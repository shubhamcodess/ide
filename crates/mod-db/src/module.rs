//! The commands.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use plugin_sdk::{ModuleContext, Peek, PluginError, Secret};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::connection::{Rules, Saved, by_hand, sounds_like_production};
use crate::found::{self, Found, Given};
use crate::helper::{Failure, Helper, SERVICE, downloaded, driver_jars, lock};
use crate::{R, fail, migrations, params, sql, url};

/// Off: no writes to databases on other machines, whatever a connection says.
const REMOTE_WRITES: &str = "db.remote_writes";
/// Minutes without use after which the helper ends.
const IDLE: &str = "db.idle_min";
/// Seconds a query may take.
const TIMEOUT: &str = "db.query_timeout_s";
const RED: &str = "#d93025";

/// A secret that is not read yet: its key between these.
const KEY: (char, char) = ('\u{1}', '\u{2}');

#[derive(Default)]
pub(crate) struct Inner {
    helper: tokio::sync::Mutex<Option<Arc<Helper>>>,
    opened: Mutex<HashMap<String, Arc<Opened>>>,
    pub(crate) exports: Mutex<std::collections::BTreeMap<u64, crate::export::Export>>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner").finish_non_exhaustive()
    }
}

/// A connection that the helper has.
#[derive(Debug)]
pub(crate) struct Opened {
    /// Refuses writes by itself.
    pub(crate) held: bool,
    pub(crate) engine: String,
    info: Value,
    /// What it was opened with, to see when a service got another address.
    url: String,
}

impl Inner {
    pub(crate) async fn close(&self) {
        // The helper ends when its input does.
        self.helper.lock().await.take();
        lock(&self.opened).clear();
    }
}

pub(crate) fn reaper(inner: &Arc<Inner>, ctx: &ModuleContext) -> tokio::task::JoinHandle<()> {
    let weak: Weak<Inner> = Arc::downgrade(inner);
    let ctx = ctx.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let Some(inner) = weak.upgrade() else { return };
            let min = ctx
                .setting(IDLE)
                .and_then(|v| v.as_u64())
                .unwrap_or(10)
                .clamp(1, 240);
            let mut h = inner.helper.lock().await;
            if h.as_ref()
                .is_some_and(|h| h.idle() >= Duration::from_secs(min * 60))
            {
                h.take();
                lock(&inner.opened).clear();
                if let Err(e) = ctx.stop_service(SERVICE, 2_000).await {
                    tracing::warn!(error = %e, "the database helper did not end cleanly");
                }
                return;
            }
            if h.is_none() {
                return;
            }
        }
    })
}

pub(crate) async fn invoke(
    inner: &Arc<Inner>,
    ctx: &ModuleContext,
    command: &str,
    p: Value,
) -> R<Value> {
    match command {
        "db.list" => list(inner, ctx, p).await,
        "db.save" => save(inner, ctx, p).await,
        "db.remove" => remove(inner, ctx, p).await,
        "db.secret.set" => secret_set(inner, ctx, p).await,
        "db.test" => try_out(inner, ctx, p).await,
        "db.open" => {
            let w: Which = params(p)?;
            let (_, o) = open(inner, ctx, &w.id).await?;
            Ok(o.info.clone())
        }
        "db.close" => {
            let w: Which = params(p)?;
            lock(&inner.opened).remove(&w.id);
            if let Some(h) = running(inner).await {
                let _ = h.ask(&["close", &w.id]).await;
            }
            Ok(json!({ "closed": w.id }))
        }
        "db.tables" => {
            let w: TableP = params(p)?;
            ask(inner, ctx, &w.id, &["tables", &w.id, &w.schema]).await
        }
        "db.table" => table(inner, ctx, p).await,
        "db.objects" => objects(inner, ctx, p).await,
        "db.parts" => parts(inner, ctx, p).await,
        "db.object" => object(inner, ctx, p).await,
        "db.statement" => statement(p),
        "db.statements" => statements(p),
        "db.migrations" => read_migrations(p).await,
        "db.query" => query(inner, ctx, p).await,
        "db.more" => {
            let q: QueryP = params(p)?;
            let limit = q.limit.unwrap_or(500).clamp(1, 5_000).to_string();
            let h = running(inner)
                .await
                .ok_or_else(|| fail("the result was closed; run the query again"))?;
            h.ask(&["more", &q.id, &q.query, &limit])
                .await
                .map_err(|e| said(&e))
        }
        "db.stop" => {
            let q: QueryP = params(p)?;
            match running(inner).await {
                Some(h) => h
                    .ask(&["stop", &q.id, &q.query])
                    .await
                    .map_err(|e| said(&e)),
                None => Ok(json!({ "stopped": false })),
            }
        }
        "db.write" => write(inner, ctx, p).await,
        "db.export" => crate::export::start(inner, ctx, p).await,
        "db.exports" => Ok(crate::export::list(inner)),
        "db.export.stop" => crate::export::stop(inner, p).await,
        other => Err(PluginError::UnknownCommand(other.to_owned())),
    }
}

pub(crate) fn said(f: &Failure) -> PluginError {
    if f.stopped {
        fail("stopped")
    } else {
        fail(f.text.trim())
    }
}

#[derive(Debug, Deserialize)]
struct Which {
    id: String,
}

#[derive(Debug, Deserialize)]
struct TableP {
    id: String,
    #[serde(default)]
    schema: String,
    #[serde(default)]
    table: String,
}

#[derive(Debug, Deserialize)]
struct QueryP {
    id: String,
    /// The caller's name for this query, to stop it and to read on.
    query: String,
    #[serde(default)]
    limit: Option<u32>,
}

// ----------------------------------------------------------- where they are

/// A connection with where it came from. Secrets in it are still keys.
#[derive(Debug, Clone, Default)]
struct Cand {
    id: String,
    name: String,
    /// `run`, `file`, `container` or `own`.
    from: &'static str,
    /// The service, the module's folder or the container.
    of: String,
    profile: Option<String>,
    running: bool,
    url: String,
    user: String,
    password: String,
    driver: String,
    jar: String,
    /// The folder of the build, for the driver; the module in it.
    root: Option<PathBuf>,
    module: Option<PathBuf>,
    /// Where the service runs, when a run setting says so.
    runs_in: Option<PathBuf>,
    file: Option<PathBuf>,
    missing: Vec<String>,
}

fn show(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        if c == KEY.0 {
            inside = true;
            out.push('…');
        } else if c == KEY.1 {
            inside = false;
        } else if !inside {
            out.push(c);
        }
    }
    out
}

