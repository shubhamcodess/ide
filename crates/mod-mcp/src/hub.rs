//! One connection to each server for all agents: begun when an agent needs
//! it, ended when nobody has used it for a while.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core_fetch::programs;
use plugin_sdk::{ModuleContext, Secret, ServiceSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::client::{Client, Told, Way};
use crate::server::{self, Kind, Known, Server, Values, filled, without_secrets};
use crate::signin::{self, Token};
use crate::wire::{Http, Line, Trouble};
use crate::{R, fail, lock};

const IDLE: &str = "mcp.idle_minutes";
const SECONDS: &str = "mcp.call_seconds";
const MEMORY: &str = "mcp.memory_mb";
const LOG_LINES: usize = 500;

fn number(ctx: &ModuleContext, key: &str, usual: u64) -> u64 {
    ctx.setting(key).and_then(|v| v.as_u64()).unwrap_or(usual)
}

/// Who speaks through the bridge.
#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Who {
    #[serde(default)]
    pub(crate) server: String,
    #[serde(default)]
    pub(crate) session: Option<String>,
    #[serde(default)]
    pub(crate) agent: Option<String>,
    #[serde(default)]
    pub(crate) folder: Option<PathBuf>,
}

#[derive(Debug)]
struct Running {
    server: String,
    client: Client,
    service: Option<String>,
    pid: Option<u32>,
    since: Instant,
    last: Mutex<Instant>,
    busy: AtomicUsize,
}

struct Busy<'a>(&'a Running);

impl<'a> Busy<'a> {
    fn new(r: &'a Running) -> Self {
        r.busy.fetch_add(1, Ordering::Relaxed);
        Self(r)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::Relaxed);
        *lock(&self.0.last) = Instant::now();
    }
}

#[derive(Debug, Clone, Default)]
struct State {
    /// `starting`, `failed`, `sign_in`; what runs is not in here.
    is: &'static str,
    why: String,
    /// What the server said about where one signs in.
    header: String,
}

/// An agent that was given a server and has greeted it.
#[derive(Debug, Clone)]
struct Link {
    server: String,
    chat: Option<String>,
    agent: String,
}

#[derive(Debug, Default)]
pub(crate) struct Hub {
    running: Mutex<BTreeMap<String, Arc<Running>>>,
    states: Mutex<BTreeMap<String, State>>,
    /// One begins at a time for each server.
    begins: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
    told: Mutex<BTreeMap<String, Told>>,
    links: Mutex<Vec<Link>>,
    signing: Mutex<BTreeMap<String, Arc<AtomicBool>>>,
    reaper: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// So many were tried: each has a process name of its own.
    tries: AtomicUsize,
}

fn low(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn tell(ctx: &ModuleContext, name: &str) {
    let _ = ctx.emit("mcp.state", json!({ "name": name }));
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The last words of a program that ended or refused.
fn last_words(ctx: &ModuleContext, service: &str, values: &Values) -> String {
    let lines = ctx.service_logs(service, 12);
    let lines: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    without_secrets(&lines.join("\n"), values)
}

fn token_of(ctx: &ModuleContext, s: &Server) -> Option<Token> {
    let kept = ctx.secret(&Server::token_key(&s.name)).ok()??;
    let t: Token = serde_json::from_str(kept.expose()).ok()?;
    // One for another address is not sent here.
    (t.url == s.url).then_some(t)
}

fn keep_token(ctx: &ModuleContext, name: &str, t: &Token) -> R<()> {
    let text = serde_json::to_string(t).map_err(|e| fail(e.to_string()))?;
    ctx.set_secret(&Server::token_key(name), Secret::new(text))
}

/// What a server said of itself, for the page.
fn said(t: &Told) -> Value {
    json!({
        "version": t.version, "title": t.info["title"].as_str().or_else(|| t.info["name"].as_str()),
        "its_version": t.info["version"], "tools": t.tools.len(), "prompts": t.prompts.len(),
        "resources": t.resources.len() + t.templates.len(), "instructions": t.instructions,
    })
}

/// Refuses in the words of the protocol.
fn refusal(code: i64, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message } })
}

