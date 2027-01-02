//! The module contract (northstar §16). First-party modules (git, run,
//! kafka, ai, ...) and third-party plugins are written against exactly this
//! crate (rule M2). It is semver'd independently through [`API_VERSION`]
//! (rule M3).
//!
//! A module declares in its [`Manifest`] what it contributes, when it wants
//! to be activated, and which capabilities it needs. Every capability use
//! goes through [`ModuleContext`], which refuses anything not declared.

use std::sync::Arc;

pub use async_trait::async_trait;
pub use core_secrets::{Peek, Secret};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version of this contract. Manifests declare a compatible range in `api`.
pub const API_VERSION: Version = Version::new(1, 12, 0);

/// How a module is hosted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// Compiled into the daemon (first-party).
    Builtin,
    /// WebAssembly component (sandboxed).
    Wasm,
    /// Separate process speaking JSON-RPC over stdio.
    Process,
}

/// When a module is activated. Modules are lazy (§16.4): nothing runs until
/// a trigger fires. Invoking a contributed command always activates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activation {
    /// Triggers such as `panel:db`, `command:db.connect`, `file:*.sql`.
    #[serde(default)]
    pub on: Vec<String>,
}

/// Capabilities a module asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permissions {
    /// `host:port` patterns, `*` wildcards allowed.
    #[serde(default)]
    pub network: Vec<String>,
    /// Secret key patterns such as `db/*`.
    #[serde(default)]
    pub secrets: Vec<String>,
    /// File-system scopes such as `workspace:read`.
    #[serde(default)]
    pub fs: Vec<String>,
    /// Whether the module may ask the supervisor to start processes.
    #[serde(default)]
    pub process: bool,
    /// Commands of other modules this module may run, `*` wildcards
    /// allowed (`git.*`). A module may always run its own. Since API 1.5.
    #[serde(default)]
    pub commands: Vec<String>,
}

/// What a module adds to the product.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contributes {
    /// Command ids (stable; keymaps bind to these).
    #[serde(default)]
    pub commands: Vec<String>,
    /// Ledger event types the module may emit (`ns.*` allowed).
    #[serde(default)]
    pub ledger_events: Vec<String>,
}

/// Module metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Reverse-DNS id.
    pub id: String,
    /// Module version.
    pub version: Version,
    /// Compatible contract versions.
    pub api: VersionReq,
    /// Hosting kind.
    pub kind: PluginKind,
    /// Activation triggers.
    #[serde(default)]
    pub activation: Activation,
    /// Requested capabilities.
    #[serde(default)]
    pub permissions: Permissions,
    /// Contributions.
    #[serde(default)]
    pub contributes: Contributes,
}

#[derive(Deserialize)]
struct ManifestFile {
    plugin: PluginSection,
    #[serde(default)]
    activation: Activation,
    #[serde(default)]
    permissions: Permissions,
    #[serde(default)]
    contributes: Contributes,
}

#[derive(Deserialize)]
struct PluginSection {
    id: String,
    version: Version,
    api: VersionReq,
    kind: PluginKind,
}

impl Manifest {
    /// Parses the TOML manifest format of northstar §16.2.
    ///
    /// # Errors
    /// [`PluginError::InvalidManifest`].
    pub fn from_toml(text: &str) -> Result<Self, PluginError> {
        let f: ManifestFile =
            toml::from_str(text).map_err(|e| PluginError::InvalidManifest(e.to_string()))?;
        let m = Self {
            id: f.plugin.id,
            version: f.plugin.version,
            api: f.plugin.api,
            kind: f.plugin.kind,
            activation: f.activation,
            permissions: f.permissions,
            contributes: f.contributes,
        };
        m.validate()?;
        Ok(m)
    }

