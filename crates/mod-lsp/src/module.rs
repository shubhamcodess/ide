//! The `dev.core.lsp` module: server lifecycle and editor commands.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use core_lsp::{Client, Handler, ResponseError, path_to_uri, uri_to_path};
use mod_toolchains::Jdk;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, ServiceSpec, async_trait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::install;
use crate::nav;

mod across;
mod actions;
mod debug;
mod files;
mod inherit;
mod interop;
mod library;
mod pull;
mod usages;
use crate::servers::{self, Language, Probe};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "lsp.servers",
    "lsp.status",
    "lsp.open",
    "lsp.change",
    "lsp.close",
    "lsp.diagnostics",
    "lsp.definition",
    "lsp.references",
    "lsp.hover",
    "lsp.completion",
    "lsp.completion_resolve",
    "lsp.implementation",
    "lsp.type_definition",
    "lsp.call_hierarchy",
    "lsp.type_hierarchy",
    "lsp.signature_help",
    "lsp.code_actions",
    "lsp.resolve_action",
    "lsp.rename",
    "lsp.library",
    "lsp.super",
    "lsp.inheritance",
    "lsp.relatives",
    "lsp.usages",
    "lsp.change_signature",
    "lsp.files_changed",
    "lsp.watch",
    "lsp.build_state",
    "lsp.load_build",
    "lsp.folders_changed",
    "lsp.will_rename",
    "lsp.extract",
    "lsp.organize_imports",
    "lsp.format",
    "lsp.apply_edit",
    "lsp.stop",
    "lsp.configure",
    "lsp.install",
    "debug.attach",
    "debug.listening",
    "debug.sessions",
    "debug.breakpoints",
    "debug.exception_breakpoints",
    "debug.continue",
    "debug.next",
    "debug.step_in",
    "debug.step_out",
    "debug.pause",
    "debug.threads",
    "debug.stack",
    "debug.scopes",
    "debug.variables",
    "debug.evaluate",
    "debug.events",
    "debug.disconnect",
    "debug.request",
];

/// Where the pinned tools come from, with the hosts those send us on to.
const DOWNLOAD_HOSTS: &[&str] = &[
    "download.eclipse.org:443",
    "repo1.maven.org:443",
    "download.jetbrains.com:443",
    "download-cdn.jetbrains.com:443",
];

/// The language level when the only Java is the one inside the Kotlin server.
const BUNDLED_JAVA: u32 = 21;

const DEFAULT_IDLE: Duration = Duration::from_secs(30 * 60);
const DEFAULT_MAX_SERVERS: usize = 4;
/// JDT LS heap by machine class (northstar §20, U2 item 5): large enterprise
/// workspaces need more than 1 GB, small laptops cannot spare it.
#[must_use]
pub fn default_heap_mb(physical_mb: Option<u64>) -> u32 {
    use mod_toolchains::machine::{Class, class};
    match class(physical_mb) {
        Class::Small => 768,
        Class::Medium => 1024,
        Class::Large => 2048,
        Class::Huge => 3072,
    }
}
/// Economy mode (northstar §7.2, §7.4): one Tier 1 server, 3 minutes idle,
/// a 768 MB heap cap.
const ECONOMY_IDLE: Duration = Duration::from_secs(3 * 60);
const ECONOMY_HEAP_MB: u32 = 768;
/// More than this the Kotlin server does not ask for by itself either.
const KOTLIN_HEAP_MB: u32 = 2048;
const INIT_TIMEOUT: Duration = Duration::from_secs(180);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const EXIT_WAIT_MS: u64 = 5_000;
const BUILD_FILES: &[&str] = &[
    "pom.xml",
    "settings.gradle",
    "settings.gradle.kts",
    "build.gradle",
    "build.gradle.kts",
];

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// The worktree a file belongs to: the highest directory with a build file
/// below the repository root (the directory holding `.git`), else that
/// root, else the file's directory.
#[must_use]
pub fn find_root(file: &Path) -> PathBuf {
    let start = file.parent().unwrap_or(file);
    let mut best: Option<&Path> = None;
    for dir in start.ancestors() {
        if BUILD_FILES.iter().any(|f| dir.join(f).is_file()) {
            best = Some(dir);
        }
        if dir.join(".git").exists() {
            return best.unwrap_or(dir).to_path_buf();
        }
    }
    best.unwrap_or(start).to_path_buf()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    lang: Language,
    root: PathBuf,
}

/// Diagnostics as last received for a file.
#[derive(Debug, Clone)]
struct Said {
    at: Instant,
    /// Counts up over all servers.
    seq: u64,
    list: Value,
}

/// What the server pushed to us.
#[derive(Debug, Default)]
struct Pushed {
    /// uri → what was last said about it.
    diagnostics: HashMap<String, Said>,
    /// Last `language/status` message (JDT LS).
    status: Option<String>,
    /// While a server command runs: the edits the server asks us to apply
    /// (`workspace/applyEdit`), handed to the caller instead (ADR-0020).
    capture: Option<Vec<Value>>,
    /// Where the server puts the cursor after those edits.
    cursor: Option<Value>,
    /// The server has read its project (one that is asked for diagnostics).
    ready: bool,
}

struct ServerHandler {
    pushed: Arc<Mutex<Pushed>>,
    settings: Value,
    news: files::News,
    /// Has the open files asked about again (`pull`).
    poke: Arc<tokio::sync::Notify>,
}

impl Handler for ServerHandler {
    fn notification(&self, method: &str, params: Value) {
        match method {
            "textDocument/publishDiagnostics" => {
                if let Some(uri) = params.get("uri").and_then(Value::as_str) {
                    let diags = params.get("diagnostics").cloned().unwrap_or(json!([]));
                    self.news.send_modify(|seq| {
                        *seq += 1;
                        lock(&self.pushed).diagnostics.insert(
                            uri.to_owned(),
                            Said {
                                at: Instant::now(),
                                seq: *seq,
                                list: diags,
                            },
                        );
                    });
                }
            }
            "intellij/ready-for-test" => {
                lock(&self.pushed).ready = true;
                self.poke.notify_one();
            }
            "language/status" => {
                let msg = params
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                lock(&self.pushed).status = msg;
            }
            _ => {}
        }
    }

    fn request(&self, method: &str, params: &Value) -> Result<Value, ResponseError> {
        if method == "workspace/applyEdit" {
            let mut pushed = lock(&self.pushed);
            return Ok(match pushed.capture.as_mut() {
                Some(list) => {
                    list.push(params.get("edit").cloned().unwrap_or(Value::Null));
                    json!({ "applied": true })
                }
                None => json!({
                    "applied": false,
                    "failureReason": "edits reach files only through lsp.resolve_action",
                }),
            });
        }
        if method == "workspace/diagnostic/refresh" {
            self.poke.notify_one();
            return Ok(Value::Null);
        }
        if method == "window/showDocument" {
            let mut pushed = lock(&self.pushed);
            let shown = pushed.capture.is_some();
            if shown {
                pushed.cursor = params.pointer("/selection/start").cloned();
            }
            return Ok(json!({ "success": shown }));
        }
        core_lsp::default_request(method, params, |section| match section {
            None => self.settings.clone(),
            Some(s) => s
                .split('.')
                .try_fold(&self.settings, |v, k| v.get(k))
                .cloned()
                .unwrap_or(Value::Null),
        })
    }
}

struct Doc {
    version: i64,
    changed_at: Instant,
    /// As last told, for the server of the other language.
    text: Arc<str>,
}

struct Server {
    key: Key,
    service: String,
    client: Client,
    pid: Option<u32>,
    pushed: Arc<Mutex<Pushed>>,
    docs: Mutex<HashMap<String, Doc>>,
    last_used: Mutex<Instant>,
    started_at: Instant,
    start_ms: u64,
    detail: Value,
    /// The server's capabilities from `initialize`.
    caps: Value,
    /// Serialises server commands so captured edits are not mixed.
    exec: tokio::sync::Mutex<()>,
    /// Watches the server's folder for changes made outside the editor.
    watch: Mutex<Option<crate::watch::RootWatch>>,
    /// The latest completion list, as sent, for `lsp.completion_resolve`.
    completions: Mutex<Vec<Value>>,
    /// How the generated project was made.
    layout: Option<files::Layout>,
    /// Has the repository's Kotlin compiled for the Java server (`interop`).
    kotlin_changed: tokio::sync::watch::Sender<()>,
    made: Mutex<interop::Made>,
    /// The Kotlin beside it was looked at once.
    kotlin_seen: std::sync::atomic::AtomicBool,
    /// Java files open in the editor, as this Kotlin server was told them.
    lent: Mutex<HashMap<String, (i64, Arc<str>)>>,
    /// Its problems wait: until it knows the Kotlin, names from there are
    /// errors that are none.
    held: std::sync::atomic::AtomicBool,
    /// Has the open files asked about again (`pull`).
    poke: Arc<tokio::sync::Notify>,
}

