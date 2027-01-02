//! The kernel (northstar rule M1): bootstraps the core services in a fixed
//! order, wires them together and shuts them down cleanly.
//!
//! Start order:
//! 1. data directories and the single-instance lock;
//! 2. settings (defaults + policy + user);
//! 3. ledger (source of truth) and state (rebuilt from it if needed);
//! 4. the recorder (ledger → state → bus) and event bus;
//! 5. supervisor, after reaping orphans of a crashed predecessor;
//! 6. plugin host with built-in modules registered (not activated);
//! 7. the local API gateway, whose endpoint is written to `run/api.json`.
//!
//! Shutdown runs in reverse and leaves a fresh snapshot behind.

mod api_methods;
mod recorder;

use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use core_api::{ApiConfig, ApiServer};
pub use core_events::{BusEvent, EventBus};
use core_ledger::{Actor, EventDraft, Ledger, LedgerConfig, LedgerEvent};
use core_plugin_host::PluginHost;
use core_secrets::{Peek, Secret, SecretStore};
use core_settings::{Paths, Settings};
use core_state::{CoreProjector, Projector, StateStore, SyncReport};
use core_supervisor::{OrphanReport, Supervisor, SupervisorConfig};
use plugin_sdk::{HostServices, Module};
use recorder::Recorder;
use serde_json::{Value, json};

