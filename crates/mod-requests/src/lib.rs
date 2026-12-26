//! Built-in module for HTTP requests that a person sends (ADR-0069).
//!
//! A request goes to an application that runs here or to any address. It can
//! be kept in a group; kept requests and environments (named sets of
//! variables) belong to a place, the folder of an organisation or project.
//! What was sent is listed without its secrets. Tokens, passwords and secret
//! variables live in the keychain, never in the ledger or a file.
//!
//! Only the public plugin contract is used (rule M2).

mod model;
mod openapi;
mod projection;
mod send;
mod sent;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, Secret, async_trait};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use model::{Auth, Body, KEPT, Pair, Request, Secrets};
pub use openapi::{Description, Operation};
pub use projection::RequestsProjector;
use sent::{Before, Sent};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "requests.list",
    "requests.send",
    "requests.wait",
    "requests.stop",
    "requests.save",
    "requests.remove",
    "requests.restore",
    "requests.env.save",
    "requests.env.remove",
    "requests.forget",
    "requests.openapi",
];

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

static COUNT: AtomicU64 = AtomicU64::new(0);
fn new_id(kind: char) -> String {
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{kind}{:x}-{n:x}", now_ms())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A variable of an environment.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Var {
    name: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    secret: bool,
}
/// A named set of variables.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Env {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default)]
    place: String,
    #[serde(default)]
    vars: Vec<Var>,
}

/// How long an answer may take, in seconds; 0 is without end.
const TIMEOUT: &str = "requests.timeout_seconds";
const TIMEOUT_SECONDS: u64 = 60;

/// A request that waits for its answer.
#[derive(Debug, Clone)]
struct OnWay {
    agent: ureq::Agent,
    /// Told once it may take as long as it takes.
    unhurried: Arc<Notify>,
}
type OnWays = Arc<Mutex<HashMap<String, OnWay>>>;
/// Ends the request when nobody waits for it any more.
struct Waiting {
    ways: OnWays,
    ticket: String,
}
impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(w) = lock(&self.ways).remove(&self.ticket) {
            w.agent.shutdown();
        }
    }
}

/// The requests module.
#[derive(Debug, Default)]
pub struct RequestsModule {
    on_way: OnWays,
    before: Mutex<Before>,
    /// Removed in this session, with their secrets, so that it can be undone.
    gone: Mutex<HashMap<String, (Request, Secrets)>>,
}

