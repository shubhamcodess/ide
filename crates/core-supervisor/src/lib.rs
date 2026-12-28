//! The process supervisor (northstar §7): the one owner of every child
//! process — language servers, JVM services, build daemons, brokers, agents.
//!
//! * Launch with explicit command, cwd, environment and limits.
//! * Each process runs in its own process group (Unix) or Job Object
//!   (Windows) so the whole tree is stopped together.
//! * stdout/stderr go to a bounded ring buffer and a rotating spill file.
//! * Idle policies: keep / stop / freeze after a timeout (rule L2).
//! * Restart with exponential backoff on failure.
//! * PID files let the next daemon kill trees orphaned by a crash.
//! * Every state transition is emitted through the [`EventSink`].

mod logs;
mod registry;
mod spec;
mod sys;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use core_events::{Emitted, EventSink};
pub use logs::{LogLine, LogRing, MAX_LINE_BYTES, Stream};
use registry::{PidRecord, PidRegistry};
use serde_json::json;
pub use spec::{
    ExitInfo, IdlePolicy, Limits, ProcessInfo, ProcessSpec, ProcessState, RestartPolicy, StdioMode,
};
#[cfg(unix)]
pub use sys::process_group_alive;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

/// Errors raised by the supervisor.
#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    /// The spec is not acceptable.
    #[error("invalid process spec: {0}")]
    InvalidSpec(String),
    /// A process with this id is still alive.
    #[error("process `{0}` is already running")]
    AlreadyRunning(String),
    /// The app ends; nothing is started any more.
    #[error("process `{0}` was not started: the app is closing")]
    Closing(String),
    /// No such process.
    #[error("no process `{0}`")]
    NotFound(String),
    /// The OS refused to start the process.
    #[error("could not start process `{id}`: {source}")]
    Spawn {
        /// Process id.
        id: String,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// File-system failure (pid files, log directory).
    #[error("supervisor I/O error at {path}: {source}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The process did not exit in time even after a forced kill.
    #[error("process `{0}` did not exit after being killed")]
    StopTimeout(String),
}

/// Supervisor configuration.
#[derive(Debug, Clone)]
pub struct SupervisorConfig {
    /// Directory for PID files (`<root>/run/procs`).
    pub pid_dir: PathBuf,
    /// Directory for log spill files (`<root>/logs/procs`).
    pub log_dir: PathBuf,
    /// Spill file size before rotation.
    pub log_spill_max_bytes: u64,
    /// How often the idle reaper runs.
    pub idle_tick: Duration,
}

impl SupervisorConfig {
    /// Defaults rooted at the given data directories.
    #[must_use]
    pub fn new(pid_dir: PathBuf, log_dir: PathBuf) -> Self {
        Self {
            pid_dir,
            log_dir,
            log_spill_max_bytes: 4 * 1024 * 1024,
            idle_tick: Duration::from_secs(5),
        }
    }
}

/// The pipes of a process started with [`StdioMode::Attached`].
#[derive(Debug)]
pub struct AttachedStdio {
    /// Write end of the process's stdin.
    pub stdin: tokio::process::ChildStdin,
    /// Read end of the process's stdout.
    pub stdout: tokio::process::ChildStdout,
}

/// Result of [`Supervisor::reap_orphans`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrphanReport {
    /// Ids whose leftover process trees were killed.
    pub killed: Vec<String>,
    /// Ids whose records were stale (process already gone or pid reused).
    pub stale: Vec<String>,
}

struct Runtime {
    state: ProcessState,
    pid: Option<u32>,
    restarts: u32,
    last_activity: Instant,
    started: Option<Instant>,
    stop_requested: bool,
    last_exit: Option<ExitInfo>,
    kill_tx: Option<oneshot::Sender<()>>,
    platform: sys::PlatformHandle,
    attached: Option<AttachedStdio>,
}

struct Entry {
    spec: ProcessSpec,
    ring: Arc<LogRing>,
    spill: mpsc::UnboundedSender<LogLine>,
    rt: Mutex<Runtime>,
    state_tx: watch::Sender<ProcessState>,
}