impl Hub {
    fn key(s: &Server, who: Option<&Who>) -> String {
        match who.and_then(|w| w.session.as_deref()).filter(|_| s.each) {
            Some(chat) => format!("{}#{chat}", low(&s.name)),
            None => low(&s.name),
        }
    }

    fn state(
        &self,
        ctx: &ModuleContext,
        key: &str,
        name: &str,
        is: &'static str,
        why: &str,
        header: &str,
    ) {
        let s = State {
            is,
            why: why.to_owned(),
            header: header.to_owned(),
        };
        if is.is_empty() {
            lock(&self.states).remove(key);
        } else {
            lock(&self.states).insert(key.to_owned(), s);
        }
        tell(ctx, name);
    }

    // -------------------------------------------------------- what was told

    fn told_file(ctx: &ModuleContext, name: &str) -> Option<PathBuf> {
        Some(
            ctx.data_dir("cache")?
                .join("mcp")
                .join(format!("{}.json", low(name))),
        )
    }

    /// What a server said the last time, if it is still the same one.
    fn told(&self, ctx: &ModuleContext, s: &Server) -> Option<Told> {
        let key = low(&s.name);
        let mark = s.mark();
        let here = lock(&self.told).get(&key).cloned();
        let t = here.or_else(|| {
            let text = std::fs::read(Self::told_file(ctx, &s.name)?).ok()?;
            let t: Told = serde_json::from_slice(&text).ok()?;
            lock(&self.told).insert(key, t.clone());
            Some(t)
        })?;
        (t.mark == mark).then_some(t)
    }