impl Server {
    fn touch(&self) {
        *lock(&self.last_used) = Instant::now();
    }

    fn idle(&self) -> Duration {
        lock(&self.last_used).elapsed()
    }

    fn status(&self, alive: bool) -> Value {
        json!({
            "language": self.key.lang,
            "root": self.key.root,
            "service": self.service,
            "pid": self.pid,
            "state": if alive && !self.client.is_closed() { "running" } else { "exited" },
            "idle_ms": millis(self.idle()),
            "uptime_ms": millis(self.started_at.elapsed()),
            "start_ms": self.start_ms,
            "open_documents": lock(&self.docs).len(),
            "server_status": lock(&self.pushed).status,
            "detail": self.detail,
            "kotlin_trouble": lock(&self.made).trouble,
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Limits {
    idle: Duration,
    max_servers: usize,
    economy: bool,
}

struct Inner {
    probe: Probe,
    jdk_probe: mod_toolchains::Probe,
    ctx: OnceLock<ModuleContext>,
    fetcher: OnceLock<Arc<core_fetch::Fetcher>>,
    installing: Mutex<std::collections::HashSet<Language>>,
    servers: Mutex<HashMap<Key, Arc<Server>>>,
    start_lock: tokio::sync::Mutex<()>,
    /// Held while a service stops, so a new start of the same service waits
    /// for the old process to be gone.
    stopping: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    overrides: Mutex<(Option<Duration>, Option<usize>)>,
    reaper: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Wakes the idle reaper early (the idle time changed).
    wake: tokio::sync::Notify,
    /// Debug sessions (ADR-0025).
    debug: debug::Sessions,
    /// Wakes `lsp.watch` when a server says something.
    news: files::News,
}

/// The language-server module.
pub struct LspModule {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for LspModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LspModule").finish_non_exhaustive()
    }
}

impl LspModule {
    /// A module that finds servers and JDKs where the probes say.
    #[must_use]
    pub fn with_probes(probe: Probe, jdk_probe: mod_toolchains::Probe) -> Self {
        Self {
            inner: Arc::new(Inner {
                probe,
                jdk_probe,
                ctx: OnceLock::new(),
                fetcher: OnceLock::new(),
                installing: Mutex::new(std::collections::HashSet::new()),
                servers: Mutex::new(HashMap::new()),
                start_lock: tokio::sync::Mutex::new(()),
                stopping: Mutex::new(HashMap::new()),
                overrides: Mutex::new((None, None)),
                reaper: Mutex::new(None),
                wake: tokio::sync::Notify::new(),
                debug: debug::Sessions::default(),
                news: Arc::new(tokio::sync::watch::Sender::new(0)),
            }),
        }
    }

    /// The module for this machine, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::with_probes(
            Probe::from_env(),
            mod_toolchains::Probe::from_env(),
        ))
    }
}