impl RequestsModule {
    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::default()), vec![Box::new(RequestsProjector)])
    }

    /// The secrets of a kept request, or of one that was sent.
    fn secrets(&self, ctx: &ModuleContext, id: &str) -> R<Secrets> {
        if id.is_empty() {
            return Ok(Secrets::new());
        }
        if let Some(s) = lock(&self.before).secrets(id) {
            return Ok(s);
        }
        read_secrets(ctx, id)
    }

    /// With its secrets put back, from the request it was made from.
    fn whole(&self, ctx: &ModuleContext, r: Request, from: &str) -> R<Request> {
        if !serde_json::to_string(&r).is_ok_and(|t| t.contains(KEPT)) {
            return Ok(r);
        }
        let known = self.secrets(ctx, from)?;
        let (r, missing) = model::fill(r, &known);
        if missing.is_empty() {
            Ok(r)
        } else {
            Err(fail(format!(
                "Type {} again: it was only kept while the program ran.",
                missing.join(" and ")
            )))
        }
    }

    async fn send(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            request: Request,
            #[serde(default)]
            base: String,
            #[serde(default)]
            env: String,
            #[serde(default)]
            from: String,
            /// Names it for `requests.wait` and `requests.stop`.
            #[serde(default)]
            ticket: String,
            /// Without a limit, such as while the program is debugged.
            #[serde(default)]
            unhurried: bool,
            /// Those of the file it is written in; they win over the environment.
            #[serde(default)]
            vars: Vec<(String, String)>,
        }
        let p: P = params(p)?;
        let whole = self.whole(ctx, p.request, &p.from)?;
        let vars = model::layered(vars_of(ctx, &p.env).await?, &p.vars).map_err(fail)?;
        let ready = model::ready(whole.clone(), &p.base, &vars).map_err(fail)?;
        let (host, port) = send::target(&ready.url).map_err(fail)?;
        ctx.check_network(&format!("{host}:{port}"))?;
        let seconds = ctx
            .setting(TIMEOUT)
            .and_then(|v| v.as_u64())
            .unwrap_or(TIMEOUT_SECONDS);
        let to = ready
            .url
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .to_owned();
        let agent = send::agent(&ready).map_err(fail)?;
        let way = OnWay {
            agent: agent.clone(),
            unhurried: Arc::new(Notify::new()),
        };
        let ticket = if p.ticket.is_empty() {
            new_id('t')
        } else {
            p.ticket
        };
        lock(&self.on_way).insert(ticket.clone(), way.clone());
        let waiting = Waiting {
            ways: self.on_way.clone(),
            ticket,
        };
        let too_long = async {
            if seconds == 0 || p.unhurried {
                std::future::pending::<()>().await;
            }
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(seconds)) => {}
                () = way.unhurried.notified() => std::future::pending().await,
            }
        };
        let answer = tokio::select! {
            r = tokio::task::spawn_blocking(move || send::send(&ready, &agent)) => {
                r.map_err(|e| fail(e.to_string()))?
            }
            () = too_long => Err(format!("{host}:{port} did not answer within {seconds} s.")),
        };
        drop(waiting);
        let (shown, secrets) = model::hide(whole);
        let id = new_id('s');
        let got = answer.as_ref().ok();
        let entry = Sent {
            id: id.clone(),
            at_ms: now_ms(),
            request: shown,
            to,
            status: got
                .and_then(|a| a["status"].as_u64())
                .and_then(|s| u16::try_from(s).ok()),
            ms: got.and_then(|a| a["ms"].as_u64()).unwrap_or(0),
            short: false,
        };
        lock(&self.before).add(cache(ctx).as_deref(), entry, secrets);
        match answer {
            Ok(mut a) => {
                a["sent"] = json!(id);
                Ok(a)
            }
            Err(e) => Err(fail(e)),
        }
    }

    async fn save(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            request: Request,
            #[serde(default)]
            from: String,
        }
        let p: P = params(p)?;
        let mut r = p.request;
        r.name = r.name.trim().to_owned();
        r.group = r.group.trim().to_owned();
        if r.name.is_empty() {
            return Err(fail("a request needs a name"));
        }
        if r.id.is_empty() {
            r.id = new_id('r');
        }
        let whole = self.whole(ctx, r, &p.from)?;
        keep(ctx, whole).await
    }

    async fn remove(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            ids: Vec<String>,
        }
        let p: P = params(p)?;
        let mut removed = Vec::new();
        for id in p.ids {
            let Some(r) = one::<Request>(ctx, "requests_kept", &id).await? else {
                continue;
            };
            let secrets = read_secrets(ctx, &id)?;
            ctx.record("requests.removed", None, json!({ "id": id }))
                .await?;
            if !secrets.is_empty() {
                ctx.delete_secret(&secret_key(&id))?;
            }
            lock(&self.gone).insert(id.clone(), (r, secrets));
            removed.push(id);
        }
        Ok(json!({ "removed": removed }))
    }

    async fn restore(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            ids: Vec<String>,
        }
        let p: P = params(p)?;
        for id in &p.ids {
            let was = lock(&self.gone).remove(id);
            let (r, secrets) = was.ok_or_else(|| fail("it cannot be brought back any more"))?;
            keep(ctx, model::fill(r, &secrets).0).await?;
        }
        Ok(json!({ "restored": p.ids }))
    }
}

fn cache(ctx: &ModuleContext) -> Option<PathBuf> {
    ctx.data_dir("cache")
}

fn secret_key(id: &str) -> String {
    format!("requests/{id}")
}

fn read_secrets(ctx: &ModuleContext, id: &str) -> R<Secrets> {
    Ok(ctx
        .secret(&secret_key(id))?
        .and_then(|s| serde_json::from_str(s.expose()).ok())
        .unwrap_or_default())
}

fn write_secrets(ctx: &ModuleContext, id: &str, secrets: &Secrets, had: bool) -> R<()> {
    let key = secret_key(id);
    if secrets.is_empty() {
        return if had { ctx.delete_secret(&key) } else { Ok(()) };
    }
    let text = serde_json::to_string(secrets).map_err(|e| fail(e.to_string()))?;
    ctx.set_secret(&key, Secret::new(text))
}