    /// Checks id format and contract compatibility.
    ///
    /// # Errors
    /// [`PluginError::InvalidManifest`] or [`PluginError::Incompatible`].
    pub fn validate(&self) -> Result<(), PluginError> {
        let id_ok = self.id.split('.').count() >= 2
            && self.id.split('.').all(|s| {
                !s.is_empty()
                    && s.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            });
        if !id_ok {
            return Err(PluginError::InvalidManifest(format!(
                "id `{}` must be reverse-DNS, lower-case",
                self.id
            )));
        }
        if !self.api.matches(&API_VERSION) {
            return Err(PluginError::Incompatible {
                id: self.id.clone(),
                wants: self.api.to_string(),
            });
        }
        Ok(())
    }
}

/// Errors in the module contract.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PluginError {
    /// Manifest cannot be parsed or is malformed.
    #[error("invalid manifest: {0}")]
    InvalidManifest(String),
    /// Module needs a contract version this host does not provide.
    #[error("module `{id}` needs API {wants}, host provides {API_VERSION}")]
    Incompatible {
        /// Module id.
        id: String,
        /// Requested range.
        wants: String,
    },
    /// A capability was used without being declared.
    #[error("module `{id}` is not permitted: {capability}")]
    PermissionDenied {
        /// Module id.
        id: String,
        /// What was attempted.
        capability: String,
    },
    /// Nobody contributes this command.
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    /// The module is disabled after a failure.
    #[error("module `{id}` is disabled: {reason}")]
    Disabled {
        /// Module id.
        id: String,
        /// Why.
        reason: String,
    },
    /// The module failed (its own error).
    #[error("{0}")]
    Failed(String),
}

/// Services the host provides to modules. Implemented by the plugin host;
/// modules never see it directly, only through [`ModuleContext`].
#[async_trait]
pub trait HostServices: Send + Sync + std::fmt::Debug {
    /// Reads a secret.
    ///
    /// # Errors
    /// Backend failure as a message.
    fn secret(&self, key: &str) -> Result<Option<Secret>, String>;
    /// Reads a secret without ever stopping to ask the person. Since API 1.7.
    ///
    /// # Errors
    /// Backend failure as a message.
    fn peek_secret(&self, key: &str) -> Result<Peek, String> {
        Ok(self.secret(key)?.map_or(Peek::Absent, Peek::Here))
    }
    /// Records an event on behalf of a module (fire and forget).
    fn emit(&self, module_id: &str, event_type: &str, data: Value);
    /// Tells whoever listens right now; nothing is recorded. A host without
    /// listeners does nothing.
    fn tell(&self, _module_id: &str, _event_type: &str, _data: Value) {}
    /// Reads an effective setting.
    fn setting(&self, key: &str) -> Option<Value>;

    /// Stores a secret. Since API 1.1.
    ///
    /// # Errors
    /// Backend failure or unsupported host.
    fn set_secret(&self, _key: &str, _value: Secret) -> Result<(), String> {
        Err("set_secret is not supported by this host".to_owned())
    }

    /// Forgets a secret; an absent one is no error. Since API 1.6.
    ///
    /// # Errors
    /// Backend failure or unsupported host.
    fn delete_secret(&self, _key: &str) -> Result<(), String> {
        Err("delete_secret is not supported by this host".to_owned())
    }

    /// Whether org policy locks a setting. Since API 1.1.
    fn setting_locked(&self, _key: &str) -> bool {
        false
    }

    /// Changes a setting of the person. Since API 1.11.
    ///
    /// # Errors
    /// It is locked or not valid, or the host has no settings.
    async fn set_setting(&self, _module_id: &str, _key: &str, _value: Value) -> Result<(), String> {
        Err("set_setting is not supported by this host".to_owned())
    }

    /// A host data directory: `repos`, `worktrees` or `cache`. Since API 1.1.
    fn data_dir(&self, _kind: &str) -> Option<std::path::PathBuf> {
        None
    }

    /// Records an event durably and returns its sequence number once it is
    /// in the ledger and applied to state. Since API 1.1.
    ///
    /// # Errors
    /// Invalid event, ledger failure or unsupported host.
    async fn record(
        &self,
        _module_id: &str,
        _event_type: &str,
        _ws: Option<String>,
        _data: Value,
    ) -> Result<u64, String> {
        Err("record is not supported by this host".to_owned())
    }