#[derive(Debug, Deserialize)]
struct OpenParams {
    path: PathBuf,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PathParams {
    path: PathBuf,
    #[serde(default)]
    wait_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct PosParams {
    path: PathBuf,
    line: u32,
    character: u32,
    #[serde(default)]
    limit: Option<usize>,
    /// For usages: also search the other repositories of this workspace folder.
    #[serde(default)]
    workspace: Option<PathBuf>,
    /// For usages: only those of the other repositories.
    #[serde(default)]
    others_only: bool,
    /// For usages: whether the declaration counts as one (it does if unset).
    #[serde(default)]
    declaration: Option<bool>,
}

/// A hierarchy query: a position to start from, or an item from an earlier
/// answer to expand.
#[derive(Debug, Deserialize)]
struct HierarchyParams {
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    character: Option<u32>,
    #[serde(default)]
    item: Option<Value>,
    #[serde(default)]
    direction: Option<String>,
}

#[derive(Debug, Deserialize)]
struct InstallParams {
    language: String,
}

#[derive(Debug, Default, Deserialize)]
struct StopParams {
    #[serde(default)]
    path: Option<PathBuf>,
    /// Only the servers of this language.
    #[serde(default)]
    language: Option<Language>,
}

#[derive(Debug, Default, Deserialize)]
struct ConfigureParams {
    #[serde(default)]
    idle_ms: Option<u64>,
    #[serde(default)]
    max_servers: Option<usize>,
}

fn params<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, PluginError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

/// Canonical absolute path of a file (so our URIs match the server's).
fn file(path: &Path) -> Result<PathBuf, PluginError> {
    path.canonicalize()
        .map(|p| PathBuf::from(core_lsp::strip_verbatim(&p.to_string_lossy())))
        .map_err(|e| fail(format!("cannot open {}: {e}", path.display())))
}

/// A command line from a setting: a string (one program) or an array.
fn command_setting(v: Option<Value>) -> Option<Vec<String>> {
    match v? {
        Value::String(s) if !s.is_empty() => Some(vec![s]),
        Value::Array(a) => {
            let v: Vec<String> = a
                .iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect();
            (!v.is_empty()).then_some(v)
        }
        _ => None,
    }
}

fn location(v: &Value) -> Option<Value> {
    let uri = v
        .get("uri")
        .or_else(|| v.get("targetUri"))
        .and_then(Value::as_str)?;
    let range = v
        .get("range")
        .or_else(|| v.get("targetSelectionRange"))
        .cloned()
        .unwrap_or(Value::Null);
    Some(json!({ "uri": uri, "path": uri_to_path(uri), "range": range }))
}

fn locations(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.iter().filter_map(location).collect(),
        Value::Object(_) => location(v).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn hover_text(v: &Value) -> Option<String> {
    let c = v.get("contents")?;
    let one = |x: &Value| -> Option<String> {
        match x {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => o.get("value").and_then(Value::as_str).map(|s| {
                match o.get("language").and_then(Value::as_str) {
                    Some(lang) => format!("```{lang}\n{s}\n```"),
                    None => s.to_owned(),
                }
            }),
            _ => None,
        }
    };
    let text = match c {
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().filter_map(one).collect();
            (!parts.is_empty()).then(|| parts.join("\n\n"))
        }
        other => one(other),
    };
    text.map(|t| without_commands(&t))
}

/// Links that run a command of the server's own editor lead nowhere here:
/// their words stay, the link goes.
fn without_commands(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("](command:") {
        let Some(end) = rest[at..].find(')') else {
            break;
        };
        let head = &rest[..at];
        match head.rfind('[') {
            Some(open) => {
                out.push_str(&head[..open]);
                out.push_str(&head[open + 1..]);
            }
            None => out.push_str(head),
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

impl Inner {
    fn ctx(&self) -> Result<&ModuleContext, PluginError> {
        self.ctx
            .get()
            .ok_or_else(|| fail("the language-server module is not active"))
    }

    fn limits(&self) -> Limits {
        let (idle, max) = *lock(&self.overrides);
        let setting = |k: &str| self.ctx.get().and_then(|c| c.setting(k));
        let economy = setting("resources.economy").and_then(|v| v.as_bool()) == Some(true);
        let mut limits = Limits {
            economy,
            idle: idle
                .or_else(|| {
                    setting("lsp.idle_minutes")
                        .and_then(|v| v.as_u64())
                        .map(|m| Duration::from_secs(m.saturating_mul(60)))
                })
                .unwrap_or(DEFAULT_IDLE),
            max_servers: max
                .or_else(|| {
                    setting("lsp.max_servers")
                        .and_then(|v| v.as_u64())
                        .and_then(|n| usize::try_from(n).ok())
                })
                .unwrap_or(DEFAULT_MAX_SERVERS)
                .max(1),
        };
        if economy {
            limits.max_servers = 1;
            limits.idle = limits.idle.min(ECONOMY_IDLE);
        }
        limits
    }

    /// Installed JDKs, including ones `jdk.install` added since the last
    /// look (detection only reads a few small files).
    fn jdks(&self) -> Vec<Jdk> {
        let probe = match self.ctx.get().and_then(|c| c.data_dir("toolchains")) {
            Some(tc) => self.jdk_probe.clone().with_managed(&tc),
            None => self.jdk_probe.clone(),
        };
        mod_toolchains::detect(&probe)
    }

    /// The server probe, including servers `lsp.install` put in place.
    fn probe(&self) -> Probe {
        match self.ctx.get().and_then(|c| c.data_dir("toolchains")) {
            Some(tc) => self.probe.clone().with_managed(&tc),
            None => self.probe.clone(),
        }
    }

    /// The JDK that runs JDT LS: `lsp.java.runtime` when set, else the
    /// oldest installed feature version that JDT LS supports (21 today), its
    /// newest update. Newer JVMs can be ahead of the JDT LS release and fail
    /// to start it, so the oldest supported one is the safe pick.
    fn runtime(&self, ctx: &ModuleContext) -> Option<PathBuf> {
        if let Some(home) = ctx
            .setting("lsp.java.runtime")
            .and_then(|v| v.as_str().map(PathBuf::from))
        {
            return Some(home);
        }
        self.jdks()
            .iter()
            .filter(|j| !j.jre_only && j.major >= servers::JDTLS_MIN_JAVA)
            .max_by_key(|j| {
                (
                    std::cmp::Reverse(j.major),
                    mod_toolchains::jdk::version_parts(&j.version),
                )
            })
            .map(|j| j.home.clone())
    }

    fn alive(&self, s: &Server) -> bool {
        !s.client.is_closed() && self.ctx.get().is_some_and(|c| c.service_alive(&s.service))
    }

    fn running(&self) -> Vec<Arc<Server>> {
        lock(&self.servers).values().cloned().collect()
    }

    /// Stops a server and tells the editor why (`idle`, `cap`, `exited`,
    /// `request`), so the status line can say so (U2 item 5).
    async fn stop_for(&self, server: &Server, reason: &str) {
        self.stop(server).await;
        if let Ok(ctx) = self.ctx() {
            let _ = ctx.emit(
                "lsp.stopped",
                json!({ "service": server.service, "language": server.key.lang, "root": server.key.root, "reason": reason }),
            );
        }
    }

    /// Shuts a server down politely, then makes sure its process is gone.
    fn service_gate(&self, service: &str) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(lock(&self.stopping).entry(service.to_owned()).or_default())
    }

    async fn stop(&self, server: &Server) {
        let gate = self.service_gate(&server.service);
        let _stopping = gate.lock().await;
        lock(&self.servers).remove(&server.key);
        self.lend_java(&server.key.root);
        lock(&server.watch).take();
        if !server.client.is_closed() {
            let _ = server
                .client
                .request("shutdown", Value::Null, SHUTDOWN_TIMEOUT)
                .await;
            let _ = server.client.notify("exit", Value::Null);
        }
        if let Ok(ctx) = self.ctx()
            && let Err(e) = ctx.stop_service(&server.service, EXIT_WAIT_MS).await
        {
            tracing::warn!(service = %server.service, error = %e, "language server did not stop cleanly");
        }
        tracing::info!(service = %server.service, "language server stopped");
    }

    async fn stop_idle(&self) {
        let Limits {
            idle, max_servers, ..
        } = self.limits();
        for s in self.running() {
            // A server a debug session runs in is not idle (ADR-0025).
            let debugging = self.debug.uses(&s.key.root);
            if !self.alive(&s) {
                self.stop_for(&s, "exited").await;
            } else if s.idle() >= idle && !debugging {
                self.stop_for(&s, "idle").await;
            }
        }
        // A lower cap (economy mode turned on) stops the least recently used
        // servers; the most recently used one stays.
        let mut running = self.running();
        if running.len() > max_servers {
            running.sort_by_key(|s| s.idle());
            for s in running
                .into_iter()
                .skip(max_servers)
                .filter(|s| !self.debug.uses(&s.key.root))
            {
                tracing::info!(service = %s.service, "stopping language server over the cap ({max_servers})");
                self.stop_for(&s, "cap").await;
            }
        }
    }

    /// The server for a file, started if needed.
    async fn server_for(&self, path: &Path) -> Result<Arc<Server>, PluginError> {
        let lang = Language::of(path)
            .ok_or_else(|| fail(format!("no language server for {}", path.display())))?;
        self.server_at(Key {
            lang,
            root: find_root(path),
        })
        .await
    }

    /// The server for a worktree and language, started if needed.
    async fn server_at(&self, key: Key) -> Result<Arc<Server>, PluginError> {
        if let Some(s) = self.live(&key).await {
            s.touch();
            return Ok(s);
        }
        // One start per repository at a time; resolving its libraries may take a
        // while and must not hold up another repository's server.
        let gate = self.service_gate(&format!("start-{}", key.root.display()));
        let _starting = gate.lock().await;
        if let Some(s) = self.live(&key).await {
            s.touch();
            return Ok(s);
        }
        let resolve_error = match key.lang {
            // A custom server command brings its own project import.
            lang if command_setting(self.ctx()?.setting(lang.command_key())).is_some() => None,
            lang => {
                // Said at once, not after a wait for the libraries.
                match lang {
                    Language::Java => drop(self.jdtls(self.ctx()?)?),
                    Language::Kotlin => drop(self.kotlin_program()?),
                }
                resolve_classpath(self.ctx()?, &key.root).await
            }
        };
        let _guard = self.start_lock.lock().await;
        if let Some(s) = self.live(&key).await {
            s.touch();
            return Ok(s);
        }
        let max = self.limits().max_servers;
        loop {
            let running = self.running();
            if running.len() < max {
                break;
            }
            let Some(lru) = running
                .into_iter()
                .filter(|s| !self.debug.uses(&s.key.root))
                .max_by_key(|s| s.idle())
            else {
                break;
            };
            tracing::info!(service = %lru.service, "stopping least recently used language server (cap {max})");
            self.stop_for(&lru, "cap").await;
        }
        let server = Arc::new(self.start(key.clone(), resolve_error).await?);
        // Outside changes reach the server; the watch ends with it. It does not
        // count as use, so build churn never keeps an idle server alive.
        let weak = Arc::downgrade(&server);
        let ctx = self.ctx()?.clone();
        let news = Arc::clone(&self.news);
        *lock(&server.watch) = crate::watch::start(&server.key.root, move |paths| {
            if let Some(s) = weak.upgrade() {
                s.outside(&ctx, paths);
                // An open file may have gone or come back.
                news.send_modify(|_| {});
            }
        });
        pull::start(&server, Arc::clone(&self.news));
        interop::start(
            &server,
            self.ctx()?.clone(),
            self.runtime(self.ctx()?),
            Arc::clone(&self.news),
        );
        lock(&self.servers).insert(key, Arc::clone(&server));
        self.lend_java(&server.key.root);
        Ok(server)
    }

    /// The installed Java server, or why there is none.
    fn jdtls(&self, ctx: &ModuleContext) -> Result<crate::servers::JdtLs, PluginError> {
        let setting_home = ctx
            .setting("lsp.java.home")
            .and_then(|v| v.as_str().map(PathBuf::from));
        self.probe().find_jdtls(setting_home.as_deref()).ok_or_else(|| {
            fail("Eclipse JDT LS is not installed: run `lsp.install` with language `java`, or set `lsp.java.home` to its folder")
        })
    }

    /// The installed Kotlin server's launcher, or why there is none.
    fn kotlin_program(&self) -> Result<PathBuf, PluginError> {
        self.probe().find_kotlin(None).ok_or_else(|| {
            fail("the Kotlin language server is not installed: run `lsp.install` with language `kotlin`, or set `lsp.kotlin.command`")
        })
    }

    /// A running server for `key`; a dead one is cleaned up.
    async fn live(&self, key: &Key) -> Option<Arc<Server>> {
        let s = lock(&self.servers).get(key).cloned()?;
        if self.alive(&s) {
            return Some(s);
        }
        tracing::warn!(service = %s.service, "language server exited; it will be started again");
        self.stop(&s).await;
        None
    }

    async fn start(&self, key: Key, resolve_error: Option<String>) -> Result<Server, PluginError> {
        let ctx = self.ctx()?.clone();
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?;
        let short = mod_build::cache_key(&key.root);
        let lang_dir = cache.join("lsp").join(key.lang.id()).join(&short);
        let service = format!("{}-{short}", key.lang.id());
        let mut launch = match key.lang {
            Language::Java => self.java_launch(&ctx, &key.root, &lang_dir)?,
            Language::Kotlin => self.kotlin_launch(&ctx, &key.root, &lang_dir)?,
        };
        if let Some(e) = resolve_error {
            launch.detail["untrusted"] = json!(e == UNTRUSTED);
            launch.detail["classpath_error"] = json!(e);
        }
        std::fs::create_dir_all(&lang_dir)
            .map_err(|e| fail(format!("cannot create {}: {e}", lang_dir.display())))?;
        let (program, args) = launch
            .command
            .split_first()
            .map(|(p, a)| (PathBuf::from(p), a.to_vec()))
            .ok_or_else(|| fail("empty language server command"))?;
        // A stop of this worktree's previous server may still be waiting for
        // its process to exit.
        let gate = self.service_gate(&service);
        drop(gate.lock().await);
        let started = Instant::now();
        let io = ctx
            .spawn_service(ServiceSpec {
                name: service.clone(),
                program,
                args,
                cwd: Some(launch.workspace.clone()),
                env: launch.env.clone(),
                memory_bytes: None,
                log_lines: 400,
            })
            .await?;
        let pushed = Arc::new(Mutex::new(Pushed::default()));
        let poke = Arc::new(tokio::sync::Notify::new());
        let handler = Arc::new(ServerHandler {
            poke: Arc::clone(&poke),
            pushed: Arc::clone(&pushed),
            settings: launch.settings.clone(),
            news: Arc::clone(&self.news),
        });
        let client = Client::start(io.stdout, io.stdin, handler);
        let root_uri = path_to_uri(&launch.workspace);
        let init = json!({
            "processId": std::process::id(),
            "clientInfo": { "name": "core-lsp" },
            "rootUri": root_uri,
            "rootPath": launch.workspace,
            "workspaceFolders": [{ "uri": root_uri, "name": key.root.file_name().and_then(|n| n.to_str()).unwrap_or("root") }],
            "capabilities": {
                "workspace": {
                    "applyEdit": true,
                    "workspaceEdit": {
                        "documentChanges": true,
                        "resourceOperations": ["create", "rename", "delete"],
                        "failureHandling": "abort",
                    },
                    "executeCommand": { "dynamicRegistration": false },
                    "configuration": true,
                    "diagnostics": { "refreshSupport": true },
                    "workspaceFolders": true,
                    "didChangeConfiguration": { "dynamicRegistration": true },
                    "didChangeWatchedFiles": { "dynamicRegistration": true },
                    "fileOperations": { "dynamicRegistration": false, "willRename": true },
                },
                "textDocument": {
                    "synchronization": { "didSave": true, "dynamicRegistration": false },
                    "publishDiagnostics": { "relatedInformation": false, "versionSupport": true },
                    "diagnostic": { "dynamicRegistration": false, "relatedDocumentSupport": false },
                    "hover": { "contentFormat": ["markdown", "plaintext"] },
                    "definition": { "linkSupport": true },
                    "implementation": { "linkSupport": true },
                    "typeDefinition": { "linkSupport": true },
                    "references": {},
                    "callHierarchy": { "dynamicRegistration": false },
                    "typeHierarchy": { "dynamicRegistration": false },
                    "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                    "signatureHelp": {
                        "signatureInformation": {
                            "documentationFormat": ["markdown", "plaintext"],
                            "parameterInformation": { "labelOffsetSupport": true },
                            "activeParameterSupport": true,
                        },
                        "contextSupport": true,
                    },
                    "completion": {
                        "completionItem": {
                            "snippetSupport": false,
                            "documentationFormat": ["markdown", "plaintext"],
                            "resolveSupport": { "properties": ["additionalTextEdits", "detail", "documentation"] },
                        },
                        "contextSupport": true,
                    },
                    "codeAction": {
                        "codeActionLiteralSupport": { "codeActionKind": { "valueSet": [
                            "", "quickfix", "refactor", "refactor.extract", "refactor.inline",
                            "refactor.rewrite", "source", "source.organizeImports",
                        ] } },
                        "isPreferredSupport": true,
                        "disabledSupport": true,
                        "dataSupport": true,
                        "resolveSupport": { "properties": ["edit"] },
                    },
                    "rename": { "prepareSupport": true },
                    "formatting": { "dynamicRegistration": false },
                    "rangeFormatting": { "dynamicRegistration": false },
                },
                "window": { "workDoneProgress": false, "showDocument": { "support": true } },
            },
            "initializationOptions": launch.init_options,
        });
        let init_result = match client.request("initialize", init, INIT_TIMEOUT).await {
            Ok(v) => v,
            Err(e) => {
                let tail = ctx.service_logs(&service, 20);
                let _ = ctx.stop_service(&service, 0).await;
                return Err(fail(format!(
                    "{} language server did not start: {e}\n{}",
                    key.lang.id(),
                    tail.join("\n")
                )));
            }
        };
        client
            .notify("initialized", json!({}))
            .map_err(|e| fail(e.to_string()))?;
        if launch.settings.is_object() {
            let _ = client.notify(
                "workspace/didChangeConfiguration",
                json!({ "settings": launch.settings }),
            );
        }
        let start_ms = millis(started.elapsed());
        tracing::info!(service = %service, start_ms, "language server ready");
        let mut detail = launch.detail;
        if let Some(name) = init_result.pointer("/serverInfo/name") {
            detail["server"] = name.clone();
        }
        Ok(Server {
            key,
            service,
            client,
            pid: io.pid,
            pushed,
            docs: Mutex::new(HashMap::new()),
            last_used: Mutex::new(Instant::now()),
            started_at: Instant::now(),
            start_ms,
            detail,
            caps: init_result
                .get("capabilities")
                .cloned()
                .unwrap_or(Value::Null),
            exec: tokio::sync::Mutex::new(()),
            watch: Mutex::new(None),
            completions: Mutex::new(Vec::new()),
            layout: launch.layout,
            kotlin_changed: tokio::sync::watch::Sender::new(()),
            made: Mutex::new(interop::Made::default()),
            kotlin_seen: std::sync::atomic::AtomicBool::new(false),
            lent: Mutex::new(HashMap::new()),
            held: std::sync::atomic::AtomicBool::new(false),
            poke,
        })
    }

    fn java_launch(
        &self,
        ctx: &ModuleContext,
        root: &Path,
        dir: &Path,
    ) -> Result<Launch, PluginError> {
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?;
        let jdks = self.jdks();
        let repo_jdk = mod_toolchains::choose(&jdks, mod_toolchains::requirements(root)).jdk;
        let wanted = mod_toolchains::requirements(root).first().map(|r| r.major);
        let mut project = mod_build::read(root)
            .map_err(|e| fail(e.to_string()))?
            .unwrap_or_else(|| bare_project(root));
        let marks = files::marks(ctx.setting("folders.marks").as_ref());
        files::mark(&mut project, &marks);
        let cp_file = mod_build::classpath_file(&cache, root);
        let cp = mod_build::classpath::load(&cp_file);
        let cp_state = match &cp {
            None => "none",
            Some(c) if c.fingerprint == project.fingerprint => "fresh",
            Some(_) => "stale",
        };
        let workspace = dir.join("project");
        let explicit = ctx
            .setting("lsp.java.format_profile")
            .and_then(|v| v.as_str().map(str::to_owned));
        let profile = crate::format::java_profile(root, explicit.as_deref());
        let shadow = crate::java::write_shadow(
            &workspace,
            &project,
            cp.as_ref(),
            wanted.or(repo_jdk.as_ref().map(|j| j.major)),
            profile
                .as_ref()
                .map(|p| p.prefs.as_slice())
                .unwrap_or_default(),
        )
        .map_err(|e| fail(format!("cannot write the Java project files: {e}")))?;

        let mut settings = json!({
            "java": {
                "import": {
                    "maven": { "enabled": false },
                    "gradle": { "enabled": false },
                },
                "configuration": { "updateBuildConfiguration": "disabled" },
                "autobuild": { "enabled": true },
                // A change in one open file shows in the others.
                "edit": { "validateAllOpenBuffersOnChanges": true },
                "maven": { "downloadSources": false },
            }
        });
        if let Some(p) = &profile
            && let Some(xml) = &p.xml
        {
            settings["java"]["format"] = json!({
                "enabled": true,
                "settings": { "url": xml, "profile": p.name },
            });
        }
        if let Some(j) = &repo_jdk {
            settings["java"]["configuration"]["runtimes"] = json!([{
                "name": format!("JavaSE-{}", crate::java::compliance(j.major)),
                "path": j.home,
                "default": true,
            }]);
        }
        let layout = files::Layout {
            dir: workspace.clone(),
            classpath: cp_file,
            java_major: wanted.or(repo_jdk.as_ref().map(|j| j.major)),
            platform: None,
            server: None,
            formatter: profile
                .as_ref()
                .map(|p| p.prefs.clone())
                .unwrap_or_default(),
            sources: Mutex::new(shadow.folders),
            marks: Mutex::new(marks),
            fingerprint: Mutex::new(project.fingerprint.clone()),
        };
        let bundle = debug_bundle(ctx);
        let detail = json!({
            "debug_bundle": bundle,
            "project": workspace,
            "classpath": cp_state,
            "sources": shadow.sources,
            "libraries": shadow.libraries,
            "jdk": repo_jdk.as_ref().map(|j| &j.home),
            "formatter": profile.as_ref().map(|p| &p.source),
        });
        let init_options = json!({
            "settings": settings,
            "bundles": bundle.iter().collect::<Vec<_>>(),
            "extendedClientCapabilities": { "classFileContentsSupport": true },
        });

        if let Some(cmd) = command_setting(ctx.setting("lsp.java.command")) {
            return Ok(Launch {
                command: cmd,
                env: std::collections::BTreeMap::new(),
                workspace,
                settings,
                init_options,
                detail,
                layout: Some(layout),
            });
        }
        let ls = self.jdtls(ctx)?;
        let runtime = self.runtime(ctx).ok_or_else(|| {
            fail(format!(
                "JDT LS needs Java {} or newer to run, and none is installed",
                servers::JDTLS_MIN_JAVA
            ))
        })?;
        let explicit = ctx
            .setting("lsp.java.heap_mb")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok());
        let heap =
            explicit.unwrap_or_else(|| default_heap_mb(mod_toolchains::machine::physical_mb()));
        let heap = if self.limits().economy {
            heap.min(ECONOMY_HEAP_MB)
        } else {
            heap
        };
        let mut detail = detail;
        detail["heap_mb"] = json!(heap);
        detail["heap_from"] = json!(if explicit.is_some() {
            "setting"
        } else if self.limits().economy {
            "economy"
        } else {
            "machine"
        });
        let mut command = vec![servers::java_bin(&runtime).to_string_lossy().into_owned()];
        // One archive per runtime and JDT LS build, shared by every worktree.
        let class_cache = dir.parent().map(|p| {
            let key = mod_build::cache_key(Path::new(&format!(
                "{}|{}",
                runtime.display(),
                ls.launcher.display()
            )));
            p.join(format!("classes-{key}.jsa"))
        });
        let lombok = cp.as_ref().and_then(crate::lombok::agent);
        if let Some(l) = &lombok {
            detail["lombok"] = json!(l);
        }
        command.extend(servers::jdtls_args(
            &ls,
            &dir.join("config"),
            &dir.join("data"),
            heap,
            class_cache.as_deref(),
            lombok.as_deref(),
        ));
        Ok(Launch {
            command,
            env: std::collections::BTreeMap::new(),
            workspace,
            settings,
            init_options,
            detail,
            layout: Some(layout),
        })
    }

    /// The Kotlin server with the project we made for it, so that it runs no
    /// build (ADR-0062). A command of the person's own is run as it is.
    fn kotlin_launch(
        &self,
        ctx: &ModuleContext,
        root: &Path,
        dir: &Path,
    ) -> Result<Launch, PluginError> {
        if let Some(mut command) = command_setting(ctx.setting("lsp.kotlin.command")) {
            if command.len() == 1 {
                command.push("--stdio".to_owned());
            }
            return Ok(Launch {
                command,
                env: std::collections::BTreeMap::new(),
                workspace: root.to_path_buf(),
                settings: json!({}),
                init_options: json!({}),
                detail: json!({ "import": "by the server" }),
                layout: None,
            });
        }
        let program = self.kotlin_program()?;
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?;
        let mut project = mod_build::read(root)
            .map_err(|e| fail(e.to_string()))?
            .unwrap_or_else(|| bare_project(root));
        let marks = files::marks(ctx.setting("folders.marks").as_ref());
        files::mark(&mut project, &marks);
        let classpath = mod_build::classpath_file(&cache, root);
        let cp = mod_build::classpath::load(&classpath);
        let jdks = self.jdks();
        let wants = mod_toolchains::requirements(root);
        let wanted = wants.first().map(|r| r.major);
        // Any JDK is better than none: without one even `String` of Java is unknown.
        let platform = mod_toolchains::choose(&jdks, wants)
            .jdk
            .or_else(|| {
                jdks.iter()
                    .filter(|j| !j.jre_only)
                    .max_by_key(|j| j.major)
                    .cloned()
            })
            .map(|j| crate::kotlin::Platform {
                major: wanted.unwrap_or(j.major),
                home: j.home,
            })
            .or_else(|| {
                servers::bundled_java(&program).map(|home| crate::kotlin::Platform {
                    major: wanted.unwrap_or(BUNDLED_JAVA),
                    home,
                })
            });
        let workspace = dir.join("project");
        let made = crate::kotlin::write_model(
            &workspace,
            &project,
            cp.as_ref(),
            platform.as_ref(),
            servers::kotlin_home(&program).as_deref(),
        )
        .map_err(|e| fail(format!("cannot write the Kotlin project file: {e}")))?;
        let explicit = ctx
            .setting("lsp.kotlin.heap_mb")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok());
        let mut heap = explicit.unwrap_or_else(|| {
            default_heap_mb(mod_toolchains::machine::physical_mb()).min(KOTLIN_HEAP_MB)
        });
        if self.limits().economy {
            heap = heap.min(ECONOMY_HEAP_MB);
        }
        let mut command = vec![program.to_string_lossy().into_owned()];
        command.extend(servers::kotlin_args(dir));
        Ok(Launch {
            command,
            env: [(
                "IJ_JAVA_OPTIONS".to_owned(),
                format!("-Xmx{heap}m -XX:ReservedCodeCacheSize=256m"),
            )]
            .into(),
            workspace: workspace.clone(),
            settings: json!({}),
            // Its index is large: beside what else we keep for this worktree.
            init_options: json!({ "indexDir": dir.join("index") }),
            detail: json!({
                "project": workspace,
                "classpath": match &cp {
                    None => "none",
                    Some(c) if c.fingerprint == project.fingerprint => "fresh",
                    Some(_) => "stale",
                },
                "sources": made.sources,
                "libraries": made.libraries,
                "jdk": platform.as_ref().map(|p| &p.home),
                "heap_mb": heap,
            }),
            layout: Some(files::Layout {
                dir: workspace,
                classpath,
                java_major: platform.as_ref().map(|p| p.major),
                platform,
                server: servers::kotlin_home(&program),
                formatter: Vec::new(),
                sources: Mutex::new(made.folders),
                marks: Mutex::new(marks),
                fingerprint: Mutex::new(project.fingerprint),
            }),
        })
    }

    async fn open(
        &self,
        path: &Path,
        text: Option<String>,
    ) -> Result<(Arc<Server>, String), PluginError> {
        let path = file(path)?;
        let server = self.server_for(&path).await?;
        server.learn(&path);
        let uri = path_to_uri(&path);
        let text = match text {
            Some(t) => t,
            None => std::fs::read_to_string(&path)
                .map_err(|e| fail(format!("cannot read {}: {e}", path.display())))?,
        };
        let mut docs = lock(&server.docs);
        let res = if let Some(doc) = docs.get_mut(&uri) {
            doc.version += 1;
            doc.changed_at = Instant::now();
            doc.text = text.as_str().into();
            server.client.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": doc.version },
                    "contentChanges": [{ "text": text }],
                }),
            )
        } else {
            docs.insert(
                uri.clone(),
                Doc {
                    version: 1,
                    changed_at: Instant::now(),
                    text: text.as_str().into(),
                },
            );
            server.client.notify(
                "textDocument/didOpen",
                json!({ "textDocument": {
                    "uri": uri,
                    "languageId": server.key.lang.id(),
                    "version": 1,
                    "text": text,
                }}),
            )
        };
        drop(docs);
        res.map_err(|e| fail(e.to_string()))?;
        server.poke.notify_one();
        self.lend_java(&server.key.root);
        Ok((server, uri))
    }

    /// The server and URI of a file, opening it from disk if needed.
    async fn ensure_open(&self, path: &Path) -> Result<(Arc<Server>, String), PluginError> {
        let canon = file(path)?;
        let uri = path_to_uri(&canon);
        let key = Key {
            lang: Language::of(&canon)
                .ok_or_else(|| fail(format!("no language server for {}", canon.display())))?,
            root: find_root(&canon),
        };
        if let Some(s) = self.live(&key).await
            && lock(&s.docs).contains_key(&uri)
        {
            s.touch();
            return Ok((s, uri));
        }
        self.open(&canon, None).await
    }

    /// Call hierarchy (`calls`) or type hierarchy around a position or an
    /// item from an earlier answer.
    async fn hierarchy(&self, calls: bool, q: HierarchyParams) -> Result<Value, PluginError> {
        let (prepare, dirs, default_dir) = if calls {
            (
                "textDocument/prepareCallHierarchy",
                [
                    ("incoming", "callHierarchy/incomingCalls"),
                    ("outgoing", "callHierarchy/outgoingCalls"),
                ],
                "incoming",
            )
        } else {
            (
                "textDocument/prepareTypeHierarchy",
                [
                    ("supertypes", "typeHierarchy/supertypes"),
                    ("subtypes", "typeHierarchy/subtypes"),
                ],
                "supertypes",
            )
        };
        let dir = q.direction.as_deref().unwrap_or(default_dir);
        let method = dirs
            .iter()
            .find(|(d, _)| *d == dir)
            .map(|(_, m)| *m)
            .ok_or_else(|| {
                fail(format!(
                    "direction must be `{}` or `{}`",
                    dirs[0].0, dirs[1].0
                ))
            })?;
        // The file whose server answers: the given path, else the item's.
        let path = match (&q.path, &q.item) {
            (Some(p), _) => p.clone(),
            (None, Some(item)) => item
                .get("uri")
                .and_then(Value::as_str)
                .and_then(uri_to_path)
                .ok_or_else(|| fail("the item has no file"))?,
            (None, None) => return Err(fail("give a path and position, or an item")),
        };
        let (server, uri) = self.ensure_open(&path).await?;
        let (root_items, start) = match q.item {
            Some(item) => (Vec::new(), item),
            None => {
                let (Some(line), Some(character)) = (q.line, q.character) else {
                    return Err(fail("give a line and character, or an item"));
                };
                let r = self
                    .request(
                        &server,
                        prepare,
                        json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": line, "character": character },
                        }),
                    )
                    .await?;
                let raw: Vec<Value> = r.as_array().cloned().unwrap_or_default();
                let Some(first) = raw.first().cloned() else {
                    return Ok(json!({ "items": [], "direction": dir, "results": [] }));
                };
                (nav::items(&r), first)
            }
        };
        let r = self
            .request(&server, method, json!({ "item": start }))
            .await?;
        let results = if calls {
            nav::calls(&r, if dir == "incoming" { "from" } else { "to" })
        } else {
            nav::items(&r)
        };
        Ok(
            json!({ "items": root_items, "of": nav::item(&start), "direction": dir, "results": results }),
        )
    }

    async fn request(
        &self,
        server: &Server,
        method: &str,
        params: Value,
    ) -> Result<Value, PluginError> {
        server.touch();
        server.settled().await?;
        let r = server
            .client
            .request(method, params, REQUEST_TIMEOUT)
            .await
            .map_err(|e| fail(e.to_string()));
        server.touch();
        r
    }

    async fn diagnostics(&self, path: &Path, wait: Duration) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(path).await?;
        let since = lock(&server.docs)
            .get(&uri)
            .map_or_else(Instant::now, |d| d.changed_at);
        let deadline = Instant::now() + wait;
        loop {
            let got = if server.held() {
                None
            } else {
                lock(&server.pushed).diagnostics.get(&uri).cloned()
            };
            match got {
                Some(d) if d.at >= since => {
                    return Ok(
                        json!({ "uri": uri, "diagnostics": d.list, "seq": d.seq, "current": true }),
                    );
                }
                other if Instant::now() >= deadline || server.client.is_closed() => {
                    let d = other.map_or(json!([]), |d| d.list);
                    return Ok(json!({ "uri": uri, "diagnostics": d, "current": false }));
                }
                _ => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    }
}