/// `orders` of `jdbc:postgresql://localhost:5432/orders?ssl=true`.
fn database(shown: &str) -> String {
    let lower = shown.to_lowercase();
    if let Some(at) = lower.find("databasename=") {
        let rest = shown.get(at + 13..).unwrap_or("");
        return rest.split(';').next().unwrap_or("").to_owned();
    }
    let head = shown.split(['?', ';']).next().unwrap_or("");
    let last = head.rsplit(['/', ':', '\\']).next().unwrap_or("");
    if last.is_empty() || last.chars().all(|c| c.is_ascii_digit()) {
        head.trim_start_matches("jdbc:").to_owned()
    } else {
        last.trim_end_matches(".db").to_owned()
    }
}

/// The folder of the whole build that `module` belongs to.
fn build_root(module: &Path) -> PathBuf {
    let builds = |d: &Path| {
        [
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ]
        .iter()
        .any(|f| d.join(f).is_file())
    };
    let mut best = module.to_path_buf();
    for d in module.ancestors() {
        if builds(d) {
            best = d.to_path_buf();
        }
        if d.join(".git").exists() {
            break;
        }
    }
    best
}

fn of_found(f: Found, id: String, from: &'static str, of: String, root: PathBuf) -> Cand {
    let shown = url::shown(&show(&f.url));
    let part = f
        .prefix
        .trim_end_matches(".datasource")
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_owned();
    let base = database(&shown);
    let name = if matches!(part.as_str(), "spring" | "" | "hikari") {
        base
    } else {
        format!("{base} ({part})")
    };
    Cand {
        id,
        name,
        from,
        of,
        profile: f.profile,
        url: f.url,
        user: f.user,
        password: f.password,
        driver: f.driver,
        root: Some(root),
        file: (!f.file.as_os_str().is_empty()).then_some(f.file),
        module: Some(f.module),
        missing: f.missing,
        ..Cand::default()
    }
}

async fn files_of(root: PathBuf) -> R<Vec<found::Files>> {
    tokio::task::spawn_blocking(move || found::read_files(&root))
        .await
        .map_err(|e| fail(e.to_string()))
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn short(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The migrations of a project, as its files have them. No database is asked.
async fn read_migrations(p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        root: PathBuf,
    }
    let p: P = params(p)?;
    let sets = tokio::task::spawn_blocking(move || migrations::read(&p.root))
        .await
        .map_err(|e| fail(e.to_string()))?;
    Ok(json!({ "sets": sets }))
}

async fn from_files(root: &Path) -> R<Vec<Cand>> {
    let mut out = Vec::new();
    for f in files_of(root.to_path_buf()).await? {
        for c in found::connections(&f, None) {
            let id = format!(
                "file|{}|{}|{}",
                c.module.display(),
                c.prefix,
                c.profile.as_deref().unwrap_or("")
            );
            let of = short(&c.module);
            let root = build_root(&c.module);
            out.push(of_found(c, id, "file", of, root));
        }
    }
    Ok(out)
}

/// What a run setting would open, or has open when it runs.
async fn from_run(ctx: &ModuleContext, key: &str, running: bool) -> R<Vec<Cand>> {
    let prof = ctx.invoke("run.profile.get", json!({ "run": key })).await?["profile"].take();
    let root = PathBuf::from(prof["root"].as_str().unwrap_or_default());
    let env = ctx
        .invoke("run.env", json!({ "run": key, "keys": true }))
        .await?;
    let take = |kind: &str| -> BTreeMap<String, String> {
        env[kind]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| {
                let value = match v["key"].as_str() {
                    // Said to be missing below, by its name.
                    Some(_) if v["missing"] == true => return None,
                    Some(key) => format!("{}{key}{}", KEY.0, KEY.1),
                    None => v["value"].as_str()?.to_owned(),
                };
                Some((k.clone(), value))
            })
            .collect()
    };
    let mut given = Given {
        env: take("env"),
        props: take("props"),
    };
    // A service also gets what this program has.
    for (k, v) in std::env::vars() {
        given.env.entry(k).or_insert(v);
    }
    let module = prof["module"].as_str().unwrap_or_default();
    let folder = module
        .rsplit([':', '/'])
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut files = files_of(root.clone()).await?;
    if !folder.is_empty() && files.iter().any(|f| f.folder() == folder) {
        files.retain(|f| f.folder() == folder);
    }
    let build = build_root(&root);
    let mut out: Vec<Cand> = Vec::new();
    let of = prof["name"].as_str().unwrap_or(key).to_owned();
    if running && let Some(c) = from_log(ctx, key, &of, &build).await {
        out.push(c);
    }
    for f in &files {
        for c in found::connections(f, Some(&given)) {
            let id = format!("run|{key}|{}", c.prefix);
            if out.iter().all(|o| o.id != id) {
                out.push(of_found(c, id, "run", of.clone(), build.clone()));
            }
        }
    }
    let runs_in = prof["cwd"]
        .as_str()
        .map_or_else(|| root.clone(), |c| root.join(c));
    for c in &mut out {
        c.running = running;
        c.runs_in = Some(runs_in.clone());
    }
    Ok(out)
}

/// Testcontainers says in the log where the database it started is.
async fn from_log(ctx: &ModuleContext, key: &str, of: &str, root: &Path) -> Option<Cand> {
    let log = ctx
        .invoke(
            "run.logs",
            json!({ "run": key, "query": "JDBC URL: jdbc:", "limit": 5 }),
        )
        .await
        .ok()?;
    let address = log["lines"].as_array()?.iter().rev().find_map(|l| {
        let text = l["text"].as_str().or_else(|| l["message"].as_str())?;
        let at = text.find("JDBC URL: ")? + 10;
        let u = text.get(at..)?.split([' ', ')', ',']).next()?;
        u.starts_with("jdbc:").then(|| u.to_owned())
    })?;
    let mut c = Cand {
        id: format!("run|{key}|testcontainers"),
        name: database(&address),
        from: "run",
        of: of.to_owned(),
        user: "test".to_owned(),
        password: "test".to_owned(),
        root: Some(root.to_path_buf()),
        url: address,
        ..Cand::default()
    };
    // Its real name and password, when they are not the usual ones.
    let port = port_of(&c.url);
    if let Ok(all) = from_containers(ctx).await
        && let Some(k) = all
            .into_iter()
            .find(|k| port.is_some() && port_of(&k.url) == port)
    {
        c.user = k.user;
        c.password = k.password;
    }
    Some(c)
}

fn port_of(url: &str) -> Option<u16> {
    let rest = url.split_once("//")?.1;
    rest.split(['/', '?', ';'])
        .next()?
        .rsplit_once(':')?
        .1
        .parse()
        .ok()
}

/// Images of databases: port, scheme, and the names of their variables for
/// user, password and database, with what counts without them.
struct Image {
    words: &'static [&'static str],
    port: u16,
    scheme: &'static str,
    user: (&'static str, &'static str),
    password: &'static str,
    base: (&'static str, &'static str),
}