    /// Runs a read-only SQL query against derived state; each row is a JSON
    /// object keyed by column name. Since API 1.1.
    ///
    /// # Errors
    /// Not read-only, SQL error or unsupported host.
    async fn query(&self, _sql: &str, _params: Vec<Value>) -> Result<Vec<Value>, String> {
        Err("query is not supported by this host".to_owned())
    }

    /// Runs a job to completion under the supervisor. Since API 1.2.
    ///
    /// # Errors
    /// Invalid spec, spawn failure or unsupported host.
    async fn run_job(&self, _module_id: &str, _spec: JobSpec) -> Result<JobResult, String> {
        Err("run_job is not supported by this host".to_owned())
    }

    /// Stops a running job's process tree; its `run_job` call then returns.
    /// Returns `false` when no such job is running. Since API 1.4.
    ///
    /// # Errors
    /// Invalid name or unsupported host.
    async fn stop_job(&self, _module_id: &str, _name: &str) -> Result<bool, String> {
        Err("stop_job is not supported by this host".to_owned())
    }

    /// The newest `n` output lines of a job, running or finished.
    /// Since API 1.4.
    fn job_output(&self, _module_id: &str, _name: &str, _n: usize) -> Vec<String> {
        Vec::new()
    }

    /// Starts a long-lived process whose stdin/stdout the module drives (a
    /// language server). Since API 1.3.
    ///
    /// # Errors
    /// Invalid spec, already running, spawn failure or unsupported host.
    async fn spawn_service(
        &self,
        _module_id: &str,
        _spec: ServiceSpec,
    ) -> Result<ServiceIo, String> {
        Err("spawn_service is not supported by this host".to_owned())
    }

    /// Waits up to `wait_ms` for a service to exit on its own, then stops
    /// its process tree. Since API 1.3.
    ///
    /// # Errors
    /// Unknown service or unsupported host.
    async fn stop_service(
        &self,
        _module_id: &str,
        _name: &str,
        _wait_ms: u64,
    ) -> Result<(), String> {
        Err("stop_service is not supported by this host".to_owned())
    }

    /// Whether a service's process is alive. Since API 1.3.
    fn service_alive(&self, _module_id: &str, _name: &str) -> bool {
        false
    }

    /// How a service ended, once it has. Since API 1.8.
    fn service_exit(&self, _module_id: &str, _name: &str) -> Option<ServiceExit> {
        None
    }

    /// The newest `n` stderr lines of a service. Since API 1.3.
    fn service_logs(&self, _module_id: &str, _name: &str, _n: usize) -> Vec<String> {
        Vec::new()
    }

    /// Runs another module's command for `caller`, which must declare it
    /// in `permissions.commands`. With an [`Attribution`], everything the
    /// command records is attributed to that agent. Since API 1.5.
    ///
    /// # Errors
    /// Permission denied, unknown command, or the command's own error.
    async fn invoke(
        &self,
        _caller: &str,
        _command: &str,
        _params: Value,
        _attribution: Option<Attribution>,
    ) -> Result<Value, PluginError> {
        Err(PluginError::Failed(
            "invoke is not supported by this host".to_owned(),
        ))
    }
}

/// Who a command runs for when an agent drives it (northstar §15.3): the
/// ledger records the events it causes with `actor: agent:<agent>` and the
/// correlation id, so a plan's steps can be found and audited together.
/// Since API 1.5.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribution {
    /// Agent id, `[a-z0-9._-]`, recorded as `agent:<agent>`.
    pub agent: String,
    /// Correlation id stamped on every event (a plan id, a chat turn).
    #[serde(default)]
    pub corr: Option<String>,
}

impl Attribution {
    /// An attribution to `agent`, optionally correlated.
    #[must_use]
    pub fn new(agent: &str, corr: Option<&str>) -> Self {
        Self {
            agent: agent.to_owned(),
            corr: corr.map(str::to_owned),
        }
    }

    /// Whether the agent id is well formed.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.agent.is_empty()
            && self.agent.len() <= 64
            && self
                .agent
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
    }
}