struct Launch {
    command: Vec<String>,
    env: std::collections::BTreeMap<String, String>,
    workspace: PathBuf,
    settings: Value,
    init_options: Value,
    detail: Value,
    layout: Option<files::Layout>,
}

/// Why libraries are unknown while the person has not trusted the folder.
pub const UNTRUSTED: &str = "the folder is not trusted yet";

/// Whether `root` lies in a folder the person trusts (`trust.folders`). Only
/// then may the app run the repository's build by itself (ADR-0043). A review
/// copy holds somebody else's code, so a trusted folder around it does not
/// count: it has to be trusted itself (ADR-0058).
#[must_use]
pub fn trusted(folders: Option<&Value>, root: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let root = real(root);
    let own = root
        .ancestors()
        .find(|at| review_copy(at))
        .map(Path::to_path_buf);
    folders
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|f| !f.trim().is_empty())
        .map(|f| real(Path::new(f)))
        .any(|f| root.starts_with(&f) && own.as_ref().is_none_or(|own| f.starts_with(own)))
}

/// The top folder of a worktree made to review a pull request.
fn review_copy(folder: &Path) -> bool {
    std::fs::read_to_string(folder.join(".git"))
        .ok()
        .and_then(|t| t.strip_prefix("gitdir:").map(|d| folder.join(d.trim())))
        .is_some_and(|dir| dir.join("review.json").is_file())
}