impl Entry {
    fn rt(&self) -> MutexGuard<'_, Runtime> {
        self.rt.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Inner {
    config: SupervisorConfig,
    sink: Arc<dyn EventSink>,
    registry: PidRegistry,
    procs: Mutex<HashMap<String, Arc<Entry>>>,
    /// Set under the lock of `procs`, so that nothing starts behind
    /// [`Supervisor::stop_all`] and outlives it.
    closing: AtomicBool,
}

/// Handle to the supervisor. Cheap to clone.
#[derive(Clone)]
pub struct Supervisor {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Supervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Supervisor")
            .field("config", &self.inner.config)
            .finish_non_exhaustive()
    }
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

impl Supervisor {
    /// Creates the supervisor. Call [`Self::reap_orphans`] before starting
    /// anything when a previous daemon may have crashed.
    ///
    /// # Errors
    /// Directory creation failures.
    pub fn new(
        config: SupervisorConfig,
        sink: Arc<dyn EventSink>,
    ) -> Result<Self, SupervisorError> {
        std::fs::create_dir_all(&config.log_dir).map_err(|source| SupervisorError::Io {
            path: config.log_dir.clone(),
            source,
        })?;
        let registry = PidRegistry::open(config.pid_dir.clone())?;
        Ok(Self {
            inner: Arc::new(Inner {
                config,
                sink,
                registry,
                procs: Mutex::new(HashMap::new()),
                closing: AtomicBool::new(false),
            }),
        })
    }

    fn procs(&self) -> MutexGuard<'_, HashMap<String, Arc<Entry>>> {
        self.inner
            .procs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Kills process trees left behind by a previous daemon that died without
    /// cleaning up, and removes their PID files.
    #[must_use]
    pub fn reap_orphans(&self) -> OrphanReport {
        let me = std::process::id();
        let live: Vec<String> = self.procs().keys().cloned().collect();
        let mut report = OrphanReport::default();
        for record in self.inner.registry.list() {
            if record.owner_pid == me && live.contains(&record.id) {
                continue;
            }
            if sys::reap_group(record.pgid, record.start_marker) {
                tracing::warn!(id = %record.id, pid = record.pid, "killed orphaned process tree");
                self.inner.sink.emit(Emitted::durable(
                    "process",
                    "process.orphan_reaped",
                    json!({ "id": record.id, "kind": record.kind, "pid": record.pid }),
                ));
                report.killed.push(record.id.clone());
            } else {
                report.stale.push(record.id.clone());
            }
            self.inner.registry.remove(&record.id);
        }
        report
    }

    /// Starts a process.
    ///
    /// # Errors
    /// Invalid spec, id already running, or spawn failure.
    pub async fn start(&self, spec: ProcessSpec) -> Result<ProcessInfo, SupervisorError> {
        spec.validate().map_err(SupervisorError::InvalidSpec)?;
        let entry = {
            let mut procs = self.procs();
            if self.inner.closing.load(Ordering::Acquire) {
                return Err(SupervisorError::Closing(spec.id));
            }
            if let Some(existing) = procs.get(&spec.id)
                && !existing.rt().state.is_terminal()
            {
                return Err(SupervisorError::AlreadyRunning(spec.id));
            }
            let spill_path = self.inner.config.log_dir.join(format!("{}.log", spec.id));
            let (state_tx, _) = watch::channel(ProcessState::Defined);
            let entry = Arc::new(Entry {
                ring: Arc::new(LogRing::new(spec.log_ring_lines)),
                spill: logs::spawn_spill_writer(spill_path, self.inner.config.log_spill_max_bytes),
                rt: Mutex::new(Runtime {
                    state: ProcessState::Defined,
                    pid: None,
                    restarts: 0,
                    last_activity: Instant::now(),
                    started: None,
                    stop_requested: false,
                    last_exit: None,
                    kill_tx: None,
                    #[allow(clippy::default_constructed_unit_structs)] // not a unit struct on Windows
                    platform: sys::PlatformHandle::default(),
                    attached: None,
                }),
                state_tx,
                spec,
            });
            procs.insert(entry.spec.id.clone(), Arc::clone(&entry));
            entry
        };
        launch(Arc::clone(&self.inner), Arc::clone(&entry)).await?;
        Ok(info_of(&entry))
    }

    /// Starts a process whose stdin/stdout belong to the caller (language
    /// servers). stderr is still captured in the logs. Attached processes
    /// never restart on their own; the owner decides.
    ///
    /// # Errors
    /// As [`Self::start`].
    pub async fn start_attached(
        &self,
        mut spec: ProcessSpec,
    ) -> Result<(ProcessInfo, AttachedStdio), SupervisorError> {
        spec.stdio = StdioMode::Attached;
        let id = spec.id.clone();
        let info = self.start(spec).await?;
        let pipes =
            self.entry(&id)?
                .rt()
                .attached
                .take()
                .ok_or_else(|| SupervisorError::Spawn {
                    id: id.clone(),
                    source: std::io::Error::other("process pipes were not available"),
                })?;
        Ok((info, pipes))
    }