/// Secrets first: a request never says that something is kept which is not.
async fn keep(ctx: &ModuleContext, whole: Request) -> R<Value> {
    let had = one::<Value>(ctx, "requests_kept", &whole.id)
        .await?
        .is_some_and(|v| v.to_string().contains(KEPT));
    let (shown, secrets) = model::hide(whole);
    write_secrets(ctx, &shown.id, &secrets, had)?;
    ctx.record("requests.saved", None, json!({ "request": shown }))
        .await?;
    Ok(json!({ "request": shown }))
}

async fn all<T: DeserializeOwned>(ctx: &ModuleContext, table: &str, place: &str) -> R<Vec<T>> {
    let sql = format!("SELECT body FROM {table} WHERE place = ?1 ORDER BY seq");
    let rows = ctx.query(&sql, vec![json!(place)]).await?;
    Ok(rows.iter().filter_map(body_of).collect())
}

async fn one<T: DeserializeOwned>(ctx: &ModuleContext, table: &str, id: &str) -> R<Option<T>> {
    let sql = format!("SELECT body FROM {table} WHERE id = ?1");
    let rows = ctx.query(&sql, vec![json!(id)]).await?;
    Ok(rows.first().and_then(body_of))
}

fn body_of<T: DeserializeOwned>(row: &Value) -> Option<T> {
    serde_json::from_str(row.get("body")?.as_str()?).ok()
}

async fn vars_of(ctx: &ModuleContext, id: &str) -> R<BTreeMap<String, String>> {
    if id.is_empty() {
        return Ok(BTreeMap::new());
    }
    let env: Env = one(ctx, "requests_envs", id)
        .await?
        .ok_or_else(|| fail("this environment is not there any more"))?;
    let secrets = if env.vars.iter().any(|v| v.secret) {
        read_secrets(ctx, id)?
    } else {
        Secrets::new()
    };
    Ok(env
        .vars
        .into_iter()
        .filter_map(|v| {
            let value = if v.secret {
                secrets.get(&v.name)?.clone()
            } else {
                v.value
            };
            Some((v.name, value))
        })
        .collect())
}

async fn env_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        env: Env,
    }
    let mut env = params::<P>(p)?.env;
    env.name = env.name.trim().to_owned();
    if env.name.is_empty() {
        return Err(fail("an environment needs a name"));
    }
    if env.id.is_empty() {
        env.id = new_id('e');
    }
    let had = one::<Env>(ctx, "requests_envs", &env.id)
        .await?
        .is_some_and(|e| e.vars.iter().any(|v| v.secret));
    let known = if had {
        read_secrets(ctx, &env.id)?
    } else {
        Secrets::new()
    };
    let mut secrets = Secrets::new();
    env.vars.retain(|v| !v.name.trim().is_empty());
    for v in &mut env.vars {
        v.name = v.name.trim().to_owned();
        if !v.secret {
            continue;
        }
        let typed = std::mem::replace(&mut v.value, KEPT.to_owned());
        let value = if typed == KEPT {
            known.get(&v.name).cloned()
        } else {
            Some(typed)
        };
        if let Some(value) = value {
            secrets.insert(v.name.clone(), value);
        }
    }
    write_secrets(ctx, &env.id, &secrets, had)?;
    ctx.record("requests.env.saved", None, json!({ "env": env }))
        .await?;
    Ok(json!({ "env": env }))
}

/// Where applications describe what they offer: springdoc, Springfox, Quarkus.
const DESCRIBED_AT: &[&str] = &[
    "/v3/api-docs",
    "/v2/api-docs",
    "/q/openapi?format=json",
    "/openapi.json",
];

/// Reads a description from a text, a file, or a running application.
async fn openapi(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    #[serde(default)]
    struct P {
        text: Option<String>,
        path: PathBuf,
        /// The address of an application.
        base: String,
    }
    impl Default for P {
        fn default() -> Self {
            Self {
                text: None,
                path: PathBuf::new(),
                base: String::new(),
            }
        }
    }
    let p: P = params(p)?;
    if !p.base.is_empty() {
        let (host, port) = send::target(&p.base).map_err(fail)?;
        ctx.check_network(&format!("{host}:{port}"))?;
    }
    let read = move || -> Result<openapi::Description, String> {
        if !p.base.is_empty() {
            return described(p.base.trim_end_matches('/'));
        }
        let text = match p.text {
            Some(t) => t,
            None => {
                let said = |e: std::io::Error| format!("The file cannot be read: {e}");
                if std::fs::metadata(&p.path).map_err(said)?.len() > openapi::MOST {
                    return Err("The file is larger than 20 MB.".to_owned());
                }
                std::fs::read_to_string(&p.path).map_err(said)?
            }
        };
        openapi::read(&text, &p.path)
    };
    let d = tokio::time::timeout(
        Duration::from_secs(TIMEOUT_SECONDS),
        tokio::task::spawn_blocking(read),
    )
    .await
    .map_err(|_| fail("It took too long."))?
    .map_err(|e| fail(e.to_string()))?
    .map_err(fail)?;
    serde_json::to_value(d).map_err(|e| fail(e.to_string()))
}