/// For which agents something of the person is, and where (ADR-0129): the same
/// for skills, MCP servers, hooks and all that comes after them. Nothing named
/// is everyone and everywhere. Since API 1.10.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Audience {
    /// Accounts by their id, or all of a kind as `kind:claude`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// Folders; what is below them counts as well.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<std::path::PathBuf>,
}

impl Audience {
    /// Whether it is for this account of this kind, at work in these folders.
    #[must_use]
    pub fn reaches(&self, agent: &str, kind: &str, roots: &[std::path::PathBuf]) -> bool {
        reaches_agent(&self.agents, agent, kind) && reaches_place(&self.projects, roots)
    }
}

/// Whether a list of accounts and kinds has this account.
#[must_use]
pub fn reaches_agent(agents: &[String], agent: &str, kind: &str) -> bool {
    agents.is_empty()
        || agents.iter().any(|a| match a.strip_prefix("kind:") {
            Some(k) => !kind.is_empty() && k == kind,
            None => a == agent,
        })
}

/// Whether one of the folders is in a list of places.
#[must_use]
pub fn reaches_place(projects: &[std::path::PathBuf], roots: &[std::path::PathBuf]) -> bool {
    projects.is_empty()
        || roots
            .iter()
            .any(|r| projects.iter().any(|p| r.starts_with(p)))
}

/// Host-side plumbing for attributions and nested calls. Hosts run every
/// command inside [`scope`]; the ledger writer reads [`current`]. Modules
/// do not need this: they use [`ModuleContext::invoke_as`]. Since API 1.5.
pub mod calls {
    use super::Attribution;

    /// Deepest chain of module-to-module calls allowed.
    pub const MAX_DEPTH: u32 = 8;

    /// What the current command runs under.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Frame {
        /// The agent the command runs for, if any.
        pub attribution: Option<Attribution>,
        /// How many module-to-module calls led here (0 for a client call).
        pub depth: u32,
    }

    tokio::task_local! {
        static FRAME: Frame;
    }

    /// The frame of the command running on this task, if any.
    #[must_use]
    pub fn current() -> Option<Frame> {
        FRAME.try_with(Clone::clone).ok()
    }

    /// Runs `fut` with `frame` as the current frame.
    pub async fn scope<F: std::future::Future>(frame: Frame, fut: F) -> F::Output {
        FRAME.scope(frame, fut).await
    }
}

/// A long-lived process a module talks to over stdin/stdout, for example a
/// language server. The host supervises it (process tree, memory cap,
/// stderr logs, orphan clean-up) but never restarts it on its own: the
/// module decides. Since API 1.3.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceSpec {
    /// Short name, `[A-Za-z0-9._-]`; unique per module while running.
    pub name: String,
    /// Executable.
    pub program: std::path::PathBuf,
    /// Arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory.
    #[serde(default)]
    pub cwd: Option<std::path::PathBuf>,
    /// Extra environment variables.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Memory cap for the whole process tree, if any.
    #[serde(default)]
    pub memory_bytes: Option<u64>,
    /// stderr lines kept in memory.
    #[serde(default)]
    pub log_lines: usize,
}

/// Write half of a service's stdin.
pub type ServiceWriter = std::pin::Pin<Box<dyn tokio::io::AsyncWrite + Send>>;
/// Read half of a service's stdout.
pub type ServiceReader = std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>;

/// How a service ended. Since API 1.8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceExit {
    /// Exit code, when it ended by itself.
    pub code: Option<i32>,
    /// The signal that ended it (Unix).
    pub signal: Option<i32>,
}

/// A started service: its supervisor id and its pipes.
pub struct ServiceIo {
    /// The host's process id for it (shown in process lists).
    pub id: String,
    /// OS process id.
    pub pid: Option<u32>,
    /// The service's stdin.
    pub stdin: ServiceWriter,
    /// The service's stdout.
    pub stdout: ServiceReader,
}

impl std::fmt::Debug for ServiceIo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceIo")
            .field("id", &self.id)
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