/// Resolves the libraries of a Maven or Gradle repository before its
/// server starts, when they are unknown or the build files changed (ADR-0040).
/// Without them every library import, annotation and Lombok member is an
/// error. Returns why it failed; the server then starts with what is known.
async fn resolve_classpath(ctx: &ModuleContext, root: &Path) -> Option<String> {
    let on = ctx
        .setting("lsp.java.resolve_classpath")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if !on {
        return None;
    }
    // No Maven or Gradle build (or no build module): nothing to resolve.
    let known = ctx
        .invoke("build.classpath", json!({ "path": root }))
        .await
        .ok()?;
    if known["status"] == "fresh" {
        return None;
    }
    if !trusted(ctx.setting("trust.folders").as_ref(), root) {
        return Some(UNTRUSTED.to_owned());
    }
    let _ = ctx.emit(
        "lsp.preparing",
        json!({ "root": root, "step": "libraries" }),
    );
    match ctx
        .invoke("build.classpath", json!({ "path": root, "resolve": true }))
        .await
    {
        Ok(v) if v["status"] == "failed" => Some(
            v["reason"]
                .as_str()
                .unwrap_or("the build tool failed")
                .to_owned(),
        ),
        Ok(_) => None,
        Err(e) => Some(e.to_string()),
    }
}

