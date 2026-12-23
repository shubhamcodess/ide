//! Pull requests of the repositories in a workspace (northstar §9.7,
//! ADR-0044): the lists, and one with its text and checks.
//!
//! Questions to the server's API live here, what the person wrote and has not
//! sent (`review`, `talk`; ADR-0059), and what changes one (`act`; ADR-0060). The commits and files of a
//! pull request come through git (`git.fetch.pull`), so looking at one works
//! with an SSH key alone. What was read last is kept on this computer and is
//! shown while there is no network. A key is chosen by the access module; no
//! answer ever holds one.

mod act;
mod projection;
pub mod read;
pub mod review;
mod talk;

pub use projection::PullsProjector;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use host_github::{Answer, Client, HostError};
use plugin_sdk::{Manifest, Module, ModuleContext, Peek, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "pulls.list",
    "pulls.get",
    "pulls.threads",
    "pulls.thread.resolve",
    "pulls.draft.save",
    "pulls.draft.drop",
    "pulls.review.plan",
    "pulls.review.send",
    "pulls.new",
    "pulls.people",
    "pulls.open",
    "pulls.merge.plan",
    "pulls.merge",
    "pulls.change",
    "pulls.checks.rerun",
    "pulls.suggestion.commit",
];

/// Repositories in one question: more would run into GitHub's time limit.
const TOGETHER: usize = 6;
/// Marks one pull request among what is kept, and how many of them stay.
const PAGE: &str = "page:";
const PAGES: usize = 120;
/// Questions at the same time.
const AT_ONCE: usize = 4;

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

async fn blocking<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))
}

/// The module.
#[derive(Debug, Default)]
pub struct PullsModule {
    /// The last list of each `server/owner/name` and the last pages; `None`
    /// until the file is read.
    kept: Mutex<Option<HashMap<String, Value>>>,
    /// One review goes out at a time, and its draft stands still meanwhile.
    sending: tokio::sync::Mutex<()>,
}

/// Where a repository's pull requests are.
#[derive(Debug, Clone)]
struct Place {
    root: String,
    remote: String,
    server: String,
    repo: String,
    url: String,
    /// The repository that branches go to: a fork, where there is one.
    pushes: String,
}

impl Place {
    fn id(&self) -> String {
        format!("{}/{}", self.server, self.repo).to_ascii_lowercase()
    }

    /// Any folder of the repository leads to it; `None` without a server.
    async fn of(ctx: &ModuleContext, root: &str) -> R<Option<Self>> {
        let w = ctx.invoke("git.web", json!({ "root": root })).await?;
        let s = |k: &str| w[k].as_str().map(str::to_owned);
        Ok((|| {
            Some(Self {
                root: root.to_owned(),
                remote: s("remote")?,
                server: s("host")?,
                repo: s("repo")?,
                url: s("url")?,
                pushes: s("pushes").or_else(|| s("repo"))?,
            })
        })())
    }
}

/// A key ready to ask with, and its id.
struct Ready {
    client: Client,
    key: Value,
}

/// Why nothing new could be read, with what the person can do about it.
fn problem(e: &HostError, key: &Value) -> Value {
    let (kind, url) = match e {
        HostError::Offline { .. } | HostError::Decode { .. } => ("offline", None),
        HostError::Wait { .. } => ("wait", None),
        HostError::Refused { status: 401, .. } => ("renew", None),
        HostError::Refused { sso: Some(u), .. } => ("sso", Some(u.clone())),
        HostError::Refused { .. } | HostError::Locked { .. } => ("refused", None),
    };
    let message = match e {
        HostError::Offline { host, .. } => format!("{host} could not be reached."),
        _ => e.to_string(),
    };
    json!({ "kind": kind, "message": message, "key": key, "url": url })
}

fn no_key(server: &str) -> Value {
    json!({ "kind": "sign_in", "message": format!("Sign in to {server} to see its pull requests.") })
}