    fn learn(&self, ctx: &ModuleContext, name: &str, t: &Told) {
        if lock(&self.told).insert(low(name), t.clone()).as_ref() == Some(t) {
            return;
        }
        let Some(file) = Self::told_file(ctx, name) else {
            return;
        };
        let text = serde_json::to_vec(t).unwrap_or_default();
        let done = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&file, text));
        if let Err(e) = done {
            tracing::warn!(error = %e, "what an MCP server offers was not kept");
        }
    }

    pub(crate) fn forget(&self, ctx: &ModuleContext, name: &str) {
        lock(&self.told).remove(&low(name));
        lock(&self.states).retain(|k, _| k.split('#').next() != Some(&low(name)));
        if let Some(f) = Self::told_file(ctx, name) {
            let _ = std::fs::remove_file(f);
        }
    }

    // ------------------------------------------------------------ beginning

    async fn start_program(
        ctx: &ModuleContext,
        k: &Known,
        service: &str,
        who: Option<&Who>,
        values: &Values,
    ) -> Result<(Way, Option<u32>), Trouble> {
        let s = &k.server;
        let gone = Trouble::Gone;
        let command = filled(&s.command, values).map_err(gone)?;
        let args = s
            .args
            .iter()
            .map(|a| filled(a, values))
            .collect::<Result<Vec<_>, _>>()
            .map_err(gone)?;
        let mut env = BTreeMap::new();
        for name in &s.env {
            let v = values
                .get(&format!("env:{name}"))
                .ok_or_else(|| gone(format!("`{name}` has no value yet")))?;
            env.insert(name.clone(), filled(v, values).map_err(gone)?);
        }
        let program = if command.contains(['/', '\\']) {
            match (command.strip_prefix("~/"), home()) {
                (Some(rest), Some(h)) => h.join(rest),
                _ => PathBuf::from(&command),
            }
        } else {
            programs::find(&command)
                .ok_or_else(|| gone(format!("there is no program `{command}` on this computer")))?
        };
        if program.is_absolute() && !program.exists() {
            return Err(gone(format!(
                "there is no program `{command}` on this computer"
            )));
        }
        // `npx` looks for the `node` beside it.
        env.entry("PATH".to_owned())
            .or_insert_with(|| programs::path_with(&[&program]));
        let cwd = s
            .cwd
            .clone()
            .or_else(|| who.and_then(|w| w.folder.clone()).filter(|_| s.each))
            .or_else(|| match &s.projects[..] {
                [one] => Some(one.clone()),
                _ => home(),
            });
        let io = ctx
            .spawn_service(ServiceSpec {
                name: service.to_owned(),
                program,
                args,
                cwd,
                env,
                memory_bytes: Some(number(ctx, MEMORY, 2048).max(64) * 1024 * 1024),
                log_lines: LOG_LINES,
            })
            .await
            .map_err(|e| gone(format!("`{command}` could not be started: {e}")))?;
        Ok((
            Way::Line(Arc::new(Line::pipes(io.stdin, io.stdout))),
            io.pid,
        ))
    }

    fn http(
        ctx: &ModuleContext,
        s: &Server,
        values: &Values,
        token: Option<&Token>,
    ) -> Result<Arc<Http>, Trouble> {
        let gone = Trouble::Gone;
        let url = filled(&s.url, values).map_err(gone)?;
        let target = server::target(&url, server::plain(ctx)).map_err(gone)?;
        ctx.check_network(&target)
            .map_err(|e| gone(e.to_string()))?;
        let mut headers = Vec::new();
        for name in &s.headers {
            let v = values
                .get(&format!("header:{name}"))
                .ok_or_else(|| gone(format!("the header `{name}` has no value yet")))?;
            let v = filled(v, values).map_err(gone)?;
            if v.contains(['\r', '\n']) {
                return Err(gone(format!("the header `{name}` has more than one line")));
            }
            headers.push((name.clone(), v));
        }
        Ok(Arc::new(Http::new(url, headers, token.map(Token::bearer))))
    }

    /// Meets one over HTTP: in the way of today, then in the older one.
    async fn meet_http(
        ctx: &ModuleContext,
        k: &Known,
        values: &Values,
        token: Option<&Token>,
        old: bool,
    ) -> Result<Client, Trouble> {
        let s = &k.server;
        let events = async || {
            let line = Line::events(Self::http(ctx, s, values, token)?).await?;
            let line = Arc::new(line);
            let r = Client::meet(Way::Line(Arc::clone(&line)), s.mark(), true).await;
            if r.is_err() {
                line.close();
            }
            r
        };
        if s.kind == Kind::Sse {
            return events().await;
        }
        match Client::meet(Way::Http(Self::http(ctx, s, values, token)?), s.mark(), old).await {
            Err(e) if Client::try_older(&e) => events().await.map_err(|_| e),
            r => r,
        }
    }

    /// The connection for one who asks, begun if there is none.
    async fn connect(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        k: &Known,
        who: Option<&Who>,
    ) -> Result<Arc<Running>, Trouble> {
        let s = &k.server;
        server::may(ctx, s).map_err(Trouble::Gone)?;
        let key = Self::key(s, who);
        let begins = Arc::clone(lock(&self.begins).entry(key.clone()).or_default());
        let _one = begins.lock().await;
        let there = lock(&self.running).get(&key).cloned();
        if let Some(r) = there {
            if !r.client.is_gone() {
                return Ok(r);
            }
            self.stop_one(ctx, &key).await;
        }
        self.state(ctx, &key, &s.name, "starting", "", "");
        let r = self.begin(ctx, k, &key, who).await;
        match &r {
            Ok(_) => self.state(ctx, &key, &s.name, "", "", ""),
            Err(Trouble::SignIn(h)) => self.state(ctx, &key, &s.name, "sign_in", "", h),
            Err(e) => self.state(ctx, &key, &s.name, "failed", &e.to_string(), ""),
        }
        r
    }

    async fn begin(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        k: &Known,
        key: &str,
        who: Option<&Who>,
    ) -> Result<Arc<Running>, Trouble> {
        let s = &k.server;
        let old = self.told(ctx, s).is_some_and(|t| t.is_old());
        let service: String = format!("mcp-{key}")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '.'
                }
            })
            .collect();
        let (client, pid) = self.meet(ctx, k, &service, who, old).await?;
        self.learn(ctx, &s.name, &client.told);
        let r = Arc::new(Running {
            server: s.name.clone(),
            client,
            service: (s.kind == Kind::Stdio).then_some(service),
            pid,
            since: Instant::now(),
            last: Mutex::new(Instant::now()),
            busy: AtomicUsize::new(0),
        });
        lock(&self.running).insert(key.to_owned(), Arc::clone(&r));
        self.reap(ctx);
        Ok(r)
    }

    /// Meets a server once, whether it is kept or not. A program that was
    /// started and did not answer is ended here.
    async fn meet(
        &self,
        ctx: &ModuleContext,
        k: &Known,
        service: &str,
        who: Option<&Who>,
        old: bool,
    ) -> Result<(Client, Option<u32>), Trouble> {
        let s = &k.server;
        let values = k.values(ctx).map_err(|e| Trouble::Gone(e.to_string()))?;
        let mut pid = None;
        let met = if s.kind == Kind::Stdio {
            let mut old = old;
            loop {
                let (way, p) = Self::start_program(ctx, k, service, who, &values).await?;
                pid = p;
                let met = Client::meet(way, s.mark(), old).await;
                if met.is_ok() {
                    break met;
                }
                let words = last_words(ctx, service, &values);
                let _ = ctx.stop_service(service, 2_000).await;
                match met {
                    // Some older ones end at a question they do not know.
                    Err(Trouble::Gone(_)) if !old => old = true,
                    Err(e) if words.is_empty() => break Err(e),
                    Err(e) => break Err(Trouble::Gone(format!("{e}\n{words}"))),
                    ok => break ok,
                }
            }
        } else {
            let mut token = token_of(ctx, s);
            if token.as_ref().is_some_and(Token::old) {
                token = self.refreshed(ctx, &s.name, token).await;
            }
            match Self::meet_http(ctx, k, &values, token.as_ref(), old).await {
                Err(Trouble::SignIn(h)) if token.as_ref().is_some_and(Token::can_refresh) => {
                    let next = self.refreshed(ctx, &s.name, token).await;
                    if next.is_some() {
                        Self::meet_http(ctx, k, &values, next.as_ref(), old).await
                    } else {
                        Err(Trouble::SignIn(h))
                    }
                }
                r => r,
            }
        };
        let client = met.map_err(|e| match e {
            Trouble::Gone(t) => Trouble::Gone(without_secrets(&t, &values)),
            Trouble::Status { status, text } => Trouble::Status {
                status,
                text: without_secrets(&text, &values),
            },
            e => e,
        })?;
        Ok((client, pid))
    }

    /// Tries a server that is not kept: it is met, asked what it offers and
    /// let go. No agent gets it and nothing of it is remembered.
    pub(crate) async fn try_out(&self, ctx: &ModuleContext, k: &Known) -> Value {
        let service = format!("mcp-try-{}", self.tries.fetch_add(1, Ordering::Relaxed));
        let r = self.meet(ctx, k, &service, None, false).await;
        let v = match &r {
            Ok((client, _)) => json!({ "is": "on", "why": "", "told": said(&client.told),
                "names": client.told.tools.iter().filter_map(|t| t["name"].as_str()).collect::<Vec<_>>() }),
            Err(Trouble::SignIn(_)) => json!({ "is": "sign_in", "why": "" }),
            Err(e) => json!({ "is": "failed", "why": e.to_string() }),
        };
        if let Ok((client, _)) = r {
            client.close();
            if k.server.kind == Kind::Stdio {
                let _ = ctx.stop_service(&service, 3_000).await;
            }
        }
        v
    }

    /// A new token for an old one; none when the person has to sign in again.
    async fn refreshed(
        &self,
        ctx: &ModuleContext,
        name: &str,
        token: Option<Token>,
    ) -> Option<Token> {
        let t = token.filter(Token::can_refresh)?;
        let plain = server::plain(ctx);
        let next = tokio::task::spawn_blocking(move || t.refreshed(plain))
            .await
            .ok()?;
        match next {
            Ok(n) => {
                if let Err(e) = keep_token(ctx, name, &n) {
                    tracing::warn!(error = %e, "a renewed sign-in was not kept");
                }
                Some(n)
            }
            Err(e) => {
                tracing::debug!(server = %name, error = %e, "a sign-in was not renewed");
                None
            }
        }
    }

    // --------------------------------------------------------------- ending

    async fn stop_one(&self, ctx: &ModuleContext, key: &str) {
        let r = lock(&self.running).remove(key);
        if let Some(r) = r {
            r.client.close();
            if let Some(s) = &r.service {
                let _ = ctx.stop_service(s, 3_000).await;
            }
            tell(ctx, &r.server);
        }
    }

    /// Ends all connections to a server.
    pub(crate) async fn stop(&self, ctx: &ModuleContext, name: &str) {
        let keys: Vec<String> = lock(&self.running)
            .iter()
            .filter(|(_, r)| r.server.eq_ignore_ascii_case(name))
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            self.stop_one(ctx, &k).await;
        }
    }

    fn reap(self: &Arc<Self>, ctx: &ModuleContext) {
        let mut slot = lock(&self.reaper);
        if slot.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let (me, ctx) = (Arc::downgrade(self), ctx.clone());
        *slot = Some(tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                let Some(me) = me.upgrade() else { return };
                let minutes = number(&ctx, IDLE, 10);
                let most = Duration::from_secs(minutes.saturating_mul(60));
                let old: Vec<String> = lock(&me.running)
                    .iter()
                    .filter(|(_, r)| {
                        r.client.is_gone()
                            || (minutes > 0
                                && r.busy.load(Ordering::Relaxed) == 0
                                && lock(&r.last).elapsed() > most)
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in old {
                    me.stop_one(&ctx, &k).await;
                }
                // Nothing to look after: it begins again with the next one.
                let mut slot = lock(&me.reaper);
                if lock(&me.running).is_empty() {
                    *slot = None;
                    return;
                }
            }
        }));
    }

    pub(crate) fn close(&self) {
        if let Some(t) = lock(&self.reaper).take() {
            t.abort();
        }
        for s in std::mem::take(&mut *lock(&self.signing)).values() {
            s.store(true, Ordering::Relaxed);
        }
        for r in std::mem::take(&mut *lock(&self.running)).values() {
            r.client.close();
        }
    }

    // ----------------------------------------------------------- for agents

    pub(crate) async fn open(self: &Arc<Self>, ctx: &ModuleContext, k: &Known) -> R<Told> {
        match self.connect(ctx, k, None).await {
            Ok(r) => {
                *lock(&r.last) = Instant::now();
                Ok(r.client.told.clone())
            }
            Err(e) => Err(fail(e.to_string())),
        }
    }

    pub(crate) async fn told_or_open(self: &Arc<Self>, ctx: &ModuleContext, k: &Known) -> R<Told> {
        match self.told(ctx, &k.server) {
            Some(t) => Ok(t),
            None => self.open(ctx, k).await,
        }
    }

    /// Answers a message of an agent for a server.
    pub(crate) async fn forward(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        who: &Who,
        method: &str,
        params: Value,
    ) -> R<Value> {
        let k = server::find(ctx, &who.server).await?;
        let s = &k.server;
        if !server::enabled(ctx) {
            return Ok(refusal(-32603, "the person has switched off MCP servers"));
        }
        if let Err(e) = server::may(ctx, s) {
            return Ok(refusal(
                -32603,
                &format!("`{}` may not be used: {e}", s.name),
            ));
        }
        if s.off {
            return Ok(refusal(
                -32603,
                &format!("the person has switched off `{}`", s.name),
            ));
        }
        let list = |key: &str, all: Vec<Value>| json!({ "result": { key: all } });
        let told = async || match self.told(ctx, s) {
            Some(t) => Ok(t),
            None => self
                .connect(ctx, &k, Some(who))
                .await
                .map(|r| r.client.told.clone()),
        };
        let from_told = matches!(
            method,
            "initialize"
                | "tools/list"
                | "prompts/list"
                | "resources/list"
                | "resources/templates/list"
        );
        if from_told {
            let t = match told().await {
                Ok(t) => t,
                Err(e) => return Ok(refusal(-32603, &format!("`{}`: {e}", s.name))),
            };
            return Ok(match method {
                "initialize" => {
                    self.link(ctx, who, &s.name);
                    let has = |k: &str| t.capabilities.get(k).is_some_and(|v| !v.is_null());
                    // Only what is passed on is promised.
                    let caps: serde_json::Map<String, Value> =
                        ["tools", "prompts", "resources", "completions"]
                            .iter()
                            .filter(|k| has(k))
                            .map(|k| ((*k).to_owned(), json!({})))
                            .collect();
                    json!({ "result": { "capabilities": caps, "serverInfo": t.info, "instructions": t.instructions } })
                }
                "tools/list" => list(
                    "tools",
                    t.tools
                        .into_iter()
                        .filter(|x| !s.without.iter().any(|w| x["name"] == json!(w)))
                        .collect(),
                ),
                "prompts/list" => list("prompts", t.prompts),
                "resources/list" => list("resources", t.resources),
                _ => list("resourceTemplates", t.templates),
            });
        }
        let what = match method {
            "tools/call" | "prompts/get" => params["name"].as_str(),
            "resources/read" => params["uri"].as_str(),
            "completion/complete" => Some(""),
            "logging/setLevel" => return Ok(json!({ "result": {} })),
            _ => return Ok(refusal(-32601, &format!("`{method}` is not offered"))),
        };
        let what = what.unwrap_or_default().to_owned();
        if method == "tools/call" && s.without.contains(&what) {
            return Ok(refusal(
                -32602,
                &format!("the person has switched off the tool `{what}`"),
            ));
        }
        let at = Instant::now();
        let most = Duration::from_secs(
            s.seconds
                .unwrap_or_else(|| number(ctx, SECONDS, 300))
                .max(1),
        );
        let r = self.ask(ctx, &k, who, method, params, most).await;
        let values = || k.values(ctx).unwrap_or_default();
        let (failed, why) = match &r {
            Err(e) => (true, without_secrets(&e.to_string(), &values())),
            Ok(v) if v["isError"] == true => (
                true,
                without_secrets(
                    v["content"][0]["text"].as_str().unwrap_or_default(),
                    &values(),
                ),
            ),
            Ok(_) => (false, String::new()),
        };
        if method != "completion/complete" {
            // Where a thing lies may hold a secret in its query.
            let what = if method == "resources/read" {
                what.split('?').next().unwrap_or_default()
            } else {
                &what
            };
            let seen: String = why.chars().take(300).collect();
            ctx.record(
                "mcp.called",
                None,
                json!({
                    "server": s.name, "what": what, "agent": who.agent, "chat": who.session,
                    "ms": u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX),
                    "failed": failed, "why": seen,
                }),
            )
            .await?;
        }
        Ok(match r {
            Ok(v) => json!({ "result": v }),
            Err(Trouble::Says { code, .. }) => refusal(code, &why),
            Err(Trouble::SignIn(_)) => {
                json!({ "result": { "isError": true, "content": [{ "type": "text",
                "text": format!("The person has to sign in to `{}` first: in the IDE, Agent activity, MCP servers. Tell them, and go on without it.", s.name) }] } })
            }
            Err(_) if method == "tools/call" => {
                json!({ "result": { "isError": true, "content": [{ "type": "text", "text": format!("`{}`: {why}", s.name) }] } })
            }
            Err(_) => refusal(-32603, &why),
        })
    }

    async fn ask(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        k: &Known,
        who: &Who,
        method: &str,
        params: Value,
        most: Duration,
    ) -> Result<Value, Trouble> {
        let key = Self::key(&k.server, Some(who));
        let mut again = true;
        loop {
            let r = self.connect(ctx, k, Some(who)).await?;
            let busy = Busy::new(&r);
            let e = match r.client.ask(method, params.clone(), most).await {
                Ok(v) => return Ok(v),
                Err(e) => e,
            };
            drop(busy);
            match &e {
                // It was not carried out: with a new token or a new session
                // it can be sent once more.
                Trouble::SignIn(h) => {
                    self.stop_one(ctx, &key).await;
                    let fresh = again
                        && self
                            .refreshed(ctx, &k.server.name, token_of(ctx, &k.server))
                            .await
                            .is_some();
                    if !fresh {
                        self.state(ctx, &key, &k.server.name, "sign_in", "", h);
                        return Err(e);
                    }
                }
                Trouble::Lost if again => self.stop_one(ctx, &key).await,
                Trouble::Gone(_) if r.client.is_gone() => {
                    let words = r.service.as_deref().map_or_else(String::new, |s| {
                        last_words(ctx, s, &k.values(ctx).unwrap_or_default())
                    });
                    self.stop_one(ctx, &key).await;
                    let why = format!("it ended while it worked\n{words}")
                        .trim()
                        .to_owned();
                    self.state(ctx, &key, &k.server.name, "failed", &why, "");
                    return Err(Trouble::Gone(why));
                }
                _ => return Err(e),
            }
            again = false;
        }
    }

    fn link(&self, ctx: &ModuleContext, who: &Who, name: &str) {
        let l = Link {
            server: name.to_owned(),
            chat: who.session.clone(),
            agent: who.agent.clone().unwrap_or_default(),
        };
        let mut all = lock(&self.links);
        all.retain(|x| x.server != l.server || x.chat != l.chat);
        all.push(l);
        drop(all);
        tell(ctx, name);
    }

    /// Somebody uses it no more: a session with one server, a session as a
    /// whole, or all sessions of an agent whose program ended.
    pub(crate) async fn left(&self, ctx: &ModuleContext, who: &Who) {
        let of = |l: &Link| {
            (who.server.is_empty() || l.server.eq_ignore_ascii_case(&who.server))
                && match &who.session {
                    Some(_) => l.chat == who.session,
                    None if who.server.is_empty() => who.agent.as_ref() == Some(&l.agent),
                    None => l.chat.is_none(),
                }
        };
        let mut gone = Vec::new();
        lock(&self.links).retain(|l| {
            let of = of(l);
            if of {
                gone.push((l.server.clone(), l.chat.clone()));
            }
            !of
        });
        for (server, chat) in gone {
            // One of its own is of no use to others.
            if let Some(chat) = &chat {
                self.stop_one(ctx, &format!("{}#{chat}", low(&server)))
                    .await;
            }
            tell(ctx, &server);
        }
    }

    // ---------------------------------------------------------- for people

    /// How a server is doing.
    pub(crate) fn seen(&self, ctx: &ModuleContext, s: &Server) -> Value {
        let mine = |key: &str| key.split('#').next() == Some(&low(&s.name));
        let runs: Vec<Value> = lock(&self.running)
            .iter()
            .filter(|(k, r)| mine(k) && !r.client.is_gone())
            .map(|(k, r)| {
                json!({
                    "chat": k.split_once('#').map(|(_, c)| c), "pid": r.pid,
                    "seconds": r.since.elapsed().as_secs(), "busy": r.busy.load(Ordering::Relaxed),
                    "events": matches!((r.client.way(), s.kind), (Way::Line(_), Kind::Http | Kind::Sse)),
                })
            })
            .collect();
        let state = lock(&self.states)
            .iter()
            .filter(|(k, _)| mine(k))
            .map(|(_, v)| v.clone())
            .next_back()
            .unwrap_or_default();
        let is = if state.is == "starting" || (runs.is_empty() && !state.is.is_empty()) {
            state.is
        } else if runs.is_empty() {
            "off"
        } else {
            "on"
        };
        let links: Vec<Value> = lock(&self.links)
            .iter()
            .filter(|l| l.server.eq_ignore_ascii_case(&s.name))
            .map(|l| json!({ "chat": l.chat, "agent": l.agent }))
            .collect();
        let told = self.told(ctx, s).map(|t| said(&t));
        json!({
            "is": is, "why": state.why, "runs": runs, "links": links, "told": told,
            "signing": lock(&self.signing).contains_key(&low(&s.name)),
        })
    }

    /// What it printed beside its messages.
    pub(crate) fn log(&self, ctx: &ModuleContext, k: &Known) -> Vec<String> {
        let values = k.values(ctx).unwrap_or_default();
        let mut names = vec![format!("mcp-{}", low(&k.server.name))];
        names.extend(
            lock(&self.running)
                .values()
                .filter(|r| r.server == k.server.name)
                .filter_map(|r| r.service.clone()),
        );
        names.dedup();
        names
            .iter()
            .flat_map(|n| ctx.service_logs(n, LOG_LINES))
            .map(|l| without_secrets(&l, &values))
            .collect()
    }

    /// Begins to sign in, and tells the address for the browser. The rest
    /// happens when the person is done there.
    pub(crate) async fn sign_in(self: &Arc<Self>, ctx: &ModuleContext, k: &Known) -> R<Value> {
        let s = &k.server;
        if s.kind == Kind::Stdio {
            return Err(fail("a program signs in by itself; see what it prints"));
        }
        server::may(ctx, s).map_err(fail)?;
        self.stop_signing(&s.name);
        let values = k.values(ctx)?;
        let header = lock(&self.states)
            .iter()
            .find(|(key, st)| key.split('#').next() == Some(&low(&s.name)) && !st.header.is_empty())
            .map(|(_, st)| st.header.clone())
            .unwrap_or_default();
        let want = signin::Want {
            url: s.url.clone(),
            header,
            client_id: s.client_id.clone(),
            client_secret: values.get("client_secret").cloned().unwrap_or_default(),
            scopes: s.scopes.clone(),
            port: s.callback_port,
            plain: server::plain(ctx),
        };
        let begun = tokio::task::spawn_blocking(move || signin::begin(&want))
            .await
            .map_err(|e| fail(e.to_string()))?
            .map_err(fail)?;
        let r = json!({ "url": begun.url, "host": begun.host });
        let stop = Arc::clone(&begun.stop);
        lock(&self.signing).insert(low(&s.name), Arc::clone(&stop));
        let (me, ctx, k) = (Arc::clone(self), ctx.clone(), k.clone());
        tell(&ctx, &s.name);
        tokio::spawn(async move {
            let name = &k.server.name;
            let done = tokio::task::spawn_blocking(move || begun.finish()).await;
            {
                let mut all = lock(&me.signing);
                if all.get(&low(name)).is_some_and(|s| Arc::ptr_eq(s, &stop)) {
                    all.remove(&low(name));
                }
            }
            if stop.load(Ordering::Relaxed) {
                tell(&ctx, name);
                return;
            }
            let kept = match done {
                Ok(Ok(t)) => keep_token(&ctx, name, &t).map_err(|e| e.to_string()),
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.to_string()),
            };
            match kept {
                Ok(()) => {
                    me.stop(&ctx, name).await;
                    let _ = me.open(&ctx, &k).await;
                }
                Err(e) => me.state(&ctx, &low(name), name, "failed", &e, ""),
            }
        });
        Ok(r)
    }

    pub(crate) fn stop_signing(&self, name: &str) {
        if let Some(s) = lock(&self.signing).remove(&low(name)) {
            s.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the person is signed in there.
    pub(crate) fn signed_in(ctx: &ModuleContext, s: &Server) -> bool {
        s.kind != Kind::Stdio
            && matches!(
                ctx.peek_secret(&Server::token_key(&s.name)),
                Ok(p) if !matches!(p, plugin_sdk::Peek::Absent)
            )
    }

    pub(crate) async fn sign_out(&self, ctx: &ModuleContext, name: &str) -> R<()> {
        self.stop(ctx, name).await;
        ctx.delete_secret(&Server::token_key(name))?;
        tell(ctx, name);
        Ok(())
    }
}