/// The Java debugger jar to load into JDT LS, when there is one.
fn debug_bundle(ctx: &ModuleContext) -> Option<PathBuf> {
    let setting = ctx
        .setting(install::JAVA_DEBUG_SETTING)
        .and_then(|v| v.as_str().map(PathBuf::from));
    let version = install::debug_download(ctx.setting(install::JAVA_DEBUG_DOWNLOAD).as_ref())
        .map_or_else(|_| install::JAVA_DEBUG_VERSION.to_owned(), |d| d.version);
    install::debug_bundle(
        ctx.data_dir("toolchains").as_deref(),
        setting.as_deref(),
        &version,
    )
}

/// A worktree without a recognised build: its own directory is the one
/// source root.
/// The project of a folder without a build file. The conventional source
/// roots (`src/main/java`, `src/test/java` and the Kotlin ones) are used when
/// they exist, so packages match their folders; otherwise the folder itself.
#[must_use]
pub fn bare_project(root: &Path) -> mod_build::Project {
    const CONVENTIONAL: [(&str, mod_build::RootKind); 4] = [
        ("src/main/java", mod_build::RootKind::Main),
        ("src/main/kotlin", mod_build::RootKind::Main),
        ("src/test/java", mod_build::RootKind::Test),
        ("src/test/kotlin", mod_build::RootKind::Test),
    ];
    let mut sources: Vec<mod_build::SourceRoot> = CONVENTIONAL
        .iter()
        .filter(|(p, _)| root.join(p).is_dir())
        .map(|(p, kind)| mod_build::SourceRoot {
            path: (*p).to_owned(),
            kind: *kind,
        })
        .collect();
    let note = if sources.is_empty() {
        sources.push(mod_build::SourceRoot {
            path: String::new(),
            kind: mod_build::RootKind::Main,
        });
        "no build file: the folder itself is the source root"
    } else {
        "no build file: the conventional source folders are the source roots"
    };
    mod_build::Project {
        root: root.to_path_buf(),
        tool: mod_build::Tool::Maven,
        wrapper: false,
        modules: vec![mod_build::BuildModule {
            name: "root".to_owned(),
            dir: String::new(),
            coords: None,
            packaging: None,
            sources,
            depends_on: Vec::new(),
            dependencies: Vec::new(),
        }],
        build_files: Vec::new(),
        fingerprint: String::new(),
        notes: vec![note.to_owned()],
    }
}

fn spawn_reaper(inner: &Arc<Inner>) -> tokio::task::JoinHandle<()> {
    let weak: Weak<Inner> = Arc::downgrade(inner);
    tokio::spawn(async move {
        loop {
            let Some(inner) = weak.upgrade() else { return };
            inner.stop_idle().await;
            let tick =
                (inner.limits().idle / 4).clamp(Duration::from_millis(50), Duration::from_secs(10));
            tokio::select! {
                () = tokio::time::sleep(tick) => {}
                () = inner.wake.notified() => {}
            }
        }
    })
}

