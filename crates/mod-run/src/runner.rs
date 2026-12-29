//! The run manager: profiles and layers in the ledger, launches under the
//! supervisor, readiness, the governor, freeze and thaw, logs and hints.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mod_toolchains::{Jdk, Probe};
use plugin_sdk::{JobSpec, ModuleContext, PluginError, Secret, ServiceSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::governor::{self, Seat};
use crate::jvm;
use crate::logs::{Log, Sources};
use crate::profile::{
    Effective, Kind, Launch, Layer, LayerSpec, PortSpec, Profile, Sets, secret_key_ok,
};
use crate::{R, fail, now_ms, params, perf, plain, processes, sys};

mod group;

/// How long a start waits for readiness unless the profile says otherwise.
const READY_TIMEOUT_MS: u64 = 120_000;
/// How long a start waits for the end of the run before it.
const ENDING: Duration = Duration::from_secs(12);
/// One that waits for its debugger: a breakpoint may hold it while someone looks.
const DEBUG_READY_MS: u64 = 3_600_000;
/// Longest log line kept.
const MAX_LINE_BYTES: usize = 16 * 1024;
/// Extra memory a build-tool launch takes (the build tool's own JVM).
const BUILD_TOOL_MB: u64 = 512;
/// Compile before launch may take this long.
const COMPILE_TIMEOUT_MS: u64 = 600_000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a run is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Starting,
    Running,
    Stopping,
    Freezing,
    Frozen,
    Stopped,
    Exited,
}

impl Status {
    fn alive(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::Stopping | Self::Freezing
        )
    }
}

/// Values given for one run only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Instance {
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    props: BTreeMap<String, String>,
    #[serde(default)]
    args: Option<Vec<String>>,
    #[serde(default)]
    debug: bool,
    #[serde(default)]
    suspend: bool,
    /// Record what it does from its very start.
    #[serde(default)]
    record: bool,
    /// See which lines of the project it runs; read once it has ended.
    #[serde(default)]
    coverage: bool,
    /// Skip the compile step this once.
    #[serde(default)]
    compile: Option<bool>,
}

#[derive(Debug, Clone)]
struct State {
    /// Its coverage is read when it ends.
    covers: bool,
    status: Status,
    generation: u64,
    profile: Profile,
    instance: Instance,
    pid: Option<u32>,
    started_ms: u64,
    /// When and how it ended, once it has.
    ended_ms: Option<u64>,
    exit: Option<plugin_sdk::ServiceExit>,
    /// The last line written before this start: what follows is its own.
    began: u64,
    ready_ms: Option<u64>,
    ports: BTreeMap<String, u16>,
    /// Every server it said it started, with the path its addresses begin with.
    servers: Vec<(u16, String)>,
    /// Where Spring said it answers about itself.
    actuator: Option<String>,
    debug_port: Option<u16>,
    projected_mb: u64,
    java: String,
    jdk_home: PathBuf,
    crac_dir: Option<PathBuf>,
    /// How the last freeze was done (`crac` or `stop`).
    frozen_with: Option<&'static str>,
    /// The command line with secrets masked.
    shown_command: Vec<String>,
    /// What it was started with, secrets by their keys.
    settings: Effective,
    /// The real environment, kept for a CRaC restore.
    process_env: BTreeMap<String, String>,
    cwd: PathBuf,
    /// Since when it is recorded, and the file that will hold it.
    recording: Option<(u64, PathBuf)>,
}

/// One run: a profile in a workspace, and its process when there is one.
struct Run {
    key: String,
    ws: String,
    name: String,
    service: String,
    log: Mutex<Log>,
    /// Where what is typed for it goes, while it lives.
    input: tokio::sync::Mutex<Option<plugin_sdk::ServiceWriter>>,
    st: Mutex<State>,
}

/// The run manager.
pub struct Runner {
    probe: Probe,
    ctx: OnceLock<ModuleContext>,
    runs: Mutex<BTreeMap<String, Arc<Run>>>,
    /// Serialises admission and spawn, so two starts cannot both fit.
    gate: tokio::sync::Mutex<()>,
    sources: Mutex<HashMap<PathBuf, Sources>>,
    /// Groups that are starting, and what they do.
    groups: Mutex<BTreeMap<String, group::Step>>,
}

impl fmt::Debug for Runner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runner")
            .field("runs", &lock(&self.runs).keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Runner {
    pub(crate) fn new(probe: Probe) -> Self {
        Self {
            probe,
            ctx: OnceLock::new(),
            runs: Mutex::new(BTreeMap::new()),
            gate: tokio::sync::Mutex::new(()),
            sources: Mutex::new(HashMap::new()),
            groups: Mutex::new(BTreeMap::new()),
        }
    }

    pub(crate) fn remember(&self, ctx: &ModuleContext) {
        let _ = self.ctx.set(ctx.clone());
    }

    /// Stops every run (the daemon is shutting down).
    pub(crate) async fn stop_all(&self) {
        let Some(ctx) = self.ctx.get() else {
            return;
        };
        let runs: Vec<Arc<Run>> = lock(&self.runs).values().cloned().collect();
        for run in runs {
            let alive = {
                let mut st = lock(&run.st);
                let alive = st.status.alive();
                if alive {
                    st.status = Status::Stopping;
                }
                alive
            };
            if alive && let Err(e) = ctx.stop_service(&run.service, 0).await {
                tracing::warn!(run = %run.key, error = %e, "stopping a run at shutdown failed");
            }
        }
    }

    fn jdks(&self, ctx: &ModuleContext) -> Vec<Jdk> {
        mod_toolchains::jdks_now(ctx, &self.probe)
    }

    fn run(&self, key: &str) -> Option<Arc<Run>> {
        lock(&self.runs).get(key).cloned()
    }
}

// ---------------------------------------------------------------------------
// Dispatch

pub(crate) async fn invoke(
    r: &Arc<Runner>,
    ctx: &ModuleContext,
    command: &str,
    p: Value,
) -> R<Value> {
    r.remember(ctx);
    match command {
        "run.profile.save" => profile_save(ctx, p).await,
        "run.profile.remove" => profile_remove(ctx, p).await,
        "run.profile.list" => profile_list(r, ctx, p).await,
        "run.profile.get" => {
            let t: Target = params(p)?;
            let (_, prof) = resolve(ctx, &t).await?;
            Ok(json!({ "profile": prof }))
        }
        "run.profile.export" => {
            let t: Target = params(p)?;
            let (_, mut prof) = resolve(ctx, &t).await?;
            // Where it is on this machine says nothing to anyone else.
            prof.root = ".".into();
            let toml = prof.to_toml().map_err(fail)?;
            Ok(json!({ "toml": toml, "file_name": format!("{}.run.toml", prof.name) }))
        }
        "run.profile.import" => profile_import(ctx, p).await,
        "run.layer.save" => layer_save(ctx, p).await,
        "run.layer.remove" => layer_remove(ctx, p).await,
        "run.layer.list" => {
            let rows = ctx
                .query(
                    "SELECT scope, name, body FROM run_layers ORDER BY scope, name",
                    Vec::new(),
                )
                .await?;
            let layers: Vec<Value> = rows
                .iter()
                .filter_map(|r| r.get("body").and_then(Value::as_str))
                .filter_map(|b| serde_json::from_str(b).ok())
                .collect();
            Ok(json!({ "layers": layers }))
        }
        "run.secret.set" => secret_set(ctx, p),
        "run.detect" => {
            #[derive(Deserialize)]
            struct P {
                root: String,
            }
            let p: P = params(p)?;
            let root = dir(&p.root)?;
            let (found, around) = tokio::task::spawn_blocking(move || {
                (crate::detect::detect(&root), crate::detect::around(&root))
            })
            .await
            .map_err(|e| fail(e.to_string()))?;
            Ok(json!({
                "candidates": found,
                "profiles": around.profiles,
                "env_files": around.env_files,
            }))
        }
        "run.source" => {
            #[derive(Deserialize)]
            struct P {
                root: String,
                class: String,
            }
            let p: P = params(p)?;
            let root = dir(&p.root)?;
            let file = tokio::task::spawn_blocking(move || {
                crate::logs::Sources::of(&root).of_class(&p.class)
            })
            .await
            .map_err(|e| fail(e.to_string()))?;
            Ok(json!({ "source": file }))
        }
        "run.jdks" => {
            let (r, ctx) = (Arc::clone(r), ctx.clone());
            let list = tokio::task::spawn_blocking(move || {
                r.jdks(&ctx)
                    .iter()
                    .map(|j| {
                        json!({
                            "home": j.home, "version": j.version, "major": j.major,
                            "vendor": j.vendor, "implementor": j.implementor,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(|e| fail(e.to_string()))?;
            Ok(json!({ "jdks": list }))
        }
        "run.ides" => ides_cmd(p).await,
        "run.adopt" => adopt(ctx, p).await,
        "run.env" => env_cmd(r, ctx, p).await,
        "run.plan" => plan_cmd(r, ctx, p).await,
        "run.start" => {
            let s: StartParams = params(p)?;
            start_with_deps(r, ctx, &s).await
        }
        "run.stop" => {
            let t: Target = params(p)?;
            let run = find_run(r, ctx, &t).await?;
            stop(ctx, &run, Status::Stopping).await
        }
        "run.restart" => restart(r, ctx, p).await,
        "run.freeze" => freeze(r, ctx, p).await,
        "run.thaw" => thaw(r, ctx, p).await,
        "run.list" => Ok(list(r, ctx)),
        "run.logs" => logs(r, ctx, p).await,
        "run.input" => input(r, ctx, p).await,
        "run.hints" => hints(r, ctx, p).await,
        "run.threads" | "run.heap" | "run.heap.dump" | "run.record.start" | "run.record.stop"
        | "run.record.discard" => look_inside(r, ctx, command, p).await,
        "run.record.open" | "run.recordings" | "run.recordings.remove" => {
            kept(r, ctx, command, p).await
        }
        "run.usage" => spent(r, ctx, p).await,
        "run.request" => request(r, ctx, p).await,
        "run.actuator" => actuator(r, ctx, p).await,
        "run.address" => {
            #[derive(Deserialize)]
            struct P {
                port: u16,
            }
            let p: P = params(p)?;
            Ok(json!({ "addresses": crate::network::addresses(p.port).await }))
        }
        "run.processes" => jvms(r, ctx, p).await,
        "run.outside" => {
            let p: Roots = params(p)?;
            Ok(json!({ "outside": outside(r, ctx, p.roots).await? }))
        }
        "run.outside.stop" => stop_outside(r, ctx, p).await,
        "run.process.debug" => {
            #[derive(Deserialize)]
            struct P {
                pid: u32,
            }
            let p: P = params(p)?;
            let jcmd = jcmd(r, ctx).ok_or_else(|| fail("no JDK with jcmd was found"))?;
            let port = blocking(move || processes::wake(&jcmd, p.pid))
                .await?
                .map_err(fail)?;
            Ok(json!({ "port": port }))
        }
        "run.group.save" => group::save(ctx, p).await,
        "run.group.remove" => group::remove(ctx, p).await,
        "run.group.list" => group::list(r, ctx).await,
        "run.group.start" => group::start(r, ctx, p).await,
        "run.group.stop" => group::stop_group(r, ctx, p).await,
        "run.governor" => Ok(governor_view(r, ctx)),
        other => Err(PluginError::UnknownCommand(other.to_owned())),
    }
}

// ---------------------------------------------------------------------------
// Profiles and layers

/// Which profile: `run` (`ws/name` or `name`), or `name` and `ws`.
#[derive(Debug, Clone, Default, Deserialize)]
struct Target {
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    ws: Option<String>,
}

impl Target {
    fn parts(&self) -> R<(Option<String>, String)> {
        if let Some(run) = &self.run {
            return Ok(match run.split_once('/') {
                Some((ws, name)) => (Some(ws.to_owned()), name.to_owned()),
                None => (self.ws.clone(), run.clone()),
            });
        }
        let name = self
            .name
            .clone()
            .ok_or_else(|| fail("name the profile (`name` or `run`)"))?;
        Ok((self.ws.clone(), name))
    }
}

fn key_of(ws: &str, name: &str) -> String {
    if ws.is_empty() {
        name.to_owned()
    } else {
        format!("{ws}/{name}")
    }
}

fn service_of(key: &str) -> String {
    let clean: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '.'
            }
        })
        .collect();
    // Names that differ in other characters only are two processes.
    if key
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')))
    {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        return format!("run.{clean}.{:08x}", h.finish() >> 32);
    }
    format!("run.{clean}")
}

fn ws_arg(ws: &str) -> Option<String> {
    (!ws.is_empty()).then(|| ws.to_owned())
}

fn dir(root: &str) -> R<PathBuf> {
    let p = PathBuf::from(root);
    if !p.is_absolute() {
        return Err(fail(format!("`{root}` is not an absolute path")));
    }
    if !p.is_dir() {
        return Err(fail(format!("`{root}` is not a directory")));
    }
    Ok(p)
}

fn parse_profile(body: &str) -> R<Profile> {
    serde_json::from_str(body).map_err(|e| fail(format!("stored profile is unreadable: {e}")))
}

/// The profile a target names: `(workspace, profile)`.
async fn resolve(ctx: &ModuleContext, t: &Target) -> R<(String, Profile)> {
    let (ws, name) = t.parts()?;
    let rows = match &ws {
        Some(ws) => {
            ctx.query(
                "SELECT ws, body FROM run_profiles WHERE ws = ?1 AND name = ?2",
                vec![json!(ws), json!(name)],
            )
            .await?
        }
        None => {
            ctx.query(
                "SELECT ws, body FROM run_profiles WHERE name = ?1 ORDER BY ws",
                vec![json!(name)],
            )
            .await?
        }
    };
    match rows.as_slice() {
        [] => Err(fail(format!(
            "no run profile `{name}`{}",
            ws.map(|w| format!(" in workspace `{w}`"))
                .unwrap_or_default()
        ))),
        [one] => {
            let ws = one
                .get("ws")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let body = one.get("body").and_then(Value::as_str).unwrap_or_default();
            Ok((ws, parse_profile(body)?))
        }
        many => {
            let list: Vec<&str> = many
                .iter()
                .filter_map(|r| r.get("ws").and_then(Value::as_str))
                .collect();
            Err(fail(format!(
                "`{name}` is a profile in several workspaces ({}); pass `ws`",
                list.join(", ")
            )))
        }
    }
}

async fn profile_exists(ctx: &ModuleContext, ws: &str, name: &str) -> R<bool> {
    Ok(!ctx
        .query(
            "SELECT 1 AS x FROM run_profiles WHERE ws = ?1 AND name = ?2",
            vec![json!(ws), json!(name)],
        )
        .await?
        .is_empty())
}

async fn save(ctx: &ModuleContext, mut prof: Profile, ws: Option<String>) -> R<Value> {
    if let Some(ws) = ws {
        prof.ws = (!ws.is_empty()).then_some(ws);
    }
    prof.validate().map_err(fail)?;
    dir(&prof.root)?;
    let ws = prof.ws.clone().unwrap_or_default();
    let body = serde_json::to_value(&prof).map_err(|e| fail(e.to_string()))?;
    let seq = ctx
        .record("run.profile.saved", ws_arg(&ws), json!({ "profile": body }))
        .await?;
    Ok(json!({ "saved": prof.name, "ws": ws, "run": key_of(&ws, &prof.name), "seq": seq }))
}

async fn profile_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        profile: Profile,
        #[serde(default)]
        ws: Option<String>,
    }
    let p: P = params(p)?;
    save(ctx, p.profile, p.ws).await
}

async fn profile_import(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        toml: String,
        #[serde(default)]
        ws: Option<String>,
        /// Where the worktree is on this machine.
        #[serde(default)]
        root: Option<String>,
        #[serde(default)]
        overwrite: bool,
    }
    let p: P = params(p)?;
    let mut prof: Profile =
        toml::from_str(&p.toml).map_err(|e| fail(format!("not a run profile: {e}")))?;
    if let Some(root) = p.root {
        prof.root = root;
    }
    let ws = p.ws.clone().unwrap_or_default();
    if !p.overwrite && profile_exists(ctx, &ws, &prof.name).await? {
        return Err(fail(format!(
            "a profile `{}` already exists here; import with `overwrite: true` to replace it",
            prof.name
        )));
    }
    save(ctx, prof, Some(ws)).await
}

async fn profile_remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let t: Target = params(p)?;
    let (ws, prof) = resolve(ctx, &t).await?;
    let seq = ctx
        .record(
            "run.profile.removed",
            ws_arg(&ws),
            json!({ "ws": ws, "name": prof.name }),
        )
        .await?;
    Ok(json!({ "removed": prof.name, "ws": ws, "seq": seq }))
}