const IMAGES: &[Image] = &[
    Image {
        words: &["postgres", "postgis", "timescaledb", "pgvector"],
        port: 5432,
        scheme: "postgresql",
        user: ("POSTGRES_USER", "postgres"),
        password: "POSTGRES_PASSWORD",
        base: ("POSTGRES_DB", ""),
    },
    Image {
        words: &["mariadb"],
        port: 3306,
        scheme: "mariadb",
        user: ("MARIADB_USER", "root"),
        password: "MARIADB_PASSWORD",
        base: ("MARIADB_DATABASE", ""),
    },
    Image {
        words: &["mysql", "percona"],
        port: 3306,
        scheme: "mysql",
        user: ("MYSQL_USER", "root"),
        password: "MYSQL_PASSWORD",
        base: ("MYSQL_DATABASE", ""),
    },
];

async fn from_containers(ctx: &ModuleContext) -> R<Vec<Cand>> {
    let list = ctx
        .invoke("containers.list", json!({ "everything": true }))
        .await?;
    let mut out = Vec::new();
    for c in list["containers"].as_array().into_iter().flatten() {
        let image = c["image"].as_str().unwrap_or_default();
        let short = image
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split([':', '@'])
            .next()
            .unwrap_or("");
        let Some(kind) = IMAGES
            .iter()
            .find(|i| i.words.iter().any(|w| short.contains(w)))
        else {
            continue;
        };
        // Tools around a database, such as `postgres-exporter`, have no such port.
        let Some(name) = c["container"].as_str() else {
            continue;
        };
        let Ok(more) = ctx
            .invoke("containers.inspect", json!({ "container": name }))
            .await
        else {
            continue;
        };
        let want = format!("{}/tcp", kind.port);
        let Some(port) = more["ports"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["container"] == want.as_str() && p["host_port"].is_u64())
        else {
            continue;
        };
        let env = |k: &str| {
            more["env"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|e| e["name"] == k)
                .and_then(|e| e["value"].as_str())
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let user = env(kind.user.0).unwrap_or_else(|| kind.user.1.to_owned());
        let base = env(kind.base.0).unwrap_or_else(|| {
            if kind.base.1.is_empty() {
                user.clone()
            } else {
                kind.base.1.to_owned()
            }
        });
        let has = env(kind.password).is_some();
        out.push(Cand {
            id: format!("container|{name}"),
            name: base.clone(),
            from: "container",
            of: name.to_owned(),
            running: true,
            url: format!(
                "jdbc:{}://{}:{}/{base}",
                kind.scheme,
                port["connect"].as_str().unwrap_or("127.0.0.1"),
                port["host_port"]
            ),
            user,
            // Read from the container only when it is opened.
            password: if has {
                format!("{}container|{name}|{}{}", KEY.0, kind.password, KEY.1)
            } else {
                String::new()
            },
            ..Cand::default()
        });
    }
    Ok(out)
}

fn of_saved(s: &Saved) -> Cand {
    Cand {
        id: s.id.clone(),
        name: s.name.clone(),
        from: "own",
        url: s.url.clone(),
        user: s.user.clone(),
        password: format!("{}{}{}", KEY.0, secret_key(&s.id), KEY.1),
        driver: s.driver.clone(),
        jar: s.jar.clone(),
        root: (!s.root.is_empty()).then(|| build_root(Path::new(&s.root))),
        module: (!s.root.is_empty()).then(|| PathBuf::from(&s.root)),
        ..Cand::default()
    }
}

fn secret_key(id: &str) -> String {
    format!("db/{}", id.trim_start_matches("own|"))
}

/// Reads what stands behind a key.
async fn reveal(ctx: &ModuleContext, text: &str, missing: &mut Vec<String>) -> R<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(KEY.0) {
        out.push_str(before);
        let (key, tail) = after.split_once(KEY.1).unwrap_or((after, ""));
        rest = tail;
        if let Some((name, var)) = key
            .strip_prefix("container|")
            .and_then(|k| k.split_once('|'))
        {
            let got = ctx
                .invoke(
                    "containers.exec",
                    json!({ "container": name, "cmd": ["printenv", var], "timeout_ms": 5_000 }),
                )
                .await?;
            out.push_str(
                got["stdout"]
                    .as_str()
                    .unwrap_or("")
                    .trim_end_matches(['\n', '\r']),
            );
        } else if let Some(s) = ctx.secret(key)? {
            out.push_str(s.expose());
        } else {
            missing.push(key.to_owned());
        }
    }
    out.push_str(rest);
    Ok(out)
}

async fn all_saved(ctx: &ModuleContext) -> R<Vec<Saved>> {
    Ok(ctx
        .query("SELECT body FROM db_connections ORDER BY id", Vec::new())
        .await?
        .iter()
        .filter_map(|r| serde_json::from_str(r.get("body")?.as_str()?).ok())
        .collect())
}

/// Finds a connection again by its id, as it is now.
async fn find(ctx: &ModuleContext, id: &str, saved: &[Saved]) -> R<Cand> {
    let gone = || fail("this connection is not there any more");
    if by_hand(id) {
        return saved
            .iter()
            .find(|s| s.id == id)
            .map(of_saved)
            .ok_or_else(gone);
    }
    let all = match id.split_once('|') {
        Some(("file", rest)) => {
            let module = rest.split('|').next().unwrap_or("");
            from_files(Path::new(module)).await?
        }
        Some(("run", rest)) => {
            let key = rest.rsplit_once('|').map_or(rest, |(k, _)| k);
            from_run(ctx, key, alive(ctx).await.contains(key)).await?
        }
        Some(("container", _)) => from_containers(ctx).await?,
        _ => Vec::new(),
    };
    all.into_iter().find(|c| c.id == id).ok_or_else(gone)
}