#[async_trait]
impl Module for LspModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.lsp".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(3),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:lsp.*", "command:debug.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(DOWNLOAD_HOSTS),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read", "toolchains:write", "cache:write"]),
                process: true,
                commands: strings(&["search.text", "build.classpath"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&[
                    "lsp.installed",
                    "lsp.preparing",
                    "lsp.stopped",
                    "lsp.build_changed",
                    "lsp.kotlin_unseen",
                ]),
            },
        }
    }

    async fn activate(&self, ctx: &ModuleContext) -> Result<(), PluginError> {
        ctx.check_process()?;
        let _ = self.inner.ctx.set(ctx.clone());
        let mut reaper = lock(&self.inner.reaper);
        if reaper.is_none() {
            *reaper = Some(spawn_reaper(&self.inner));
        }
        Ok(())
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        let _ = self.inner.ctx.set(ctx.clone());
        let inner = &self.inner;
        match command {
            "lsp.servers" => {
                let java_home = ctx
                    .setting("lsp.java.home")
                    .and_then(|v| v.as_str().map(PathBuf::from));
                let probe = inner.probe();
                let jdtls = probe.find_jdtls(java_home.as_deref());
                let custom_java = command_setting(ctx.setting("lsp.java.command"));
                let runtime = inner.runtime(ctx);
                let kotlin = command_setting(ctx.setting("lsp.kotlin.command")).or_else(|| {
                    probe
                        .find_kotlin(None)
                        .map(|p| vec![p.to_string_lossy().into_owned()])
                });
                Ok(json!({
                    "java": {
                        "found": custom_java.is_some() || (jdtls.is_some() && runtime.is_some()),
                        "jdtls": jdtls.as_ref().map(|l| &l.home),
                        "runtime": runtime,
                        "command": custom_java,
                        "hint": if jdtls.is_none() && custom_java.is_none() {
                            Some("run `lsp.install` with language `java`, or set `lsp.java.home` to an Eclipse JDT LS folder")
                        } else if runtime.is_none() && custom_java.is_none() {
                            Some("JDT LS needs Java 21 or newer to run")
                        } else { None },
                    },
                    "kotlin": {
                        "found": kotlin.is_some(),
                        "command": kotlin,
                        "hint": if kotlin.is_none() { Some("run `lsp.install` with language `kotlin`, or set `lsp.kotlin.command`") } else { None },
                    },
                }))
            }
            "lsp.status" => {
                let limits = inner.limits();
                let list: Vec<Value> = inner
                    .running()
                    .iter()
                    .map(|s| s.status(inner.alive(s)))
                    .collect();
                Ok(json!({
                    "servers": list,
                    "idle_ms": millis(limits.idle),
                    "max_servers": limits.max_servers,
                    "economy": limits.economy,
                }))
            }
            "lsp.open" | "lsp.change" => {
                let OpenParams { path, text } = params(p)?;
                if command == "lsp.change" && text.is_none() {
                    return Err(fail("`text` is required"));
                }
                let (server, uri) = inner.open(&path, text).await?;
                Ok(json!({ "uri": uri, "server": server.status(true) }))
            }
            "lsp.close" => {
                let PathParams { path, .. } = params(p)?;
                let canon = file(&path)?;
                let uri = path_to_uri(&canon);
                for s in inner.running() {
                    if lock(&s.docs).remove(&uri).is_some() {
                        let _ = s.client.notify(
                            "textDocument/didClose",
                            json!({ "textDocument": { "uri": uri } }),
                        );
                        s.touch();
                        inner.lend_java(&s.key.root);
                    }
                }
                Ok(json!({ "uri": uri }))
            }
            "lsp.files_changed" => inner.files_changed(params(p)?),
            "lsp.build_state" => inner.build_state(params(p)?).await,
            "lsp.folders_changed" => inner.folders_changed(),
            "lsp.load_build" => inner.load_build(params(p)?).await,
            "lsp.watch" => Ok(inner.watch(params(p)?).await),
            "lsp.will_rename" => inner.will_rename(params(p)?).await,
            "lsp.diagnostics" => {
                let PathParams { path, wait_ms } = params(p)?;
                inner
                    .diagnostics(&path, Duration::from_millis(wait_ms.unwrap_or(0)))
                    .await
            }
            "lsp.implementation" | "lsp.type_definition" => {
                let q: PosParams = params(p)?;
                let (server, uri) = inner.ensure_open(&q.path).await?;
                let method = if command == "lsp.implementation" {
                    "textDocument/implementation"
                } else {
                    "textDocument/typeDefinition"
                };
                let r = inner
                    .request(
                        &server,
                        method,
                        json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": q.line, "character": q.character },
                        }),
                    )
                    .await?;
                let name = interop::name_at(&q.path, q.line, q.character);
                let name = name.filter(|_| command == "lsp.implementation");
                let mut found = server.in_sources(locations(&r), name.as_deref());
                let total = found.len();
                found.truncate(q.limit.unwrap_or(500));
                Ok(json!({ "locations": found, "total": total }))
            }
            "lsp.call_hierarchy" | "lsp.type_hierarchy" => {
                let calls = command == "lsp.call_hierarchy";
                inner.hierarchy(calls, params(p)?).await
            }
            "lsp.signature_help" => {
                let q: PosParams = params(p)?;
                let (server, uri) = inner.ensure_open(&q.path).await?;
                let r = inner
                    .request(
                        &server,
                        "textDocument/signatureHelp",
                        json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": q.line, "character": q.character },
                            "context": { "triggerKind": 1, "isRetrigger": false },
                        }),
                    )
                    .await?;
                Ok(nav::signature_help(&r))
            }
            "lsp.definition" | "lsp.references" => {
                let q: PosParams = params(p)?;
                let mut why = None;
                let mut locs = if q.others_only {
                    Vec::new()
                } else if command == "lsp.definition" {
                    inner.definition(&q.path, q.line, q.character).await?
                } else {
                    let (locs, w) = inner
                        .references(&q.path, q.line, q.character, q.declaration.unwrap_or(true))
                        .await?;
                    why = w;
                    locs
                };
                let mut skipped: Vec<Value> = why
                    .map(|w| json!({ "root": find_root(&q.path), "reason": w }))
                    .into_iter()
                    .collect();
                let (Some(ws), "lsp.references") = (&q.workspace, command) else {
                    return Ok(json!({ "locations": locs, "skipped": skipped }));
                };
                let Some(origin) = inner.origin(&q.path, q.line, q.character).await? else {
                    return Ok(json!({ "locations": locs, "skipped": skipped }));
                };
                let more = inner.across(ctx, ws, &origin).await?;
                skipped.extend(more.skipped);
                locs.extend(more.locations);
                Ok(json!({ "locations": locs, "repositories": more.repos, "skipped": skipped }))
            }
            "lsp.hover" => {
                let q: PosParams = params(p)?;
                let (server, uri) = inner.ensure_open(&q.path).await?;
                let r = inner
                    .request(
                        &server,
                        "textDocument/hover",
                        json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": q.line, "character": q.character },
                        }),
                    )
                    .await?;
                Ok(json!({ "text": hover_text(&r), "range": r.get("range") }))
            }
            "lsp.completion" => {
                let q: PosParams = params(p)?;
                let (server, uri) = inner.ensure_open(&q.path).await?;
                let r = inner
                    .request(
                        &server,
                        "textDocument/completion",
                        json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": q.line, "character": q.character },
                            "context": { "triggerKind": 1 },
                        }),
                    )
                    .await?;
                let (items, incomplete) = match &r {
                    Value::Array(a) => (a.clone(), false),
                    Value::Object(o) => (
                        o.get("items")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default(),
                        o.get("isIncomplete")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    ),
                    _ => (Vec::new(), false),
                };
                let limit = q.limit.unwrap_or(100);
                let total = items.len();
                let shown: Vec<Value> = items.iter().take(limit).cloned().collect();
                *lock(&server.completions) = shown.clone();
                let items: Vec<Value> = shown
                    .iter()
                    .enumerate()
                    .map(|(index, i)| {
                        json!({
                            "index": index,
                            "label": i.get("label"),
                            "kind": i.get("kind"),
                            "detail": i.get("detail"),
                            "insert": i.pointer("/textEdit/newText").or_else(|| i.get("insertText")).or_else(|| i.get("label")),
                            "signature": i.pointer("/labelDetails/detail"),
                            "result": i.pointer("/labelDetails/description"),
                            // The server writes the text itself when it is picked.
                            "by_server": actions::written_by_server(i),
                            "sort": i.get("sortText"),
                        })
                    })
                    .collect();
                Ok(
                    json!({ "items": items, "total": total, "incomplete": incomplete || total > limit }),
                )
            }
            "lsp.completion_resolve" => inner.completion_resolve(params(p)?).await,
            "lsp.code_actions" => inner.code_actions(params(p)?).await,
            "lsp.resolve_action" => inner.resolve_action(params(p)?).await,
            "lsp.library" => inner.library(ctx, params(p)?).await,
            "lsp.inheritance" => inner.inheritance(params(p)?).await,
            "lsp.relatives" => inner.relatives(params(p)?).await,
            "lsp.usages" => inner.usages(params(p)?).await,
            "lsp.super" => inner.super_of(params(p)?).await,
            "lsp.rename" => inner.rename(ctx, params(p)?).await,
            "lsp.change_signature" => inner.change_signature(params(p)?).await,
            "lsp.extract" => inner.extract(params(p)?).await,
            "lsp.organize_imports" => inner.organize_imports(params(p)?).await,
            "lsp.format" => inner.format(params(p)?).await,
            "lsp.apply_edit" => actions::apply_edit(params(p)?).await,
            "lsp.stop" => {
                let StopParams { path, language } = params(p)?;
                let targets: Vec<Arc<Server>> = match path {
                    Some(path) => {
                        let root = find_root(&file(&path).unwrap_or(path));
                        inner
                            .running()
                            .into_iter()
                            .filter(|s| s.key.root == root || s.key.root.starts_with(&root))
                            .collect()
                    }
                    None => inner.running(),
                };
                let mut stopped = Vec::new();
                for s in targets
                    .iter()
                    .filter(|s| language.is_none_or(|l| l == s.key.lang))
                {
                    inner.stop_for(s, "request").await;
                    stopped.push(s.service.clone());
                }
                Ok(json!({ "stopped": stopped }))
            }
            "lsp.configure" => {
                let c: ConfigureParams = params(p)?;
                {
                    let mut o = lock(&inner.overrides);
                    if let Some(ms) = c.idle_ms {
                        o.0 = Some(Duration::from_millis(ms));
                    }
                    if let Some(n) = c.max_servers {
                        o.1 = Some(n.max(1));
                    }
                }
                inner.wake.notify_waiters();
                let limits = inner.limits();
                Ok(
                    json!({ "idle_ms": millis(limits.idle), "max_servers": limits.max_servers, "economy": limits.economy }),
                )
            }
            "lsp.install" => {
                let r: InstallParams = serde_json::from_value(p)
                    .map_err(|e| fail(format!("invalid parameters: {e}")))?;
                let lang = match r.language.as_str() {
                    "java" | "jdtls" => Language::Java,
                    "kotlin" => Language::Kotlin,
                    other => return Err(fail(format!("no server to install for `{other}`"))),
                };
                inner.install(ctx, lang).await
            }
            other if other.starts_with("debug.") => inner.debug_command(other, p).await,
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn deactivate(&self) {
        self.inner.debug.close_all().await;
        if let Some(h) = lock(&self.inner.reaper).take() {
            h.abort();
        }
        for s in self.inner.running() {
            self.inner.stop(&s).await;
        }
    }
}