/// A one-off job (a build tool run, a code generator) that the host runs
/// to completion under its process supervisor: limits, logs and clean-up
/// apply as for any supervised process. Since API 1.2.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobSpec {
    /// Short name, `[A-Za-z0-9._-]`; one job per name runs at a time,
    /// the next one waits for it.
    pub name: String,
    /// Executable.
    pub program: std::path::PathBuf,
    /// Arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory.
    #[serde(default)]
    pub cwd: Option<std::path::PathBuf>,
    /// Extra environment variables.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// The job is stopped after this long.
    pub timeout_ms: u64,
    /// Memory cap for the whole process tree, if any.
    #[serde(default)]
    pub memory_bytes: Option<u64>,
    /// Output lines returned (the last ones).
    #[serde(default)]
    pub tail_lines: usize,
}

/// How a job ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobResult {
    /// Exit code when it exited by itself.
    pub exit_code: Option<i32>,
    /// It ran past `timeout_ms` and was stopped.
    pub timed_out: bool,
    /// The last lines of its output (stdout and stderr, in order).
    pub output: Vec<String>,
    /// Wall time in milliseconds.
    pub elapsed_ms: u64,
}

impl JobResult {
    /// Exited with code 0.
    #[must_use]
    pub fn success(&self) -> bool {
        self.exit_code == Some(0) && !self.timed_out
    }
}

/// A module's handle to the host, scoped to its declared permissions.
#[derive(Debug, Clone)]
pub struct ModuleContext {
    manifest: Arc<Manifest>,
    services: Arc<dyn HostServices>,
}

/// Matches `pattern` (with `*` wildcards) against `value`.
#[must_use]
pub fn glob_match(pattern: &str, value: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == value;
    }
    let mut rest = value;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(pos) => rest = &rest[pos + part.len()..],
                None => return false,
            }
        }
    }
    true
}

impl ModuleContext {
    /// Created by the host.
    #[must_use]
    pub fn new(manifest: Arc<Manifest>, services: Arc<dyn HostServices>) -> Self {
        Self { manifest, services }
    }