async fn profile_list(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        #[serde(default)]
        ws: Option<String>,
    }
    let p: P = params(p)?;
    let rows = match &p.ws {
        Some(ws) => {
            ctx.query(
                "SELECT ws, body FROM run_profiles WHERE ws = ?1 ORDER BY name",
                vec![json!(ws)],
            )
            .await?
        }
        None => {
            ctx.query(
                "SELECT ws, body FROM run_profiles ORDER BY ws, name",
                Vec::new(),
            )
            .await?
        }
    };
    let mut out = Vec::new();
    for row in &rows {
        let Some(prof) = row
            .get("body")
            .and_then(Value::as_str)
            .and_then(|b| parse_profile(b).ok())
        else {
            continue;
        };
        let ws = row.get("ws").and_then(Value::as_str).unwrap_or_default();
        let key = key_of(ws, &prof.name);
        let status = r
            .run(&key)
            .map_or(Status::Stopped, |run| lock(&run.st).status);
        out.push(json!({
            "run": key, "ws": ws, "name": prof.name, "root": prof.root, "group": prof.group, "folder": prof.folder, "quiet": prof.quiet,
            "kind": prof.kind, "main": prof.main, "method": prof.method, "module": prof.module, "launch": prof.launch,
            "depends_on": prof.depends_on, "status": status,
        }));
    }
    Ok(json!({ "profiles": out }))
}

/// Every configuration other IDEs have for this repository.
async fn ides_of(root: &str) -> R<Vec<crate::ides::Found>> {
    let root = dir(root)?;
    tokio::task::spawn_blocking(move || {
        let mains: Vec<_> = crate::detect::detect(&root)
            .into_iter()
            .map(|c| (c.main, c.module, c.kind))
            .collect();
        crate::ides::find(&root, &mains)
    })
    .await
    .map_err(|e| fail(e.to_string()))
}

async fn ides_cmd(p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        root: String,
    }
    let p: P = params(p)?;
    let found: Vec<Value> = ides_of(&p.root)
        .await?
        .into_iter()
        .map(|f| {
            let (secrets, plain): (Vec<_>, Vec<_>) = f
                .profile
                .env
                .keys()
                .cloned()
                .partition(|k| crate::ides::secret_name(k));
            json!({
                "from": f.from, "file": f.file, "title": f.title, "name": f.profile.name,
                "main": f.profile.main, "module": f.profile.module, "env": plain, "secrets": secrets,
            })
        })
        .collect();
    Ok(json!({ "found": found }))
}

/// Takes configurations over from another IDE. A variable whose name says it
/// is a secret goes to the keychain, never into the profile.
async fn adopt(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        root: String,
        #[serde(default)]
        ws: Option<String>,
        /// Titles to take; all when empty.
        #[serde(default)]
        titles: Vec<String>,
    }
    let p: P = params(p)?;
    let ws = p.ws.clone().unwrap_or_default();
    let mut saved = Vec::new();
    for f in ides_of(&p.root).await? {
        if !p.titles.is_empty() && !p.titles.contains(&f.title) {
            continue;
        }
        let mut prof = f.profile;
        let base = prof.name.clone();
        let mut n = 2;
        while profile_exists(ctx, &ws, &prof.name).await? {
            prof.name = format!("{base}-{n}");
            n += 1;
        }
        let secrets: Vec<String> = prof
            .env
            .keys()
            .filter(|k| crate::ides::secret_name(k))
            .cloned()
            .collect();
        for k in secrets {
            if let Some(v) = prof.env.remove(&k) {
                let key = crate::ides::secret_key(&prof.name, &k);
                ctx.set_secret(&key, Secret::new(v))?;
                prof.secret_env.insert(k, key);
            }
        }
        saved.push(save(ctx, prof, Some(ws.clone())).await?);
    }
    Ok(json!({ "saved": saved }))
}

async fn layer_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    let l: LayerSpec = params(p)?;
    l.validate().map_err(fail)?;
    let ws = (l.scope == "workspace").then(|| l.name.clone());
    let seq = ctx
        .record(
            "run.layer.saved",
            ws,
            json!({ "layer": serde_json::to_value(&l).map_err(|e| fail(e.to_string()))? }),
        )
        .await?;
    Ok(json!({ "saved": { "scope": l.scope, "name": l.name }, "seq": seq }))
}

async fn layer_remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        scope: String,
        name: String,
    }
    let p: P = params(p)?;
    let seq = ctx
        .record(
            "run.layer.removed",
            None,
            json!({ "scope": p.scope, "name": p.name }),
        )
        .await?;
    Ok(json!({ "removed": { "scope": p.scope, "name": p.name }, "seq": seq }))
}

async fn layer(ctx: &ModuleContext, scope: &str, name: &str) -> R<Option<LayerSpec>> {
    let rows = ctx
        .query(
            "SELECT body FROM run_layers WHERE scope = ?1 AND name = ?2",
            vec![json!(scope), json!(name)],
        )
        .await?;
    Ok(rows
        .first()
        .and_then(|r| r.get("body").and_then(Value::as_str))
        .and_then(|b| serde_json::from_str(b).ok()))
}

fn secret_set(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        key: String,
        value: String,
    }
    let p: P = params(p)?;
    if !secret_key_ok(&p.key) {
        return Err(fail("a run secret's key starts with `run/`"));
    }
    ctx.set_secret(&p.key, Secret::new(p.value))?;
    Ok(json!({ "saved": p.key }))
}

// ---------------------------------------------------------------------------
// Environment

/// The ports a run will get, with the profile's implicit HTTP port for
/// Spring web apps.
fn port_specs(prof: &Profile) -> Vec<PortSpec> {
    let mut specs = prof.ports.clone();
    if specs.is_empty() && prof.kind == Kind::SpringBoot && prof.web != Some(false) {
        specs.push(PortSpec {
            name: "http".to_owned(),
            property: Some("server.port".to_owned()),
            env: None,
            fixed: None,
            own: false,
        });
    }
    for s in &mut specs {
        if !s.own
            && s.property.is_none()
            && s.env.is_none()
            && s.name == "http"
            && prof.kind == Kind::SpringBoot
        {
            s.property = Some("server.port".to_owned());
        }
    }
    specs
}

fn group_suffix(ctx: &ModuleContext) -> Option<String> {
    let raw = ctx
        .setting("run.kafka.group_suffix")
        .and_then(|v| v.as_str().map(str::to_owned))
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("USERNAME").ok())?;
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    (!clean.is_empty()).then_some(clean)
}

/// Values the run manager sets: ports and Kafka isolation.
fn managed(
    ctx: &ModuleContext,
    prof: &Profile,
    service: &str,
    ports: &BTreeMap<String, String>,
    so_far: &Effective,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let (mut env, mut props) = (BTreeMap::new(), BTreeMap::new());
    for spec in port_specs(prof) {
        let Some(v) = ports.get(&spec.name) else {
            continue;
        };
        if let Some(p) = &spec.property {
            props.insert(p.clone(), v.clone());
        }
        if let Some(e) = &spec.env {
            env.insert(e.clone(), v.clone());
        }
    }
    let spring = matches!(prof.kind, Kind::SpringBoot)
        || so_far.props.keys().any(|k| k.starts_with("spring."));
    let kafka = prof
        .kafka
        .clone()
        .or_else(|| (prof.kind == Kind::KafkaStreams).then(Default::default));
    if let Some(k) = kafka {
        if let Some(b) = &k.bootstrap {
            let prop = k.bootstrap_property.clone().unwrap_or_else(|| {
                if spring {
                    "spring.kafka.bootstrap-servers"
                } else {
                    "bootstrap.servers"
                }
                .to_owned()
            });
            props.insert(prop, b.clone());
        }
        let group_props = if k.group_properties.is_empty() {
            vec![
                "spring.kafka.consumer.group-id".to_owned(),
                "spring.kafka.streams.application-id".to_owned(),
                "group.id".to_owned(),
                "application.id".to_owned(),
            ]
        } else {
            k.group_properties.clone()
        };
        if let Some(suffix) = group_suffix(ctx) {
            for gp in group_props {
                if let Some(base) = so_far.props.get(&gp)
                    && !base.secret
                    && !base.value.ends_with(&format!("-{suffix}"))
                {
                    props.insert(gp, format!("{}-{suffix}", base.value));
                }
            }
        }
        let state_prop = k.state_dir_property.clone().unwrap_or_else(|| {
            if spring {
                "spring.kafka.streams.state-dir"
            } else {
                "state.dir"
            }
            .to_owned()
        });
        if let Some(cache) = ctx.data_dir("cache") {
            let d = cache.join("run-state").join(service);
            props.insert(state_prop, d.to_string_lossy().into_owned());
        }
    }
    (env, props)
}

/// The shared values of the folders a profile is in, the outermost first.
async fn folder_layers(ctx: &ModuleContext, root: &str) -> R<Vec<LayerSpec>> {
    let rows = ctx
        .query(
            "SELECT body FROM run_layers WHERE scope = 'folder' ORDER BY length(name)",
            Vec::new(),
        )
        .await?;
    Ok(rows
        .iter()
        .filter_map(|r| r.get("body").and_then(Value::as_str))
        .filter_map(|b| serde_json::from_str::<LayerSpec>(b).ok())
        .filter(|l| Path::new(root).starts_with(&l.name))
        .collect())
}