    /// Stops a process tree: polite signal, then a forced kill after the
    /// spec's grace period. Returns once the process has exited.
    ///
    /// # Errors
    /// Unknown id, or the tree survived the forced kill.
    pub async fn stop(&self, id: &str) -> Result<ProcessInfo, SupervisorError> {
        let entry = self.entry(id)?;
        let mut state_rx = entry.state_tx.subscribe();
        {
            let mut rt = entry.rt();
            rt.stop_requested = true;
            if rt.state.is_terminal() {
                return Ok(info_of_locked(&entry, &rt));
            }
            let pid = rt.pid;
            if rt.state == ProcessState::Frozen
                && let Some(pid) = pid
            {
                sys::resume_group(pid);
            }
            set_state(
                &self.inner,
                &entry,
                &mut rt,
                ProcessState::Stopping,
                json!({}),
            );
            if let Some(pid) = pid {
                sys::terminate_group(pid, &mut rt.platform);
            }
        }
        let grace = entry.spec.stop_grace;
        if tokio::time::timeout(grace, wait_terminal(&mut state_rx))
            .await
            .is_err()
        {
            tracing::warn!(id, "process ignored stop request; killing");
            {
                let mut rt = entry.rt();
                if let Some(pid) = rt.pid {
                    sys::kill_group(pid, &mut rt.platform);
                }
                if let Some(tx) = rt.kill_tx.take() {
                    let _ = tx.send(());
                }
            }
            if tokio::time::timeout(Duration::from_secs(5), wait_terminal(&mut state_rx))
                .await
                .is_err()
            {
                return Err(SupervisorError::StopTimeout(id.to_owned()));
            }
        }
        Ok(info_of(&entry))
    }

    /// Stops every live process concurrently and starts none after it (daemon
    /// shutdown).
    pub async fn stop_all(&self) {
        let ids: Vec<String> = {
            let procs = self.procs();
            self.inner.closing.store(true, Ordering::Release);
            procs
                .iter()
                .filter(|(_, e)| !e.rt().state.is_terminal())
                .map(|(id, _)| id.clone())
                .collect()
        };
        let mut tasks = tokio::task::JoinSet::new();
        for id in ids {
            let me = self.clone();
            tasks.spawn(async move { me.stop(&id).await });
        }
        while let Some(res) = tasks.join_next().await {
            if let Ok(Err(e)) = res {
                tracing::error!(error = %e, "stop during shutdown failed");
            }
        }
    }

    /// Records activity for a process (resets its idle timer) and resumes it
    /// if it was frozen.
    ///
    /// # Errors
    /// Unknown id.
    pub fn touch(&self, id: &str) -> Result<ProcessInfo, SupervisorError> {
        let entry = self.entry(id)?;
        let mut rt = entry.rt();
        rt.last_activity = Instant::now();
        if rt.state == ProcessState::Frozen
            && let Some(pid) = rt.pid
            && sys::resume_group(pid)
        {
            set_state(
                &self.inner,
                &entry,
                &mut rt,
                ProcessState::Running,
                json!({ "reason": "activity" }),
            );
        }
        Ok(info_of_locked(&entry, &rt))
    }

    /// Applies idle policies once. Called periodically by
    /// [`Self::spawn_idle_reaper`]; public for tests and on-demand use.
    pub async fn tick_idle(&self) {
        let entries: Vec<Arc<Entry>> = self.procs().values().cloned().collect();
        for entry in entries {
            let action = {
                let rt = entry.rt();
                let idle = rt.last_activity.elapsed();
                match (entry.spec.idle, rt.state) {
                    (IdlePolicy::Stop { after }, ProcessState::Running) if idle >= after => {
                        Some(false)
                    }
                    (IdlePolicy::Freeze { after }, ProcessState::Running) if idle >= after => {
                        Some(true)
                    }
                    _ => None,
                }
            };
            match action {
                Some(true) if sys::FREEZE_SUPPORTED => {
                    let mut rt = entry.rt();
                    if let Some(pid) = rt.pid
                        && sys::freeze_group(pid)
                    {
                        set_state(
                            &self.inner,
                            &entry,
                            &mut rt,
                            ProcessState::Frozen,
                            json!({ "reason": "idle" }),
                        );
                    }
                }
                Some(_) => {
                    tracing::info!(id = %entry.spec.id, "stopping idle process");
                    if let Err(e) = self.stop(&entry.spec.id).await {
                        tracing::warn!(id = %entry.spec.id, error = %e, "idle stop failed");
                    }
                }
                None => {}
            }
        }
    }