/// No key opens the repository: what each one was told. Said by owner, so that
/// twelve repositories of one organisation are one line.
fn not_opened(at: &Place, tried: &[Value]) -> Value {
    let owner = at.repo.split('/').next().unwrap_or_default();
    let all = |why: &str| tried.iter().all(|t| t["why"] == why);
    if tried.is_empty() {
        return no_key(&at.server);
    }
    if all("offline") {
        return json!({ "kind": "offline", "message": format!("{} could not be reached.", at.server) });
    }
    if all("wait") {
        return json!({ "kind": "wait", "message": tried[0]["said"] });
    }
    let told: Vec<String> = tried
        .iter()
        .map(|t| {
            // One kept before anybody asked whose it is has only its server's name.
            let name = t["key"]["name"]
                .as_str()
                .filter(|n| *n != at.server)
                .unwrap_or("A key of an unknown account");
            match t["why"].as_str().unwrap_or_default() {
                "locked" => format!("{name} is locked in the keychain."),
                "expired" => format!("{name} is no longer accepted."),
                "sso" => format!("{name} has to be approved there (single sign-on)."),
                "unseen" => format!("{name} has no access."),
                "offline" => format!("{name} could not be asked."),
                _ => format!(
                    "{name}: {}.",
                    t["said"]
                        .as_str()
                        .unwrap_or("refused")
                        .trim_end_matches('.')
                ),
            }
        })
        .collect();
    json!({ "kind": "unseen", "owner": owner, "tried": tried,
            "message": format!("None of your keys opens the repositories of {owner}. {}", told.join(" ")) })
}

/// The key for the API of a place, or what is in the way.
async fn ready(ctx: &ModuleContext, at: &Place, refused: Option<&str>) -> R<Result<Ready, Value>> {
    let a = match ctx
        .invoke(
            "access.api",
            json!({ "url": at.url, "repo": at.repo, "refused": refused }),
        )
        .await
    {
        Ok(a) => a,
        Err(PluginError::UnknownCommand(_)) => return Ok(Err(no_key(&at.server))),
        Err(e) => {
            return Ok(Err(json!({ "kind": "refused", "message": e.to_string() })));
        }
    };
    let (Some(secret), Some(api), Some(id)) = (
        a["secret"].as_str().map(str::to_owned),
        a["api"].as_str().map(str::to_owned),
        a["key"]["id"].as_str().map(str::to_owned),
    ) else {
        let tried = a["tried"].as_array().map_or(&[][..], Vec::as_slice);
        return Ok(Err(not_opened(at, tried)));
    };
    if refused.is_some() && a["renewed"] != true {
        return Ok(Err(Value::Null));
    }
    ctx.check_network(&at.server)?;
    let c = ctx.clone();
    let token = blocking(move || c.peek_secret(&secret)).await??;
    let key = a["key"].clone();
    let Peek::Here(token) = token else {
        return Ok(Err(json!({ "kind": "renew", "key": key,
            "message": format!("The key {} is no longer in the keychain.", key["name"].as_str().unwrap_or(&id)) })));
    };
    Ok(match Client::new(&api, &id, token) {
        Ok(client) => Ok(Ready { client, key }),
        Err(e) => Err(problem(&e, &key)),
    })
}

/// Asks a question, and once more when the key could renew itself.
async fn ask(
    ctx: &ModuleContext,
    at: &Place,
    r: &Ready,
    text: String,
    vars: Value,
) -> R<Result<Value, Value>> {
    asked(ctx, at, r, move |c| c.query(&text, &vars)).await
}

/// The same for what only the older API can do.
async fn post(
    ctx: &ModuleContext,
    at: &Place,
    r: &Ready,
    path: String,
    body: Value,
) -> R<Result<Value, Value>> {
    asked(ctx, at, r, move |c| c.post(&path, &body)).await
}