/// The layered environment. A secret stands in it by its key: only those
/// that count are read, by [`unlock`].
async fn effective(
    ctx: &ModuleContext,
    prof: &Profile,
    ws: &str,
    instance: &Instance,
    ports: &BTreeMap<String, String>,
    service: &str,
) -> R<Effective> {
    let mut e = Effective::default();
    e.plain(
        Layer::Defaults,
        &BTreeMap::new(),
        &jvm::framework_props(prof),
    );
    for l in folder_layers(ctx, &prof.root).await? {
        e.layer(Layer::Folder, Some(&l.name), l.sets());
    }
    let (_, props) = prof.options();
    e.layer(
        Layer::Profile,
        None,
        Sets {
            env: &prof.env,
            props: &props,
            secret_env: &prof.secret_env,
            secret_props: &prof.secret_props,
        },
    );
    if !ws.is_empty()
        && let Some(l) = layer(ctx, "workspace", ws).await?
    {
        e.layer(Layer::Workspace, Some(ws), l.sets());
    }
    if let Some(g) = &prof.group
        && let Some(l) = layer(ctx, "group", g).await?
    {
        e.layer(Layer::Group, Some(g), l.sets());
    }
    let (menv, mprops) = managed(ctx, prof, service, ports, &e);
    e.plain(Layer::Managed, &menv, &mprops);
    e.plain(Layer::Instance, &instance.env, &instance.props);
    Ok(e)
}

/// Puts the values of the secrets in, for a launch; those that are not in the
/// keychain are named.
fn unlock(ctx: &ModuleContext, e: &mut Effective) -> R<Vec<String>> {
    let mut missing = Vec::new();
    for x in e.env.values_mut().chain(e.props.values_mut()) {
        if x.secret {
            match ctx.secret(&x.value)? {
                Some(s) => s.expose().clone_into(&mut x.value),
                None => missing.push(x.value.clone()),
            }
        }
    }
    missing.dedup();
    Ok(missing)
}

fn values(e: &Effective, mask: bool) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let pick = |m: &BTreeMap<String, crate::profile::Entry>| {
        m.iter()
            .map(|(k, v)| {
                let value = if mask && v.secret {
                    "********".to_owned()
                } else {
                    v.value.clone()
                };
                (k.clone(), value)
            })
            .collect()
    };
    (pick(&e.env), pick(&e.props))
}

#[derive(Debug, Clone, Default, Deserialize)]
struct StartParams {
    #[serde(flatten)]
    target: Target,
    #[serde(flatten)]
    instance: Instance,
    /// One that is not kept: what to start, in place of a name.
    #[serde(default)]
    profile: Option<Box<Profile>>,
    /// Start even when over the memory budget.
    #[serde(default)]
    force: bool,
    /// The group it is started for: that one's shared values count.
    #[serde(default)]
    group: Option<String>,
    /// Wait until the service is ready (default true).
    #[serde(default)]
    wait: Option<bool>,
}

/// What a start would get, value by value with where each comes from. Of one
/// that runs, unless `group` asks for another start: what is not as it was.
///
/// With `keys`, a secret says under which key the keychain has it. Never the
/// secret: who may read that key is for the reader's own permissions.
async fn env_cmd(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let keys = p.get("keys").and_then(Value::as_bool) == Some(true);
    let s: StartParams = params(p)?;
    let (ws, mut prof) = resolve(ctx, &s.target).await?;
    let key = key_of(&ws, &prof.name);
    let service = service_of(&key);
    let mut instance = s.instance.clone();
    let mut running = None;
    let mut held = BTreeMap::new();
    let live = r.run(&key).filter(|x| lock(&x.st).status.alive());
    if let Some(run) = live.filter(|x| {
        s.group
            .as_ref()
            .is_none_or(|g| *g == lock(&x.st).profile.group.clone().unwrap_or_default())
    }) {
        let st = lock(&run.st);
        prof.group.clone_from(&st.profile.group);
        instance = st.instance.clone();
        held.clone_from(&st.ports);
        running = Some(st.settings.clone());
    } else {
        within(ctx, &ws, &mut prof, s.group.as_deref()).await?;
    }
    let ports: BTreeMap<String, String> = port_specs(&prof)
        .iter()
        .map(|p| {
            (
                p.name.clone(),
                held.get(&p.name)
                    .copied()
                    .or(p.fixed)
                    .map_or_else(|| "auto".to_owned(), |f| f.to_string()),
            )
        })
        .collect();
    let mut e = effective(ctx, &prof, &ws, &instance, &ports, &service).await?;
    let changed = running.as_ref().map(|was| changed(was, &e));
    if prof.kind == Kind::SpringBoot {
        // They count more than every property (Spring Boot's own order).
        let args = instance.args.as_ref().unwrap_or(&prof.args);
        let given = args
            .iter()
            .filter_map(|a| a.strip_prefix("--"))
            .map(|a| a.split_once('=').unwrap_or((a, "")))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        e.plain(Layer::Arguments, &BTreeMap::new(), &given);
    }
    // Only looked for: the keychain is not to ask for anything here.
    let missing: Vec<&str> = e
        .secrets()
        .filter(|k| matches!(ctx.peek_secret(k), Ok(plugin_sdk::Peek::Absent)))
        .collect();
    let mut shown = e.shown();
    for (kind, map) in [("env", &e.env), ("props", &e.props)] {
        for (name, x) in map {
            if x.secret && missing.contains(&x.value.as_str()) {
                shown[kind][name]["missing"] = json!(true);
            }
            if x.secret && keys {
                shown[kind][name]["key"] = json!(x.value);
            }
        }
    }
    shown["missing_secrets"] = json!(missing);
    shown["group"] = json!(prof.group);
    if let Some(names) = changed {
        shown["running"] = json!({ "changed": names });
    }
    Ok(shown)
}

/// Names whose value is another one than what it was started with.
fn changed(was: &Effective, now: &Effective) -> Vec<String> {
    let mut names = BTreeSet::new();
    for (a, b) in [(&was.env, &now.env), (&was.props, &now.props)] {
        for k in a.keys().chain(b.keys()) {
            let of = |m: &BTreeMap<String, crate::profile::Entry>| {
                m.get(k).map(|e| (e.secret, e.value.clone()))
            };
            if of(a) != of(b) {
                names.insert(k.clone());
            }
        }
    }
    names.into_iter().collect()
}

// ---------------------------------------------------------------------------
// Launch

/// Everything a start needs, worked out before the process exists.
struct Prepared {
    /// Since when it is recorded, and into which file.
    recording: Option<(u64, PathBuf)>,
    program: PathBuf,
    args: Vec<String>,
    shown: Vec<String>,
    env: BTreeMap<String, String>,
    settings: Effective,
    cwd: PathBuf,
    jdk: Jdk,
    jdk_reason: &'static str,
    projected_mb: u64,
    ports: BTreeMap<String, u16>,
    debug_port: Option<u16>,
    crac_dir: Option<PathBuf>,
    notes: Vec<String>,
}

fn physical_mb() -> u64 {
    sys::physical_mb().unwrap_or(8 * 1024)
}

fn cache_dir(ctx: &ModuleContext) -> R<PathBuf> {
    ctx.data_dir("cache")
        .ok_or_else(|| fail("the host has no cache directory"))
}

/// The runtime classpath of the profile's module from the build cache.
fn cached_classpath(
    ctx: &ModuleContext,
    prof: &Profile,
    root: &Path,
    notes: &mut Vec<String>,
) -> R<Vec<PathBuf>> {
    if !prof.classpath.is_empty() {
        return Ok(prof
            .classpath
            .iter()
            .map(|c| {
                let p = PathBuf::from(c);
                if p.is_absolute() { p } else { root.join(p) }
            })
            .collect());
    }
    let cache = cache_dir(ctx)?;
    let file = mod_build::classpath_file(&cache, root);
    if matches!(mod_build::read(root), Ok(None)) {
        let kotlin = plain::sources(root)
            .kotlin
            .first()
            .and_then(|_| plain::kotlin());
        return Ok(plain::class_path(&cache, root, kotlin.as_ref()));
    }
    let missing = || {
        PluginError::Failed(
            json!({
                "message": "the classpath for this worktree has not been resolved yet",
                "fix": { "command": "build.classpath", "params": { "path": root, "resolve": true } },
            })
            .to_string(),
        )
    };
    let cp = mod_build::classpath::load(&file).ok_or_else(missing)?;
    if let Ok(Some(project)) = mod_build::read(root)
        && project.fingerprint != cp.fingerprint
    {
        notes.push("the build files changed since the classpath was resolved; run build.classpath to refresh it".to_owned());
    }
    let module = match &prof.module {
        Some(m) => m.clone(),
        None if cp.modules.len() == 1 => cp.modules.keys().next().cloned().unwrap_or_default(),
        None => {
            return Err(fail(format!(
                "this build has several modules ({}); set the profile's `module`",
                cp.modules.keys().cloned().collect::<Vec<_>>().join(", ")
            )));
        }
    };
    let sets = cp.modules.get(&module).ok_or_else(|| {
        fail(format!(
            "module `{module}` is not in the resolved classpath"
        ))
    })?;
    let main = sets
        .get("main")
        .ok_or_else(|| fail(format!("module `{module}` has no main classpath")))?;
    let mut out = main.runtime.clone();
    let tests = sets.get("test").filter(|_| prof.test_classpath);
    let more = tests
        .map(|t| &t.runtime)
        .into_iter()
        .chain(prof.provided.then_some(&main.compile));
    for p in more.flatten() {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    Ok(out)
}

fn module_dir(project: Option<&mod_build::Project>, module: Option<&str>) -> Option<String> {
    let (p, m) = (project?, module?);
    p.modules
        .iter()
        .find(|b| b.name == m)
        .map(|b| b.dir.clone())
}

#[cfg(windows)]
const JAVAC: &str = "javac.exe";
#[cfg(not(windows))]
const JAVAC: &str = "javac";

fn compile_job(service: &str) -> String {
    format!("{service}.compile")
}

/// The JDK that `prof` runs on, and why that one.
fn runtime_of(
    r: &Runner,
    ctx: &ModuleContext,
    prof: &Profile,
    root: &Path,
) -> R<(mod_toolchains::Jdk, &'static str)> {
    let chosen = mod_toolchains::pinned(ctx, root).is_some();
    let jdks = r.jdks(ctx);
    jvm::runtime(prof, &jdks, root, chosen, || {
        if prof.kind == crate::profile::Kind::Build {
            mod_toolchains::for_build(ctx, &jdks, root)
        } else {
            mod_toolchains::for_repo(ctx, &jdks, root).jdk
        }
    })
    .ok_or_else(|| {
        fail("no JDK found for this profile; install one with toolchains.install or set `runtime`")
    })
}

/// Compiles a folder without Maven or Gradle.
async fn compile_plain(
    ctx: &ModuleContext,
    r: &Runner,
    prof: &Profile,
    root: &Path,
    service: &str,
) -> R<Option<u64>> {
    let at = root.to_path_buf();
    let s = tokio::task::spawn_blocking(move || plain::sources(&at))
        .await
        .map_err(|e| fail(e.to_string()))?;
    if s.java.is_empty() && s.kotlin.is_empty() {
        return Err(fail(
            "There is no Maven or Gradle build in this folder, and no Java or Kotlin source in it or in `src`.",
        ));
    }
    let kotlin = match s.kotlin.first() {
        None => None,
        Some(_) => Some(plain::kotlin().ok_or_else(|| {
            fail("No Kotlin compiler was found. Install one so that `kotlinc` works in a terminal, or give the folder a Maven or Gradle build.")
        })?),
    };
    let (jdk, _) = runtime_of(r, ctx, prof, root)?;
    let to = plain::classes(&cache_dir(ctx)?, root);
    let io = |e: std::io::Error| fail(format!("{}: {e}", to.display()));
    // Classes whose sources are gone would still be found.
    if to.exists() {
        std::fs::remove_dir_all(&to).map_err(io)?;
    }
    std::fs::create_dir_all(&to).map_err(io)?;
    let mut took = 0;
    let mut steps = Vec::new();
    if let Some(k) = &kotlin {
        steps.push((
            jvm::java_bin(&jdk.home),
            plain::kotlin_args(k, &s, &to, &jdk.home, jdk.major),
        ));
    }
    if !s.java.is_empty() {
        let list = to.with_extension("args");
        let stdlib = kotlin.as_ref().map(|k| k.stdlib.as_path());
        std::fs::write(&list, plain::java_args(&s, stdlib, &to, jdk.major)).map_err(io)?;
        steps.push((
            jdk.home.join("bin").join(JAVAC),
            vec![format!("@{}", list.display())],
        ));
    }
    for (program, args) in steps {
        took += job(
            ctx,
            service,
            (program, args),
            root,
            BTreeMap::new(),
            "compile",
        )
        .await?;
    }
    Ok(Some(took))
}

/// Runs a step before a start to its end; its last words when it fails.
async fn job(
    ctx: &ModuleContext,
    service: &str,
    (program, args): (PathBuf, Vec<String>),
    root: &Path,
    env: BTreeMap<String, String>,
    what: &str,
) -> R<u64> {
    let res = ctx
        .run_job(JobSpec {
            name: compile_job(service),
            program,
            args,
            cwd: Some(root.to_path_buf()),
            env,
            timeout_ms: COMPILE_TIMEOUT_MS,
            memory_bytes: None,
            tail_lines: 40,
        })
        .await?;
    if !res.success() {
        return Err(fail(format!(
            "{what} failed{}:\n{}",
            if res.timed_out { " (timed out)" } else { "" },
            res.output.join("\n")
        )));
    }
    Ok(res.elapsed_ms)
}

/// Compiles the module before a direct launch, or runs `step` when given: goals, or
/// another program when its first word is `$`.
async fn compile(
    ctx: &ModuleContext,
    r: &Runner,
    prof: &Profile,
    root: &Path,
    service: &str,
    step: Option<&[String]>,
) -> R<Option<u64>> {
    if let Some([first, program, args @ ..]) = step
        && first == plain::PROGRAM
    {
        let own = root.join(program);
        let is_path = program.contains('/') || program.contains('\\');
        let program = if is_path && own.is_file() {
            own
        } else {
            PathBuf::from(program)
        };
        let what = step.unwrap_or_default().join(" ");
        let todo = (program, args.to_vec());
        return job(ctx, service, todo, root, BTreeMap::new(), &what)
            .await
            .map(Some);
    }
    let Ok(Some(mut project)) = mod_build::read(root) else {
        return match step {
            None => compile_plain(ctx, r, prof, root, service).await,
            Some(s) => Err(fail(format!(
                "`{}` needs a Maven or Gradle build, and there is none here. Another program is written as `$ program`.",
                s.join(" ")
            ))),
        };
    };
    project.options = mod_build::Options::of(ctx, root, project.tool);
    let (program, mut args) =
        mod_build::classpath::tool_launcher(&project).map_err(|e| fail(e.to_string()))?;
    match project.tool {
        _ if step.is_some() => {
            let own = Profile {
                goals: step.unwrap_or_default().to_vec(),
                ..prof.clone()
            };
            args.extend(goals(&project, &own));
        }
        mod_build::Tool::Maven => {
            let phase = if prof.test_classpath {
                "test-compile"
            } else {
                "compile"
            };
            args.extend(["-B".to_owned(), "-q".to_owned(), phase.to_owned()]);
            if let Some(d) =
                module_dir(Some(&project), prof.module.as_deref()).filter(|d| !d.is_empty())
            {
                args.extend(["-pl".to_owned(), d, "-am".to_owned()]);
            }
        }
        mod_build::Tool::Gradle => {
            args.extend(["--console=plain".to_owned(), "-q".to_owned()]);
            let task = if prof.test_classpath {
                "testClasses"
            } else {
                "classes"
            };
            args.push(match prof.module.as_deref() {
                Some(m) if m != ":" => format!("{m}:{task}"),
                _ => task.to_owned(),
            });
        }
    }
    let mut env = BTreeMap::new();
    if let Some(j) = mod_toolchains::for_build(ctx, &r.jdks(ctx), root) {
        env.insert(
            "JAVA_HOME".to_owned(),
            j.home.to_string_lossy().into_owned(),
        );
    }
    project.options.env(project.tool, &mut env);
    let what = step.map_or_else(|| "compile".to_owned(), |s| s.join(" "));
    job(ctx, service, (program, args), root, env, &what)
        .await
        .map(Some)
}

/// Picks ports: the profile's fixed one, else this run's last one if still
/// free, else a fresh one no other run holds.
fn alloc_ports(
    prof: &Profile,
    prev: &BTreeMap<String, u16>,
    taken: &BTreeSet<u16>,
) -> R<BTreeMap<String, u16>> {
    let mut out = BTreeMap::new();
    let mut used = taken.clone();
    for spec in port_specs(prof).into_iter().filter(|s| !s.own) {
        let port = if let Some(f) = spec.fixed {
            f
        } else if let Some(&p) = prev.get(&spec.name)
            && !used.contains(&p)
            && !sys::port_open(p)
        {
            p
        } else {
            let mut found = None;
            for _ in 0..20 {
                if let Some(p) = sys::free_port()
                    && !used.contains(&p)
                {
                    found = Some(p);
                    break;
                }
            }
            found.ok_or_else(|| fail("no free port"))?
        };
        used.insert(port);
        out.insert(spec.name.clone(), port);
    }
    Ok(out)
}

fn taken_ports(r: &Runner, except: &str) -> BTreeSet<u16> {
    lock(&r.runs)
        .values()
        .filter(|run| run.key != except)
        .flat_map(|run| {
            let st = lock(&run.st);
            if st.status.alive() || st.status == Status::Frozen {
                st.ports
                    .values()
                    .copied()
                    .chain(st.debug_port)
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            }
        })
        .collect()
}

const GRADLE_INIT: &str = r#"// Written by the run manager: JVM options and arguments for run tasks.
allprojects {
    tasks.withType(JavaExec).configureEach { t ->
        def j = System.getProperty("run.jvmArgs")
        if (j) { t.jvmArgs(j.split("\u001f") as List) }
        def a = System.getProperty("run.args")
        if (a) { t.args(a.split("\u001f") as List) }
    }
}
"#;

/// Waits until a build is done. One that fails is an error: nobody starts on it.
async fn wait_done(run: &Run) -> R<u64> {
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let st = lock(&run.st);
        if st.status.alive() {
            continue;
        }
        return match &st.exit {
            Some(e) if e.code == Some(0) => Ok(now_ms().saturating_sub(st.started_ms)),
            _ => Err(fail(format!(
                "the build `{}` failed; see its output",
                run.name
            ))),
        };
    }
}