    /// The module's manifest.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn deny(&self, capability: String) -> PluginError {
        PluginError::PermissionDenied {
            id: self.manifest.id.clone(),
            capability,
        }
    }

    /// Reads a secret, if `permissions.secrets` allows the key.
    ///
    /// # Errors
    /// Permission denied or backend failure.
    pub fn secret(&self, key: &str) -> Result<Option<Secret>, PluginError> {
        if !self
            .manifest
            .permissions
            .secrets
            .iter()
            .any(|p| glob_match(p, key))
        {
            return Err(self.deny(format!("secret `{key}`")));
        }
        self.services.secret(key).map_err(PluginError::Failed)
    }

    /// Reads a secret without ever stopping to ask the person, if
    /// `permissions.secrets` allows the key. For work that nobody clicked for.
    ///
    /// # Errors
    /// Permission denied or backend failure.
    pub fn peek_secret(&self, key: &str) -> Result<Peek, PluginError> {
        if !self
            .manifest
            .permissions
            .secrets
            .iter()
            .any(|p| glob_match(p, key))
        {
            return Err(self.deny(format!("secret `{key}`")));
        }
        self.services.peek_secret(key).map_err(PluginError::Failed)
    }

    /// Emits a ledger event declared in `contributes.ledger_events`.
    ///
    /// # Errors
    /// Permission denied.
    pub fn emit(&self, event_type: &str, data: Value) -> Result<(), PluginError> {
        self.check_event(event_type)?;
        self.services.emit(&self.manifest.id, event_type, data);
        Ok(())
    }

    /// Tells whoever listens right now of an event declared in
    /// `contributes.ledger_events`, without recording it: for what happens
    /// often and is worth nothing later. Since API 1.9.
    ///
    /// # Errors
    /// Permission denied.
    pub fn tell(&self, event_type: &str, data: Value) -> Result<(), PluginError> {
        self.check_event(event_type)?;
        self.services.tell(&self.manifest.id, event_type, data);
        Ok(())
    }

    /// Checks a network target such as `localhost:9092`.
    ///
    /// # Errors
    /// Permission denied.
    pub fn check_network(&self, target: &str) -> Result<(), PluginError> {
        if self
            .manifest
            .permissions
            .network
            .iter()
            .any(|p| glob_match(p, target))
        {
            Ok(())
        } else {
            Err(self.deny(format!("network `{target}`")))
        }
    }

    /// Runs a one-off job under the host's supervisor, if `permissions.process`
    /// allows it. Since API 1.2.
    ///
    /// # Errors
    /// Permission denied, invalid spec or spawn failure.
    pub async fn run_job(&self, spec: JobSpec) -> Result<JobResult, PluginError> {
        self.check_process()?;
        self.services
            .run_job(&self.manifest.id, spec)
            .await
            .map_err(PluginError::Failed)
    }

    /// Stops one of this module's running jobs; the matching `run_job` call
    /// returns soon after. `false` when no job of that name is running.
    /// Since API 1.4.
    ///
    /// # Errors
    /// Permission denied or invalid name.
    pub async fn stop_job(&self, name: &str) -> Result<bool, PluginError> {
        self.check_process()?;
        self.services
            .stop_job(&self.manifest.id, name)
            .await
            .map_err(PluginError::Failed)
    }

    /// The newest `n` output lines of one of this module's jobs, so a long
    /// job can be followed while it runs. Since API 1.4.
    #[must_use]
    pub fn job_output(&self, name: &str, n: usize) -> Vec<String> {
        self.services.job_output(&self.manifest.id, name, n)
    }

    /// Starts a long-lived stdio service (a language server) under the
    /// host's supervisor, if `permissions.process` allows it. Since API 1.3.
    ///
    /// # Errors
    /// Permission denied, invalid spec, already running or spawn failure.
    pub async fn spawn_service(&self, spec: ServiceSpec) -> Result<ServiceIo, PluginError> {
        self.check_process()?;
        self.services
            .spawn_service(&self.manifest.id, spec)
            .await
            .map_err(PluginError::Failed)
    }

    /// Waits up to `wait_ms` for one of this module's services to exit,
    /// then stops it. Since API 1.3.
    ///
    /// # Errors
    /// Permission denied or unknown service.
    pub async fn stop_service(&self, name: &str, wait_ms: u64) -> Result<(), PluginError> {
        self.check_process()?;
        self.services
            .stop_service(&self.manifest.id, name, wait_ms)
            .await
            .map_err(PluginError::Failed)
    }

    /// Whether one of this module's services is alive. Since API 1.3.
    #[must_use]
    pub fn service_alive(&self, name: &str) -> bool {
        self.services.service_alive(&self.manifest.id, name)
    }

    /// How one of this module's services ended; `None` while it lives. Known
    /// a moment after its output closes. Since API 1.8.
    #[must_use]
    pub fn service_exit(&self, name: &str) -> Option<ServiceExit> {
        self.services.service_exit(&self.manifest.id, name)
    }

    /// The newest `n` stderr lines of one of this module's services.
    /// Since API 1.3.
    #[must_use]
    pub fn service_logs(&self, name: &str, n: usize) -> Vec<String> {
        self.services.service_logs(&self.manifest.id, name, n)
    }

    /// Runs another module's command, if `permissions.commands` allows it
    /// (a module may always run its own). It runs under the same agent as
    /// the current command, if any. Since API 1.5.
    ///
    /// # Errors
    /// Permission denied, unknown command, or the command's own error.
    pub async fn invoke(&self, command: &str, params: Value) -> Result<Value, PluginError> {
        self.check_command(command)?;
        self.services
            .invoke(&self.manifest.id, command, params, None)
            .await
    }

    /// Runs another module's command on behalf of an agent: what it records
    /// is attributed to `agent:<id>` with the correlation id. Since API 1.5.
    ///
    /// # Errors
    /// Invalid agent id, permission denied, unknown command, or the
    /// command's own error.
    pub async fn invoke_as(
        &self,
        attribution: &Attribution,
        command: &str,
        params: Value,
    ) -> Result<Value, PluginError> {
        if !attribution.is_valid() {
            return Err(PluginError::Failed(format!(
                "invalid agent id `{}`",
                attribution.agent
            )));
        }
        self.check_command(command)?;
        self.services
            .invoke(
                &self.manifest.id,
                command,
                params,
                Some(attribution.clone()),
            )
            .await
    }

    /// Checks permission to run a command of another module.
    ///
    /// # Errors
    /// Permission denied.
    pub fn check_command(&self, command: &str) -> Result<(), PluginError> {
        let own = self
            .manifest
            .contributes
            .commands
            .iter()
            .any(|c| c == command);
        if own
            || self
                .manifest
                .permissions
                .commands
                .iter()
                .any(|p| glob_match(p, command))
        {
            Ok(())
        } else {
            Err(self.deny(format!("run `{command}`")))
        }
    }

    /// Checks permission to start processes.
    ///
    /// # Errors
    /// Permission denied.
    pub fn check_process(&self) -> Result<(), PluginError> {
        if self.manifest.permissions.process {
            Ok(())
        } else {
            Err(self.deny("start processes".to_owned()))
        }
    }

    fn check_event(&self, event_type: &str) -> Result<(), PluginError> {
        if self
            .manifest
            .contributes
            .ledger_events
            .iter()
            .any(|p| glob_match(p, event_type))
        {
            Ok(())
        } else {
            Err(self.deny(format!("emit `{event_type}`")))
        }
    }

    /// Records a declared ledger event durably and waits until state has it.
    ///
    /// # Errors
    /// Permission denied or ledger failure.
    pub async fn record(
        &self,
        event_type: &str,
        ws: Option<String>,
        data: Value,
    ) -> Result<u64, PluginError> {
        self.check_event(event_type)?;
        self.services
            .record(&self.manifest.id, event_type, ws, data)
            .await
            .map_err(PluginError::Failed)
    }

    /// Read-only query against derived state.
    ///
    /// # Errors
    /// Write statements, SQL errors.
    pub async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Value>, PluginError> {
        self.services
            .query(sql, params)
            .await
            .map_err(PluginError::Failed)
    }

    /// Stores a secret, if `permissions.secrets` allows the key.
    ///
    /// # Errors
    /// Permission denied or backend failure.
    pub fn set_secret(&self, key: &str, value: Secret) -> Result<(), PluginError> {
        if !self
            .manifest
            .permissions
            .secrets
            .iter()
            .any(|p| glob_match(p, key))
        {
            return Err(self.deny(format!("secret `{key}`")));
        }
        self.services
            .set_secret(key, value)
            .map_err(PluginError::Failed)
    }

    /// Forgets a secret, if `permissions.secrets` allows the key.
    ///
    /// # Errors
    /// Permission denied or backend failure.
    pub fn delete_secret(&self, key: &str) -> Result<(), PluginError> {
        if !self
            .manifest
            .permissions
            .secrets
            .iter()
            .any(|p| glob_match(p, key))
        {
            return Err(self.deny(format!("secret `{key}`")));
        }
        self.services
            .delete_secret(key)
            .map_err(PluginError::Failed)
    }

    /// Whether org policy locks a setting.
    #[must_use]
    pub fn setting_locked(&self, key: &str) -> bool {
        self.services.setting_locked(key)
    }

    /// A host data directory (`repos`, `worktrees`, `cache`, since API 1.3
    /// `toolchains`, and since API 1.5 `settings`, which modules only read:
    /// org-managed files such as instruction files live there), and `history`
    /// for the versions of files. Since API 1.12 `memory`, for the notes that
    /// agents are told of.
    #[must_use]
    pub fn data_dir(&self, kind: &str) -> Option<std::path::PathBuf> {
        self.services.data_dir(kind)
    }

    /// Reads an effective setting.
    #[must_use]
    pub fn setting(&self, key: &str) -> Option<Value> {
        self.services.setting(key)
    }

    /// Changes a setting of the person. Only one that the manifest names, as
    /// `settings:<key>:write` in `fs`.
    ///
    /// # Errors
    /// [`PluginError::PermissionDenied`] when the manifest does not name it; otherwise what the host says.
    pub async fn set_setting(&self, key: &str, value: Value) -> Result<(), PluginError> {
        let may = format!("settings:{key}:write");
        if !self.manifest.permissions.fs.contains(&may) {
            return Err(PluginError::PermissionDenied {
                id: self.manifest.id.clone(),
                capability: may,
            });
        }
        self.services
            .set_setting(&self.manifest.id, key, value)
            .await
            .map_err(PluginError::Failed)
    }
}