/// The runs that live.
async fn alive(ctx: &ModuleContext) -> BTreeSet<String> {
    let Ok(l) = ctx.invoke("run.list", Value::Null).await else {
        return BTreeSet::new();
    };
    l["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["uptime_ms"].is_u64())
        .filter_map(|r| r["run"].as_str().map(str::to_owned))
        .collect()
}

fn rules(ctx: &ModuleContext, c: &Cand, saved: &[Saved]) -> (Rules, Option<String>, bool) {
    let shown = url::shown(&show(&c.url));
    let s = saved
        .iter()
        .find(|s| s.id == c.id && (by_hand(&s.id) || s.counts_for(&shown)));
    let local = url::is_local(&shown);
    let guessed =
        !local && sounds_like_production(&[&shown, &c.name, c.profile.as_deref().unwrap_or("")]);
    let production = s.and_then(|s| s.production).unwrap_or(guessed);
    let locked = !local && ctx.setting(REMOTE_WRITES) == Some(Value::Bool(false));
    let name = s
        .map(|s| s.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(&c.name)
        .to_owned();
    let color = s
        .and_then(|s| s.color.clone())
        .or_else(|| production.then(|| RED.to_owned()));
    (
        Rules {
            name,
            local,
            writes: s.is_some_and(|s| s.writes) && !locked,
            production,
        },
        color,
        locked,
    )
}

/// The same database for the same user.
fn same(c: &Cand) -> (String, String) {
    let u = show(&c.url).replace("127.0.0.1", "localhost");
    (
        u.split(['?', ';']).next().unwrap_or("").to_owned(),
        show(&c.user),
    )
}

async fn list(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        /// Projects to look into.
        #[serde(default)]
        roots: Vec<PathBuf>,
        /// Only what this run has.
        #[serde(default)]
        run: Option<String>,
        /// The one that is looked at: of several that name its database it
        /// is the one that stays.
        #[serde(default)]
        keep: String,
    }
    let p: P = params(p)?;
    let saved = all_saved(ctx).await?;
    let mut all: Vec<Cand> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let live = alive(ctx).await;
    if let Some(run) = &p.run {
        all = from_run(ctx, run, live.contains(run)).await?;
    } else {
        all.extend(saved.iter().filter(|s| by_hand(&s.id)).map(of_saved));
        if let Ok(l) = ctx.invoke("run.profile.list", Value::Null).await {
            let mut runs: Vec<&str> = l["profiles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| {
                    let root = Path::new(r["root"].as_str().unwrap_or("/"));
                    p.roots
                        .iter()
                        .any(|w| root.starts_with(w) || w.starts_with(root))
                })
                .filter_map(|r| r["run"].as_str())
                .collect();
            runs.sort_by_key(|r| !live.contains(*r));
            for r in runs.into_iter().take(40) {
                match from_run(ctx, r, live.contains(r)).await {
                    Ok(l) => all.extend(l),
                    Err(e) => notes.push(format!("{r}: {e}")),
                }
            }
        }
        for r in &p.roots {
            all.extend(from_files(r).await?);
        }
        // No engine is no problem of this window.
        if let Ok(l) = from_containers(ctx).await {
            all.extend(l);
        }
    }
    // A file asks for values that the run setting of its module has.
    let of_runs: BTreeSet<(PathBuf, String)> = all
        .iter()
        .filter(|c| c.from == "run" && c.missing.is_empty())
        .filter_map(|c| Some((c.module.clone()?, c.id.rsplit('|').next()?.to_owned())))
        .collect();
    all.retain(|c| {
        let prefix = c.id.split('|').nth(2).unwrap_or("").to_owned();
        c.from != "file"
            || c.profile.is_some()
            || c.missing.is_empty()
            || !c
                .module
                .clone()
                .is_some_and(|m| of_runs.contains(&(m, prefix)))
    });
    // The first that names a database counts: a run knows the password.
    let kept: BTreeSet<_> = all.iter().filter(|c| c.id == p.keep).map(same).collect();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut out = Vec::new();
    for c in all {
        let other = c.id != p.keep && kept.contains(&same(&c));
        if !by_hand(&c.id) && (other || !seen.insert(same(&c))) {
            continue;
        }
        out.push(view(inner, ctx, &c, &saved));
    }
    let pid = running(inner).await.and_then(|h| h.pid);
    Ok(json!({ "connections": out, "notes": notes, "helper": pid }))
}

fn view(inner: &Inner, ctx: &ModuleContext, c: &Cand, saved: &[Saved]) -> Value {
    let (r, color, locked) = rules(ctx, c, saved);
    let shown = url::shown(&show(&c.url));
    let own = saved.iter().find(|s| s.id == c.id && by_hand(&s.id));
    let password = if own.is_some() {
        !matches!(
            ctx.peek_secret(&secret_key(&c.id)),
            Ok(Peek::Absent) | Err(_)
        )
    } else {
        !c.password.is_empty()
    };
    json!({
        "id": c.id, "name": r.name, "from": c.from, "of": c.of, "profile": c.profile, "running": c.running,
        "engine": url::engine_of(&shown).map(|e| e.id), "engine_name": url::engine_of(&shown).map(|e| e.name),
        "url": shown, "user": show(&c.user), "password": password, "local": r.local,
        "writes": r.writes, "writes_locked": locked, "production": r.production, "color": color,
        "missing": c.missing, "in_memory": url::in_memory(&shown), "file": c.file,
        "open": lock(&inner.opened).contains_key(&c.id),
        "own": own,
    })
}

// ------------------------------------------------------------------- keeping

async fn save(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        connection: Saved,
    }
    let P { mut connection } = params(p)?;
    connection.validate().map_err(fail)?;
    let saved = all_saved(ctx).await?;
    if !by_hand(&connection.id) {
        // It counts for the address the connection has now.
        let c = find(ctx, &connection.id, &saved).await?;
        connection.url = url::shown(&show(&c.url));
    }
    if connection.writes
        && !url::is_local(&connection.url)
        && ctx.setting(REMOTE_WRITES) == Some(Value::Bool(false))
    {
        return Err(fail(format!(
            "writing to databases on other machines is turned off (`{REMOTE_WRITES}`)"
        )));
    }
    let what = if connection.writes {
        "writing allowed"
    } else {
        "read only"
    };
    let summary = format!("Saved database connection {} ({what})", connection.name);
    ctx.record(
        "db.connection.saved",
        None,
        json!({ "connection": connection, "summary": summary }),
    )
    .await?;
    // Opened again with what is said now.
    shut(inner, &connection.id).await;
    Ok(json!({ "saved": connection.id }))
}

async fn shut(inner: &Inner, id: &str) {
    if lock(&inner.opened).remove(id).is_some()
        && let Some(h) = running(inner).await
    {
        let _ = h.ask(&["close", id]).await;
    }
}

async fn remove(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let saved = all_saved(ctx).await?;
    let s = saved
        .iter()
        .find(|s| s.id == w.id)
        .ok_or_else(|| fail("no such connection"))?;
    ctx.record(
        "db.connection.removed",
        None,
        json!({ "id": w.id, "summary": format!("Removed database connection {}", s.name) }),
    )
    .await?;
    if by_hand(&w.id) {
        ctx.delete_secret(&secret_key(&w.id))?;
    }
    shut(inner, &w.id).await;
    Ok(json!({ "removed": w.id }))
}

async fn secret_set(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        value: String,
    }
    let p: P = params(p)?;
    if !by_hand(&p.id) {
        return Err(fail(
            "the password of a found connection stays where the service has it",
        ));
    }
    if p.value.is_empty() {
        ctx.delete_secret(&secret_key(&p.id))?;
    } else {
        ctx.set_secret(&secret_key(&p.id), Secret::new(p.value))?;
    }
    shut(inner, &p.id).await;
    Ok(json!({ "set": p.id }))
}

// ------------------------------------------------------------------- opening

pub(crate) async fn running(inner: &Inner) -> Option<Arc<Helper>> {
    inner.helper.lock().await.clone().filter(|h| h.alive())
}