/// What Maven or Gradle is told for a build of one module or all.
fn goals(project: &mod_build::Project, prof: &Profile) -> Vec<String> {
    let own = prof.goals.iter().filter(|g| !g.trim().is_empty());
    match project.tool {
        mod_build::Tool::Maven => {
            let mut out = vec!["-B".to_owned()];
            let dir = module_dir(Some(project), prof.module.as_deref());
            if let Some(d) = dir.filter(|d| !d.is_empty()) {
                out.extend(["-pl".to_owned(), d]);
                // A phase needs the modules before it; a goal of a plugin is for this one.
                let phases = own.clone().filter(|g| !g.starts_with('-'));
                if phases.clone().count() > 0 && phases.clone().all(|g| !g.contains(':')) {
                    out.push("-am".to_owned());
                }
            }
            out.extend(own.cloned());
            out
        }
        mod_build::Tool::Gradle => {
            let mut out = vec!["--console=plain".to_owned()];
            let module = prof.module.as_deref().filter(|m| *m != ":");
            // What follows such an option is its value, not a task.
            let mut value = false;
            for g in own {
                let task = !value && !g.starts_with('-') && !g.contains(':');
                value = matches!(
                    g.as_str(),
                    "--tests" | "-x" | "--exclude-task" | "-p" | "-I" | "-b" | "-g"
                );
                match module {
                    Some(m) if task => out.push(format!("{m}:{g}")),
                    _ => out.push(g.clone()),
                }
            }
            out
        }
    }
}

/// The build tool's run task, for profiles that cannot launch directly.
fn build_tool_command(
    ctx: &ModuleContext,
    prof: &Profile,
    root: &Path,
    service: &str,
    jvm: &[String],
    args: &[String],
) -> R<(PathBuf, Vec<String>, BTreeMap<String, String>)> {
    let mut project = mod_build::read(root)
        .map_err(|e| fail(e.to_string()))?
        .ok_or_else(|| fail("no Maven or Gradle build here"))?;
    project.options = mod_build::Options::of(ctx, root, project.tool);
    let (program, mut a) =
        mod_build::classpath::tool_launcher(&project).map_err(|e| fail(e.to_string()))?;
    let mut env = BTreeMap::new();
    if prof.kind == Kind::Build {
        project.options.env(project.tool, &mut env);
        a.extend(goals(&project, prof));
        return Ok((program, a, env));
    }
    match project.tool {
        mod_build::Tool::Maven => {
            a.push("-B".to_owned());
            if let Some(d) =
                module_dir(Some(&project), prof.module.as_deref()).filter(|d| !d.is_empty())
            {
                a.extend(["-pl".to_owned(), d]);
            }
            if prof.kind == Kind::Main {
                // exec:java runs inside Maven's JVM.
                a.push("exec:java".to_owned());
                if let Some(m) = &prof.main {
                    a.push(format!("-Dexec.mainClass={m}"));
                }
                if !args.is_empty() {
                    a.push(format!("-Dexec.args={}", args.join(" ")));
                }
                env.insert("MAVEN_OPTS".to_owned(), jvm.join(" "));
            } else {
                a.push("spring-boot:run".to_owned());
                a.push(format!("-Dspring-boot.run.jvmArguments={}", jvm.join(" ")));
                if !args.is_empty() {
                    a.push(format!("-Dspring-boot.run.arguments={}", args.join(",")));
                }
            }
        }
        mod_build::Tool::Gradle => {
            let work = cache_dir(ctx)?.join("run-gradle");
            std::fs::create_dir_all(&work)
                .map_err(|e| fail(format!("cannot create {}: {e}", work.display())))?;
            let init = work.join("run.gradle");
            std::fs::write(&init, GRADLE_INIT)
                .map_err(|e| fail(format!("cannot write {}: {e}", init.display())))?;
            a.extend([
                "--console=plain".to_owned(),
                "--init-script".to_owned(),
                init.to_string_lossy().into_owned(),
                format!("-Drun.jvmArgs={}", jvm.join("\u{1f}")),
            ]);
            if !args.is_empty() {
                a.push(format!("-Drun.args={}", args.join("\u{1f}")));
            }
            let task = if prof.kind == Kind::SpringBoot {
                "bootRun"
            } else {
                "run"
            };
            a.push(match prof.module.as_deref() {
                Some(m) if m != ":" => format!("{m}:{task}"),
                _ => task.to_owned(),
            });
        }
    }
    let _ = service;
    Ok((program, a, env))
}

/// Works out the command line, environment and memory of a start.
#[allow(clippy::too_many_lines)]
async fn prepare(
    r: &Runner,
    ctx: &ModuleContext,
    ws: &str,
    prof: &Profile,
    instance: &Instance,
    prev_ports: &BTreeMap<String, u16>,
    dry_run: bool,
) -> R<Prepared> {
    let key = key_of(ws, &prof.name);
    let service = service_of(&key);
    let root = dir(&prof.root)?;
    let place = if prof.module.is_some() {
        module_dir(
            mod_build::read(&root).ok().flatten().as_ref(),
            prof.module.as_deref(),
        )
    } else {
        None
    };
    let prof = &prof.filled(&root, place.as_deref());
    let mut notes = Vec::new();
    let (jdk, jdk_reason) = runtime_of(r, ctx, prof, &root)?;
    let physical = physical_mb();
    let ports = if dry_run {
        port_specs(prof)
            .iter()
            .map(|s| (s.name.clone(), s.fixed.unwrap_or(0)))
            .collect()
    } else {
        alloc_ports(prof, prev_ports, &taken_ports(r, &key))?
    };
    let port_text: BTreeMap<String, String> = ports
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                if *v == 0 {
                    "auto".to_owned()
                } else {
                    v.to_string()
                },
            )
        })
        .collect();
    let mut eff = effective(ctx, prof, ws, instance, &port_text, &service).await?;
    let settings = eff.clone();
    let missing = if dry_run {
        Vec::new()
    } else {
        unlock(ctx, &mut eff)?
    };
    if !missing.is_empty() {
        return Err(fail(format!(
            "these secrets are not in the keychain yet: {}; add them with run.secret.set",
            missing.join(", ")
        )));
    }
    let (env, props) = values(&eff, false);
    let (_, shown_props) = values(&eff, true);
    let builds = prof.kind == Kind::Build;
    let debug_port = if instance.debug && !builds {
        if dry_run {
            Some(0)
        } else {
            let taken = taken_ports(r, &key);
            let mut p = None;
            for _ in 0..20 {
                if let Some(x) = sys::free_port()
                    && !taken.contains(&x)
                    && !ports.values().any(|v| *v == x)
                {
                    p = Some(x);
                    break;
                }
            }
            Some(p.ok_or_else(|| fail("no free port for the debugger"))?)
        }
    } else {
        None
    };
    let mut flags = if builds {
        Vec::new()
    } else {
        jvm::dev_flags(prof, jdk.major, physical)
    };
    let crac_dir = if prof.launch == Launch::Direct
        && jvm::crac_capable(&jdk)
        && ctx.setting("run.crac").and_then(|v| v.as_bool()) != Some(false)
    {
        let d = cache_dir(ctx)?.join("run-crac").join(&service);
        flags.push(format!("-XX:CRaCCheckpointTo={}", d.to_string_lossy()));
        Some(d)
    } else {
        None
    };
    if let Some(port) = debug_port {
        flags.push(jvm::debug_agent(port, instance.suspend));
    }
    let recording = if !instance.record || dry_run {
        None
    } else if prof.launch == Launch::Direct {
        let dir = performance_dir(ctx)?;
        std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        let file = perf::file_for(&dir, &prof.name, "jfr");
        flags.extend(perf::from_start(&file));
        Some((now_ms(), file))
    } else {
        notes.push("it is not recorded from its start: the build tool starts it".to_owned());
        None
    };
    let covers = instance.coverage && !dry_run;
    if covers && prof.launch != Launch::Direct {
        return Err(fail(
            "coverage needs a direct start; this one is started by the build tool",
        ));
    }
    if covers {
        let v = ctx
            .invoke(
                "test.coverage.begin",
                json!({
                    "path": root, "run": key, "name": prof.name,
                    "module": prof.module, "cover": prof.cover,
                }),
            )
            .await?;
        flags.extend(strings_of(&v["vm_args"]));
    }
    let args = instance.args.clone().unwrap_or_else(|| prof.args.clone());
    let (vm_args, _) = prof.options();
    let mut process_env = env;
    process_env
        .entry("JAVA_HOME".to_owned())
        .or_insert_with(|| jdk.home.to_string_lossy().into_owned());
    let mut projected = u64::from(jvm::projected_mb(prof, physical));
    let cwd = match &prof.cwd {
        Some(c) if Path::new(c).is_absolute() => PathBuf::from(c),
        Some(c) => root.join(c),
        None => root.clone(),
    };
    let launch = if builds {
        Launch::BuildTool
    } else {
        prof.launch
    };
    let (program, real, shown) = match launch {
        Launch::Direct => {
            let main = prof
                .main
                .clone()
                .ok_or_else(|| fail("a direct launch needs `main`"))?;
            let cp = cached_classpath(ctx, prof, &root, &mut notes)?;
            // While it writes its class archive a JVM does not record.
            if recording.is_none()
                && !covers
                && ctx.setting("run.cds").and_then(|v| v.as_bool()) != Some(false)
            {
                let cds = cache_dir(ctx)?.join("run-cds");
                if !dry_run {
                    std::fs::create_dir_all(&cds)
                        .map_err(|e| fail(format!("cannot create {}: {e}", cds.display())))?;
                }
                match jvm::cds_flags(&cds, &jdk, &cp) {
                    Ok(f) => flags.extend(f),
                    Err(why) => notes.push(why.to_owned()),
                }
            }
            let real = jvm::direct_args(&flags, &vm_args, &props, &cp, &main, &args);
            let shown = jvm::direct_args(&flags, &vm_args, &shown_props, &cp, &main, &args);
            (jvm::java_bin(&jdk.home), real, shown)
        }
        Launch::BuildTool => {
            projected = if builds { 0 } else { projected } + BUILD_TOOL_MB;
            let jvm_opts = |p: &BTreeMap<String, String>| {
                let mut v = flags.clone();
                v.extend(vm_args.iter().cloned());
                v.extend(p.iter().map(|(k, v)| format!("-D{k}={v}")));
                v
            };
            let (program, real, extra_env) =
                build_tool_command(ctx, prof, &root, &service, &jvm_opts(&props), &args)?;
            let (_, shown, _) =
                build_tool_command(ctx, prof, &root, &service, &jvm_opts(&shown_props), &args)?;
            process_env.extend(extra_env);
            if !builds {
                notes.push("launched through the build tool: freeze is a stop, and the heap numbers are the build tool's".to_owned());
            }
            (program, real, shown)
        }
    };
    let mut shown_command = vec![program.to_string_lossy().into_owned()];
    shown_command.extend(shown);
    Ok(Prepared {
        program,
        args: real,
        shown: shown_command,
        env: process_env,
        settings,
        cwd,
        recording,
        jdk,
        jdk_reason,
        projected_mb: projected,
        ports,
        debug_port,
        crac_dir,
        notes,
    })
}