fn described(base: &str) -> Result<openapi::Description, String> {
    let mut last = String::new();
    for at in DESCRIBED_AT {
        let r = Request {
            url: format!("{base}{at}"),
            ..Request::default()
        };
        let a = send::send(&r, &send::agent(&r)?)?;
        if a["status"] != 200 {
            last = format!("{at} answered {}", a["status"]);
            continue;
        }
        if a["cut"] == true {
            return Err("Its description is larger than 4 MB.".to_owned());
        }
        match openapi::read(
            a["body"].as_str().unwrap_or_default(),
            std::path::Path::new(""),
        ) {
            Ok(d) => return Ok(d),
            Err(e) => last = format!("{at}: {e}"),
        }
    }
    Err(format!(
        "This application gives no OpenAPI description ({last}). In Spring, the library springdoc-openapi makes one."
    ))
}

#[async_trait]
impl Module for RequestsModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.requests".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(1),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["panel:requests", "command:requests.*"]),
            },
            permissions: plugin_sdk::Permissions {
                // Wherever the person sends it.
                network: strings(&["*"]),
                secrets: strings(&["requests/*"]),
                fs: strings(&["cache:write"]),
                process: false,
                commands: Vec::new(),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["requests.*"]),
            },
        }
    }

    async fn deactivate(&self) {
        let ways: Vec<OnWay> = lock(&self.on_way).drain().map(|(_, w)| w).collect();
        for w in ways {
            w.agent.shutdown();
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct At {
            #[serde(default)]
            place: String,
            #[serde(default)]
            id: Option<String>,
        }
        match command {
            "requests.list" => {
                let at: At = params(p)?;
                let kept: Vec<Request> = all(ctx, "requests_kept", &at.place).await?;
                let envs: Vec<Env> = all(ctx, "requests_envs", &at.place).await?;
                let sent: Vec<Sent> = lock(&self.before)
                    .list(cache(ctx).as_deref())
                    .iter()
                    .filter(|s| s.request.place == at.place)
                    .cloned()
                    .collect();
                Ok(json!({ "kept": kept, "envs": envs, "sent": sent }))
            }
            "requests.openapi" => openapi(ctx, p).await,
            "requests.send" => self.send(ctx, p).await,
            // It may take as long as it takes from now on.
            "requests.wait" => {
                let id = params::<At>(p)?.id.unwrap_or_default();
                let way = lock(&self.on_way).get(&id).cloned();
                if let Some(w) = &way {
                    w.unhurried.notify_one();
                }
                Ok(json!({ "waits": way.is_some() }))
            }
            "requests.stop" => {
                let id = params::<At>(p)?.id.unwrap_or_default();
                let way = lock(&self.on_way).remove(&id);
                let stopped = way.map(|w| w.agent.shutdown()).is_some();
                Ok(json!({ "stopped": stopped }))
            }
            "requests.save" => self.save(ctx, p).await,
            "requests.remove" => self.remove(ctx, p).await,
            "requests.restore" => self.restore(ctx, p).await,
            "requests.env.save" => env_save(ctx, p).await,
            "requests.env.remove" => {
                let id = params::<At>(p)?.id.unwrap_or_default();
                let env: Option<Env> = one(ctx, "requests_envs", &id).await?;
                let env = env.ok_or_else(|| fail("this environment is not there any more"))?;
                ctx.record("requests.env.removed", None, json!({ "id": id }))
                    .await?;
                write_secrets(ctx, &id, &Secrets::new(), env.vars.iter().any(|v| v.secret))?;
                Ok(json!({ "removed": id }))
            }
            "requests.forget" => {
                let at: At = params(p)?;
                lock(&self.before).forget(cache(ctx).as_deref(), at.id.as_deref(), &at.place);
                Ok(Value::Null)
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}