async fn asked<F>(ctx: &ModuleContext, at: &Place, r: &Ready, how: F) -> R<Result<Value, Value>>
where
    F: Fn(&Client) -> Result<Answer, HostError> + Send + Sync + 'static,
{
    let how = Arc::new(how);
    let go = |c: Client| {
        let how = Arc::clone(&how);
        blocking(move || how(&c).map(|a| a.body))
    };
    let e = match go(r.client.clone()).await? {
        Ok(b) => return Ok(Ok(b)),
        Err(e) => e,
    };
    if matches!(e, HostError::Refused { status: 401, .. })
        && let Ok(again) = ready(ctx, at, r.key["id"].as_str()).await?
    {
        return Ok(go(again.client).await?.map_err(|e| problem(&e, &again.key)));
    }
    Ok(Err(problem(&e, &r.key)))
}

#[derive(Deserialize)]
struct List {
    /// Folders of the workspace; several of one repository count once.
    roots: Vec<String>,
    /// Only what was read before.
    #[serde(default)]
    kept: bool,
    /// Nobody clicked: leave the key enough for when somebody does.
    #[serde(default)]
    quiet: bool,
}

#[derive(Deserialize)]
struct Get {
    root: String,
    number: u64,
}

impl PullsModule {
    /// The module and the projector of its drafts, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::default()), vec![Box::new(PullsProjector)])
    }

    fn kept(&self, ctx: &ModuleContext) -> MutexGuard<'_, Option<HashMap<String, Value>>> {
        let mut k = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if k.is_none() {
            *k = Some(
                file(ctx)
                    .and_then(|f| std::fs::read(f).ok())
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default(),
            );
        }
        k
    }

    fn keep(&self, ctx: &ModuleContext, new: Vec<(String, Value)>) {
        if new.is_empty() {
            return;
        }
        let mut k = self.kept(ctx);
        let all = k.get_or_insert_default();
        all.extend(new);
        let mut pages: Vec<(u64, String)> = all
            .iter()
            .filter(|(id, _)| id.starts_with(PAGE))
            .map(|(id, v)| (v["at"].as_u64().unwrap_or(0), id.clone()))
            .collect();
        pages.sort_unstable_by(|a, b| b.cmp(a));
        for (_, old) in pages.drain(PAGES.min(pages.len())..) {
            all.remove(&old);
        }
        // Only a copy of what the server has: losing it costs one question.
        if let (Some(f), Ok(b)) = (file(ctx), serde_json::to_vec(all)) {
            let part = f.with_extension("part");
            let done = f
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&part, b))
                .and_then(|()| std::fs::rename(&part, &f));
            if let Err(e) = done {
                tracing::debug!(target: "pulls", error = %e, "list not kept");
            }
        }
    }

    async fn list(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: List = params(p)?;
        let mut places: BTreeMap<String, Place> = BTreeMap::new();
        let mut looking = tokio::task::JoinSet::new();
        for root in q.roots {
            let ctx = ctx.clone();
            looking.spawn(async move { Place::of(&ctx, &root).await });
        }
        let mut found = Vec::new();
        while let Some(r) = looking.join_next().await {
            // A folder that is gone or is no repository has none.
            if let Ok(Ok(Some(at))) = r {
                found.push(at);
            }
        }
        // The same folder each time, whatever came back first.
        found.sort_by(|a, b| a.root.cmp(&b.root));
        for at in found {
            places.entry(at.id()).or_insert(at);
        }
        let mut problems: HashMap<String, Value> = HashMap::new();
        if !q.kept {
            problems = self.fresh(ctx, &places, q.quiet).await?;
        }
        let kept = self.kept(ctx);
        let all = kept.as_ref();
        let repos: Vec<Value> = places
            .iter()
            .map(|(id, at)| {
                let known = all.and_then(|k| k.get(id));
                json!({
                    "server": at.server, "repo": at.repo, "root": at.root, "remote": at.remote,
                    "at": known.map(|k| &k["at"]), "total": known.map(|k| &k["total"]),
                    "pulls": known.map_or_else(|| json!([]), |k| k["pulls"].clone()),
                    "problem": problems.get(id),
                })
            })
            .collect();
        Ok(json!({ "repos": repos }))
    }

    /// Reads the lists of all places again; answers what was in the way.
    async fn fresh(
        &self,
        ctx: &ModuleContext,
        places: &BTreeMap<String, Place>,
        quiet: bool,
    ) -> R<HashMap<String, Value>> {
        let mut problems = HashMap::new();
        let mut by_key: BTreeMap<String, (Ready, Vec<Place>)> = BTreeMap::new();
        for (id, at) in places {
            match ready(ctx, at, None).await? {
                Ok(r) => {
                    let key = r.key["id"].as_str().unwrap_or_default().to_owned();
                    if quiet && !host_github::may_refresh(&key) {
                        continue;
                    }
                    by_key
                        .entry(key)
                        .or_insert_with(|| (r, Vec::new()))
                        .1
                        .push(at.clone());
                }
                Err(why) => {
                    problems.insert(id.clone(), why);
                }
            }
        }
        for (r, of_key) in by_key.into_values() {
            let r = Arc::new(r);
            let gate = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
            let mut asking = tokio::task::JoinSet::new();
            for (n, some) in of_key.chunks(TOGETHER).enumerate() {
                let (ctx, r, gate, some) = (ctx.clone(), r.clone(), gate.clone(), some.to_vec());
                asking.spawn(async move {
                    let _turn = gate.acquire_owned().await;
                    let names: Vec<String> = some.iter().map(|a| a.repo.clone()).collect();
                    let text = read::list(&names, n == 0);
                    let said = match some.first() {
                        Some(at) => ask(&ctx, at, &r, text, json!({})).await,
                        None => Ok(Ok(Value::Null)),
                    };
                    (some, said)
                });
            }
            let (mut new, mut mine) = (HashMap::new(), Value::Null);
            while let Some(done) = asking.join_next().await {
                let (some, said) = done.map_err(|e| fail(e.to_string()))?;
                let body = match said? {
                    Ok(b) => b,
                    Err(why) => {
                        problems.extend(some.iter().map(|a| (a.id(), why.clone())));
                        continue;
                    }
                };
                if body["data"].get("asked").is_some() {
                    mine = body["data"].clone();
                }
                sort_out(&some, &body, &r.key, &mut new, &mut problems);
            }
            add_mine(&mut new, &mine);
            self.keep(ctx, new.into_iter().collect());
        }
        Ok(problems)
    }

    async fn get(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Get = params(p)?;
        let Some(at) = Place::of(ctx, &q.root).await? else {
            return Err(fail("this repository has no server with pull requests"));
        };
        let mut out = json!({ "server": at.server, "repo": at.repo, "root": at.root,
                              "remote": at.remote, "number": q.number });
        let page = format!("{PAGE}{}#{}", at.id(), q.number);
        // What was read last stands in for an answer that did not come.
        let without = |mut out: Value, why: Value| {
            if let Some(k) = self.kept(ctx).as_ref().and_then(|k| k.get(&page)) {
                out["pull"] = k["pull"].clone();
                out["me"] = k["me"].clone();
                out["at"] = k["at"].clone();
            }
            out["problem"] = why;
            out
        };
        let r = match ready(ctx, &at, None).await? {
            Ok(r) => r,
            Err(why) => return Ok(without(out, why)),
        };
        let (owner, name) = at.repo.rsplit_once('/').unwrap_or(("", &at.repo));
        let vars = json!({ "owner": owner, "name": name, "number": q.number });
        match ask(ctx, &at, &r, read::one(), vars).await? {
            Ok(b) => {
                let me = b["data"]["viewer"]["login"].as_str().unwrap_or_default();
                let pull = &b["data"]["repository"]["pullRequest"];
                if pull.is_null() {
                    out["problem"] = json!({ "kind": "gone",
                        "message": format!("{} has no pull request #{}.", at.repo, q.number) });
                } else {
                    out["pull"] = read::page(pull, me);
                    let keep = json!({ "at": host_github::now(), "me": me, "pull": out["pull"] });
                    self.keep(ctx, vec![(page, keep)]);
                }
                out["me"] = json!(me);
            }
            Err(why) => return Ok(without(out, why)),
        }
        Ok(out)
    }
}