/// Errors raised while starting or running the kernel.
#[derive(Debug, thiserror::Error)]
pub enum KernelError {
    /// No data directory.
    #[error(transparent)]
    Paths(#[from] core_settings::NoDataDir),
    /// File-system failure.
    #[error("kernel I/O error at {path}: {source}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// Another daemon owns this data directory.
    #[error("another instance is already running for {0}")]
    AlreadyRunning(PathBuf),
    /// Ledger failure.
    #[error(transparent)]
    Ledger(#[from] core_ledger::LedgerError),
    /// State failure.
    #[error(transparent)]
    State(#[from] core_state::StateError),
    /// Settings failure.
    #[error(transparent)]
    Settings(#[from] core_settings::SettingsError),
    /// Supervisor failure.
    #[error(transparent)]
    Supervisor(#[from] core_supervisor::SupervisorError),
    /// API failure.
    #[error(transparent)]
    Api(#[from] core_api::ApiError),
    /// Plugin failure.
    #[error(transparent)]
    Plugin(#[from] plugin_sdk::PluginError),
    /// The kernel is shutting down.
    #[error("kernel is shut down")]
    Closed,
    /// Unexpected internal failure.
    #[error("internal error: {0}")]
    Internal(String),
}

fn io(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> KernelError + '_ {
    move |source| KernelError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// How to start the kernel.
pub struct KernelConfig {
    /// Data layout.
    pub paths: Paths,
    /// Ledger tuning.
    pub ledger: LedgerConfig,
    /// Take a snapshot every this many events (0 = only on shutdown).
    pub snapshot_every: u64,
    /// Start the WebSocket API.
    pub api_enabled: bool,
    /// Port override for the API (`None` = setting `api.port`, 0 = any free port).
    pub api_port: Option<u16>,
    /// Secret backend.
    pub secrets: Arc<dyn SecretStore>,
    /// Built-in modules to register (activated lazily).
    pub modules: Vec<Arc<dyn Module>>,
    /// Extra projectors contributed by modules.
    pub projectors: Vec<Box<dyn Projector>>,
}

impl std::fmt::Debug for KernelConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KernelConfig")
            .field("paths", &self.paths)
            .finish_non_exhaustive()
    }
}

impl KernelConfig {
    /// Defaults for a data root: OS keychain secrets (when built with the
    /// `os-keychain` feature), API on, snapshot every 10 000 events.
    #[must_use]
    pub fn new(paths: Paths) -> Self {
        #[cfg(feature = "os-keychain")]
        let secrets: Arc<dyn SecretStore> = Arc::new(core_secrets::KeychainStore::default());
        #[cfg(not(feature = "os-keychain"))]
        let secrets: Arc<dyn SecretStore> = Arc::new(core_secrets::MemoryStore::default());
        Self {
            paths,
            ledger: LedgerConfig::default(),
            snapshot_every: 10_000,
            api_enabled: true,
            api_port: None,
            secrets,
            modules: Vec::new(),
            projectors: Vec::new(),
        }
    }
}

/// Built-in default settings of the kernel services.
#[must_use]
pub fn default_settings() -> Value {
    json!({
        "api": {
            "port": 0,
            "allowed_origins": ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"]
        },
        "supervisor": { "idle_tick_ms": 5000, "log_spill_max_bytes": 4_194_304 },
        "editor": { "keymap": "intellij" }
    })
}

/// What happened during start-up.
#[derive(Debug, Clone)]
pub struct StartReport {
    /// How state was brought in line with the ledger.
    pub state: SyncReport,
    /// Orphans of a crashed predecessor.
    pub orphans: OrphanReport,
}

/// Where clients find the API. Written to `run/api.json` (owner-only).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Endpoint {
    /// WebSocket URL.
    pub url: String,
    /// Session token.
    pub token: String,
    /// Daemon pid.
    pub pid: u32,
}

/// The running kernel.
pub struct Kernel {
    paths: Paths,
    settings: Arc<RwLock<Settings>>,
    ledger: Arc<Mutex<Ledger>>,
    state: Arc<Mutex<StateStore>>,
    bus: EventBus,
    recorder: Recorder,
    writer: tokio::task::JoinHandle<()>,
    supervisor: Supervisor,
    idle_reaper: tokio::task::JoinHandle<()>,
    plugins: Arc<PluginHost>,
    api: Option<ApiServer>,
    report: StartReport,
    /// Set when a client asked the kernel to end.
    stop: Arc<tokio::sync::Notify>,
    _lock: File,
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kernel")
            .field("root", &self.paths.root)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct Services {
    /// Set once the plugin host exists, for module-to-module calls.
    host: std::sync::OnceLock<std::sync::Weak<PluginHost>>,
    supervisor: Supervisor,
    /// Jobs by id: one of a name at a time, from its start until its output
    /// is read, which the next run throws away.
    jobs: Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    secrets: Arc<dyn SecretStore>,
    recorder: Recorder,
    settings: Arc<RwLock<Settings>>,
    state: Arc<Mutex<StateStore>>,
    paths: Paths,
}

#[plugin_sdk::async_trait]
impl HostServices for Services {
    fn secret(&self, key: &str) -> Result<Option<Secret>, String> {
        self.secrets.get(key).map_err(|e| e.to_string())
    }

    fn peek_secret(&self, key: &str) -> Result<Peek, String> {
        self.secrets.peek(key).map_err(|e| e.to_string())
    }

    fn emit(&self, module_id: &str, event_type: &str, data: Value) {
        let module = event_type.split('.').next().unwrap_or_default().to_owned();
        let (actor, _) = attributed(module_id);
        self.recorder.emit_as(actor, &module, event_type, data);
    }

    fn tell(&self, _module_id: &str, event_type: &str, data: Value) {
        self.recorder.tell(event_type, data);
    }

    fn setting(&self, key: &str) -> Option<Value> {
        self.settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
    }

    fn set_secret(&self, key: &str, value: Secret) -> Result<(), String> {
        self.secrets.set(key, &value).map_err(|e| e.to_string())
    }

    fn delete_secret(&self, key: &str) -> Result<(), String> {
        self.secrets.delete(key).map_err(|e| e.to_string())
    }

    fn setting_locked(&self, key: &str) -> bool {
        self.settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_locked(key)
    }

    async fn set_setting(&self, module_id: &str, key: &str, value: Value) -> Result<(), String> {
        self.settings
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .set_user(key, value)
            .map_err(|e| e.to_string())?;
        let (actor, corr) = attributed(module_id);
        let mut draft =
            EventDraft::new(actor, "settings", "settings.changed", json!({ "key": key }));
        draft.corr = corr;
        self.recorder
            .record(draft)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn data_dir(&self, kind: &str) -> Option<PathBuf> {
        match kind {
            "repos" => Some(self.paths.repos.clone()),
            "worktrees" => Some(self.paths.worktrees.clone()),
            "cache" => Some(self.paths.cache.clone()),
            "toolchains" => Some(self.paths.toolchains.clone()),
            "settings" => Some(self.paths.settings.clone()),
            "history" => Some(self.paths.history.clone()),
            "clusters" => Some(self.paths.clusters.clone()),
            "agents" => Some(self.paths.agents.clone()),
            "memory" => Some(self.paths.memory.clone()),
            _ => None,
        }
    }

    async fn record(
        &self,
        module_id: &str,
        event_type: &str,
        ws: Option<String>,
        data: Value,
    ) -> Result<u64, String> {
        let module = event_type.split('.').next().unwrap_or_default().to_owned();
        let (actor, corr) = attributed(module_id);
        let mut draft = EventDraft::new(actor, &module, event_type, data);
        draft.ws = ws;
        draft.corr = corr;
        self.recorder
            .record(draft)
            .await
            .map(|e| e.seq)
            .map_err(|e| e.to_string())
    }

    async fn run_job(
        &self,
        module_id: &str,
        spec: plugin_sdk::JobSpec,
    ) -> Result<plugin_sdk::JobResult, String> {
        let turn = {
            let mut jobs = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
            // Those nobody holds any more are done.
            jobs.retain(|_, j| Arc::strong_count(j) > 1);
            Arc::clone(jobs.entry(job_id(module_id, &spec.name)?).or_default())
        };
        let asked = std::time::Duration::from_millis(spec.timeout_ms.max(1));
        let _turn = tokio::time::timeout(asked, turn.lock())
            .await
            .map_err(|_| format!("`{}` is still running for somebody else", spec.name))?;
        run_job(&self.supervisor, module_id, spec).await
    }

    async fn stop_job(&self, module_id: &str, name: &str) -> Result<bool, String> {
        let id = job_id(module_id, name)?;
        match self.supervisor.info(&id) {
            Ok(info) if !info.state.is_terminal() => {
                self.supervisor.stop(&id).await.map_err(|e| e.to_string())?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn job_output(&self, module_id: &str, name: &str, n: usize) -> Vec<String> {
        job_id(module_id, name)
            .ok()
            .and_then(|id| self.supervisor.logs(&id, n).ok())
            .map(|lines| lines.into_iter().map(|l| l.text).collect())
            .unwrap_or_default()
    }

    async fn spawn_service(
        &self,
        module_id: &str,
        spec: plugin_sdk::ServiceSpec,
    ) -> Result<plugin_sdk::ServiceIo, String> {
        use core_supervisor::ProcessSpec;
        let id = service_id(module_id, &spec.name)?;
        let mut p = ProcessSpec::new(&id, "service", spec.program);
        p.args = spec.args;
        p.cwd = spec.cwd;
        p.env = spec.env;
        p.limits.memory_bytes = spec.memory_bytes;
        p.log_ring_lines = spec.log_lines.clamp(1, 20_000);
        let (info, pipes) = self
            .supervisor
            .start_attached(p)
            .await
            .map_err(|e| e.to_string())?;
        Ok(plugin_sdk::ServiceIo {
            id,
            pid: info.pid,
            stdin: Box::pin(pipes.stdin),
            stdout: Box::pin(pipes.stdout),
        })
    }

    async fn stop_service(&self, module_id: &str, name: &str, wait_ms: u64) -> Result<(), String> {
        let id = service_id(module_id, name)?;
        let info = self
            .supervisor
            .wait_exit(&id, std::time::Duration::from_millis(wait_ms))
            .await
            .map_err(|e| e.to_string())?;
        if !info.state.is_terminal() {
            self.supervisor.stop(&id).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn service_alive(&self, module_id: &str, name: &str) -> bool {
        service_id(module_id, name)
            .ok()
            .and_then(|id| self.supervisor.info(&id).ok())
            .is_some_and(|i| !i.state.is_terminal())
    }

    fn service_exit(&self, module_id: &str, name: &str) -> Option<plugin_sdk::ServiceExit> {
        let id = service_id(module_id, name).ok()?;
        let e = self.supervisor.info(&id).ok()?.last_exit?;
        Some(plugin_sdk::ServiceExit {
            code: e.code,
            signal: e.signal,
        })
    }

    fn service_logs(&self, module_id: &str, name: &str, n: usize) -> Vec<String> {
        service_id(module_id, name)
            .ok()
            .and_then(|id| self.supervisor.logs(&id, n).ok())
            .map(|lines| lines.into_iter().map(|l| l.text).collect())
            .unwrap_or_default()
    }

    async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Value>, String> {
        let state = Arc::clone(&self.state);
        let sql = sql.to_owned();
        tokio::task::spawn_blocking(move || {
            let guard = state.lock().unwrap_or_else(PoisonError::into_inner);
            query_json(guard.conn(), &sql, &params)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn invoke(
        &self,
        caller: &str,
        command: &str,
        params: Value,
        attribution: Option<plugin_sdk::Attribution>,
    ) -> Result<Value, plugin_sdk::PluginError> {
        let host = self
            .host
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                plugin_sdk::PluginError::Failed("the kernel is shutting down".to_owned())
            })?;
        host.invoke_from(caller, command, params, attribution).await
    }
}

/// Who an event a module records is attributed to: the agent the current
/// command runs for (API 1.5 calls), else the module itself.
fn attributed(module_id: &str) -> (Actor, Option<String>) {
    match plugin_sdk::calls::current().and_then(|f| f.attribution) {
        Some(a) => (Actor::agent(&a.agent), a.corr),
        None => (Actor::plugin(module_id), None),
    }
}

/// The supervisor id of a module's service.
fn service_id(module_id: &str, name: &str) -> Result<String, String> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if ok {
        Ok(format!("svc.{module_id}.{name}"))
    } else {
        Err(format!("invalid service name `{name}`"))
    }
}

/// The supervisor id of a module's job.
fn job_id(module_id: &str, name: &str) -> Result<String, String> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if ok {
        Ok(format!("job.{module_id}.{name}"))
    } else {
        Err(format!("invalid job name `{name}`"))
    }
}

/// Runs a module's one-off job under the supervisor and waits for it. One of
/// the same name that still runs is waited for first: two never write to the
/// same place, and nobody is told to come back later.
async fn run_job(
    supervisor: &Supervisor,
    module_id: &str,
    spec: plugin_sdk::JobSpec,
) -> Result<plugin_sdk::JobResult, String> {
    use core_supervisor::{ProcessSpec, SupervisorError};
    let id = job_id(module_id, &spec.name)?;
    let mut p = ProcessSpec::new(&id, "job", spec.program);
    p.args = spec.args;
    p.cwd = spec.cwd;
    p.env = spec.env;
    p.limits.memory_bytes = spec.memory_bytes;
    p.log_ring_lines = spec.tail_lines.clamp(1, 20_000);
    let timeout = std::time::Duration::from_millis(spec.timeout_ms.max(1));
    let asked = std::time::Instant::now();
    loop {
        match supervisor.start(p.clone()).await {
            Ok(_) => break,
            Err(SupervisorError::AlreadyRunning(_)) if asked.elapsed() < timeout => {
                supervisor
                    .wait_exit(&id, timeout.saturating_sub(asked.elapsed()))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let started = std::time::Instant::now();
    let mut info = supervisor
        .wait_exit(&id, timeout)
        .await
        .map_err(|e| e.to_string())?;
    let timed_out = !info.state.is_terminal();
    if timed_out {
        info = supervisor.stop(&id).await.map_err(|e| e.to_string())?;
    }
    let output = supervisor
        .logs(&id, spec.tail_lines.max(1))
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|l| l.text)
        .collect();
    Ok(plugin_sdk::JobResult {
        exit_code: if timed_out {
            None
        } else {
            info.last_exit.and_then(|e| e.code)
        },
        timed_out,
        output,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// Runs a read-only statement and returns rows as JSON objects.
fn query_json(
    conn: &core_state::rusqlite::Connection,
    sql: &str,
    params: &[Value],
) -> Result<Vec<Value>, String> {
    use core_state::rusqlite::types::{Value as Sql, ValueRef};
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    if !stmt.readonly() {
        return Err("only read-only statements are allowed".to_owned());
    }
    let bound: Vec<Sql> = params
        .iter()
        .map(|v| match v {
            Value::Null => Sql::Null,
            Value::Bool(b) => Sql::Integer(i64::from(*b)),
            Value::Number(n) => n
                .as_i64()
                .map_or_else(|| Sql::Real(n.as_f64().unwrap_or_default()), Sql::Integer),
            Value::String(s) => Sql::Text(s.clone()),
            other => Sql::Text(other.to_string()),
        })
        .collect();
    let names: Vec<String> = stmt.column_names().map(|c| (*c).to_owned()).collect();
    let mut rows = stmt
        .query(core_state::rusqlite::params_from_iter(bound))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let mut obj = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            let v = match row.get_ref(i).map_err(|e| e.to_string())? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(f) => json!(f),
                ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Blob(b) => json!(b.len()),
            };
            obj.insert(name.clone(), v);
        }
        out.push(Value::Object(obj));
    }
    Ok(out)
}

const LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

impl Kernel {
    /// Starts every core service.
    ///
    /// # Errors
    /// Any service failing to start; already-started ones are dropped.
    pub async fn start(config: KernelConfig) -> Result<Self, KernelError> {
        let paths = config.paths.clone();
        paths.create_all().map_err(io(&paths.root))?;
        let lock_path = paths.run.join("daemon.lock");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(io(&lock_path))?;
        // One that just ended may hold it for a moment more: a program it was
        // starting has a copy until that begins to run.
        let asked = std::time::Instant::now();
        while lock.try_lock().is_err() {
            if asked.elapsed() > LOCK_WAIT {
                return Err(KernelError::AlreadyRunning(paths.root.clone()));
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        // A copy that cannot be made is no reason not to start.
        match core_settings::before_update(&paths, core_product::VERSION) {
            Ok(Some(at)) => {
                tracing::info!(at = %at.display(), "settings copied before this version")
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "settings could not be copied before this version")
            }
        }
        let settings = Settings::load(&paths.settings, default_settings())?;

        let (ledger, state, sync) = {
            let (ledger_dir, db, ledger_cfg) = (
                paths.ledger.clone(),
                paths.state_db.clone(),
                config.ledger.clone(),
            );
            let mut projectors: Vec<Box<dyn Projector>> = vec![Box::new(CoreProjector)];
            projectors.extend(config.projectors);
            tokio::task::spawn_blocking(move || -> Result<_, KernelError> {
                let ledger = Ledger::open(ledger_dir, ledger_cfg)?;
                let (state, sync) = StateStore::open_synced(db, &ledger, projectors)?;
                Ok((ledger, state, sync))
            })
            .await
            .map_err(|e| KernelError::Internal(e.to_string()))??
        };
        let ledger = Arc::new(Mutex::new(ledger));
        let state = Arc::new(Mutex::new(state));

        let bus = EventBus::new(4096);
        let (recorder, writer) = Recorder::spawn(
            Arc::clone(&ledger),
            Arc::clone(&state),
            bus.clone(),
            config.snapshot_every,
        );
        let settings = Arc::new(RwLock::new(settings));

        let mut sup_cfg = SupervisorConfig::new(paths.run.join("procs"), paths.logs.join("procs"));
        {
            let s = settings.read().unwrap_or_else(PoisonError::into_inner);
            if let Ok(ms) = s.get_as::<u64>("supervisor.idle_tick_ms") {
                sup_cfg.idle_tick = std::time::Duration::from_millis(ms.max(100));
            }
            if let Ok(bytes) = s.get_as::<u64>("supervisor.log_spill_max_bytes") {
                sup_cfg.log_spill_max_bytes = bytes;
            }
        }
        let supervisor = Supervisor::new(sup_cfg, Arc::new(recorder.clone()))?;
        let orphans = supervisor.reap_orphans();
        let idle_reaper = supervisor.spawn_idle_reaper();

        let services = Arc::new(Services {
            host: std::sync::OnceLock::new(),
            supervisor: supervisor.clone(),
            jobs: Mutex::default(),
            secrets: config.secrets,
            recorder: recorder.clone(),
            settings: Arc::clone(&settings),
            state: Arc::clone(&state),
            paths: paths.clone(),
        });
        let plugins = Arc::new(PluginHost::new(
            Arc::clone(&services) as Arc<dyn HostServices>,
            Arc::new(recorder.clone()),
        ));
        let _ = services.host.set(Arc::downgrade(&plugins));
        for module in config.modules {
            plugins.register(module)?;
        }

        let report = StartReport {
            state: sync,
            orphans,
        };
        let mut kernel = Self {
            paths,
            settings,
            ledger,
            state,
            bus,
            recorder,
            writer,
            supervisor,
            idle_reaper,
            plugins,
            api: None,
            report,
            stop: Arc::default(),
            _lock: lock,
        };

        if config.api_enabled {
            kernel.start_api(config.api_port).await?;
        }

        kernel
            .record(EventDraft::new(
                Actor::system(),
                "kernel",
                "kernel.started",
                json!({
                    "version": core_product::VERSION,
                    "state_source": format!("{:?}", kernel.report.state.source),
                    "replayed": kernel.report.state.replayed,
                    "orphans_killed": kernel.report.orphans.killed,
                }),
            ))
            .await?;
        tracing::info!(root = %kernel.paths.root.display(), "kernel started");
        Ok(kernel)
    }

    async fn start_api(&mut self, port_override: Option<u16>) -> Result<(), KernelError> {
        let api_config = {
            let s = self.settings.read().unwrap_or_else(PoisonError::into_inner);
            ApiConfig {
                port: port_override.unwrap_or_else(|| s.get_as("api.port").unwrap_or(0)),
                allowed_origins: s.get_as("api.allowed_origins").unwrap_or_default(),
                ..ApiConfig::default()
            }
        };
        let router = Arc::new(api_methods::router(self.handle()));
        let server = self.serve_api(&router, api_config).await?;
        let endpoint = Endpoint {
            url: server.url(),
            token: server.token().expose().to_owned(),
            pid: std::process::id(),
        };
        write_private(
            &self.endpoint_path(),
            &serde_json::to_vec_pretty(&endpoint).unwrap_or_default(),
        )?;
        self.api = Some(server);
        Ok(())
    }

    /// At the port of last time where it is free: a window that is open may talk to
    /// that one only (ADR-0148).
    async fn serve_api(
        &self,
        router: &Arc<core_api::Router>,
        config: ApiConfig,
    ) -> Result<core_api::ApiServer, KernelError> {
        if config.port != 0 {
            return Ok(core_api::serve(Arc::clone(router), self.bus.clone(), config).await?);
        }
        let file = self.paths.run.join("port");
        let last = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| t.trim().parse::<u16>().ok())
            .filter(|p| *p >= 1024);
        if let Some(port) = last {
            let again = ApiConfig {
                port,
                ..config.clone()
            };
            if let Ok(server) = core_api::serve(Arc::clone(router), self.bus.clone(), again).await {
                return Ok(server);
            }
        }
        let server = core_api::serve(Arc::clone(router), self.bus.clone(), config).await?;
        // Without the note the next start takes any port.
        let _ = write_private(&file, server.addr().port().to_string().as_bytes());
        Ok(server)
    }

    /// A cloneable handle for API handlers and modules.
    #[must_use]
    pub fn handle(&self) -> KernelHandle {
        KernelHandle {
            settings: Arc::clone(&self.settings),
            ledger: Arc::clone(&self.ledger),
            state: Arc::clone(&self.state),
            recorder: self.recorder.clone(),
            supervisor: self.supervisor.clone(),
            plugins: Arc::clone(&self.plugins),
            stop: Arc::clone(&self.stop),
        }
    }

    /// Waits until a client asks the kernel to end (`kernel.stop`). Whoever runs
    /// it then calls [`Kernel::shutdown`].
    pub async fn stop_asked(&self) {
        self.stop.notified().await;
    }

    /// Path of the endpoint file.
    #[must_use]
    pub fn endpoint_path(&self) -> PathBuf {
        self.paths.run.join("api.json")
    }

    /// The API endpoint, when enabled.
    #[must_use]
    pub fn endpoint(&self) -> Option<Endpoint> {
        self.api.as_ref().map(|s| Endpoint {
            url: s.url(),
            token: s.token().expose().to_owned(),
            pid: std::process::id(),
        })
    }

    /// Start-up report.
    #[must_use]
    pub fn report(&self) -> &StartReport {
        &self.report
    }

    /// Data layout.
    #[must_use]
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// The event bus.
    #[must_use]
    pub fn bus(&self) -> &EventBus {
        &self.bus
    }

    /// The supervisor.
    #[must_use]
    pub fn supervisor(&self) -> &Supervisor {
        &self.supervisor
    }

    /// Records an event durably (ledger → state → bus).
    ///
    /// # Errors
    /// Invalid event or ledger failure.
    pub async fn record(&self, draft: EventDraft) -> Result<LedgerEvent, KernelError> {
        self.recorder.record(draft).await
    }

    /// Runs a read-only query against derived state on a blocking thread.
    ///
    /// # Errors
    /// The closure's error.
    pub async fn query<T, F>(&self, f: F) -> Result<T, KernelError>
    where
        T: Send + 'static,
        F: FnOnce(&StateStore) -> Result<T, core_state::StateError> + Send + 'static,
    {
        self.handle().query(f).await
    }

    /// Stops services in reverse order and leaves a snapshot behind.
    ///
    /// # Errors
    /// Snapshot failure (services are stopped regardless).
    pub async fn shutdown(self) -> Result<(), KernelError> {
        tracing::info!("kernel shutting down");
        if let Some(api) = self.api {
            api.stop().await;
        }
        let _ = std::fs::remove_file(self.paths.run.join("api.json"));
        self.idle_reaper.abort();
        self.supervisor.stop_all().await;
        self.plugins.shutdown().await;
        let _ = self
            .recorder
            .record(EventDraft::new(
                Actor::system(),
                "kernel",
                "kernel.stopped",
                json!({}),
            ))
            .await;
        let snapshot = self.recorder.snapshot().await;
        drop(self.recorder);
        drop(self.supervisor);
        drop(self.plugins);
        let _ = self.writer.await;
        snapshot.map(|_| ())
    }
}

/// Shared access to kernel services, for API handlers and modules.
#[derive(Clone)]
pub struct KernelHandle {
    settings: Arc<RwLock<Settings>>,
    ledger: Arc<Mutex<Ledger>>,
    state: Arc<Mutex<StateStore>>,
    recorder: Recorder,
    supervisor: Supervisor,
    plugins: Arc<PluginHost>,
    stop: Arc<tokio::sync::Notify>,
}

impl std::fmt::Debug for KernelHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KernelHandle").finish_non_exhaustive()
    }
}

impl KernelHandle {
    /// Asks whoever runs the kernel to end it.
    pub(crate) fn ask_to_stop(&self) {
        self.stop.notify_one();
    }

    /// Records an event durably.
    ///
    /// # Errors
    /// Invalid event or ledger failure.
    pub async fn record(&self, draft: EventDraft) -> Result<LedgerEvent, KernelError> {
        self.recorder.record(draft).await
    }

    /// Read-only query on derived state.
    ///
    /// # Errors
    /// The closure's error.
    pub async fn query<T, F>(&self, f: F) -> Result<T, KernelError>
    where
        T: Send + 'static,
        F: FnOnce(&StateStore) -> Result<T, core_state::StateError> + Send + 'static,
    {
        let state = Arc::clone(&self.state);
        tokio::task::spawn_blocking(move || {
            let guard = state.lock().unwrap_or_else(PoisonError::into_inner);
            f(&guard)
        })
        .await
        .map_err(|e| KernelError::Internal(e.to_string()))?
        .map_err(KernelError::State)
    }

    /// Verifies every ledger record.
    ///
    /// # Errors
    /// The first problem found.
    pub async fn verify_ledger(&self) -> Result<u64, KernelError> {
        let ledger = Arc::clone(&self.ledger);
        tokio::task::spawn_blocking(move || {
            ledger
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .verify()
        })
        .await
        .map_err(|e| KernelError::Internal(e.to_string()))?
        .map_err(KernelError::Ledger)
    }

    /// Settings.
    #[must_use]
    pub fn settings(&self) -> &Arc<RwLock<Settings>> {
        &self.settings
    }

    /// Supervisor.
    #[must_use]
    pub fn supervisor(&self) -> &Supervisor {
        &self.supervisor
    }

    /// Plugin host.
    #[must_use]
    pub fn plugins(&self) -> &PluginHost {
        &self.plugins
    }
}

fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<(), KernelError> {
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut opts = File::options();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).map_err(io(&tmp))?;
        f.write_all(bytes).map_err(io(&tmp))?;
    }
    std::fs::rename(&tmp, path).map_err(io(path))
}