async fn helper(inner: &Inner, ctx: &ModuleContext) -> R<Arc<Helper>> {
    let mut g = inner.helper.lock().await;
    if let Some(h) = g.as_ref().filter(|h| h.alive()) {
        return Ok(Arc::clone(h));
    }
    lock(&inner.opened).clear();
    if g.take().is_some() {
        let _ = ctx.stop_service(SERVICE, 0).await;
    }
    let mut probe = mod_toolchains::Probe::from_env();
    if let Some(t) = ctx.data_dir("toolchains") {
        probe = probe.with_managed(&t);
    }
    let jdks = tokio::task::spawn_blocking(move || mod_toolchains::detect(&probe))
        .await
        .map_err(|e| fail(e.to_string()))?;
    let home = jdks
        .iter()
        .filter(|j| !j.jre_only && j.major >= 11)
        // Tried with 17 to 25; the newest of those first.
        .max_by_key(|j| (j.major <= 25, j.major))
        .map(|j| j.home.clone())
        .ok_or_else(|| {
            fail("the database window needs a JDK 11 or newer; install one in the toolchains")
        })?;
    let h = Arc::new(Helper::start(ctx, &home).await?);
    *g = Some(Arc::clone(&h));
    Ok(h)
}

/// The driver's files: from the project's libraries, else what its build
/// tool downloaded before, else by asking the build tool.
async fn jars(ctx: &ModuleContext, c: &Cand) -> R<Vec<PathBuf>> {
    if !c.jar.is_empty() {
        let jar = PathBuf::from(&c.jar);
        return if jar.is_file() {
            Ok(vec![jar])
        } else {
            Err(fail(format!("there is no file {}", c.jar)))
        };
    }
    let engine = url::engine_of(&c.url);
    let of_build = |v: &Value| {
        let modules = v["classpath"]["modules"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        let folder = c.module.as_deref().map(short).unwrap_or_default();
        let mut names: Vec<&String> = modules.keys().collect();
        names.sort_by_key(|n| n.rsplit([':', '/']).next() != Some(folder.as_str()));
        names
            .into_iter()
            .map(|n| {
                let cp: Vec<PathBuf> = modules[n]["main"]["runtime"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p.as_str().map(PathBuf::from))
                    .collect();
                driver_jars(&cp, engine.map(|e| e.jar))
            })
            .find(|j| !j.is_empty())
    };
    if let Some(root) = &c.root
        && let Ok(v) = ctx.invoke("build.classpath", json!({ "path": root })).await
        && let Some(j) = of_build(&v)
    {
        return Ok(j);
    }
    if let (Some(e), Some(home)) = (engine, home())
        && let Some(j) = downloaded(&home, e.coords)
    {
        return Ok(vec![j]);
    }
    if let Some(root) = &c.root {
        let v = ctx
            .invoke("build.classpath", json!({ "path": root, "resolve": true }))
            .await?;
        if let Some(j) = of_build(&v) {
            return Ok(j);
        }
    }
    Err(fail(match engine {
        Some(e) => format!(
            "no {} driver was found among the libraries of the project or in the Maven and Gradle folders; add `{}:{}` to the project, or name a driver file",
            e.name, e.coords.0, e.coords.1
        ),
        None => "no driver for this address was found; name its file and its class".to_owned(),
    }))
}

/// One more connection to the same database, under `key`; the caller closes it.
pub(crate) async fn another(
    inner: &Inner,
    ctx: &ModuleContext,
    id: &str,
    key: &str,
) -> R<Arc<Helper>> {
    let h = helper(inner, ctx).await?;
    let c = find(ctx, id, &all_saved(ctx).await?).await?;
    if let Err(e) = connect(ctx, &h, &c, key, None).await {
        let _ = h.ask(&["close", key]).await;
        return Err(e);
    }
    Ok(h)
}

pub(crate) async fn open(
    inner: &Inner,
    ctx: &ModuleContext,
    id: &str,
) -> R<(Arc<Helper>, Arc<Opened>)> {
    let h = helper(inner, ctx).await?;
    if let Some(o) = lock(&inner.opened).get(id) {
        return Ok((h, Arc::clone(o)));
    }
    let saved = all_saved(ctx).await?;
    let c = find(ctx, id, &saved).await?;
    let (mut info, engine) = connect(ctx, &h, &c, id, None).await?;
    let (r, color, _) = rules(ctx, &c, &saved);
    info["id"] = json!(id);
    info["name"] = json!(r.name);
    info["engine"] = json!(engine.map(|e| e.id));
    info["writes"] = json!(r.writes);
    info["production"] = json!(r.production);
    info["color"] = json!(color);
    let o = Arc::new(Opened {
        held: engine.is_some_and(|e| e.holds),
        engine: engine.map(|e| e.id).unwrap_or_default().to_owned(),
        info,
        url: url::shown(&show(&c.url)),
    });
    lock(&inner.opened).insert(id.to_owned(), Arc::clone(&o));
    Ok((h, o))
}

/// Connects once with what stands in the form and lets go again. Nothing is
/// kept, and a connection that is open stays as it is.
async fn try_out(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    #[derive(Deserialize)]
    struct P {
        connection: Saved,
        /// Without it the one in the keychain is used.
        #[serde(default)]
        password: Option<String>,
    }
    let P {
        mut connection,
        mut password,
    } = params(p)?;
    if connection.id.is_empty() {
        // Not saved yet: no key in the keychain may stand in for its password.
        "own|new".clone_into(&mut connection.id);
        password.get_or_insert_default();
    }
    if connection.name.trim().is_empty() {
        "new".clone_into(&mut connection.name);
    }
    connection.validate().map_err(fail)?;
    let c = if by_hand(&connection.id) {
        of_saved(&connection)
    } else {
        find(ctx, &connection.id, &all_saved(ctx).await?).await?
    };
    let h = helper(inner, ctx).await?;
    let key = format!("test|{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let start = std::time::Instant::now();
    let done = connect(ctx, &h, &c, &key, password).await;
    let ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let _ = h.ask(&["close", &key]).await;
    let (mut info, _) = done?;
    info["ms"] = json!(ms);
    Ok(info)
}

/// Opens `c` in the helper under `key`; `password` goes before its own.
async fn connect(
    ctx: &ModuleContext,
    h: &Helper,
    c: &Cand,
    key: &str,
    password: Option<String>,
) -> R<(Value, Option<url::Engine>)> {
    if c.from == "file"
        && let Some(root) = &c.root
        && !mod_toolchains::trust::trusted(ctx.setting("trust.folders").as_ref(), root)
    {
        return Err(fail(
            "this folder is not trusted; trust it to use its addresses and drivers",
        ));
    }
    if !c.missing.is_empty() {
        return Err(fail(format!(
            "no value for {}; start the service from here with it, or write the connection by hand",
            c.missing
                .iter()
                .map(|m| format!("`{m}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    if url::in_memory(&c.url) {
        return Err(fail(
            "this database lives in the memory of the service and nobody else can reach it; an address such as `jdbc:h2:file:./data/app;AUTO_SERVER=TRUE` can be opened from here",
        ));
    }
    let mut missing = Vec::new();
    let address = reveal(ctx, &c.url, &mut missing).await?;
    let folders: Vec<PathBuf> = [&c.runs_in, &c.module, &c.root]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    let address = url::placed(&address, &folders, home().as_deref()).map_err(fail)?;
    let user = reveal(ctx, &c.user, &mut missing).await?;
    // Many databases on one's own computer ask for none; the database says so.
    let password = match password {
        Some(p) => p,
        None => reveal(ctx, &c.password, &mut Vec::new()).await?,
    };
    if let Some(m) = missing.first() {
        return Err(fail(format!("the keychain has nothing under `{m}`")));
    }
    let files = jars(ctx, c).await?;
    let list = std::env::join_paths(&files)
        .map_err(|e| fail(e.to_string()))?
        .to_string_lossy()
        .into_owned();
    // A driver class of the project may be a wrapper that only Testcontainers has.
    let driver = if c.driver.contains("testcontainers") {
        ""
    } else {
        c.driver.as_str()
    };
    let info = h
        .ask(&["open", key, &list, driver, &address, &user, &password])
        .await
        .map_err(|e| said(&e))?;
    Ok((info, url::engine_of(&address)))
}

/// The connection itself broke: the helper closed it when idle, the
/// database ended or started again.
fn broke(f: &Failure) -> bool {
    !f.stopped
        && f.state
            .as_deref()
            .is_some_and(|s| s.starts_with("08") || s.starts_with("57P"))
}

/// A request that only reads; tried once more with a new connection.
async fn ask(inner: &Inner, ctx: &ModuleContext, id: &str, parts: &[&str]) -> R<Value> {
    let (h, _) = open(inner, ctx, id).await?;
    match h.ask(parts).await {
        Ok(v) => Ok(v),
        Err(f) if broke(&f) => {
            lock(&inner.opened).remove(id);
            let (h, _) = open(inner, ctx, id).await?;
            h.ask(parts).await.map_err(|e| said(&e))
        }
        Err(f) => Err(said(&f)),
    }
}

// ------------------------------------------------------------------- reading

async fn table(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: TableP = params(p)?;
    let mut v = ask(inner, ctx, &w.id, &["table", &w.id, &w.schema, &w.table]).await?;
    let q = lock(&inner.opened)
        .get(&w.id)
        .and_then(|o| o.info["quote"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "\"".to_owned());
    v["create"] = json!(create(&v, &w.schema, &w.table, q.trim()));
    Ok(v)
}

/// Asks several questions about what the database has. Each answer is a list
/// of rows, or why there is none.
async fn catalog(
    inner: &Inner,
    ctx: &ModuleContext,
    id: &str,
    questions: &[Option<&str>],
) -> R<Vec<Option<Result<Vec<Value>, String>>>> {
    let some: Vec<&str> = questions.iter().flatten().copied().collect();
    let mut answers = Vec::new();
    if !some.is_empty() {
        let mut p = vec!["catalog", id];
        p.extend(some);
        let mut v = ask(inner, ctx, id, &p).await?;
        if let Value::Array(a) = v["answers"].take() {
            answers = a;
        }
    }
    let mut answers = answers.into_iter();
    Ok(questions
        .iter()
        .map(|q| {
            q.is_some().then(|| {
                let mut a = answers.next().unwrap_or_default();
                if let Some(e) = a["error"].as_str() {
                    return Err(e.to_owned());
                }
                let columns = a["columns"].take();
                let rows = match a["rows"].take() {
                    Value::Array(r) => r,
                    _ => Vec::new(),
                };
                Ok(std::iter::once(columns).chain(rows).collect())
            })
        })
        .collect())
}

/// Rows of an answer, without the names of its columns, each as an object.
fn named(answer: Option<Result<Vec<Value>, String>>, names: &[&str]) -> Value {
    match answer {
        Some(Ok(rows)) => rows
            .into_iter()
            .skip(1)
            .map(|mut r| {
                Value::Object(
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| ((*n).to_owned(), r[i].take()))
                        .collect(),
                )
            })
            .collect(),
        _ => Value::Null,
    }
}

/// The first value of every row, one after another.
fn joined(answer: Option<Result<Vec<Value>, String>>, column: usize) -> Option<String> {
    let rows = answer?.ok()?;
    let text: String = rows
        .iter()
        .skip(1)
        .filter_map(|r| r[column].as_str())
        .collect();
    (!text.trim().is_empty()).then(|| text.trim().to_owned())
}

/// Routines, sequences, triggers, types and events, of every schema.
async fn objects(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let (_, o) = open(inner, ctx, &w.id).await?;
    let q = crate::catalog::objects(&o.engine);
    let list: Vec<_> = q.iter().map(|s| Some(s.as_str())).collect();
    let mut all = Vec::new();
    let mut refused = Vec::new();
    for a in catalog(inner, ctx, &w.id, &list).await? {
        if let Some(Err(e)) = &a {
            refused.push(e.clone());
        }
        if let Value::Array(v) = named(a, &["schema", "kind", "name", "of", "note", "key"]) {
            all.extend(v);
        }
    }
    Ok(json!({ "objects": all, "refused": refused }))
}

/// Constraints and triggers of a table, and the statement of a view. What
/// this database does not say is null.
async fn parts(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        #[serde(default)]
        schema: String,
        table: String,
        #[serde(default)]
        view: bool,
    }
    let p: P = params(p)?;
    let (_, o) = open(inner, ctx, &p.id).await?;
    let q = crate::catalog::parts(&o.engine, &p.schema, &p.table, p.view);
    let list = [
        q.constraints.as_deref(),
        q.triggers.as_deref(),
        q.made.as_deref(),
    ];
    let mut a = catalog(inner, ctx, &p.id, &list).await?.into_iter();
    let mut next = || a.next().flatten();
    let constraints = named(next(), &["name", "kind", "text"]);
    let triggers = named(next(), &["name", "note", "text"]);
    // `show create table` gives the name first.
    let second = usize::from(!p.view && matches!(o.engine.as_str(), "mysql" | "mariadb"));
    Ok(json!({
        "constraints": constraints, "triggers": triggers, "made": joined(next(), second),
    }))
}

/// One routine, sequence, trigger or type: parameters, facts, statement.
async fn object(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        #[serde(default)]
        schema: Option<String>,
        kind: String,
        name: String,
        #[serde(default)]
        of: Option<String>,
        #[serde(default)]
        key: Option<String>,
    }
    let p: P = params(p)?;
    let (_, o) = open(inner, ctx, &p.id).await?;
    let q = crate::catalog::look(
        &o.engine,
        crate::catalog::Object {
            schema: p.schema.as_deref().unwrap_or_default(),
            kind: &p.kind,
            name: &p.name,
            of: p.of.as_deref().unwrap_or_default(),
            key: p.key.as_deref().unwrap_or_default(),
        },
    )
    .map_err(fail)?;
    let list = [
        q.parameters.as_deref(),
        q.facts.as_deref(),
        q.made.as_ref().map(|m| m.0.as_str()),
    ];
    let mut a = catalog(inner, ctx, &p.id, &list).await?;
    // Everything refused is a failure; a part of it is said beside the rest.
    let refused: Vec<String> = a
        .iter()
        .flatten()
        .filter_map(|r| r.as_ref().err().cloned())
        .collect();
    if !refused.is_empty() && refused.len() == a.iter().flatten().count() {
        return Err(fail(refused.join("; ")));
    }
    let made = a.pop().flatten();
    let facts = a.pop().flatten();
    let parameters = named(a.pop().flatten(), &["name", "way", "type", "default"]);
    let facts: Vec<Value> = match facts {
        Some(Ok(rows)) => match rows.as_slice() {
            [names, row, ..] => names
                .as_array()
                .into_iter()
                .flatten()
                .zip(row.as_array().into_iter().flatten())
                .filter(|(_, v)| !v.is_null())
                .map(|(n, v)| json!([n, v]))
                .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    Ok(json!({
        "parameters": parameters, "facts": facts,
        "made": joined(made, q.made.map_or(0, |m| m.1)), "refused": refused,
    }))
}

/// The statement that would make such a table, from what the driver says.
fn create(v: &Value, schema: &str, table: &str, quote: &str) -> String {
    let name = |s: &str| {
        let plain = !s.is_empty()
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !s.starts_with(|c: char| c.is_ascii_digit());
        // Capitals only need quotes when they are mixed.
        if quote.is_empty() || (plain && (s == s.to_lowercase() || s == s.to_uppercase())) {
            s.to_owned()
        } else {
            format!("{quote}{}{quote}", s.replace(quote, &quote.repeat(2)))
        }
    };
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    let mut lines: Vec<String> = list("columns")
        .iter()
        .map(|c| {
            let ty = text(c, "type");
            let low = ty.to_lowercase();
            let size = c["size"].as_i64().unwrap_or(0);
            let ty = if ty.contains('(') || size <= 0 || size >= 1_000_000_000 {
                ty
            } else if low.contains("char") {
                format!("{ty}({size})")
            } else if low.contains("numeric") || low.contains("decimal") {
                format!("{ty}({size},{})", c["scale"])
            } else {
                ty
            };
            let mut l = format!("  {} {ty}", name(&text(c, "name")));
            // `bigserial` brings its own, and two are refused.
            let own = low.ends_with("serial");
            if let Some(d) = c["default"].as_str().filter(|_| !own) {
                l.push_str(&format!(" default {d}"));
            }
            if c["null"] == false {
                l.push_str(" not null");
            }
            l
        })
        .collect();
    let key: Vec<String> = list("key")
        .iter()
        .filter_map(|k| k.as_str().map(name))
        .collect();
    if !key.is_empty() {
        lines.push(format!("  primary key ({})", key.join(", ")));
    }
    let mut refs: BTreeMap<String, (String, Vec<String>, Vec<String>)> = BTreeMap::new();
    for r in list("refers") {
        let far = text(&r, "schema");
        let far = if far.is_empty() {
            name(&text(&r, "table"))
        } else {
            format!("{}.{}", name(&far), name(&text(&r, "table")))
        };
        let e = refs
            .entry(text(&r, "name"))
            .or_insert_with(|| (far, Vec::new(), Vec::new()));
        e.1.push(name(&text(&r, "column")));
        e.2.push(name(&text(&r, "to")));
    }
    for (n, (far, from, to)) in &refs {
        let named = if n.is_empty() {
            String::new()
        } else {
            format!("constraint {} ", name(n))
        };
        lines.push(format!(
            "  {named}foreign key ({}) references {far} ({})",
            from.join(", "),
            to.join(", ")
        ));
    }
    let whole = if schema.is_empty() {
        name(table)
    } else {
        format!("{}.{}", name(schema), name(table))
    };
    let mut out = format!("create table {whole} (\n{}\n);\n", lines.join(",\n"));
    let mut idx: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
    for i in list("indexes") {
        let e = idx
            .entry(text(&i, "name"))
            .or_insert_with(|| (i["unique"] == true, Vec::new()));
        e.1.push(name(&text(&i, "column")));
    }
    for (n, (unique, cols)) in idx {
        if cols == key {
            continue;
        }
        let u = if unique { "unique " } else { "" };
        out.push_str(&format!(
            "create {u}index {} on {whole} ({});\n",
            name(&n),
            cols.join(", ")
        ));
    }
    out
}

/// The statement at a place of a text, with its parameters. Places are
/// counted as the editor counts them (UTF-16).
fn statement(p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        sql: String,
        #[serde(default)]
        at: Option<usize>,
        #[serde(default)]
        engine: String,
    }
    let p: P = params(p)?;
    let units = |byte: usize| p.sql.get(..byte).map_or(0, |s| s.encode_utf16().count());
    let all = sql::split(&p.sql, &p.engine);
    let one = match p.at {
        // Between two it is the one before, as after typing its `;`.
        Some(at) => all
            .iter()
            .rev()
            .find(|s| units(s.from) <= at)
            .or(all.first()),
        None => all.first(),
    };
    Ok(match one {
        None => json!({ "count": 0 }),
        Some(s) => {
            let mut names: Vec<&str> = Vec::new();
            for (_, _, n) in &s.params {
                if !names.contains(&n.as_str()) {
                    names.push(n);
                }
            }
            let text = p.sql.get(s.from..s.to).unwrap_or("");
            json!({
                "count": all.len(), "from": units(s.from), "to": units(s.to),
                "sql": text, "params": names, "kind": sql::kind(text),
                "reads": sql::may_read(text, false).is_ok(), "all_rows": sql::hits_all(text),
            })
        }
    })
}

/// Where every statement of a text stands, and what kind it is.
fn statements(p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        sql: String,
        #[serde(default)]
        engine: String,
    }
    let p: P = params(p)?;
    // Counted once from the start to the end, however many there are.
    let (mut byte, mut unit) = (0, 0);
    let mut units = |to: usize| {
        unit += p.sql.get(byte..to).map_or(0, |s| s.encode_utf16().count());
        byte = to;
        unit
    };
    let all: Vec<Value> = sql::split(&p.sql, &p.engine)
        .iter()
        .map(|s| {
            let text = p.sql.get(s.from..s.to).unwrap_or("");
            json!({
                "from": units(s.from), "to": units(s.to), "kind": sql::kind(text),
                "runs": sql::may_read(text, true).is_ok() || sql::may_write(text, &p.engine).is_ok(),
            })
        })
        .collect();
    Ok(json!({ "statements": all }))
}

async fn query(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        query: String,
        sql: String,
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        values: BTreeMap<String, sql::Given>,
        /// Only the first value, whole, and the open result stays.
        #[serde(default)]
        peek: bool,
    }
    let p: P = params(p)?;
    let (_, o) = open(inner, ctx, &p.id).await?;
    let text = sql::fill(&p.sql, &o.engine, &p.values).map_err(fail)?;
    sql::may_read(&text, o.held).map_err(fail)?;
    if p.peek {
        return ask(inner, ctx, &p.id, &["peek", &p.id, &text]).await;
    }
    let limit = p.limit.unwrap_or(500).clamp(1, 5_000).to_string();
    let seconds = ctx
        .setting(TIMEOUT)
        .and_then(|v| v.as_u64())
        .unwrap_or(300)
        .min(86_400)
        .to_string();
    ask(
        inner,
        ctx,
        &p.id,
        &["query", &p.id, &p.query, &text, &limit, &seconds],
    )
    .await
}

// ------------------------------------------------------------------- writing

async fn write(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        id: String,
        #[serde(default)]
        query: String,
        statements: Vec<String>,
        /// How many rows each has to change; another number, and nothing happens.
        #[serde(default)]
        rows: Option<u32>,
        /// The person knows that a statement has no `where`.
        #[serde(default)]
        all_rows: bool,
        /// For parameters of a statement that a person wrote.
        #[serde(default)]
        values: BTreeMap<String, sql::Given>,
        #[serde(default)]
        confirm: Option<Value>,
    }
    let mut p: P = params(p)?;
    if p.statements.is_empty() || p.statements.len() > 1_000 {
        return Err(fail("a change has 1 to 1000 statements"));
    }
    if !p.values.is_empty() {
        let engine = open(inner, ctx, &p.id).await?.1.engine.clone();
        for s in &mut p.statements {
            *s = sql::fill(s, &engine, &p.values).map_err(fail)?;
        }
    }
    let saved = all_saved(ctx).await?;
    let c = find(ctx, &p.id, &saved).await?;
    let (r, _, locked) = rules(ctx, &c, &saved);
    if locked {
        return Err(fail(format!(
            "writing to databases on other machines is turned off (`{REMOTE_WRITES}`)"
        )));
    }
    r.allow_write(p.confirm.as_ref()).map_err(fail)?;
    let engine = url::engine_of(&c.url).map_or("", |e| e.id);
    for s in &p.statements {
        sql::may_write(s, engine).map_err(fail)?;
        if !p.all_rows && sql::hits_all(s) {
            return Err(fail("there is no `where`: it would change every row"));
        }
    }
    // Leave was given for the address of now, not for one that is still open.
    let shown = url::shown(&show(&c.url));
    if lock(&inner.opened)
        .get(&p.id)
        .is_some_and(|o| o.url != shown)
    {
        shut(inner, &p.id).await;
    }
    let (h, o) = open(inner, ctx, &p.id).await?;
    let want = p.rows.map_or(-1, i64::from).to_string();
    let mut parts = vec!["write", p.id.as_str(), p.query.as_str(), want.as_str()];
    parts.extend(p.statements.iter().map(String::as_str));
    let done = match h.ask(&parts).await {
        Ok(v) => v,
        // The helper closed it when idle: nothing has run.
        Err(f) if f.state.as_deref() == Some("08003") && f.text == "not connected" => {
            lock(&inner.opened).remove(&p.id);
            let (h, _) = open(inner, ctx, &p.id).await?;
            h.ask(&parts).await.map_err(|e| said(&e))?
        }
        Err(f) => {
            if broke(&f) {
                lock(&inner.opened).remove(&p.id);
            }
            return Err(said(&f));
        }
    };
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    for s in &p.statements {
        *kinds.entry(sql::kind(s)).or_default() += 1;
    }
    let rows: u64 = done["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .sum();
    let what = kinds
        .iter()
        .map(|(k, n)| format!("{n} {k}"))
        .collect::<Vec<_>>()
        .join(", ");
    ctx.record(
        "db.written",
        None,
        json!({
            "connection": r.name, "id": p.id, "engine": o.engine, "production": r.production,
            "statements": kinds, "rows": rows,
            "summary": format!("Changed {rows} row{} on {} ({what})", if rows == 1 { "" } else { "s" }, r.name),
        }),
    )
    .await?;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_databases() {
        for (u, want) in [
            ("jdbc:postgresql://localhost:5432/orders?ssl=true", "orders"),
            (
                "jdbc:sqlserver://h:1433;databaseName=Shop;encrypt=true",
                "Shop",
            ),
            ("jdbc:h2:file:./data/app;MODE=x", "app"),
            ("jdbc:oracle:thin:@h:1521:XE", "XE"),
            (
                "jdbc:postgresql://localhost:5432",
                "postgresql://localhost:5432",
            ),
        ] {
            assert_eq!(database(u), want);
        }
        assert_eq!(
            port_of("jdbc:postgresql://localhost:32768/test?x=1"),
            Some(32768)
        );
        assert_eq!(show("a\u{1}run/x\u{2}b"), "a…b");
    }

    #[test]
    fn a_table_as_a_statement() {
        let v = json!({
            "columns": [
                { "name": "id", "type": "bigserial", "size": 19, "scale": 0, "null": false, "default": "nextval('x')" },
                { "name": "Kind", "type": "varchar", "size": 20, "null": true, "default": "'a'::text" },
                { "name": "price", "type": "numeric", "size": 10, "scale": 2, "null": true, "default": null },
            ],
            "key": ["id"],
            "refers": [{ "name": "fk", "schema": "s", "table": "kinds", "column": "Kind", "to": "name" }],
            "indexes": [{ "name": "t_pkey", "column": "id", "unique": true }, { "name": "by_kind", "column": "Kind", "unique": false }],
        });
        assert_eq!(
            create(&v, "s", "t", "\""),
            "create table s.t (\n  id bigserial not null,\n  \"Kind\" varchar(20) default 'a'::text,\n  price numeric(10,2),\n  primary key (id),\n  constraint fk foreign key (\"Kind\") references s.kinds (name)\n);\ncreate index by_kind on s.t (\"Kind\");\n"
        );
    }

    #[test]
    fn places_are_counted_as_the_editor_does() {
        let v = statement(
            json!({ "sql": "select 'é😀';\nselect :a, :a", "at": 14, "engine": "postgresql" }),
        )
        .unwrap();
        assert_eq!(
            (v["from"].as_u64(), v["count"].as_u64()),
            (Some(14), Some(2))
        );
        assert_eq!(v["params"], json!(["a"]));
        assert_eq!(v["sql"], "select :a, :a");
    }
}
