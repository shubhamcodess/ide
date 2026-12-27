//! Built-in module for terminals (northstar §12).
//!
//! Nothing runs until the first `terminal.open`. Each terminal is a
//! pseudo-terminal (ConPTY on Windows) running the user's shell or a given
//! program in a worktree. Output goes to a bounded buffer (1 MiB) with
//! absolute offsets; clients long-poll `terminal.read` with the offset
//! they have, so a client that reconnects sees what it missed.
//!
//! Commands: `terminal.open {cwd, program?, args?, env?, cols?, rows?,
//! title?}`, `terminal.write {id, data}`, `terminal.resize {id, cols,
//! rows}`, `terminal.read {id, since, wait_ms?}`, `terminal.list`,
//! `terminal.close {id}`, `terminal.stop {id}` (ends what runs in it; its
//! output stays), `terminal.go {id, path}` (moves a waiting shell to a
//! folder; types the quoted path where something else is running),
//! `terminal.run {id, text}` (a command, typed into a shell that waits, with
//! Enter; answers with the offset its output starts at) and `terminal.said
//! {id, from?, wait_ms?}` (output as plain text, once the shell waits again).
//!
//! Closing a terminal (or the daemon) ends the shell and its children:
//! the pseudo-terminal hang-up reaches the whole session.

mod buffer;
mod names;
mod plain;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "terminal.open",
    "terminal.write",
    "terminal.resize",
    "terminal.read",
    "terminal.list",
    "terminal.close",
    "terminal.go",
    "terminal.find",
    "terminal.where",
    "terminal.names",
    "terminal.run",
    "terminal.said",
    "terminal.stop",
];

const BUFFER: usize = 1024 * 1024;
const MAX_READ: usize = 256 * 1024;
const MAX_WAIT: Duration = Duration::from_secs(10);
/// What is stopped may take this long to end by itself.
#[cfg(unix)]
const GRACE: Duration = Duration::from_secs(4);
/// Longest wait for a new shell to take commands.
const START: Duration = Duration::from_secs(10);
/// Longest wait for a command to end.
const MOST_WAIT: Duration = Duration::from_secs(120);
/// Something may have been installed since.
const NAMES_LAST: Duration = Duration::from_secs(300);
/// Most terminals open at once.
const MAX_TERMINALS: usize = 64;

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

#[derive(Debug, Deserialize)]
struct OpenParams {
    cwd: PathBuf,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default = "cols")]
    cols: u16,
    #[serde(default = "rows")]
    rows: u16,
    #[serde(default)]
    title: Option<String>,
}

fn cols() -> u16 {
    120
}

fn rows() -> u16 {
    30
}