    /// Runs [`Self::tick_idle`] every `idle_tick` until the returned handle
    /// is aborted.
    #[must_use]
    pub fn spawn_idle_reaper(&self) -> tokio::task::JoinHandle<()> {
        let me = self.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(me.inner.config.idle_tick);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                every.tick().await;
                me.tick_idle().await;
            }
        })
    }

    /// All known processes.
    #[must_use]
    pub fn list(&self) -> Vec<ProcessInfo> {
        let mut out: Vec<ProcessInfo> = self.procs().values().map(|e| info_of(e)).collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// One process.
    ///
    /// # Errors
    /// Unknown id.
    pub fn info(&self, id: &str) -> Result<ProcessInfo, SupervisorError> {
        let entry = self.entry(id)?;
        Ok(info_of(&entry))
    }

    /// The newest `n` captured log lines of a process.
    ///
    /// # Errors
    /// Unknown id.
    pub fn logs(&self, id: &str, n: usize) -> Result<Vec<LogLine>, SupervisorError> {
        Ok(self.entry(id)?.ring.tail(n))
    }

    /// Waits until the process reaches a terminal state or `timeout` passes.
    ///
    /// # Errors
    /// Unknown id.
    pub async fn wait_exit(
        &self,
        id: &str,
        timeout: Duration,
    ) -> Result<ProcessInfo, SupervisorError> {
        let entry = self.entry(id)?;
        let mut rx = entry.state_tx.subscribe();
        let _ = tokio::time::timeout(timeout, wait_terminal(&mut rx)).await;
        Ok(info_of(&entry))
    }

    fn entry(&self, id: &str) -> Result<Arc<Entry>, SupervisorError> {
        self.procs()
            .get(id)
            .cloned()
            .ok_or_else(|| SupervisorError::NotFound(id.to_owned()))
    }
}

async fn wait_terminal(rx: &mut watch::Receiver<ProcessState>) {
    let _ = rx.wait_for(|s| s.is_terminal()).await;
}

fn info_of(entry: &Entry) -> ProcessInfo {
    let rt = entry.rt();
    info_of_locked(entry, &rt)
}

fn info_of_locked(entry: &Entry, rt: &Runtime) -> ProcessInfo {
    ProcessInfo {
        id: entry.spec.id.clone(),
        kind: entry.spec.kind.clone(),
        state: rt.state,
        pid: rt.pid,
        restarts: rt.restarts,
        idle_ms: u64::try_from(rt.last_activity.elapsed().as_millis()).unwrap_or(u64::MAX),
        running_ms: rt
            .started
            .filter(|_| !rt.state.is_terminal())
            .map(|t| u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)),
        cwd: entry.spec.cwd.clone(),
        last_exit: rt.last_exit,
    }
}

fn set_state(
    inner: &Inner,
    entry: &Entry,
    rt: &mut Runtime,
    to: ProcessState,
    extra: serde_json::Value,
) {
    let from = rt.state;
    if from == to {
        return;
    }
    rt.state = to;
    entry.state_tx.send_replace(to);
    tracing::debug!(id = %entry.spec.id, ?from, ?to, "process state");
    inner.sink.emit(Emitted::durable(
        "process",
        "process.state_changed",
        json!({
            "id": entry.spec.id,
            "kind": entry.spec.kind,
            "from": from,
            "to": to,
            "pid": rt.pid,
            "exit": rt.last_exit,
            "restarts": rt.restarts,
            "detail": extra,
        }),
    ));
}