/// Seats for every live run, and what the IDE's other processes use.
fn seats(r: &Runner, except: &str) -> (Vec<Seat>, u64) {
    let runs: Vec<Arc<Run>> = lock(&r.runs).values().cloned().collect();
    let now = now_ms();
    let live: Vec<(Arc<Run>, State)> = runs
        .into_iter()
        .filter_map(|run| {
            let st = lock(&run.st).clone();
            st.status.alive().then_some((run, st))
        })
        .collect();
    let pids: Vec<u32> = live.iter().filter_map(|(_, st)| st.pid).collect();
    let usage = sys::usage(&pids);
    let out = live
        .iter()
        .filter(|(run, _)| run.key != except)
        .map(|(run, st)| {
            let last = lock(&run.log).last_at_ms.max(st.started_ms);
            Seat {
                run: run.key.clone(),
                projected_mb: st.projected_mb,
                rss_mb: st.pid.and_then(|p| usage.get(&p)).map(|u| u.rss_mb),
                idle_min: now.saturating_sub(last) / 60_000,
                crac: st.crac_dir.is_some(),
            }
        })
        .collect();
    let others = sys::others_mb(std::process::id(), &pids);
    (out, others)
}

fn budget(ctx: &ModuleContext) -> (u64, bool) {
    let economy = ctx.setting("resources.economy").and_then(|v| v.as_bool()) == Some(true);
    let explicit = ctx
        .setting("resources.memory_budget_mb")
        .and_then(|v| v.as_u64());
    (
        governor::budget_mb(physical_mb(), economy, explicit),
        economy,
    )
}

async fn spawn(
    ctx: &ModuleContext,
    run: &Arc<Run>,
    program: &Path,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: &Path,
) -> R<(Option<u32>, u64)> {
    let (program, args) = if cfg!(unix) {
        // Merge stderr into stdout so log lines keep their order.
        let mut a = vec![
            "-c".to_owned(),
            "exec \"$0\" \"$@\" 2>&1".to_owned(),
            program.to_string_lossy().into_owned(),
        ];
        a.extend(args.iter().cloned());
        (PathBuf::from("/bin/sh"), a)
    } else {
        (program.to_path_buf(), args.to_vec())
    };
    let io = ctx
        .spawn_service(ServiceSpec {
            name: run.service.clone(),
            program,
            args,
            cwd: Some(cwd.to_path_buf()),
            env: env.clone(),
            memory_bytes: None,
            log_lines: 2_000,
        })
        .await?;
    let generation = {
        let mut st = lock(&run.st);
        st.generation += 1;
        st.pid = io.pid;
        st.generation
    };
    *run.input.lock().await = Some(io.stdin);
    let reader = Arc::clone(run);
    let ctx2 = ctx.clone();
    tokio::spawn(async move {
        let mut out = BufReader::new(io.stdout);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match out.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                        buf.pop();
                    }
                    buf.truncate(MAX_LINE_BYTES);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    if let Some(base) = crate::logs::actuator_base(&text) {
                        lock(&reader.st).actuator = Some(base.to_owned());
                    }
                    if let Some(port) = crate::logs::started_on(&text) {
                        let told = {
                            let mut st = lock(&reader.st);
                            let path = crate::logs::context_path(&text).to_owned();
                            if st.servers.len() < 8 && st.servers.iter().all(|s| s.0 != port) {
                                st.servers.push((port, path));
                            }
                            // Without a port in its settings, what it says is its address.
                            let name = match st.profile.ports.iter().find(|p| p.own) {
                                Some(p) => Some(p.name.clone()),
                                None => st.ports.is_empty().then(|| "http".to_owned()),
                            };
                            if let Some(n) = &name {
                                st.ports.entry(n.clone()).or_insert(port);
                            }
                            name.is_some()
                        };
                        // Who shows the run learns of it without asking.
                        if told
                            && let Err(e) = ctx2
                                .emit("run.listening", json!({ "run": reader.key, "port": port }))
                        {
                            tracing::debug!(error = %e, "the port was not told");
                        }
                    }
                    lock(&reader.log).push(text, now_ms());
                }
            }
        }
        ended(&ctx2, &reader, generation).await;
    });
    Ok((io.pid, generation))
}

fn strings_of(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect()
}

/// The process's output closed: it stopped, froze or exited by itself.
async fn ended(ctx: &ModuleContext, run: &Run, generation: u64) {
    if lock(&run.st).generation != generation {
        return;
    }
    run.input.lock().await.take();
    // The process is gone a moment after its output.
    let mut exit = ctx.service_exit(&run.service);
    for _ in 0..40 {
        if exit.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
        exit = ctx.service_exit(&run.service);
    }
    let (how, ws) = {
        let mut st = lock(&run.st);
        if st.generation != generation {
            return;
        }
        let (next, how) = match st.status {
            Status::Stopping => (Status::Stopped, "stopped"),
            Status::Freezing => (Status::Frozen, "frozen"),
            _ => (Status::Exited, "exited"),
        };
        st.status = next;
        st.pid = None;
        st.ended_ms = Some(now_ms());
        st.exit = exit;
        (how, run.ws.clone())
    };
    if cfg!(windows) {
        // stderr went to the supervisor's log; keep its tail with the run.
        let tail = ctx.service_logs(&run.service, 200);
        let mut log = lock(&run.log);
        for l in tail {
            log.push(l, now_ms());
        }
    }
    if std::mem::take(&mut lock(&run.st).covers)
        && let Err(e) = ctx
            .invoke("test.coverage.end", json!({ "run": run.key }))
            .await
    {
        tracing::warn!(run = %run.key, error = %e, "the coverage was not read");
    }
    let event = if how == "frozen" {
        "run.frozen"
    } else {
        "run.stopped"
    };
    let summary = match how {
        "frozen" => format!("Froze {}", run.name),
        "stopped" => format!("Stopped {}", run.name),
        _ => format!("{} exited", run.name),
    };
    if let Err(e) = ctx
        .record(
            event,
            ws_arg(&ws),
            json!({ "run": run.key, "name": run.name, "how": how, "exit": exit, "summary": summary }),
        )
        .await
    {
        tracing::warn!(run = %run.key, error = %e, "recording the end of a run failed");
    }
}