/// Takes one answer apart into its repositories.
fn sort_out(
    some: &[Place],
    body: &Value,
    key: &Value,
    new: &mut HashMap<String, Value>,
    problems: &mut HashMap<String, Value>,
) {
    let data = &body["data"];
    let me = data["viewer"]["login"].as_str().unwrap_or_default();
    for (i, at) in some.iter().enumerate() {
        let list = &data[format!("r{i}")]["pullRequests"];
        let Some(nodes) = list["nodes"].as_array() else {
            let none = Value::Null;
            let e = body["errors"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|e| e["path"][0] == format!("r{i}"))
                .unwrap_or(&none);
            let said = e["message"].as_str().unwrap_or("the server left it out");
            // Said by owner, as when no key was found at all: a key that somebody
            // chose is not tried on each repository first.
            let why = if said.to_ascii_lowercase().contains("saml") {
                "sso"
            } else if e.is_null() || e["type"] == "NOT_FOUND" {
                "unseen"
            } else {
                "right"
            };
            let tried = [json!({ "key": key, "why": why, "url": null, "said": said })];
            problems.insert(at.id(), not_opened(at, &tried));
            continue;
        };
        let pulls: Vec<Value> = nodes
            .iter()
            .filter(|n| !n.is_null())
            .map(|n| read::brief(n, me))
            .collect();
        new.insert(
            at.id(),
            json!({ "at": host_github::now(), "total": list["totalCount"], "me": me, "pulls": pulls }),
        );
    }
}