/// Spawns the process for `entry` and its monitor task. Boxed because the
/// monitor may call it again to restart.
fn launch(inner: Arc<Inner>, entry: Arc<Entry>) -> BoxFuture<Result<(), SupervisorError>> {
    Box::pin(async move {
        let spec = &entry.spec;
        let mut cmd = tokio::process::Command::new(&spec.program);
        let attached = spec.stdio == StdioMode::Attached;
        cmd.args(&spec.args)
            .stdin(if attached {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(false);
        if let Some(cwd) = &spec.cwd {
            cmd.current_dir(cwd);
        }
        if spec.clear_env {
            cmd.env_clear();
        }
        cmd.envs(&spec.env);
        sys::configure(&mut cmd, spec);

        {
            let mut rt = entry.rt();
            rt.stop_requested = false;
            set_state(&inner, &entry, &mut rt, ProcessState::Starting, json!({}));
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(source) => {
                let mut rt = entry.rt();
                rt.last_exit = None;
                set_state(
                    &inner,
                    &entry,
                    &mut rt,
                    ProcessState::Crashed,
                    json!({ "error": source.to_string() }),
                );
                return Err(SupervisorError::Spawn {
                    id: spec.id.clone(),
                    source,
                });
            }
        };
        let pid = child.id().unwrap_or(0);
        let platform = match sys::attach(&child, spec) {
            Ok(h) => h,
            Err(source) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                let mut rt = entry.rt();
                set_state(
                    &inner,
                    &entry,
                    &mut rt,
                    ProcessState::Crashed,
                    json!({ "error": source.to_string() }),
                );
                return Err(SupervisorError::Spawn {
                    id: spec.id.clone(),
                    source,
                });
            }
        };
        let record = PidRecord {
            id: spec.id.clone(),
            kind: spec.kind.clone(),
            pid,
            pgid: pid,
            owner_pid: std::process::id(),
            start_marker: sys::start_marker(pid),
        };
        if let Err(e) = inner.registry.write(&record) {
            tracing::warn!(error = %e, "pid file not written; orphan cleanup may miss this process");
        }
        let mut pipes = None;
        let mut pumps = Vec::new();
        if attached {
            if let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) {
                pipes = Some(AttachedStdio { stdin, stdout });
            }
        } else if let Some(out) = child.stdout.take() {
            pumps.push(pump(out, Stream::Stdout, Arc::clone(&entry)));
        }
        if let Some(err) = child.stderr.take() {
            pumps.push(pump(err, Stream::Stderr, Arc::clone(&entry)));
        }
        let (kill_tx, kill_rx) = oneshot::channel();
        {
            let mut rt = entry.rt();
            rt.pid = Some(pid);
            rt.platform = platform;
            rt.kill_tx = Some(kill_tx);
            rt.attached = pipes;
            rt.last_activity = Instant::now();
            rt.started = Some(Instant::now());
            set_state(&inner, &entry, &mut rt, ProcessState::Running, json!({}));
        }
        tokio::spawn(monitor(inner, entry, child, kill_rx, pid, pumps));
        Ok(())
    })
}

fn pump<R>(reader: R, stream: Stream, entry: Arc<Entry>) -> tokio::task::JoinHandle<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(text)) => {
                    let line = entry.ring.push(stream, text);
                    let _ = entry.spill.send(line);
                }
                Ok(None) => break,
                Err(e) => {
                    // Non-UTF-8 output: keep going with a marker line.
                    entry.ring.push(stream, format!("<unreadable output: {e}>"));
                }
            }
        }
    })
}

/// How long the last lines of a program that ended may take to be read. Longer
/// only when something it left behind still holds its output.
const LAST_LINES: Duration = Duration::from_millis(500);

async fn monitor(
    inner: Arc<Inner>,
    entry: Arc<Entry>,
    mut child: tokio::process::Child,
    kill_rx: oneshot::Receiver<()>,
    pid: u32,
    pumps: Vec<tokio::task::JoinHandle<()>>,
) {
    let status = tokio::select! {
        status = child.wait() => status,
        _ = kill_rx => {
            let _ = child.start_kill();
            child.wait().await
        }
    };
    let exit = match status {
        Ok(s) => sys::exit_info(s),
        Err(e) => {
            tracing::error!(id = %entry.spec.id, error = %e, "waiting for process failed");
            ExitInfo {
                code: None,
                signal: None,
            }
        }
    };

    // The leader is gone; make sure nothing else from its tree survives.
    sys::kill_group(pid, &mut entry.rt().platform);
    // Whoever waits for the end reads the output next: it has to be whole.
    let _ = tokio::time::timeout(LAST_LINES, async {
        for p in pumps {
            let _ = p.await;
        }
    })
    .await;

    let restart_after = {
        let mut rt = entry.rt();
        rt.kill_tx = None;
        rt.last_exit = Some(exit);
        inner.registry.remove(&entry.spec.id);
        let failed = !rt.stop_requested && !exit.success();
        let to = if failed {
            ProcessState::Crashed
        } else {
            ProcessState::Stopped
        };
        set_state(&inner, &entry, &mut rt, to, json!({}));
        match entry.spec.restart {
            RestartPolicy::OnFailure {
                max_restarts,
                backoff,
            } if failed && rt.restarts < max_restarts => {
                rt.restarts += 1;
                let factor = 2_u32.saturating_pow(rt.restarts - 1);
                Some(backoff.saturating_mul(factor))
            }
            _ => None,
        }
    };

    if let Some(delay) = restart_after {
        tracing::info!(id = %entry.spec.id, ?delay, "restarting after failure");
        tokio::time::sleep(delay).await;
        if entry.rt().stop_requested {
            return;
        }
        if let Err(e) = launch(inner, Arc::clone(&entry)).await {
            tracing::error!(id = %entry.spec.id, error = %e, "restart failed");
        }
    }
}