/// Waits until the run is ready by its profile's rule.
async fn wait_ready(
    run: &Run,
    prof: &Profile,
    ports: &BTreeMap<String, u16>,
    from_line: u64,
) -> R<u64> {
    let started = Instant::now();
    let ready = prof.ready.clone().unwrap_or_default();
    let port = ready
        .port
        .as_ref()
        .and_then(|n| ports.get(n).copied())
        .or_else(|| {
            (prof.ready.is_none() && prof.kind == Kind::SpringBoot)
                .then(|| ports.get("http").copied())
                .flatten()
        });
    let text = ready.log.clone();
    let timeout = Duration::from_millis(if lock(&run.st).instance.suspend {
        DEBUG_READY_MS
    } else {
        ready.timeout_ms.unwrap_or(READY_TIMEOUT_MS)
    });
    loop {
        let (status, exit) = {
            let st = lock(&run.st);
            (st.status, st.exit.and_then(|e| e.code))
        };
        // A program that did its work and ended, with nothing to be waited for.
        if status == Status::Exited
            && exit == Some(0)
            && port.is_none()
            && text.is_none()
            && prof.kind != Kind::SpringBoot
        {
            return Ok(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        }
        if !status.alive() {
            let tail: Vec<String> = lock(&run.log)
                .select(from_line, None, None, 30)
                .into_iter()
                .map(|l| l.text)
                .collect();
            return Err(fail(format!(
                "{} exited while starting:\n{}",
                run.name,
                tail.join("\n")
            )));
        }
        let mut ok = true;
        if let Some(own) = prof.ports.iter().find(|p| p.own)
            && port.is_none()
            && prof.kind == Kind::SpringBoot
        {
            ok &= lock(&run.st).ports.contains_key(&own.name)
                || !lock(&run.log)
                    .select(from_line, None, Some("Started "), 1)
                    .is_empty();
        }
        if let Some(p) = port {
            ok &= tokio::task::spawn_blocking(move || sys::port_open(p))
                .await
                .unwrap_or(false);
        }
        if let Some(t) = &text {
            ok &= !lock(&run.log)
                .select(from_line, None, Some(t), 1)
                .is_empty();
        }
        if ok {
            return Ok(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        }
        if started.elapsed() > timeout {
            return Err(fail(format!(
                "{} is running but not ready after {} s; see run.logs",
                run.name,
                timeout.as_secs()
            )));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn run_entry(r: &Runner, ws: &str, prof: &Profile) -> Arc<Run> {
    let key = key_of(ws, &prof.name);
    let mut runs = lock(&r.runs);
    Arc::clone(runs.entry(key.clone()).or_insert_with(|| {
        Arc::new(Run {
            service: service_of(&key),
            key,
            ws: ws.to_owned(),
            name: prof.name.clone(),
            log: Mutex::new(Log::default()),
            input: tokio::sync::Mutex::new(None),
            st: Mutex::new(State {
                covers: false,
                status: Status::Stopped,
                generation: 0,
                profile: prof.clone(),
                instance: Instance::default(),
                pid: None,
                started_ms: 0,
                ended_ms: None,
                exit: None,
                began: 0,
                ready_ms: None,
                ports: BTreeMap::new(),
                servers: Vec::new(),
                actuator: None,
                debug_port: None,
                projected_mb: 0,
                java: String::new(),
                jdk_home: PathBuf::new(),
                crac_dir: None,
                frozen_with: None,
                shown_command: Vec::new(),
                settings: Effective::default(),
                process_env: BTreeMap::new(),
                cwd: PathBuf::new(),
                recording: None,
            }),
        })
    }))
}

/// Starts one profile (its dependencies must be up already).
#[allow(clippy::too_many_lines)]
async fn start_one(
    r: &Runner,
    ctx: &ModuleContext,
    ws: &str,
    prof: &Profile,
    instance: &Instance,
    force: bool,
    wait: bool,
) -> R<Value> {
    ctx.check_process()?;
    if prof.kind == Kind::Tests {
        return Err(fail("this profile holds tests: test.run runs them"));
    }
    let run = run_entry(r, ws, prof);
    // One that is just ending is not one that runs.
    let deadline = Instant::now() + ENDING;
    while matches!(lock(&run.st).status, Status::Stopping | Status::Freezing)
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    {
        let st = lock(&run.st);
        if st.status.alive() {
            return Ok(
                json!({ "run": run.key, "already_running": true, "status": st.status, "pid": st.pid, "ports": st.ports }),
            );
        }
    }
    let mut compile_ms = None;
    for step in prof.before.iter().filter(|s| !s.is_empty()) {
        compile(
            ctx,
            r,
            prof,
            Path::new(&prof.root),
            &run.service,
            Some(step),
        )
        .await?;
    }
    if prof.kind != Kind::Build
        && prof.launch == Launch::Direct
        && prof.classpath.is_empty()
        && instance.compile.unwrap_or(prof.compile)
    {
        compile_ms = compile(ctx, r, prof, Path::new(&prof.root), &run.service, None).await?;
    }
    let gate = r.gate.lock().await;
    let prev_ports = lock(&run.st).ports.clone();
    let prep = prepare(r, ctx, ws, prof, instance, &prev_ports, false).await?;
    if !force {
        let (budget_mb, _) = budget(ctx);
        let (seats, others) = seats(r, &run.key);
        if let Some(mut over) =
            governor::admit(budget_mb, others, &seats, prep.projected_mb, &run.key)
        {
            over["run"] = json!(run.key);
            return Ok(over);
        }
    }
    let first_line = lock(&run.log).last();
    {
        let mut st = lock(&run.st);
        st.status = Status::Starting;
        st.profile = prof.clone();
        // Started again, it is not recorded again.
        st.instance = Instance {
            record: false,
            coverage: false,
            ..instance.clone()
        };
        st.recording.clone_from(&prep.recording);
        st.covers = instance.coverage;
        st.started_ms = now_ms();
        st.ready_ms = None;
        st.ended_ms = None;
        st.exit = None;
        st.began = first_line;
        st.ports = prep.ports.clone();
        st.servers.clear();
        st.actuator = None;
        st.debug_port = prep.debug_port;
        st.projected_mb = prep.projected_mb;
        st.java = prep.jdk.version.clone();
        st.jdk_home = prep.jdk.home.clone();
        st.crac_dir = prep.crac_dir.clone();
        st.frozen_with = None;
        st.shown_command = prep.shown.clone();
        st.settings = prep.settings;
        st.process_env = prep.env.clone();
        st.cwd = prep.cwd.clone();
    }
    if let Some(d) = &prep.crac_dir {
        let _ = std::fs::remove_dir_all(d);
    }
    let spawned = spawn(ctx, &run, &prep.program, &prep.args, &prep.env, &prep.cwd).await;
    drop(gate);
    let (pid, _) = match spawned {
        Ok(v) => v,
        Err(e) => {
            lock(&run.st).status = Status::Exited;
            return Err(e);
        }
    };
    let ready_ms = if wait && prof.kind == Kind::Build {
        Some(wait_done(&run).await?)
    } else if wait {
        Some(wait_ready(&run, prof, &prep.ports, first_line).await?)
    } else {
        None
    };
    {
        let mut st = lock(&run.st);
        if st.status == Status::Starting {
            st.status = Status::Running;
        }
        st.ready_ms = ready_ms;
    }
    let summary = match prep.ports.values().next() {
        Some(p) => format!("Started {} on port {p}", prof.name),
        None => format!("Started {}", prof.name),
    };
    ctx.record(
        "run.started",
        ws_arg(ws),
        json!({
            "run": run.key, "name": prof.name, "pid": pid, "ports": prep.ports,
            "debug_port": prep.debug_port, "java": prep.jdk.version, "projected_mb": prep.projected_mb,
            "launch": prof.launch, "summary": summary,
        }),
    )
    .await?;
    Ok(json!({
        "run": run.key,
        "status": lock(&run.st).status,
        "pid": pid,
        "ports": prep.ports,
        "debug_port": prep.debug_port,
        "java": { "version": prep.jdk.version, "home": prep.jdk.home, "why": prep.jdk_reason },
        "projected_mb": prep.projected_mb,
        "compile_ms": compile_ms,
        "ready_ms": ready_ms,
        "command": prep.shown,
        "notes": prep.notes,
        // How to attach the debugger (ADR-0025).
        "attach": prep.debug_port.map(|port| json!({
            "command": "debug.attach",
            "params": { "root": prof.root, "port": port },
        })),
    }))
}

/// Profiles in start order: dependencies first.
async fn start_order(ctx: &ModuleContext, ws: &str, first: Profile) -> R<Vec<Profile>> {
    let mut order: Vec<Profile> = Vec::new();
    let mut visiting: Vec<String> = Vec::new();
    // Iterative depth-first walk: (profile, deps pushed?).
    let mut stack: Vec<(Profile, bool)> = vec![(first, false)];
    while let Some((prof, expanded)) = stack.pop() {
        if order.iter().any(|p| p.name == prof.name) {
            continue;
        }
        if expanded {
            visiting.retain(|n| n != &prof.name);
            order.push(prof);
            continue;
        }
        if visiting.contains(&prof.name) {
            return Err(fail(format!(
                "`{}` is part of a dependency cycle",
                prof.name
            )));
        }
        visiting.push(prof.name.clone());
        let deps = prof.depends_on.clone();
        stack.push((prof, true));
        for d in deps.iter().rev() {
            if order.iter().any(|p| &p.name == d) {
                continue;
            }
            if visiting.contains(d) {
                return Err(fail(format!("`{d}` is part of a dependency cycle")));
            }
            let t = Target {
                name: Some(d.clone()),
                ws: Some(ws.to_owned()),
                run: None,
            };
            let (_, dp) = resolve(ctx, &t).await?;
            stack.push((dp, false));
        }
    }
    Ok(order)
}

/// Sets the group a profile is started for: `None` leaves the one it names
/// itself, an empty name means none.
async fn within(ctx: &ModuleContext, ws: &str, prof: &mut Profile, group: Option<&str>) -> R<()> {
    let Some(g) = group else { return Ok(()) };
    if g.is_empty() {
        prof.group = None;
    } else if group::members(ctx, ws, g).await?.contains(&prof.name) {
        prof.group = Some(g.to_owned());
    }
    Ok(())
}

async fn start_with_deps(r: &Runner, ctx: &ModuleContext, s: &StartParams) -> R<Value> {
    let (ws, mut prof) = match &s.profile {
        Some(p) => {
            p.validate().map_err(fail)?;
            (p.ws.clone().unwrap_or_default(), (**p).clone())
        }
        None => resolve(ctx, &s.target).await?,
    };
    let order = start_order(ctx, &ws, prof.clone()).await?;
    let group = s.group.as_deref();
    within(ctx, &ws, &mut prof, group).await?;
    let mut deps = Vec::new();
    for mut dep in order.into_iter().filter(|p| p.name != prof.name) {
        within(ctx, &ws, &mut dep, group).await?;
        let v = start_one(r, ctx, &ws, &dep, &Instance::default(), s.force, true).await?;
        if v.get("admission").is_some() {
            return Ok(v);
        }
        deps.push(v);
    }
    let mut v = start_one(
        r,
        ctx,
        &ws,
        &prof,
        &s.instance,
        s.force,
        s.wait.unwrap_or(true),
    )
    .await?;
    if !deps.is_empty() {
        v["dependencies"] = json!(deps);
    }
    Ok(v)
}

async fn plan_cmd(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let s: StartParams = params(p)?;
    let (ws, mut prof) = resolve(ctx, &s.target).await?;
    within(ctx, &ws, &mut prof, s.group.as_deref()).await?;
    let key = key_of(&ws, &prof.name);
    let prep = prepare(r, ctx, &ws, &prof, &s.instance, &BTreeMap::new(), true).await?;
    let (budget_mb, economy) = budget(ctx);
    let (seats, others) = seats(r, &key);
    let admission = governor::admit(budget_mb, others, &seats, prep.projected_mb, &key);
    let order = start_order(ctx, &ws, prof.clone()).await?;
    Ok(json!({
        "run": key,
        "command": prep.shown,
        "cwd": prep.cwd,
        "java": { "version": prep.jdk.version, "home": prep.jdk.home, "why": prep.jdk_reason },
        "projected_mb": prep.projected_mb,
        "ports": port_specs(&prof).iter().map(|p| json!({ "name": p.name, "fixed": p.fixed })).collect::<Vec<_>>(),
        "start_order": order.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
        "crac": prep.crac_dir.is_some(),
        "budget": { "budget_mb": budget_mb, "economy": economy },
        "admission": admission.unwrap_or_else(|| json!("fits")),
        "notes": prep.notes,
    }))
}

async fn find_run(r: &Runner, ctx: &ModuleContext, t: &Target) -> R<Arc<Run>> {
    if let Some(key) = &t.run
        && let Some(run) = r.run(key)
    {
        return Ok(run);
    }
    let (ws, prof) = resolve(ctx, t).await?;
    r.run(&key_of(&ws, &prof.name))
        .ok_or_else(|| fail(format!("`{}` has not been started", prof.name)))
}

async fn stop(ctx: &ModuleContext, run: &Run, how: Status) -> R<Value> {
    let alive = {
        let mut st = lock(&run.st);
        let alive = st.status.alive();
        if alive {
            st.status = how;
        } else if st.status == Status::Frozen && how == Status::Stopping {
            // Dropping a frozen run.
            st.status = Status::Stopped;
            st.frozen_with = None;
        }
        alive
    };
    if alive {
        ctx.stop_service(&run.service, 0).await?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock(&run.st).status.alive() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    // It may still be compiled for its start: that ends too.
    let build = !alive && ctx.stop_job(&compile_job(&run.service)).await?;
    let st = lock(&run.st);
    Ok(json!({
        "run": run.key, "status": st.status, "was_running": alive, "build_stopped": build,
    }))
}

async fn restart(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let s: StartParams = params(p.clone())?;
    let run = find_run(r, ctx, &s.target).await?;
    let explicit = p.get("env").is_some()
        || p.get("props").is_some()
        || p.get("args").is_some()
        || p.get("debug").is_some();
    let instance = if explicit {
        s.instance.clone()
    } else {
        lock(&run.st).instance.clone()
    };
    stop(ctx, &run, Status::Stopping).await?;
    let (ws, mut prof) = resolve(
        ctx,
        &Target {
            name: Some(run.name.clone()),
            ws: Some(run.ws.clone()),
            run: None,
        },
    )
    .await?;
    // It goes on in the group it was started for.
    let group = s.group.or_else(|| lock(&run.st).profile.group.clone());
    within(ctx, &ws, &mut prof, group.as_deref()).await?;
    let mut v = start_one(
        r,
        ctx,
        &ws,
        &prof,
        &instance,
        s.force,
        s.wait.unwrap_or(true),
    )
    .await?;
    v["restarted"] = json!(true);
    Ok(v)
}

async fn freeze(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let t: Target = params(p)?;
    let run = find_run(r, ctx, &t).await?;
    let (pid, crac, jdk_home, projected) = {
        let st = lock(&run.st);
        if st.status != Status::Running && st.status != Status::Starting {
            return Err(fail(format!("`{}` is not running", run.name)));
        }
        (
            st.pid,
            st.crac_dir.is_some(),
            st.jdk_home.clone(),
            st.projected_mb,
        )
    };
    if crac && let Some(pid) = pid {
        lock(&run.st).status = Status::Freezing;
        let jcmd = jdk_home
            .join("bin")
            .join(if cfg!(windows) { "jcmd.exe" } else { "jcmd" });
        let res = ctx
            .run_job(JobSpec {
                name: format!("{}.checkpoint", run.service),
                program: jcmd,
                args: vec![pid.to_string(), "JDK.checkpoint".to_owned()],
                cwd: None,
                env: BTreeMap::new(),
                timeout_ms: 60_000,
                memory_bytes: None,
                tail_lines: 20,
            })
            .await?;
        if res.success() {
            let deadline = Instant::now() + Duration::from_secs(30);
            while lock(&run.st).status == Status::Freezing && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let mut st = lock(&run.st);
            if st.status == Status::Frozen {
                st.frozen_with = Some("crac");
                return Ok(
                    json!({ "run": run.key, "status": st.status, "how": "crac", "frees_mb": projected }),
                );
            }
        }
        // The checkpoint failed: fall back to a stop.
        {
            let mut st = lock(&run.st);
            if st.status == Status::Freezing {
                st.status = Status::Running;
            }
        }
        let mut v = freeze_by_stop(ctx, &run, projected).await?;
        v["note"] = json!(format!(
            "the checkpoint failed, so the run was stopped instead: {}",
            res.output.join(" ")
        ));
        return Ok(v);
    }
    freeze_by_stop(ctx, &run, projected).await
}

async fn freeze_by_stop(ctx: &ModuleContext, run: &Run, projected: u64) -> R<Value> {
    stop(ctx, run, Status::Freezing).await?;
    let mut st = lock(&run.st);
    if st.status == Status::Frozen {
        st.frozen_with = Some("stop");
    }
    Ok(json!({
        "run": run.key, "status": st.status, "how": "stop", "frees_mb": projected,
        "note": "this runtime cannot checkpoint, so the run was stopped; thaw starts it again with the same settings",
    }))
}

async fn thaw(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        #[serde(flatten)]
        target: Target,
        #[serde(default)]
        force: bool,
    }
    let p: P = params(p)?;
    let run = find_run(r, ctx, &p.target).await?;
    let (status, with, prof, instance, crac_dir, jdk_home, env, cwd, projected) = {
        let st = lock(&run.st);
        (
            st.status,
            st.frozen_with,
            st.profile.clone(),
            st.instance.clone(),
            st.crac_dir.clone(),
            st.jdk_home.clone(),
            st.process_env.clone(),
            st.cwd.clone(),
            st.projected_mb,
        )
    };
    if status != Status::Frozen {
        return Err(fail(format!("`{}` is not frozen", run.name)));
    }
    let started = Instant::now();
    if with == Some("crac")
        && let Some(d) = crac_dir
    {
        let gate = r.gate.lock().await;
        if !p.force {
            let (budget_mb, _) = budget(ctx);
            let (seats, others) = seats(r, &run.key);
            if let Some(over) = governor::admit(budget_mb, others, &seats, projected, &run.key) {
                return Ok(over);
            }
        }
        let first = lock(&run.log).last();
        lock(&run.st).status = Status::Starting;
        let args = vec![format!("-XX:CRaCRestoreFrom={}", d.to_string_lossy())];
        let spawned = spawn(ctx, &run, &jvm::java_bin(&jdk_home), &args, &env, &cwd).await;
        drop(gate);
        if let Err(e) = spawned {
            lock(&run.st).status = Status::Frozen;
            return Err(e);
        }
        let ports = lock(&run.st).ports.clone();
        wait_ready(&run, &prof, &ports, first).await?;
        lock(&run.st).status = Status::Running;
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        ctx.record(
            "run.thawed",
            ws_arg(&run.ws),
            json!({ "run": run.key, "name": run.name, "how": "crac", "ms": ms, "summary": format!("Thawed {}", run.name) }),
        )
        .await?;
        return Ok(json!({ "run": run.key, "status": "running", "how": "crac", "thaw_ms": ms }));
    }
    let instance = Instance {
        compile: Some(false),
        ..instance
    };
    let mut v = start_one(r, ctx, &run.ws.clone(), &prof, &instance, p.force, true).await?;
    if v.get("admission").is_none() {
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        v["how"] = json!("restart");
        v["thaw_ms"] = json!(ms);
        ctx.record(
            "run.thawed",
            ws_arg(&run.ws),
            json!({ "run": run.key, "name": run.name, "how": "restart", "ms": ms, "summary": format!("Thawed {}", run.name) }),
        )
        .await?;
    }
    Ok(v)
}

// ---------------------------------------------------------------------------
// Views

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> R<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))
}

/// The newest `jcmd` here; it talks to JVMs of other versions as well.
fn jcmd(r: &Runner, ctx: &ModuleContext) -> Option<PathBuf> {
    r.jdks(ctx)
        .iter()
        .filter(|j| !j.jre_only)
        .max_by_key(|j| j.major)
        .map(|j| {
            j.home
                .join("bin")
                .join(format!("jcmd{}", std::env::consts::EXE_SUFFIX))
        })
}

/// The JVMs of this computer, whoever started them. `roots` are the projects
/// one of them may belong to.
async fn jvms(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Roots = params(p)?;
    ctx.check_process()?;
    let jcmd = jcmd(r, ctx);
    let runs = ours(r);
    let found = blocking(move || processes::list(&runs, &p.roots, jcmd.as_deref())).await?;
    Ok(json!({ "processes": found }))
}

/// Projects an application may belong to.
#[derive(Deserialize)]
struct Roots {
    #[serde(default)]
    roots: Vec<String>,
}

/// The processes that were started here: process, run and project.
fn ours(r: &Runner) -> Vec<(u32, String, String)> {
    lock(&r.runs)
        .values()
        .filter_map(|run| {
            let st = lock(&run.st);
            let pid = st.pid.filter(|_| st.status.alive())?;
            Some((pid, run.key.clone(), st.profile.root.clone()))
        })
        .collect()
}

/// Applications of the projects that were started elsewhere (ADR-0108).
async fn outside(
    r: &Runner,
    ctx: &ModuleContext,
    mut roots: Vec<String>,
) -> R<Vec<processes::Outside>> {
    ctx.check_process()?;
    let rows = ctx
        .query("SELECT ws, body FROM run_profiles", Vec::new())
        .await?;
    let settings: Vec<processes::Starts> = rows
        .iter()
        .filter_map(|row| {
            let body = row.get("body").and_then(Value::as_str)?;
            let prof = parse_profile(body).ok()?;
            let ws = row.get("ws").and_then(Value::as_str).unwrap_or_default();
            (prof.kind != Kind::Tests).then(|| processes::Starts {
                run: key_of(ws, &prof.name),
                root: prof.root,
                main: prof.main,
                module: prof.module,
            })
        })
        .collect();
    roots.extend(settings.iter().map(|s| s.root.clone()));
    roots.sort();
    roots.dedup();
    let runs = ours(r);
    blocking(move || processes::outside(&runs, &roots, &settings)).await
}

/// Ends one of those, and no other process.
async fn stop_outside(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        pid: u32,
        #[serde(default)]
        roots: Vec<String>,
        #[serde(default)]
        force: bool,
    }
    const PATIENCE: Duration = Duration::from_secs(10);
    let p: P = params(p)?;
    let all = outside(r, ctx, p.roots).await?;
    let Some(one) = all.into_iter().find(|o| o.pid == p.pid) else {
        return Ok(json!({ "stopped": true, "gone": true }));
    };
    let (pid, force) = (p.pid, p.force);
    let ended = blocking(move || {
        processes::end(pid, force)?;
        let began = Instant::now();
        while processes::lives(pid) {
            if began.elapsed() > PATIENCE {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Ok::<bool, String>(true)
    })
    .await?
    .map_err(fail)?;
    if ended {
        ctx.record(
            "run.outside.stopped",
            None,
            json!({ "run": one.run, "pid": pid, "name": one.name, "summary": format!("Stopped {}", one.name) }),
        )
        .await?;
    }
    Ok(json!({ "stopped": ended }))
}
fn list(r: &Runner, ctx: &ModuleContext) -> Value {
    let runs: Vec<Arc<Run>> = lock(&r.runs).values().cloned().collect();
    let states: Vec<State> = runs.iter().map(|run| lock(&run.st).clone()).collect();
    let pids: Vec<u32> = states.iter().filter_map(|s| s.pid).collect();
    let usage = sys::usage(&pids);
    let now = now_ms();
    let items: Vec<Value> = runs
        .iter()
        .zip(&states)
        .map(|(run, st)| {
            let u = st.pid.and_then(|p| usage.get(&p));
            let last = lock(&run.log).last_at_ms;
            json!({
                "run": run.key,
                "ws": run.ws,
                "name": run.name,
                "group": st.profile.group,
                "status": st.status,
                "pid": st.pid,
                "uptime_ms": st.status.alive().then(|| now.saturating_sub(st.started_ms)),
                "started_ms": (st.started_ms > 0).then_some(st.started_ms),
                "ended_ms": st.ended_ms,
                "exit": st.exit,
                "began": st.began,
                "ready_ms": st.ready_ms,
                "ports": st.ports,
                "debug_port": st.debug_port,
                "projected_mb": st.projected_mb,
                "rss_mb": u.map(|u| u.rss_mb),
                "cpu": u.and_then(|u| u.cpu),
                "idle_min": (last > 0).then(|| now.saturating_sub(last) / 60_000),
                "java": st.java,
                "kind": st.profile.kind,
                "root": st.profile.root,
                "module": st.profile.module,
                "goals": st.profile.goals,
                "launch": st.profile.launch,
                "dev_profile": st.profile.dev_profile,
                "frozen_with": st.frozen_with,
                "command": st.shown_command,
                "covers": st.covers,
                "recording_ms": st.recording.as_ref().map(|(at, _)| now.saturating_sub(*at)),
            })
        })
        .collect();
    let mut v = governor_view(r, ctx);
    v["runs"] = json!(items);
    v
}

fn governor_view(r: &Runner, ctx: &ModuleContext) -> Value {
    let (budget_mb, economy) = budget(ctx);
    let (seats, others) = seats(r, "");
    let used: u64 = seats.iter().map(Seat::counted_mb).sum::<u64>() + others;
    json!({
        "governor": {
            "budget_mb": budget_mb,
            "economy": economy,
            "physical_mb": sys::physical_mb(),
            "used_mb": used,
            "runs_mb": used - others,
            "others_mb": others,
            "free_mb": budget_mb.saturating_sub(used),
            "seats": seats,
        }
    })
}

async fn logs(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        #[serde(flatten)]
        target: Target,
        #[serde(default)]
        after: u64,
        #[serde(default)]
        level: Option<String>,
        #[serde(default)]
        query: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
        /// The lines that follow `after`, not the newest: for reading on.
        #[serde(default)]
        next: bool,
    }
    let p: P = params(p)?;
    let run = find_run(r, ctx, &p.target).await?;
    let limit = p.limit.unwrap_or(200).clamp(1, 2_000);
    let (mut lines, last) = {
        let log = lock(&run.log);
        (
            if p.next {
                log.next_after(p.after, limit)
            } else {
                log.select(p.after, p.level.as_deref(), p.query.as_deref(), limit)
            },
            log.last(),
        )
    };
    let root = PathBuf::from(lock(&run.st).profile.root.clone());
    {
        let mut sources = lock(&r.sources);
        let src = sources
            .entry(root.clone())
            .or_insert_with(|| Sources::of(&root));
        for l in &mut lines {
            if let Some(f) = &mut l.frame {
                src.link(f);
            }
        }
    }
    let (status, began) = {
        let st = lock(&run.st);
        (st.status, st.began)
    };
    Ok(json!({ "run": run.key, "status": status, "lines": lines, "last": last, "began": began }))
}

/// One line for a program that reads its input. What was typed is not kept or
/// logged: it may be a password.
async fn input(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        target: Target,
        #[serde(default)]
        text: Option<String>,
        /// Closes the input after the text: the program reads its end.
        #[serde(default)]
        end: bool,
    }
    let p: P = params(p)?;
    let run = find_run(r, ctx, &p.target).await?;
    let mut held = run.input.lock().await;
    let Some(to) = held.as_mut() else {
        return Err(fail(format!("{} reads no input now", run.name)));
    };
    let write = async {
        if let Some(t) = &p.text {
            to.write_all(format!("{t}\n").as_bytes()).await?;
        }
        to.flush().await
    };
    // A program that reads nothing leaves its pipe full; that must not hold anyone.
    match tokio::time::timeout(Duration::from_secs(3), write).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(fail(format!("{} took no input: {e}", run.name))),
        Err(_) => return Err(fail(format!("{} does not read its input", run.name))),
    }
    if p.end {
        held.take();
    }
    Ok(json!({ "run": run.key }))
}