/// Clears the in-progress mark when an install ends.
struct Installing<'a> {
    set: &'a Mutex<std::collections::HashSet<Language>>,
    lang: Language,
}

impl Drop for Installing<'_> {
    fn drop(&mut self) {
        lock(self.set).remove(&self.lang);
    }
}

impl Inner {
    /// Downloads, checks and unpacks a server into `<toolchains>/lsp`.
    async fn install(&self, ctx: &ModuleContext, lang: Language) -> Result<Value, PluginError> {
        mod_toolchains::downloads_allowed(ctx)?;
        let key = install::setting_key(lang);
        let spec = match ctx.setting(key).filter(|v| !v.is_null()) {
            Some(v) => install::from_setting(key, &v).map_err(fail)?,
            None => install::pinned(lang).ok_or_else(|| {
                fail(format!(
                    "there is no {} server for this system; set `{key}` to {{version, url, sha256}} to install one",
                    lang.id()
                ))
            })?,
        };
        let tc = ctx
            .data_dir("toolchains")
            .ok_or_else(|| fail("the host has no toolchains directory"))?;
        let dest = install::dest(&tc, lang, &spec.version);
        if install::usable(lang, &dest) {
            let debugger = self.install_debugger(ctx, lang, &tc).await;
            return Ok(
                json!({ "installed": false, "home": dest, "version": spec.version, "debugger": debugger }),
            );
        }
        if !lock(&self.installing).insert(lang) {
            return Err(fail(format!(
                "the {} server is already being installed",
                lang.id()
            )));
        }
        let _mark = Installing {
            set: &self.installing,
            lang,
        };
        let name = install::archive_name(&spec.url)
            .ok_or_else(|| fail(format!("unknown archive type: {}", spec.url)))?;
        let format = core_fetch::Format::of(&name)
            .ok_or_else(|| fail(format!("unknown archive type: {name}")))?;
        let archive = tc.join(".downloads").join(&name);
        let allow = mod_toolchains::network_allow(ctx, &spec.url);
        let fetcher = Arc::clone(
            self.fetcher
                .get_or_init(|| Arc::new(core_fetch::Fetcher::new(&mod_toolchains::user_agent()))),
        );
        tracing::info!(server = lang.id(), version = %spec.version, "installing language server");
        let (url, sha, d2) = (spec.url.clone(), spec.sha256.clone(), dest.clone());
        mod_toolchains::blocking(move || {
            let r = fetcher
                .download(&url, &archive, &sha, install::MAX_SERVER_BYTES, &allow)
                .and_then(|_| {
                    core_fetch::install(&archive, format, &d2, core_fetch::Limits::default())
                });
            let _ = std::fs::remove_file(&archive);
            r
        })
        .await?;
        if !install::usable(lang, &dest) {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(fail(format!(
                "{name} did not contain a {} language server; nothing was installed",
                lang.id()
            )));
        }
        ctx.emit(
            "lsp.installed",
            json!({ "language": lang.id(), "version": spec.version, "home": dest, "sha256": spec.sha256 }),
        )?;
        let debugger = self.install_debugger(ctx, lang, &tc).await;
        Ok(
            json!({ "installed": true, "home": dest, "version": spec.version, "debugger": debugger }),
        )
    }

    /// Installs the pinned Java debugger next to JDT LS (ADR-0025). A failure
    /// is reported, not raised: the language server works without it.
    async fn install_debugger(&self, ctx: &ModuleContext, lang: Language, tc: &Path) -> Value {
        if lang != Language::Java {
            return Value::Null;
        }
        if let Some(jar) = debug_bundle(ctx) {
            return json!({ "installed": false, "path": jar });
        }
        let spec = match install::debug_download(ctx.setting(install::JAVA_DEBUG_DOWNLOAD).as_ref())
        {
            Ok(d) => d,
            Err(e) => return json!({ "installed": false, "error": e }),
        };
        let dest = install::debug_dest(tc, &spec.version);
        let allow = mod_toolchains::network_allow(ctx, &spec.url);
        let fetcher = Arc::clone(
            self.fetcher
                .get_or_init(|| Arc::new(core_fetch::Fetcher::new(&mod_toolchains::user_agent()))),
        );
        let (url, sha, d2) = (spec.url.clone(), spec.sha256.clone(), dest.clone());
        let got = mod_toolchains::blocking(move || {
            fetcher.download(&url, &d2, &sha, install::MAX_BUNDLE_BYTES, &allow)
        })
        .await;
        match got {
            Ok(_) if install::looks_like_jar(&dest) => {
                let _ = ctx.emit(
                    "lsp.installed",
                    json!({ "language": "java-debug", "version": spec.version, "home": dest, "sha256": spec.sha256 }),
                );
                json!({ "installed": true, "path": dest, "version": spec.version })
            }
            Ok(_) => {
                let _ = std::fs::remove_file(&dest);
                json!({ "installed": false, "error": "the debugger download was not a jar" })
            }
            Err(e) => json!({ "installed": false, "error": e.to_string() }),
        }
    }
}

#[cfg(test)]
mod trust_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_hosts_of_the_pinned_downloads_are_declared() {
        for lang in [Language::Java, Language::Kotlin] {
            let url = crate::install::pinned(lang).unwrap().url;
            let host = url.split('/').nth(2).unwrap();
            assert!(
                DOWNLOAD_HOSTS.contains(&format!("{host}:443").as_str()),
                "{host}"
            );
        }
    }

    #[test]
    fn links_that_run_a_command_keep_their_words_only() {
        assert_eq!(
            without_commands("From [`a.B`](command:x?%5B1%5D)\nsee [docs](https://a.b)"),
            "From `a.B`\nsee [docs](https://a.b)"
        );
        assert_eq!(without_commands("[x](command:open"), "[x](command:open");
    }

    #[test]
    fn a_review_copy_is_trusted_only_by_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let copy = tmp.path().join("shop.worktrees/pr-7");
        let git = tmp.path().join("git");
        std::fs::create_dir_all(copy.join("app")).unwrap();
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(copy.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
        let above = json!([tmp.path()]);
        assert!(trusted(Some(&above), &copy), "a plain worktree");
        std::fs::write(git.join("review.json"), "{}").unwrap();
        assert!(!trusted(Some(&above), &copy));
        assert!(!trusted(Some(&above), &copy.join("app")));
        assert!(trusted(Some(&json!([copy])), &copy.join("app")));
    }
}
