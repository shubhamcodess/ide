//! A supervised JSON-RPC process: the Copilot language server or an ACP
//! agent. The host's supervisor owns the process (process tree, memory cap,
//! stderr ring, orphan clean-up), so the resource governor sees it like any
//! other service; this module decides when it starts and stops.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use core_lsp::{Client, Framing, Handler};
use plugin_sdk::{ModuleContext, PluginError, ServiceSpec};
use serde_json::Value;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

pub(crate) fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// How long to wait for a stopping process before killing its tree.
const EXIT_WAIT_MS: u64 = 3_000;
const STDERR_LINES: usize = 500;

/// A command line: program and arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Command {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: std::collections::BTreeMap<String, String>,
}

impl Command {
    /// From a setting: a string (one program) or an array of strings.
    pub(crate) fn from_value(v: &Value) -> Option<Self> {
        let parts: Vec<String> = match v {
            Value::String(s) if !s.trim().is_empty() => vec![s.clone()],
            Value::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect(),
            _ => return None,
        };
        let (program, args) = parts.split_first()?;
        Some(Self {
            program: program.clone(),
            args: args.to_vec(),
            env: std::collections::BTreeMap::new(),
        })
    }
}

/// A running process and the client talking to it.
pub(crate) struct Peer {
    pub(crate) service: String,
    pub(crate) client: Client,
    pub(crate) pid: Option<u32>,
    pub(crate) started_at: Instant,
    last_used: Mutex<Instant>,
    /// Requests that must not be cut by the idle reaper (a running turn).
    busy: std::sync::atomic::AtomicUsize,
}

impl Peer {
    /// Starts the process under the host supervisor and connects a client.
    pub(crate) async fn start(
        ctx: &ModuleContext,
        service: &str,
        cmd: &Command,
        memory_bytes: Option<u64>,
        framing: Framing,
        handler: Arc<dyn Handler>,
    ) -> Result<Self, PluginError> {
        let spec = ServiceSpec {
            name: service.to_owned(),
            program: cmd.program.clone().into(),
            args: cmd.args.clone(),
            cwd: None,
            env: cmd.env.clone(),
            memory_bytes,
            log_lines: STDERR_LINES,
        };
        let io = ctx.spawn_service(spec).await.map_err(|e| {
            fail(format!(
                "cannot start `{}` ({e}); install it or set its command in settings",
                cmd.program
            ))
        })?;
        let client = Client::start_framed(io.stdout, io.stdin, handler, framing);
        Ok(Self {
            service: service.to_owned(),
            client,
            pid: io.pid,
            started_at: Instant::now(),
            last_used: Mutex::new(Instant::now()),
            busy: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    pub(crate) fn touch(&self) {
        *lock(&self.last_used) = Instant::now();
    }

    /// A turn is running.
    pub(crate) fn at_work(&self) -> bool {
        self.busy.load(std::sync::atomic::Ordering::Relaxed) > 0
    }

    pub(crate) fn idle(&self) -> Duration {
        if self.at_work() {
            return Duration::ZERO;
        }
        lock(&self.last_used).elapsed()
    }

    /// Marks a long request; the reaper leaves the process alone until the
    /// returned guard drops.
    pub(crate) fn busy(self: &Arc<Self>) -> Busy {
        self.busy.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.touch();
        Busy(Arc::clone(self))
    }

    pub(crate) fn alive(&self, ctx: &ModuleContext) -> bool {
        !self.client.is_closed() && ctx.service_alive(&self.service)
    }

    /// The newest stderr lines, for error messages.
    pub(crate) fn logs(&self, ctx: &ModuleContext, n: usize) -> Vec<String> {
        ctx.service_logs(&self.service, n)
    }

    /// Asks politely with `shutdown` when `polite`, then makes sure the
    /// process tree is gone.
    pub(crate) async fn stop(&self, ctx: &ModuleContext, polite: bool) {
        if polite && !self.client.is_closed() {
            let _ = self
                .client
                .request("shutdown", Value::Null, Duration::from_secs(3))
                .await;
            let _ = self.client.notify("exit", Value::Null);
        }
        if let Err(e) = ctx.stop_service(&self.service, EXIT_WAIT_MS).await {
            tracing::warn!(service = %self.service, error = %e, "AI process did not stop cleanly");
        }
    }
}

/// See [`Peer::busy`].
pub(crate) struct Busy(Arc<Peer>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0
            .busy
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        self.0.touch();
    }
}