async fn hints(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let t: Target = params(p)?;
    let run = find_run(r, ctx, &t).await?;
    let st = lock(&run.st).clone();
    let Some(pid) = st.pid.filter(|_| st.status.alive()) else {
        return Err(fail(format!("`{}` is not running", run.name)));
    };
    let heap = u64::from(jvm::heap_mb(&st.profile, physical_mb()));
    let bin = st.jdk_home.join("bin");
    let used = tokio::task::spawn_blocking(move || sys::heap_used_mb(&bin, pid))
        .await
        .ok()
        .flatten();
    let rss = sys::usage(&[pid]).get(&pid).map(|u| u.rss_mb);
    let mut hints = Vec::new();
    if !st.profile.dev_profile {
        hints.push(json!({ "kind": "dev_profile", "message": "Turn on the dev JVM profile: it caps the heap, metaspace and code cache and uses the serial collector." }));
    }
    if st.profile.launch == Launch::BuildTool {
        hints.push(json!({ "kind": "launch", "message": "This run keeps a build tool JVM alive; a direct launch from the cached classpath saves about 500 MB." }));
    }
    if let Some(u) = used {
        if u * 100 < heap * 30 && heap > 128 {
            let suggest = (u * 2).max(64).div_ceil(32) * 32;
            hints.push(json!({
                "kind": "heap_too_big",
                "message": format!("The heap uses {u} MB of {heap} MB; try heap_mb = {suggest}."),
                "heap_mb": suggest,
            }));
        } else if u * 100 > heap * 85 {
            hints.push(json!({
                "kind": "heap_nearly_full",
                "message": format!("The heap uses {u} MB of {heap} MB; raise heap_mb if it slows down or fails."),
            }));
        }
    }
    Ok(
        json!({ "run": run.key, "heap_mb": heap, "heap_used_mb": used, "rss_mb": rss, "hints": hints }),
    )
}