/// A module. Built-in modules implement it directly; WASM and process
/// plugins are adapted to it by the host.
#[async_trait]
pub trait Module: Send + Sync {
    /// Metadata.
    fn manifest(&self) -> Manifest;

    /// Called once, lazily, before the first command or trigger.
    ///
    /// # Errors
    /// A failing activation disables the module.
    async fn activate(&self, _ctx: &ModuleContext) -> Result<(), PluginError> {
        Ok(())
    }

    /// Handles a contributed command.
    ///
    /// # Errors
    /// Module-defined.
    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        params: Value,
    ) -> Result<Value, PluginError>;

    /// Called on shutdown or disable.
    async fn deactivate(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_audience_is_all_kinds_or_single_accounts() {
        let to = |a: &[&str], p: &[&str]| Audience {
            agents: a.iter().map(|s| (*s).to_owned()).collect(),
            projects: p.iter().map(Into::into).collect(),
        };
        let shop = [std::path::PathBuf::from("/w/shop/api")];
        assert!(to(&[], &[]).reaches("work", "claude", &shop));
        assert!(to(&["kind:claude"], &["/w/shop"]).reaches("work", "claude", &shop));
        assert!(!to(&["kind:claude"], &[]).reaches("claude", "copilot", &shop));
        assert!(to(&["work"], &[]).reaches("work", "claude", &shop));
        assert!(!to(&["claude"], &[]).reaches("work", "claude", &shop));
        assert!(!to(&[], &["/w/sho"]).reaches("work", "claude", &shop));
        // Who is of no kind we know is none of them.
        assert!(!to(&["kind:"], &[]).reaches("outside", "", &shop));
    }

    #[test]
    fn manifest_parses_and_checks_compatibility() {
        let text = r#"
            [plugin]
            id = "com.example.db-client"
            version = "0.3.0"
            api = "^1.0"
            kind = "builtin"
            [activation]
            on = ["panel:db", "file:*.sql"]
            [permissions]
            secrets = ["db/*"]
            [contributes]
            commands = ["db.connect"]
            ledger_events = ["db.*"]
        "#;
        let m = Manifest::from_toml(text).unwrap();
        assert_eq!(m.contributes.commands, ["db.connect"]);
        let future = text.replace("^1.0", "^2.0");
        assert!(matches!(
            Manifest::from_toml(&future),
            Err(PluginError::Incompatible { .. })
        ));
        assert!(Manifest::from_toml(&text.replace("com.example.db-client", "Bad")).is_err());
    }

    #[test]
    fn agent_ids() {
        assert!(Attribution::new("git", Some("plan-1")).is_valid());
        assert!(Attribution::new("copilot.chat", None).is_valid());
        assert!(!Attribution::new("", None).is_valid());
        assert!(!Attribution::new("Bad Agent", None).is_valid());
        assert!(!Attribution::new(&"a".repeat(65), None).is_valid());
    }

    #[test]
    fn globbing() {
        assert!(glob_match("db/*", "db/prod"));
        assert!(!glob_match("db/*", "git/token"));
        assert!(glob_match("*", "anything"));
        assert!(glob_match("*.corp.example:5432", "pg.corp.example:5432"));
        assert!(glob_match("file:*.sql", "file:a/b.sql"));
        assert!(!glob_match("exact", "exactly"));
    }
}