#[derive(Debug, Deserialize)]
struct IdParam {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct WriteParams {
    id: u64,
    data: String,
}

#[derive(Debug, Deserialize)]
struct ResizeParams {
    id: u64,
    cols: u16,
    rows: u16,
}

#[derive(Debug, Deserialize)]
struct ReadParams {
    id: u64,
    #[serde(default)]
    since: u64,
    #[serde(default)]
    wait_ms: u64,
}

#[derive(Debug, Deserialize)]
struct RunParams {
    id: u64,
    text: String,
}

#[derive(Debug, Deserialize)]
struct SaidParams {
    id: u64,
    /// From this offset on; all that is kept when not given.
    #[serde(default)]
    from: u64,
    /// How long to wait for the shell to take commands again.
    #[serde(default)]
    wait_ms: u64,
}

#[derive(Debug, Deserialize)]
struct GoParams {
    id: u64,
    path: PathBuf,
}

/// A path as one word for a POSIX shell. A control character would act as a
/// key press in a terminal, so a path with one is refused.
#[cfg(target_os = "linux")]
fn folder_of(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// macOS tells it only through `lsof`, which is part of the system.
#[cfg(target_os = "macos")]
fn folder_of(pid: u32) -> Option<PathBuf> {
    let out = std::process::Command::new("/usr/sbin/lsof")
        .args(["-a", "-w", "-d", "cwd", "-Fn", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix('n').map(PathBuf::from))
}

/// Windows does not tell the folder of another program.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn folder_of(_pid: u32) -> Option<PathBuf> {
    None
}

/// A path that a program printed.
#[derive(Debug, Clone, Deserialize)]
struct FindParams {
    #[serde(default)]
    id: Option<u64>,
    /// The workspace's folder: nothing outside it is found.
    root: PathBuf,
    path: String,
}

/// The file a printed path means, relative to the workspace: as it stands, or
/// from the terminal's folder and the ones above it up to the workspace's.
fn find(f: &FindParams, from: Option<&Path>) -> Option<String> {
    let root = f.root.canonicalize().ok()?;
    let inside = |p: PathBuf| {
        let p = p.canonicalize().ok().filter(|p| p.is_file())?;
        let rel = p.strip_prefix(&root).ok()?;
        Some(rel.to_string_lossy().replace('\\', "/"))
    };
    let path = Path::new(&f.path);
    if path.is_absolute() {
        return inside(path.to_path_buf());
    }
    from.unwrap_or(&f.root)
        .ancestors()
        .take(12)
        .find_map(|dir| inside(dir.join(path)))
}

fn quoted(path: &str) -> R<String> {
    if path.chars().any(char::is_control) {
        return Err(fail("this path has control characters and is not typed"));
    }
    if cfg!(windows) {
        return if path.contains(['"', '%', '`', '$']) {
            Err(fail("this path cannot be quoted safely"))
        } else {
            Ok(format!("\"{path}\""))
        };
    }
    Ok(format!("'{}'", path.replace('\'', "'\\''")))
}

/// State shared with the reader and waiter threads.
#[derive(Debug)]
struct Shared {
    out: Mutex<buffer::Output>,
    exit: Mutex<Option<Option<u32>>>,
    /// Somebody stopped it: it did not end by itself.
    stopped: std::sync::atomic::AtomicBool,
    changed: tokio::sync::Notify,
}

struct Term {
    title: String,
    cwd: PathBuf,
    program: String,
    /// Runs the person's own shell on this machine, not a given program.
    own_shell: bool,
    pid: Option<u32>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    shared: Arc<Shared>,
    /// Its shell was seen to take commands.
    ready: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for Term {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Term")
            .field("title", &self.title)
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

impl Term {
    /// The folder the shell is in now; the one it was opened in when the
    /// system does not say.
    fn folder(&self) -> PathBuf {
        self.pid
            .and_then(folder_of)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| self.cwd.clone())
    }

    fn info(&self, id: u64) -> Value {
        let exit = *self
            .shared
            .exit
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        json!({
            "id": id,
            "title": self.title,
            "cwd": self.cwd,
            "program": self.program,
            "pid": self.pid,
            "running": exit.is_none(),
            "busy": exit.is_none() && self.busy(),
            "exit_code": exit.flatten(),
            "end": self.shared.out.lock().unwrap_or_else(PoisonError::into_inner).end(),
        })
    }

    /// Whether the shell itself waits for a command. `false` where that is
    /// not known (Windows), so nothing is ever typed into a running program.
    fn waits(&self) -> bool {
        #[cfg(unix)]
        {
            let front = self
                .master
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .process_group_leader();
            self.own_shell
                && front.is_some()
                && front.and_then(|p| u32::try_from(p).ok()) == self.pid
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    /// Whether something runs in it. Not known on Windows: then no.
    fn busy(&self) -> bool {
        cfg!(unix) && !self.waits()
    }

    /// A shell that has just started reads the person's own settings first:
    /// what is typed meanwhile is shown, but not run yet. It waits for a
    /// command once it takes a paste, or, where it does not say so, once it
    /// has written its prompt and is quiet.
    async fn get_ready(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        const LOOK: Duration = Duration::from_millis(50);
        const QUIET: u32 = 16;
        if !self.own_shell || self.ready.load(Relaxed) {
            return;
        }
        let until = tokio::time::Instant::now() + START;
        let (mut quiet, mut had) = (0, 0);
        while !self.ended() && tokio::time::Instant::now() < until {
            let out = self.output(0);
            if plain::takes_paste(&out.text) || quiet >= QUIET {
                break;
            }
            quiet = if out.next > 0 && out.next == had {
                quiet + 1
            } else {
                0
            };
            had = out.next;
            tokio::time::sleep(LOOK).await;
        }
        self.ready.store(true, Relaxed);
    }

    fn output(&self, from: u64) -> buffer::Chunk {
        let out = self
            .shared
            .out
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        out.read(from, BUFFER)
    }

    fn ended(&self) -> bool {
        self.shared
            .exit
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    fn type_in(&self, data: &str) -> R<()> {
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        writer
            .write_all(data.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|e| fail(format!("the terminal is closed: {e}")))
    }

    fn stopped(&self) -> bool {
        self.shared
            .stopped
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn exit_code(&self) -> Option<u32> {
        self.shared
            .exit
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flatten()
    }

    /// Asks everything that runs in it to end, and insists after a while.
    /// What it printed can still be read.
    fn stop(self: &Arc<Self>) {
        if self.ended() {
            return;
        }
        self.shared
            .stopped
            .store(true, std::sync::atomic::Ordering::Relaxed);
        #[cfg(unix)]
        {
            use nix::sys::signal::{Signal, killpg};
            // A pseudo-terminal's program leads a group of its own.
            let group = self
                .pid
                .and_then(|p| i32::try_from(p).ok())
                .filter(|p| *p > 1)
                .map(nix::unistd::Pid::from_raw);
            if let Some(group) = group
                && killpg(group, Signal::SIGTERM).is_ok()
            {
                let me = Arc::clone(self);
                tokio::spawn(async move {
                    tokio::time::sleep(GRACE).await;
                    if !me.ended() {
                        let _ = killpg(group, Signal::SIGKILL);
                    }
                });
                return;
            }
        }
        self.kill();
    }

    fn kill(&self) {
        let _ = self
            .killer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kill();
    }
}

/// The terminal module.
#[derive(Debug, Default)]
pub struct TerminalModule {
    next: Mutex<u64>,
    terms: Mutex<HashMap<u64, Arc<Term>>>,
    /// The commands of the person's shell, and when it was asked.
    names: tokio::sync::Mutex<Option<(std::time::Instant, Arc<BTreeSet<String>>)>>,
}

impl TerminalModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::new())
    }

    fn get(&self, id: u64) -> R<Arc<Term>> {
        self.terms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned()
            .ok_or_else(|| fail(format!("no terminal {id}")))
    }

    fn open(&self, p: OpenParams) -> R<Value> {
        if self
            .terms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
            >= MAX_TERMINALS
        {
            return Err(fail("too many terminals open"));
        }
        if !p.cwd.is_dir() {
            return Err(fail(format!("{} is not a directory", p.cwd.display())));
        }
        let size = PtySize {
            rows: p.rows.max(2),
            cols: p.cols.max(10),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|e| fail(format!("no pseudo-terminal: {e}")))?;
        let mut cmd = match &p.program {
            Some(prog) => {
                let mut c = CommandBuilder::new(prog);
                for a in &p.args {
                    c.arg(a);
                }
                c
            }
            None => CommandBuilder::new_default_prog(),
        };
        cmd.cwd(&p.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        // Colour in `ls` and other BSD tools on macOS (GNU tools take TERM).
        cmd.env("CLICOLOR", "1");
        for (k, v) in &p.env {
            cmd.env(k, v);
        }
        let program = p
            .program
            .clone()
            .unwrap_or_else(|| "default shell".to_owned());
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| fail(format!("cannot start {program}: {e}")))?;
        drop(pair.slave);
        let pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| fail(e.to_string()))?;
        let writer = pair.master.take_writer().map_err(|e| fail(e.to_string()))?;
        let shared = Arc::new(Shared {
            out: Mutex::new(buffer::Output::new(BUFFER)),
            exit: Mutex::new(None),
            stopped: std::sync::atomic::AtomicBool::new(false),
            changed: tokio::sync::Notify::new(),
        });
        let id = {
            let mut n = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            *n += 1;
            *n
        };
        let rs = Arc::clone(&shared);
        let reader_thread = std::thread::Builder::new()
            .name(format!("term-{id}-out"))
            .spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            rs.out
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push(buf.get(..n).unwrap_or_default());
                            rs.changed.notify_waiters();
                        }
                    }
                }
            });
        let ws = Arc::clone(&shared);
        let wait_thread = std::thread::Builder::new()
            .name(format!("term-{id}-wait"))
            .spawn(move || {
                let code = child.wait().ok().map(|s| s.exit_code());
                *ws.exit.lock().unwrap_or_else(PoisonError::into_inner) = Some(code);
                ws.changed.notify_waiters();
            });
        if reader_thread.is_err() || wait_thread.is_err() {
            let mut k = killer;
            let _ = k.kill();
            return Err(fail("cannot start terminal threads"));
        }
        let term = Arc::new(Term {
            title: p.title.unwrap_or_else(|| {
                p.cwd.file_name().map_or_else(
                    || "terminal".to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                )
            }),
            cwd: p.cwd,
            own_shell: p.program.is_none(),
            program,
            pid,
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
            shared,
            ready: std::sync::atomic::AtomicBool::new(false),
        });
        let info = term.info(id);
        self.terms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, term);
        tracing::info!(id, pid = ?pid, "terminal opened");
        Ok(info)
    }

    async fn read(&self, p: ReadParams) -> R<Value> {
        let t = self.get(p.id)?;
        let wait = Duration::from_millis(p.wait_ms).min(MAX_WAIT);
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            // Register interest before checking, so no wake-up is missed.
            let notified = t.shared.changed.notified();
            let (chunk, exit) = {
                let out = t.shared.out.lock().unwrap_or_else(PoisonError::into_inner);
                (
                    out.read(p.since, MAX_READ),
                    *t.shared.exit.lock().unwrap_or_else(PoisonError::into_inner),
                )
            };
            let done = !chunk.text.is_empty()
                || chunk.dropped
                || exit.is_some()
                || tokio::time::Instant::now() >= deadline;
            if done {
                return Ok(json!({
                    "data": chunk.text,
                    "next": chunk.next,
                    "dropped": chunk.dropped,
                    "running": exit.is_none(),
                    "exit_code": exit.flatten(),
                    "stopped": t.stopped(),
                }));
            }
            let _ = tokio::time::timeout_at(deadline, notified).await;
        }
    }

    /// Types a command and Enter. Several lines go as one paste where the
    /// shell takes one, so that a line that fails does not lose the others.
    async fn run(&self, p: RunParams) -> R<Value> {
        let t = self.get(p.id)?;
        let text = plain::typed(&p.text);
        if text.trim().is_empty() {
            return Err(fail("there is no command"));
        }
        if t.ended() {
            return Err(fail("this terminal has ended"));
        }
        t.get_ready().await;
        if t.busy() {
            return Err(fail(format!("something else runs in \"{}\"", t.title)));
        }
        let several = text.contains(['\n', '\t']);
        let mut paste = false;
        if several {
            // A shell that has just started says a moment later what it takes.
            for _ in 0..20 {
                paste = plain::takes_paste(&t.output(0).text);
                if paste {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        let from = t
            .shared
            .out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .end();
        if paste {
            t.type_in(&format!("\u{1b}[200~{text}\u{1b}[201~\r"))?;
        } else {
            t.type_in(&format!(
                "{}\r",
                text.replace('\t', "    ").replace('\n', "\r")
            ))?;
        }
        Ok(json!({ "id": p.id, "from": from, "title": t.title }))
    }

    async fn said(&self, p: SaidParams) -> R<Value> {
        const LOOK: Duration = Duration::from_millis(150);
        let t = self.get(p.id)?;
        let until = tokio::time::Instant::now() + Duration::from_millis(p.wait_ms).min(MOST_WAIT);
        // A command starts a moment after Enter, and a list of them has gaps.
        let mut quiet = 0;
        while p.wait_ms > 0 && quiet < 4 && !t.ended() && tokio::time::Instant::now() < until {
            tokio::time::sleep(LOOK).await;
            quiet = if t.waits() { quiet + 1 } else { 0 };
        }
        let chunk = t.output(p.from);
        Ok(json!({
            "text": plain::plain(&chunk.text), "next": chunk.next, "dropped": chunk.dropped,
            "busy": !t.ended() && t.busy(), "ended": t.ended(), "title": t.title,
            "exit_code": t.exit_code(), "stopped": t.stopped(),
        }))
    }

    fn close_all(&self) {
        let all: Vec<Arc<Term>> = self
            .terms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .map(|(_, t)| t)
            .collect();
        for t in all {
            t.kill();
        }
    }
}

#[async_trait]
impl Module for TerminalModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.terminal".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(1),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["panel:terminal", "command:terminal.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read"]),
                process: true,
                commands: strings(&["access.lend"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        ctx.check_process()?;
        match command {
            "terminal.open" => {
                let mut op: OpenParams = params(p)?;
                // Keys lent to git in the person's own shell, when they switched it on.
                if op.program.is_none()
                    && let Ok(lent) = ctx.invoke("access.lend", json!({ "root": op.cwd })).await
                    && let Some(env) = lent["env"].as_object()
                {
                    for (k, v) in env {
                        if let Some(v) = v.as_str() {
                            op.env.entry(k.clone()).or_insert_with(|| v.to_owned());
                        }
                    }
                }
                self.open(op)
            }
            "terminal.write" => {
                let w: WriteParams = params(p)?;
                let t = self.get(w.id)?;
                t.type_in(&w.data)?;
                Ok(json!({ "written": w.data.len() }))
            }
            "terminal.find" => {
                let f: FindParams = params(p)?;
                let root = f.root.clone();
                let from = f.id.and_then(|id| self.get(id).ok());
                Ok(tokio::task::spawn_blocking(move || {
                    find(&f, from.map(|t| t.folder()).as_deref())
                })
                .await
                .map_err(|e| fail(e.to_string()))?
                .map_or(Value::Null, |path| json!({ "root": root, "path": path })))
            }
            "terminal.where" => {
                let i: IdParam = params(p)?;
                let t = self.get(i.id)?;
                Ok(tokio::task::spawn_blocking(move || {
                    json!({
                        "cwd": t.folder(),
                        // Not known on Windows.
                        "waits": cfg!(unix).then(|| t.waits()),
                        "own_shell": t.own_shell,
                        "shell": names::kind(&names::shell()),
                    })
                })
                .await
                .map_err(|e| fail(e.to_string()))?)
            }
            "terminal.names" => {
                let i: IdParam = params(p)?;
                let t = self.get(i.id)?;
                if !t.own_shell {
                    return Ok(json!({ "names": Value::Null }));
                }
                let mut kept = self.names.lock().await;
                let fresh = kept.as_ref().filter(|(at, _)| at.elapsed() < NAMES_LAST);
                let names = if let Some((_, n)) = fresh {
                    Arc::clone(n)
                } else {
                    let n = tokio::task::spawn_blocking(move || {
                        Arc::new(names::of(&names::shell(), &t.cwd))
                    })
                    .await
                    .map_err(|e| fail(e.to_string()))?;
                    *kept = Some((std::time::Instant::now(), Arc::clone(&n)));
                    n
                };
                Ok(json!({ "names": &*names }))
            }
            "terminal.go" => {
                let g: GoParams = params(p)?;
                let t = self.get(g.id)?;
                let word = quoted(&g.path.to_string_lossy())?;
                let moved = g.path.is_dir() && t.waits();
                if moved {
                    // Ctrl-U first: a half-typed line must not become part of it.
                    t.type_in(&format!("\u{15}cd {word}\r"))?;
                } else {
                    t.type_in(&format!("{word} "))?;
                }
                Ok(json!({ "moved": moved }))
            }
            "terminal.resize" => {
                let r: ResizeParams = params(p)?;
                let t = self.get(r.id)?;
                t.master
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .resize(PtySize {
                        rows: r.rows.max(2),
                        cols: r.cols.max(10),
                        pixel_width: 0,
                        pixel_height: 0,
                    })
                    .map_err(|e| fail(e.to_string()))?;
                Ok(json!({ "cols": r.cols, "rows": r.rows }))
            }
            "terminal.run" => self.run(params(p)?).await,
            "terminal.said" => self.said(params(p)?).await,
            "terminal.read" => self.read(params(p)?).await,
            "terminal.list" => {
                let terms = self.terms.lock().unwrap_or_else(PoisonError::into_inner);
                let mut v: Vec<Value> = terms.iter().map(|(id, t)| t.info(*id)).collect();
                v.sort_by_key(|x| x.get("id").and_then(Value::as_u64));
                Ok(json!({ "terminals": v }))
            }
            "terminal.stop" => {
                let i: IdParam = params(p)?;
                self.get(i.id)?.stop();
                Ok(json!({ "stopped": i.id }))
            }
            "terminal.close" => {
                let IdParam { id } = params(p)?;
                let t = self
                    .terms
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&id)
                    .ok_or_else(|| fail(format!("no terminal {id}")))?;
                t.kill();
                Ok(json!({ "closed": id }))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn deactivate(&self) {
        self.close_all();
    }
}

impl Drop for TerminalModule {
    fn drop(&mut self) {
        self.close_all();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    #[cfg(unix)]
    fn a_path_is_one_word_and_never_a_key_press() {
        assert_eq!(quoted("/a b/$(x)").ok().as_deref(), Some("'/a b/$(x)'"));
        assert_eq!(quoted("/it's").ok().as_deref(), Some("'/it'\\''s'"));
        assert!(quoted("/a\nrm").is_err());
        assert!(quoted("/a\u{3}").is_err());
    }

    #[test]
    fn a_printed_path_is_found_from_the_folder_and_above_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("w");
        let deep = root.join("svc/src");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("A.java"), "").unwrap();
        std::fs::write(tmp.path().join("out.txt"), "").unwrap();
        let look = |path: &str, from: &Path| {
            find(
                &FindParams {
                    id: None,
                    root: root.clone(),
                    path: path.to_owned(),
                },
                Some(from),
            )
        };
        let there = Some("svc/src/A.java".to_owned());
        assert_eq!(look("A.java", &deep), there);
        assert_eq!(look("svc/src/A.java", &deep), there);
        assert_eq!(look(&deep.join("A.java").to_string_lossy(), &root), there);
        assert_eq!(look("B.java", &deep), None);
        // Nothing outside the workspace is opened by a line of output.
        assert_eq!(look("../../../out.txt", &deep), None);
        assert_eq!(look("out.txt", &root), None);
    }

    #[test]
    fn manifest_is_valid() {
        let m = TerminalModule::new().manifest();
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
    }
}