/// Where recordings and heaps are kept.
fn performance_dir(ctx: &ModuleContext) -> R<PathBuf> {
    Ok(ctx
        .data_dir("cache")
        .ok_or_else(|| fail("there is no cache folder"))?
        .join("performance"))
}
/// So many recordings stay; heaps are removed only by hand.
const RECORDINGS_KEPT: usize = 10;

/// Threads, memory and a recording of a process, through the tools of the
/// Java it runs on. A recording outlives the application: one that ended
/// while it was recorded has written it down.
async fn look_inside(r: &Runner, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
    let t: Target = params(p)?;
    let run = find_run(r, ctx, &t).await?;
    let dir = performance_dir(ctx)?;
    let (pid, bin, root, tool, recording) = {
        let st = lock(&run.st);
        (
            st.pid.filter(|_| st.status.alive()),
            st.jdk_home.join("bin"),
            PathBuf::from(st.profile.root.clone()),
            st.profile.launch == Launch::BuildTool,
            st.recording.clone(),
        )
    };
    let ends = matches!(command, "run.record.stop" | "run.record.discard");
    if command == "run.record.start" && recording.is_some() && pid.is_some() {
        return Err(fail(format!("`{}` is already recorded", run.name)));
    }
    if ends && recording.is_none() {
        return Err(fail(format!("`{}` is not recorded", run.name)));
    }
    if pid.is_none() && !ends {
        return Err(fail(format!("`{}` is not running", run.name)));
    }
    let (name, what) = (run.name.clone(), command.to_owned());
    let had = recording.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<(Value, Option<PathBuf>), String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let pid = pid.map(|p| if tool { sys::jvm_below(p) } else { p });
        let v = match (what.as_str(), pid, had) {
            ("run.threads", Some(pid), _) => {
                let (mut threads, deadlock) = perf::threads(&bin, pid)?;
                let mut sources = Sources::of(&root);
                for f in threads.iter_mut().flat_map(|t| t.frames.iter_mut()) {
                    sources.link(f);
                }
                json!({ "threads": threads, "deadlock": deadlock })
            }
            ("run.heap", Some(pid), _) => {
                let mut classes = perf::histogram(&bin, pid)?;
                let (count, bytes) = classes
                    .iter()
                    .fold((0, 0), |(n, b), c| (n + c.count, b + c.bytes));
                classes.truncate(3000);
                json!({ "classes": classes, "count": count, "bytes": bytes })
            }
            ("run.heap.dump", Some(pid), _) => {
                let file = perf::file_for(&dir, &name, "hprof");
                let bytes = perf::heap_dump(&bin, pid, &file)?;
                json!({ "file": file, "bytes": bytes })
            }
            ("run.record.start", Some(pid), _) => {
                let file = perf::file_for(&dir, &name, "jfr");
                perf::record(&bin, pid, &file)?;
                return Ok((json!({ "recording": true }), Some(file)));
            }
            ("run.record.discard", Some(pid), Some((_, file))) => {
                perf::discard(&bin, pid, &file)?;
                json!({ "recording": false })
            }
            ("run.record.discard", None, Some((_, file))) => {
                // It may have ended without writing one.
                let _ = std::fs::remove_file(file);
                json!({ "recording": false })
            }
            (_, pid, Some((_, file))) => {
                if let Some(pid) = pid {
                    perf::finish(&bin, pid, &file)?;
                } else if !file.is_file() {
                    return Err("it was stopped too hard to write its recording down".to_owned());
                }
                let profile = perf::read(&bin, &file, None, &mut Sources::of(&root))?;
                perf::keep_newest(&dir, "jfr", RECORDINGS_KEPT);
                json!({ "file": file, "root": root, "profile": profile })
            }
            _ => return Err("it is not recorded".to_owned()),
        };
        Ok((v, None))
    })
    .await
    .map_err(|e| fail(e.to_string()))?;
    let mut st = lock(&run.st);
    match &out {
        Ok((_, Some(file))) => st.recording = Some((now_ms(), file.clone())),
        // Also when it could not be read: it cannot be stopped twice. One
        // begun by a new start in the meantime is another one.
        _ if ends && st.recording == recording => st.recording = None,
        _ => {}
    }
    drop(st);
    out.map(|(v, _)| v).map_err(fail)
}

/// Recordings and heaps that were kept, and any other recording by its path.
async fn kept(r: &Runner, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        file: PathBuf,
        /// The project whose sources it is linked to.
        #[serde(default)]
        root: PathBuf,
        /// Only this thread, or pool of threads.
        #[serde(default)]
        thread: Option<String>,
    }
    let dir = performance_dir(ctx)?;
    if command == "run.recordings" {
        let all = tokio::task::spawn_blocking(move || perf::kept(&dir))
            .await
            .map_err(|e| fail(e.to_string()))?;
        return Ok(json!({ "kept": all }));
    }
    let p: P = params(p)?;
    if command == "run.recordings.remove" {
        // Only what was kept here, never a file someone names.
        if p.file.parent() != Some(dir.as_path())
            || !p
                .file
                .extension()
                .is_some_and(|x| x == "jfr" || x == "hprof")
        {
            return Err(fail("that is not a kept recording"));
        }
        std::fs::remove_file(&p.file).map_err(|e| fail(e.to_string()))?;
        return Ok(json!({ "removed": true }));
    }
    // A newer `jfr` reads what an older Java wrote, not the other way round.
    let jdk = r
        .jdks(ctx)
        .iter()
        .max_by_key(|j| j.major)
        .cloned()
        .ok_or_else(|| fail("no Java was found to read it with"))?;
    let profile = tokio::task::spawn_blocking(move || {
        perf::read(
            &jdk.home.join("bin"),
            &p.file,
            p.thread,
            &mut Sources::of(&p.root),
        )
    })
    .await
    .map_err(|e| fail(e.to_string()))?
    .map_err(fail)?;
    Ok(json!({ "profile": profile }))
}

/// Processor time and memory of one application, asked again and again while
/// someone looks: the difference of two answers is what it uses now.
async fn spent(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let t: Target = params(p)?;
    let run = find_run(r, ctx, &t).await?;
    let (pid, tool) = {
        let st = lock(&run.st);
        (
            st.pid.filter(|_| st.status.alive()),
            st.profile.launch == Launch::BuildTool,
        )
    };
    let Some(pid) = pid else {
        return Ok(Value::Null);
    };
    let got = tokio::task::spawn_blocking(move || {
        sys::spent(if tool { sys::jvm_below(pid) } else { pid })
    })
    .await
    .map_err(|e| fail(e.to_string()))?;
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    Ok(got.map_or(
        Value::Null,
        |(cpu_ms, rss_mb)| json!({ "at_ms": now_ms(), "cpu_ms": cpu_ms, "rss_mb": rss_mb, "cores": cores }),
    ))
}

/// A request to a running application, as a person sends one while working on
/// it. Only to this computer: the port of a run, or one that is named.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestParams {
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    method: Option<String>,
    /// With the leading `/`, and the query.
    path: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

/// An answer larger than this is cut, and says so.
const ANSWER_KEPT: usize = 4 * 1024 * 1024;

async fn request(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: RequestParams = params(p)?;
    let port = match (p.port, &p.run) {
        (Some(port), _) => port,
        (None, Some(name)) => {
            let t = Target {
                run: Some(name.clone()),
                ..Target::default()
            };
            let run = find_run(r, ctx, &t).await?;
            let st = lock(&run.st);
            st.ports
                .get("http")
                .or_else(|| st.ports.values().next())
                .copied()
                .filter(|p| *p > 0 && st.status.alive())
                .ok_or_else(|| fail(format!("`{}` has no port yet", run.name)))?
        }
        (None, None) => return Err(fail("run or port is required")),
    };
    if !p.path.starts_with('/') {
        return Err(fail("the path begins with `/`"));
    }
    ask(ctx, port, p).await
}

/// One request to a port of this computer.
async fn ask(ctx: &ModuleContext, port: u16, p: RequestParams) -> R<Value> {
    ctx.check_network(&format!("127.0.0.1:{port}"))?;
    let method = p.method.unwrap_or_else(|| "GET".to_owned()).to_uppercase();
    let limit = Duration::from_millis(p.timeout_ms.unwrap_or(60_000).clamp(100, 600_000));
    let began = Instant::now();
    tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .max_redirects(0)
            .allow_non_standard_methods(true)
            .timeout_global(Some(limit))
            .build()
            .new_agent();
        let mut b = ureq::http::Request::builder()
            .method(method.as_str())
            .uri(format!("http://127.0.0.1:{port}{}", p.path));
        for (k, v) in &p.headers {
            b = b.header(k, v);
        }
        let answer = match p.body.filter(|b| !b.is_empty()) {
            Some(body) => agent.run(b.body(body).map_err(|e| e.to_string())?),
            None => agent.run(b.body(()).map_err(|e| e.to_string())?),
        }
        .map_err(|e| match e {
            ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                format!("nothing answers on port {port} yet")
            }
            e => e.to_string(),
        })?;
        let status = answer.status();
        let headers: Vec<Value> = answer
            .headers()
            .iter()
            .map(|(k, v)| json!([k.as_str(), String::from_utf8_lossy(v.as_bytes())]))
            .collect();
        let mut bytes = Vec::new();
        let mut body = std::io::Read::take(
            answer.into_body().into_reader(),
            u64::try_from(ANSWER_KEPT).unwrap_or(u64::MAX) + 1,
        );
        std::io::Read::read_to_end(&mut body, &mut bytes).map_err(|e| e.to_string())?;
        let cut = bytes.len() > ANSWER_KEPT;
        bytes.truncate(ANSWER_KEPT);
        let text = String::from_utf8(bytes);
        Ok(json!({
            "status": status.as_u16(), "reason": status.canonical_reason(), "port": port,
            "headers": headers, "cut": cut,
            "binary": text.is_err(),
            "bytes": text.as_ref().map_or_else(|e| e.as_bytes().len(), String::len),
            "body": text.unwrap_or_default(),
            "ms": u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
        }))
    })
    .await
    .map_err(|e| fail(e.to_string()))?
    .map_err(fail)
}

/// What a running Spring application says of itself: `beans`, `env`, …
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActuatorParams {
    run: String,
    part: String,
}

/// Asks the servers the application said it started, as the actuator can have
/// a port and a path of its own. Without the part, `has` says whether there is
/// an actuator at all, and `shows` what it tells.
async fn actuator(r: &Runner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ActuatorParams = params(p)?;
    if p.part.is_empty() || !p.part.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(fail("the part is one word, such as `beans`"));
    }
    let t = Target {
        run: Some(p.run),
        ..Target::default()
    };
    let run = find_run(r, ctx, &t).await?;
    let (servers, said) = {
        let st = lock(&run.st);
        if !st.status.alive() {
            return Err(fail(format!("`{}` does not run", run.name)));
        }
        let mut servers = st.servers.clone();
        // It may write its log to a file: then its port is all that is known.
        if servers.is_empty()
            && let Some(port) = st.ports.get("http").copied().filter(|p| *p > 0)
        {
            servers.push((port, String::new()));
        }
        (servers, st.actuator.clone())
    };
    let context = servers.first().map(|s| s.1.clone()).unwrap_or_default();
    if servers.is_empty() {
        return Err(fail(format!("`{}` has no port yet", run.name)));
    }
    let base = said.clone().unwrap_or_else(|| "/actuator".to_owned());
    let get = |path: String| RequestParams {
        run: None,
        port: None,
        method: None,
        path,
        headers: BTreeMap::from([("accept".to_owned(), "application/json".to_owned())]),
        body: None,
        timeout_ms: Some(30_000),
    };
    let mut wrong = None;
    let mut other = None;
    // The server started last is the actuator's own, when it has one.
    for (port, path) in servers.iter().rev() {
        match ask(ctx, *port, get(format!("{path}{base}/{}", p.part))).await {
            Ok(a) if a["status"] != 404 => {
                let mut a = a;
                a["context"] = json!(context);
                a["has"] = json!(true);
                // A page of the application itself can answer to every address.
                if a["status"] == 200
                    && serde_json::from_str::<Value>(a["body"].as_str().unwrap_or("")).is_err()
                    && a["cut"] == false
                {
                    other = Some(a);
                    continue;
                }
                return Ok(a);
            }
            Ok(_) => {}
            Err(e) => wrong = Some(e),
        }
    }
    let mut has = said.is_some();
    let mut shows: Vec<String> = Vec::new();
    for (port, path) in servers.iter().rev() {
        let index = if base.is_empty() { "/" } else { &base };
        if let Ok(a) = ask(ctx, *port, get(format!("{path}{index}"))).await
            && let Ok(v) = serde_json::from_str::<Value>(a["body"].as_str().unwrap_or(""))
            && let Some(links) = v["_links"].as_object()
        {
            has = true;
            shows = links
                .keys()
                .filter(|k| *k != "self" && !k.contains('-'))
                .cloned()
                .collect();
            break;
        }
    }
    match wrong {
        Some(e) if !has && other.is_none() => Err(e),
        _ => {
            Ok(json!({ "status": 404, "body": "", "has": has, "shows": shows, "context": context }))
        }
    }
}