/// Marks what the person was asked for, also through a team, and adds what
/// was beyond the newest of its repository.
fn add_mine(new: &mut HashMap<String, Value>, mine: &Value) {
    for (search, mark) in [("asked", "asked"), ("own", "own"), ("given", "given")] {
        for p in mine[search]["nodes"].as_array().into_iter().flatten() {
            let Some(repo) = p["repository"]["nameWithOwner"].as_str() else {
                continue;
            };
            let end = format!("/{}", repo.to_ascii_lowercase());
            let Some(at) = new
                .iter_mut()
                .find_map(|(id, v)| id.ends_with(&end).then_some(v))
            else {
                continue;
            };
            let mut row = read::brief(p, at["me"].as_str().unwrap_or_default());
            row[mark] = json!(true);
            if let Some(pulls) = at["pulls"].as_array_mut() {
                match pulls.iter_mut().find(|x| x["number"] == row["number"]) {
                    Some(x) => x[mark] = json!(true),
                    None => pulls.push(row),
                }
            }
        }
    }
}

fn file(ctx: &ModuleContext) -> Option<PathBuf> {
    Some(ctx.data_dir("cache")?.join("pulls.json"))
}

#[async_trait]
impl Module for PullsModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.pulls".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(7),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:pulls.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(&["*"]),
                secrets: strings(&["catalog/*", "access/*", "gh/*"]),
                fs: Vec::new(),
                process: false,
                commands: strings(&["git.web", "git.diff", "git.file", "access.api"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["pulls.*"]),
            },
        }
    }

    async fn activate(&self, _ctx: &ModuleContext) -> R<()> {
        Ok(())
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "pulls.list" => self.list(ctx, p).await,
            "pulls.get" => self.get(ctx, p).await,
            "pulls.threads" => self.threads(ctx, p).await,
            "pulls.thread.resolve" => self.resolve(ctx, p).await,
            "pulls.draft.save" => self.save_draft(ctx, p).await,
            "pulls.draft.drop" => self.drop_draft(ctx, p).await,
            "pulls.review.plan" => self.plan_review(ctx, p).await,
            "pulls.review.send" => self.send_review(ctx, p).await,
            "pulls.new" => self.new_pull(ctx, p).await,
            "pulls.people" => self.people(ctx, p).await,
            "pulls.open" => self.open_pull(ctx, p).await,
            "pulls.merge.plan" => self.merge_plan(ctx, p).await,
            "pulls.merge" => self.merge(ctx, p).await,
            "pulls.change" => self.change(ctx, p).await,
            "pulls.checks.rerun" => self.rerun(ctx, p).await,
            "pulls.suggestion.commit" => self.take(ctx, p).await,
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}
