//! What a supervised process is and what state it is in.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// What to do with a process that has been idle (no [`touch`]) for a while.
///
/// [`touch`]: crate::Supervisor::touch
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
pub enum IdlePolicy {
    /// Never act on idleness (for example a JVM service the user started).
    Keep,
    /// Stop after `after` of inactivity (LSPs, build daemons, agents).
    Stop {
        /// Idle time before stopping.
        #[serde(with = "duration_ms")]
        after: Duration,
    },
    /// Freeze (pause) after `after`; resumed by the next touch. On platforms
    /// without freeze support this falls back to `Stop` (rule D4).
    Freeze {
        /// Idle time before freezing.
        #[serde(with = "duration_ms")]
        after: Duration,
    },
}

/// What to do when a process exits on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
pub enum RestartPolicy {
    /// Leave it stopped / crashed.
    Never,
    /// Restart after a failure (non-zero exit or signal), with exponential
    /// backoff starting at `backoff`, at most `max_restarts` times in a row.
    OnFailure {
        /// Maximum consecutive restarts.
        max_restarts: u32,
        /// First backoff delay; doubles each time.
        #[serde(with = "duration_ms")]
        backoff: Duration,
    },
}

/// How the process's standard streams are wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StdioMode {
    /// stdin is closed; stdout and stderr go to the log ring and spill file.
    #[default]
    Logged,
    /// stdin and stdout are handed to the owner (language servers and other
    /// stdio protocols); stderr still goes to the logs. Use
    /// [`Supervisor::start_attached`](crate::Supervisor::start_attached).
    Attached,
}

/// Resource limits. Enforcement per platform is described in ADR-0005.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Limits {
    /// Memory cap in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
}

/// Everything needed to launch and govern one process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessSpec {
    /// Unique id, `[A-Za-z0-9._-]`, for example `lsp-java.payment-router`.
    pub id: String,
    /// Process type, for example `lsp`, `jvm-service`, `build-daemon`.
    pub kind: String,
    /// Executable.
    pub program: PathBuf,
    /// Arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory.
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// Extra environment variables.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Start from an empty environment instead of inheriting the daemon's.
    #[serde(default)]
    pub clear_env: bool,
    /// Resource limits.
    #[serde(default)]
    pub limits: Limits,
    /// Idle behaviour.
    #[serde(default = "default_idle")]
    pub idle: IdlePolicy,
    /// Restart behaviour.
    #[serde(default = "default_restart")]
    pub restart: RestartPolicy,
    /// Log lines kept in memory.
    #[serde(default = "default_ring")]
    pub log_ring_lines: usize,
    /// Time between the polite stop signal and the forced kill.
    #[serde(default = "default_grace", with = "duration_ms")]
    pub stop_grace: Duration,
    /// Standard stream wiring.
    #[serde(default)]
    pub stdio: StdioMode,
}

fn default_idle() -> IdlePolicy {
    IdlePolicy::Keep
}
fn default_restart() -> RestartPolicy {
    RestartPolicy::Never
}
fn default_ring() -> usize {
    2_000
}
fn default_grace() -> Duration {
    Duration::from_secs(5)
}

impl ProcessSpec {
    /// A spec with defaults: keep when idle, never restart, 2000 log lines,
    /// 5 s stop grace, no limits.
    #[must_use]
    pub fn new(id: &str, kind: &str, program: impl Into<PathBuf>) -> Self {
        Self {
            id: id.to_owned(),
            kind: kind.to_owned(),
            program: program.into(),
            args: Vec::new(),
            cwd: None,
            env: BTreeMap::new(),
            clear_env: false,
            limits: Limits::default(),
            idle: default_idle(),
            restart: default_restart(),
            log_ring_lines: default_ring(),
            stop_grace: default_grace(),
            stdio: StdioMode::Logged,
        }
    }

    /// Adds arguments.
    #[must_use]
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= 96
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            && !self.id.starts_with('.');
        if !id_ok {
            return Err(format!(
                "process id `{}` must be 1-96 chars of [A-Za-z0-9._-]",
                self.id
            ));
        }
        if self.program.as_os_str().is_empty() {
            return Err("program is empty".to_owned());
        }
        if self.stdio == StdioMode::Attached && self.restart != RestartPolicy::Never {
            // A restarted process would get new pipes nobody holds.
            return Err("attached processes cannot restart automatically".to_owned());
        }
        if self.log_ring_lines == 0 {
            return Err("log_ring_lines must be at least 1".to_owned());
        }
        Ok(())
    }
}

/// Lifecycle states (northstar §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessState {
    /// Known but never started.
    Defined,
    /// Launching.
    Starting,
    /// Running.
    Running,
    /// Paused by the idle policy.
    Frozen,
    /// Stop requested, waiting for exit.
    Stopping,
    /// Exited after a stop request or cleanly on its own.
    Stopped,
    /// Exited unexpectedly with a failure.
    Crashed,
}

impl ProcessState {
    /// Whether the process is gone.
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Stopped | Self::Crashed)
    }
}

/// How a process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitInfo {
    /// Exit code, if it exited normally.
    pub code: Option<i32>,
    /// Terminating signal (Unix), if any.
    pub signal: Option<i32>,
}

impl ExitInfo {
    pub(crate) fn success(self) -> bool {
        self.code == Some(0)
    }
}

/// Public snapshot of a supervised process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessInfo {
    /// Id.
    pub id: String,
    /// Process type.
    pub kind: String,
    /// Current state.
    pub state: ProcessState,
    /// OS pid of the current/last leader process.
    pub pid: Option<u32>,
    /// Consecutive automatic restarts.
    pub restarts: u32,
    /// Milliseconds since the last activity.
    pub idle_ms: u64,
    /// Milliseconds since it started, while it runs.
    pub running_ms: Option<u64>,
    /// The folder it works in.
    pub cwd: Option<std::path::PathBuf>,
    /// How the last run ended.
    pub last_exit: Option<ExitInfo>,
}

pub(crate) mod duration_ms {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        Ok(Duration::from_millis(u64::deserialize(d)?))
    }
}
