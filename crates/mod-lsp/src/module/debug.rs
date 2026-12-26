//! Debugging (ADR-0025): `debug.*` commands over the Java debugger that runs
//! inside JDT LS (Microsoft's java-debug bundle). JDT LS opens a Debug
//! Adapter Protocol port on request; we attach it to a JVM started with a
//! JDWP agent (for example by `run.start` with `debug: true`), set
//! breakpoints, and drive the session. Events are buffered per session and
//! read with `debug.events`, which can wait. Where a repository has Kotlin the
//! debugger of the Kotlin server is used, which knows both languages (ADR-0063).
//!
//! Only JVMs on this machine are attached to: services in containers are
//! reached through ports published on loopback.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    Inner, Key, PluginError, Server, debug_bundle, fail, file, find_root, lock, millis, params,
};
use crate::dap::{Dap, Event};
use crate::servers::Language;

/// Requests passed on as they are (`debug.request`).
const MORE: &[&str] = &[
    "setVariable",
    "stepInTargets",
    "restartFrame",
    "dataBreakpointInfo",
    "setDataBreakpoints",
    "setFunctionBreakpoints",
    "exceptionInfo",
    "completions",
    "redefineClasses",
    "breakpointLocations",
    "pauseAll",
    "continueAll",
    "continueOthers",
    "source",
];

/// Classes a step goes through without stopping in.
const STEP_OVER: &[&str] = &[
    "java.*",
    "javax.*",
    "jdk.*",
    "sun.*",
    "com.sun.*",
    "kotlin.*",
    "org.springframework.*",
    "org.apache.*",
    "org.hibernate.*",
    "*$$*",
];

/// The classes with a `main`, each with its project.
const MAIN_CLASSES: &str = "vscode.java.resolveMainClass";
/// How old a session of the Kotlin debugger is before it is asked for values,
/// and how long ago its first stack came. Found by trying: half a second was
/// enough, a tenth was not.
const WARM_UP: Duration = Duration::from_millis(1500);
const SETTLE: Duration = Duration::from_millis(1500);
/// Requests that work out values.
const READS: &[&str] = &["scopes", "variables", "evaluate", "setVariable"];
/// Changes the settings of the Java debugger inside JDT LS.
const DEBUG_SETTINGS: &str = "vscode.java.updateDebugSettings";

/// The JDT LS command that starts a debug adapter (java-debug).
pub(super) const START_DEBUG: &str = "vscode.java.startDebugSession";
/// The Kotlin server's command for the same; its adapter knows Java too.
const START_KOTLIN_DEBUG: &str = "start_debug_server";
const DAP_TIMEOUT: Duration = Duration::from_secs(30);
const ATTACH_TIMEOUT_MS: u64 = 10_000;
const DEFAULT_LEVELS: u64 = 50;
const MAX_WAIT_MS: u64 = 60_000;
const MAX_EVENTS_PER_READ: usize = 500;

struct Session {
    id: String,
    root: PathBuf,
    lang: Language,
    host: String,
    port: u16,
    dap: Arc<Dap>,
    started: Instant,
    /// Breakpoints as last set, per file.
    breakpoints: Mutex<BTreeMap<PathBuf, Value>>,
    /// The newest event when we last resumed a thread. java-debug sends no
    /// `continued` event for our own resumes, so stops up to here are over.
    resumed: AtomicU64,
    /// Held while values are worked out ([`READS`]).
    reads: tokio::sync::Mutex<()>,
    /// When the first stack came.
    seen: std::sync::OnceLock<Instant>,
}

impl Session {
    fn summary(&self) -> Value {
        json!({
            "session": self.id,
            "root": self.root,
            "language": self.lang,
            "host": self.host,
            "port": self.port,
            "state": if self.dap.is_over() { "ended" } else { "attached" },
            "uptime_ms": millis(self.started.elapsed()),
            "breakpoint_files": lock(&self.breakpoints).len(),
            "last_event": self.dap.last_event(),
        })
    }

    async fn request(&self, command: &str, args: Value) -> Result<Value, PluginError> {
        // The Kotlin debugger never answers when it is asked for values right
        // after it attached, nor while it evaluates; a window and an agent may
        // both ask.
        let _one = if self.lang == Language::Kotlin && READS.contains(&command) {
            let one = self.reads.lock().await;
            tokio::time::sleep(WARM_UP.saturating_sub(self.started.elapsed())).await;
            // The first stack takes a cold server seconds.
            if let Some(seen) = self.seen.get() {
                tokio::time::sleep(SETTLE.saturating_sub(seen.elapsed())).await;
            }
            Some(one)
        } else {
            None
        };
        let r = self.dap.request(command, args, DAP_TIMEOUT).await;
        if command == "stackTrace" && r.is_ok() {
            let _ = self.seen.set(Instant::now());
        }
        r.map_err(fail)
    }

    /// The thread to act on: the one given, else the one that stopped last.
    fn thread(&self, given: Option<i64>) -> Result<i64, PluginError> {
        if let Some(t) = given {
            return Ok(t);
        }
        self.stopped()
            .ok_or_else(|| fail("no thread is stopped; pass `thread`"))
    }

    /// The thread that stopped last and has not been resumed.
    fn stopped(&self) -> Option<i64> {
        last_stopped(
            &self
                .dap
                .events(self.resumed.load(Ordering::SeqCst), usize::MAX),
        )
    }

    async fn set_breakpoints(
        &self,
        path: &Path,
        bps: &[Breakpoint],
        beside: Beside,
    ) -> Result<Value, PluginError> {
        let path = file(path)?;
        let mut wanted: Vec<Value> = bps.iter().map(Breakpoint::to_dap).collect();
        // The debuggers hold a breakpoint on the head of a method and never stop there.
        if !bps.is_empty() {
            let text = tokio::fs::read_to_string(&path).await.unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            for (b, v) in bps.iter().zip(&mut wanted) {
                v["line"] = json!(body_line(&lines, b.line));
            }
        }
        if beside != Beside::Instead {
            let held = lock(&self.breakpoints).get(&path).cloned();
            wanted = joined(held.as_ref(), wanted, beside);
        }
        let body = self
            .request(
                "setBreakpoints",
                json!({
                    "source": { "path": path, "name": path.file_name().map(|n| n.to_string_lossy()) },
                    "breakpoints": wanted,
                    "lines": wanted.iter().map(|b| b["line"].clone()).collect::<Vec<_>>(),
                    "sourceModified": false,
                }),
            )
            .await?;
        let mut result = verified(&body);
        // A breakpoint is told of at the line it was put on.
        for ((b, sent), got) in bps.iter().zip(&wanted).zip(&mut result) {
            if sent["line"] != json!(b.line) && got["line"] == sent["line"] {
                got["line"] = json!(b.line);
            }
        }
        let mut held = lock(&self.breakpoints);
        if wanted.is_empty() {
            held.remove(&path);
        } else {
            held.insert(path.clone(), json!(wanted));
        }
        Ok(json!({ "path": path, "breakpoints": result }))
    }
}

/// What becomes of the breakpoints that a file has already.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Beside {
    /// The new ones stand in their place.
    #[default]
    Instead,
    /// They stay, and the new ones are added.
    Added,
    /// They stay, but for those given.
    Removed,
}

/// Whether a line of Java or Kotlin starts a method.
fn is_head(line: &str) -> bool {
    let first = line.split(['(', ' ']).next().unwrap_or_default();
    let before = line.split('(').next().unwrap_or_default();
    if line.split_whitespace().any(|w| w == "fun") {
        return true;
    }
    // Java: a name with its type or a modifier before it, and nothing worked out.
    !matches!(
        first,
        "if" | "for"
            | "while"
            | "switch"
            | "try"
            | "catch"
            | "synchronized"
            | "do"
            | "else"
            | "return"
            | "new"
            | "throw"
            | "case"
            | "when"
            | "}"
            | "//"
            | "*"
            | "@"
            | ""
    ) && line.contains('(')
        && line.ends_with(['{', ',', '('])
        && !before.contains(['=', '.', '"'])
        && before.split_whitespace().count() > 1
        && !line.contains("->")
}

/// Where a function whose head is at `line` (from 1) starts to do something;
/// any other line stays.
fn body_line(lines: &[&str], line: u32) -> u32 {
    let at = line.saturating_sub(1) as usize;
    let head = lines.get(at).map_or("", |l| l.trim());
    if !is_head(head) {
        return line;
    }
    let mut depth = 0i32;
    let mut rest = lines.iter().enumerate().skip(at);
    // The head may take several lines, up to the bracket that opens the body.
    for (_, l) in rest.by_ref() {
        for c in l.chars() {
            depth += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
        }
        if depth <= 0 {
            if l.trim_end().ends_with('{') && !l.contains(" = ") {
                break;
            }
            return line;
        }
    }
    rest.find(|(_, l)| {
        let t = l.trim();
        !(t.is_empty() || t.starts_with("//") || t.starts_with("/*") || t.starts_with('*'))
    })
    .and_then(|(i, _)| u32::try_from(i + 1).ok())
    .unwrap_or(line)
}

/// The open debug sessions.
#[derive(Default)]
pub(super) struct Sessions {
    map: Mutex<BTreeMap<String, Arc<Session>>>,
    next: AtomicU64,
}

impl Sessions {
    /// Whether a live session runs in the server for `root`.
    pub(super) fn uses(&self, root: &Path) -> bool {
        lock(&self.map)
            .values()
            .any(|s| s.root == root && !s.dap.is_closed())
    }

    fn get(&self, id: &str) -> Result<Arc<Session>, PluginError> {
        lock(&self.map)
            .get(id)
            .cloned()
            .ok_or_else(|| fail(format!("no debug session `{id}`")))
    }

    /// Detaches every session (the module is stopping).
    pub(super) async fn close_all(&self) {
        let all: Vec<Arc<Session>> = std::mem::take(&mut *lock(&self.map))
            .into_values()
            .collect();
        for s in all {
            let _ = s
                .dap
                .request(
                    "disconnect",
                    json!({ "terminateDebuggee": false }),
                    Duration::from_secs(2),
                )
                .await;
        }
    }
}

/// One breakpoint line, optionally conditional or a logpoint.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Breakpoint {
    line: u32,
    #[serde(default)]
    condition: Option<String>,
    /// Logs this message (with `{expression}` parts) instead of stopping.
    #[serde(default)]
    log_message: Option<String>,
    /// Stops on the n-th hit (`"3"`, `">= 3"`).
    #[serde(default)]
    hit_condition: Option<String>,
}

impl Breakpoint {
    fn to_dap(&self) -> Value {
        let mut v = json!({ "line": self.line });
        for (k, val) in [
            ("condition", &self.condition),
            ("logMessage", &self.log_message),
            ("hitCondition", &self.hit_condition),
        ] {
            if let Some(x) = val.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
                v[k] = json!(x);
            }
        }
        v
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileBreakpoints {
    path: PathBuf,
    #[serde(default)]
    breakpoints: Vec<Breakpoint>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachParams {
    /// The worktree the code being debugged lives in.
    root: PathBuf,
    /// The JDWP port of the JVM.
    port: u16,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    breakpoints: Vec<FileBreakpoints>,
    /// `caught` and/or `uncaught`.
    #[serde(default)]
    exceptions: Option<Vec<String>>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    /// Whose debugger: `java` or `kotlin`. Unset: Kotlin's where the
    /// repository has Kotlin and that server is installed.
    #[serde(default)]
    language: Option<Language>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionParams {
    session: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BreakpointParams {
    session: String,
    path: PathBuf,
    #[serde(default)]
    breakpoints: Vec<Breakpoint>,
    #[serde(default)]
    beside: Beside,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExceptionParams {
    session: String,
    /// Only these exceptions (and those below them); every one when empty.
    #[serde(default)]
    classes: Option<Vec<String>>,
    #[serde(default)]
    filters: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThreadParams {
    session: String,
    #[serde(default)]
    thread: Option<i64>,
    /// Step into this one of the calls of the line (`stepInTargets`).
    #[serde(default)]
    target: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoreParams {
    session: String,
    request: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StackParams {
    session: String,
    #[serde(default)]
    thread: Option<i64>,
    #[serde(default)]
    levels: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameParams {
    session: String,
    frame: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VariablesParams {
    session: String,
    reference: i64,
    #[serde(default)]
    start: Option<u64>,
    #[serde(default)]
    count: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluateParams {
    session: String,
    expression: String,
    #[serde(default)]
    frame: Option<i64>,
    /// `repl` (default), `watch` or `hover`.
    #[serde(default)]
    context: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsParams {
    session: String,
    #[serde(default)]
    after: u64,
    #[serde(default)]
    wait_ms: u64,
    /// Only these event names (`stopped`, `output`, ...).
    #[serde(default)]
    types: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DisconnectParams {
    session: String,
    /// Also ends the debugged JVM.
    #[serde(default)]
    terminate: bool,
}

/// A source as a path: the Kotlin debugger names files by address.
fn source_path(path: Option<&Value>) -> Value {
    match path.and_then(Value::as_str) {
        Some(p) if p.starts_with("file:") => {
            crate::edit::path_of(p).map_or_else(|_| json!(p), |plain| json!(plain))
        }
        Some(p) => json!(p),
        None => Value::Null,
    }
}

fn event_json(e: &Event) -> Value {
    let mut body = e.body.clone();
    if let Some(p) = body.pointer_mut("/breakpoint/source/path") {
        *p = source_path(Some(p));
    }
    json!({ "n": e.n, "event": e.event, "body": body })
}

/// The thread of the newest `stopped` event not followed by a resume of it.
fn last_stopped(events: &[Event]) -> Option<i64> {
    let mut thread = None;
    for e in events {
        match e.event.as_str() {
            "stopped" => thread = e.body.get("threadId").and_then(Value::as_i64),
            "continued" => {
                let t = e.body.get("threadId").and_then(Value::as_i64);
                let all = e.body.get("allThreadsContinued").and_then(Value::as_bool) == Some(true);
                if all || t == thread {
                    thread = None;
                }
            }
            "terminated" | "exited" => thread = None,
            _ => {}
        }
    }
    thread
}

/// The adapter's answer to `setBreakpoints`, in our shape.
fn verified(body: &Value) -> Vec<Value> {
    body.get("breakpoints")
        .and_then(Value::as_array)
        .map(|bps| {
            bps.iter()
                .map(|b| {
                    json!({
                        "id": b.get("id"),
                        "line": b.get("line"),
                        "verified": b.get("verified").and_then(Value::as_bool).unwrap_or(false),
                        "message": b.get("message"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn frames(body: &Value) -> Vec<Value> {
    body.get("stackFrames")
        .and_then(Value::as_array)
        .map(|fs| {
            fs.iter()
                .map(|f| {
                    json!({
                        "id": f.get("id"),
                        "name": f.get("name"),
                        "line": f.get("line"),
                        "column": f.get("column"),
                        "path": source_path(f.pointer("/source/path")),
                        "source": f.pointer("/source/name"),
                        "reference": f.pointer("/source/sourceReference"),
                        "hint": f.get("presentationHint"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn variables(body: &Value) -> Vec<Value> {
    body.get("variables")
        .and_then(Value::as_array)
        .map(|vs| {
            vs.iter()
                .map(|v| {
                    json!({
                        "name": v.get("name"),
                        "value": v.get("value"),
                        "type": v.get("type"),
                        "named": v.get("namedVariables"),
                        "indexed": v.get("indexedVariables"),
                        "expression": v.get("evaluateName"),
                        "hint": v.get("presentationHint"),
                        "reference": v.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Only loopback hosts: a JVM in a container is reached through a port
/// published on this machine.
/// Whether a program of this computer waits at `port`. It is looked up, not
/// tried: a JVM that waits for a debugger takes one connection, and a knock
/// would use it up.
fn listening(port: u16) -> bool {
    #[cfg(target_os = "linux")]
    {
        // `local address:port` in hexadecimal, and state 0A: listening.
        let end = format!(":{port:04X}");
        ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|f| {
            std::fs::read_to_string(f).is_ok_and(|t| {
                t.lines().any(|l| {
                    let mut w = l.split_whitespace().skip(1);
                    w.next().is_some_and(|a| a.ends_with(&end)) && w.nth(1) == Some("0A")
                })
            })
        })
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/sbin/lsof")
            .args(["-nP", "-t", "-sTCP:LISTEN"])
            .arg(format!("-iTCP:{port}"))
            .output()
            .is_ok_and(|o| !o.stdout.is_empty())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        std::net::TcpListener::bind(("127.0.0.1", port)).is_err()
    }
}

fn local_host(host: Option<&str>) -> Result<String, PluginError> {
    let h = host
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or("127.0.0.1");
    match h {
        "127.0.0.1" | "localhost" | "::1" => Ok(h.to_owned()),
        other => Err(fail(format!(
            "debugging attaches to this machine only; publish the JVM's debug port on localhost instead of `{other}`"
        ))),
    }
}

fn exception_filters(names: &[String]) -> Result<Vec<String>, PluginError> {
    names
        .iter()
        .map(|n| match n.as_str() {
            "caught" | "uncaught" => Ok(n.clone()),
            other => Err(fail(format!(
                "unknown exception filter `{other}` (use `caught` or `uncaught`)"
            ))),
        })
        .collect()
}

fn can_debug(server: &Server, command: &str) -> bool {
    server
        .caps
        .pointer("/executeCommandProvider/commands")
        .and_then(Value::as_array)
        .is_some_and(|c| c.iter().any(|x| x.as_str() == Some(command)))
}

impl Inner {
    pub(super) async fn debug_command(
        &self,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "debug.attach" => self.debug_attach(params(p)?).await,
            "debug.listening" => {
                #[derive(Deserialize)]
                struct L {
                    port: u16,
                }
                let l: L = params(p)?;
                let yes = tokio::task::spawn_blocking(move || listening(l.port))
                    .await
                    .unwrap_or_default();
                Ok(json!({ "listening": yes }))
            }
            "debug.sessions" => {
                let all: Vec<Value> = lock(&self.debug.map)
                    .values()
                    .map(|s| s.summary())
                    .collect();
                Ok(json!({ "sessions": all }))
            }
            "debug.breakpoints" => {
                let b: BreakpointParams = params(p)?;
                self.debug
                    .get(&b.session)?
                    .set_breakpoints(&b.path, &b.breakpoints, b.beside)
                    .await
            }
            "debug.exception_breakpoints" => {
                let e: ExceptionParams = params(p)?;
                let filters = exception_filters(&e.filters)?;
                let s = self.debug.get(&e.session)?;
                if let Some(classes) = &e.classes {
                    if s.lang != Language::Java {
                        return Err(fail("this debugger stops at every exception or at none"));
                    }
                    self.debug_settings(
                        &s.root,
                        &json!({ "exceptionFilters": { "exceptionTypes": classes } }),
                    )
                    .await?;
                }
                s.request("setExceptionBreakpoints", json!({ "filters": filters }))
                    .await?;
                Ok(json!({ "filters": filters }))
            }
            "debug.continue" | "debug.next" | "debug.step_in" | "debug.step_out"
            | "debug.pause" => {
                let t: ThreadParams = params(p)?;
                let s = self.debug.get(&t.session)?;
                let thread = if command == "debug.pause" {
                    match t.thread {
                        Some(t) => t,
                        None => first_thread(&s).await?,
                    }
                } else {
                    s.thread(t.thread)?
                };
                let dap_cmd = match command {
                    "debug.continue" => "continue",
                    "debug.next" => "next",
                    "debug.step_in" => "stepIn",
                    "debug.step_out" => "stepOut",
                    _ => "pause",
                };
                let after = s.dap.last_event();
                if dap_cmd != "pause" {
                    s.resumed.store(after, Ordering::SeqCst);
                }
                let mut args = json!({ "threadId": thread });
                if let Some(target) = t.target {
                    args["targetId"] = json!(target);
                }
                s.request(dap_cmd, args).await?;
                Ok(json!({ "thread": thread, "after": after }))
            }
            "debug.request" => {
                let m: MoreParams = params(p)?;
                if !MORE.contains(&m.request.as_str()) {
                    return Err(fail(format!(
                        "`{}` cannot be sent to a debugger",
                        m.request
                    )));
                }
                let s = self.debug.get(&m.session)?;
                let after = s.dap.last_event();
                if m.request == "continueAll" || m.request == "restartFrame" {
                    s.resumed.store(after, Ordering::SeqCst);
                }
                s.request(&m.request, m.arguments).await
            }
            "debug.threads" => {
                let t: SessionParams = params(p)?;
                let s = self.debug.get(&t.session)?;
                let body = s.request("threads", json!({})).await?;
                let mut threads = body.get("threads").cloned().unwrap_or_else(|| json!([]));
                for t in threads.as_array_mut().into_iter().flatten() {
                    t["name"] = json!(thread_name(t["name"].as_str().unwrap_or_default()));
                }
                Ok(json!({
                    "threads": threads,
                    "stopped": s.stopped(),
                }))
            }
            "debug.stack" => {
                let st: StackParams = params(p)?;
                let s = self.debug.get(&st.session)?;
                let thread = s.thread(st.thread)?;
                let body = s
                    .request(
                        "stackTrace",
                        json!({ "threadId": thread, "startFrame": 0, "levels": st.levels.unwrap_or(DEFAULT_LEVELS) }),
                    )
                    .await?;
                Ok(
                    json!({ "thread": thread, "frames": frames(&body), "total": body.get("totalFrames") }),
                )
            }
            "debug.scopes" => {
                let f: FrameParams = params(p)?;
                let body = self
                    .debug
                    .get(&f.session)?
                    .request("scopes", json!({ "frameId": f.frame }))
                    .await?;
                let scopes: Vec<Value> = body
                    .get("scopes")
                    .and_then(Value::as_array)
                    .map(|ss| {
                        ss.iter()
                            .map(|sc| {
                                json!({
                                    "name": sc.get("name"),
                                    "reference": sc.get("variablesReference"),
                                    "expensive": sc.get("expensive").and_then(Value::as_bool).unwrap_or(false),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(json!({ "scopes": scopes }))
            }
            "debug.variables" => {
                let v: VariablesParams = params(p)?;
                let mut args = json!({ "variablesReference": v.reference });
                if let Some(start) = v.start {
                    args["start"] = json!(start);
                }
                if let Some(count) = v.count {
                    args["count"] = json!(count);
                }
                let body = self
                    .debug
                    .get(&v.session)?
                    .request("variables", args)
                    .await?;
                Ok(json!({ "variables": variables(&body) }))
            }
            "debug.evaluate" => {
                let e: EvaluateParams = params(p)?;
                let s = self.debug.get(&e.session)?;
                let frame = match e.frame {
                    Some(f) => Some(f),
                    None => top_frame(&s).await,
                };
                let mut args = json!({
                    "expression": e.expression,
                    "context": e.context.as_deref().unwrap_or("repl"),
                });
                if let Some(f) = frame {
                    args["frameId"] = json!(f);
                }
                let body = s.request("evaluate", args).await?;
                Ok(json!({
                    "result": body.get("result"),
                    "type": body.get("type"),
                    "reference": body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
                }))
            }
            "debug.events" => {
                let e: EventsParams = params(p)?;
                let s = self.debug.get(&e.session)?;
                let types: Vec<&str> = e.types.iter().map(String::as_str).collect();
                if e.wait_ms > 0 {
                    let wait = Duration::from_millis(e.wait_ms.min(MAX_WAIT_MS));
                    let _ = s.dap.wait_for(e.after, &types, wait).await;
                }
                let events: Vec<Value> = s
                    .dap
                    .events(e.after, usize::MAX)
                    .iter()
                    .filter(|ev| types.is_empty() || types.contains(&ev.event.as_str()))
                    .take(MAX_EVENTS_PER_READ)
                    .map(event_json)
                    .collect();
                Ok(
                    json!({ "events": events, "last": s.dap.last_event(), "ended": s.dap.is_closed() }),
                )
            }
            "debug.disconnect" => {
                let d: DisconnectParams = params(p)?;
                let s = lock(&self.debug.map)
                    .remove(&d.session)
                    .ok_or_else(|| fail(format!("no debug session `{}`", d.session)))?;
                if !s.dap.is_closed() {
                    s.request("disconnect", json!({ "terminateDebuggee": d.terminate }))
                        .await?;
                }
                Ok(json!({ "session": s.id, "terminated": d.terminate }))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    /// Whose debugger fits: the Java one does not know Kotlin files.
    async fn debug_language(&self, root: &Path, a: &AttachParams) -> Language {
        if let Some(l) = a.language {
            return l;
        }
        if stops_in_kotlin(root, a.breakpoints.iter().map(|f| f.path.as_path())) {
            return Language::Kotlin;
        }
        if self.kotlin_program().is_err() {
            return Language::Java;
        }
        let root = find_root(&root.join("_"));
        let found = tokio::task::spawn_blocking(move || {
            let project = mod_build::read(&root)
                .ok()
                .flatten()
                .unwrap_or_else(|| super::bare_project(&root));
            crate::compile::has_kotlin(&project)
        })
        .await;
        if found.unwrap_or(false) {
            Language::Kotlin
        } else {
            Language::Java
        }
    }

    /// The project that has the programs, when there is one only. Without its
    /// name the Java debugger looks for the class it stands in and gives up
    /// when that shares its file with another.
    async fn only_project(&self, server: &Server) -> Option<String> {
        let ask = json!({ "command": MAIN_CLASSES, "arguments": [] });
        let ask = self.request(server, "workspace/executeCommand", ask);
        let v = tokio::time::timeout(Duration::from_secs(5), ask)
            .await
            .ok()?
            .ok()?;
        only_name(&v)
    }

    /// The Kotlin server for `root`, whose debugger is part of it.
    async fn kotlin_debug_server(&self, root: &Path) -> Result<Arc<Server>, PluginError> {
        let server = self
            .server_at(Key {
                lang: Language::Kotlin,
                root: find_root(&root.join("_")),
            })
            .await?;
        if can_debug(&server, START_KOTLIN_DEBUG) {
            Ok(server)
        } else {
            Err(fail("this Kotlin server has no debugger"))
        }
    }

    /// The Java server for `root`, loaded with the debugger. A server started
    /// before the debugger was installed is restarted once.
    async fn debug_server(&self, root: &Path) -> Result<Arc<Server>, PluginError> {
        let key = Key {
            lang: Language::Java,
            root: find_root(&root.join("_")),
        };
        let server = self.server_at(key.clone()).await?;
        if can_debug(&server, START_DEBUG) {
            return Ok(server);
        }
        let installed = debug_bundle(self.ctx()?).is_some();
        if installed && server.detail.get("debug_bundle").is_none_or(Value::is_null) {
            tracing::info!(service = %server.service, "restarting JDT LS to load the debugger");
            self.stop(&server).await;
            let server = self.server_at(key).await?;
            if can_debug(&server, START_DEBUG) {
                return Ok(server);
            }
        }
        Err(fail(if installed {
            "JDT LS did not load the Java debugger; check `lsp.java.debug_bundle`"
        } else {
            "the Java debugger is not installed: run `lsp.install` with language `java`, or set `lsp.java.debug_bundle` to a java-debug jar"
        }))
    }

    async fn debug_settings(&self, root: &Path, settings: &Value) -> Result<(), PluginError> {
        let server = self.debug_server(root).await?;
        let _one = server.exec.lock().await;
        // Without a level the debugger fails after it took the rest.
        let mut settings = settings.clone();
        settings["logLevel"] = json!("WARNING");
        self.request(
            &server,
            "workspace/executeCommand",
            json!({ "command": DEBUG_SETTINGS, "arguments": [settings.to_string()] }),
        )
        .await?;
        Ok(())
    }

    async fn debug_attach(&self, a: AttachParams) -> Result<Value, PluginError> {
        let host = local_host(a.host.as_deref())?;
        let exceptions = exception_filters(a.exceptions.as_deref().unwrap_or_default())?;
        let root = file(&a.root)?;
        let t0 = Instant::now();
        let lang = self.debug_language(&root, &a).await;
        let (server, start, adapter_id) = match lang {
            Language::Java => (self.debug_server(&root).await?, START_DEBUG, "java"),
            Language::Kotlin => (
                self.kotlin_debug_server(&root).await?,
                START_KOTLIN_DEBUG,
                "intellij_jvm",
            ),
        };
        let adapter = {
            let _one = server.exec.lock().await;
            self.request(
                &server,
                "workspace/executeCommand",
                json!({ "command": start, "arguments": [] }),
            )
            .await?
        };
        let adapter_port = adapter
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .ok_or_else(|| fail(format!("the language server gave no debug port: {adapter}")))?;
        let dap = Arc::new(Dap::connect(adapter_port).await.map_err(fail)?);
        dap.request(
            "initialize",
            json!({
                "clientID": "ide",
                "adapterID": adapter_id,
                "linesStartAt1": true,
                "columnsStartAt1": true,
                "pathFormat": "path",
                "supportsVariableType": true,
                "supportsRunInTerminalRequest": false,
            }),
            DAP_TIMEOUT,
        )
        .await
        .map_err(fail)?;
        let timeout = a.timeout_ms.unwrap_or(ATTACH_TIMEOUT_MS);
        let project = if lang == Language::Java {
            self.only_project(&server).await
        } else {
            None
        };
        // An adapter may answer only after `configurationDone`.
        let mut attaching = tokio::spawn({
            let dap = Arc::clone(&dap);
            let args = json!({
                "type": adapter_id,
                "name": format!("attach {host}:{}", a.port),
                "request": "attach",
                "hostName": host,
                "host": host,
                "port": a.port,
                "timeout": timeout,
            });
            let mut args = args;
            if lang == Language::Java {
                if let Some(p) = project {
                    args["projectName"] = json!(p);
                }
                args["stepFilters"] = json!({
                    "classNameFilters": STEP_OVER,
                    "skipSynthetics": true,
                    "skipStaticInitializers": true,
                });
            }
            async move {
                dap.request("attach", args, DAP_TIMEOUT + Duration::from_millis(timeout))
                    .await
            }
        });
        let port = a.port;
        let place = format!("{host}:{port}");
        let refused = |e: String| fail(format!("cannot attach to {place}: {e}"));
        let attached = |r: Result<Result<Value, _>, tokio::task::JoinError>| match r {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => Err(refused(e)),
            Err(e) => Err(refused(e.to_string())),
        };
        let mut answered = false;
        let ready = {
            let ready = dap.wait_for(
                0,
                &["initialized"],
                DAP_TIMEOUT + Duration::from_millis(timeout),
            );
            tokio::pin!(ready);
            tokio::select! {
                r = &mut attaching => {
                    attached(r)?;
                    answered = true;
                    ready.await
                }
                e = &mut ready => e,
            }
        };
        if ready.is_none() {
            return Err(fail("the debugger attached but never became ready"));
        }
        let id = format!("dbg-{}", self.debug.next.fetch_add(1, Ordering::SeqCst) + 1);
        let session = Arc::new(Session {
            id: id.clone(),
            root: server.key.root.clone(),
            lang,
            host,
            port: a.port,
            dap,
            started: Instant::now(),
            breakpoints: Mutex::new(BTreeMap::new()),
            resumed: AtomicU64::new(0),
            reads: tokio::sync::Mutex::new(()),
            seen: std::sync::OnceLock::new(),
        });
        let mut set = Vec::new();
        for f in &a.breakpoints {
            set.push(
                session
                    .set_breakpoints(&f.path, &f.breakpoints, Beside::Instead)
                    .await?,
            );
        }
        if !exceptions.is_empty() {
            session
                .request("setExceptionBreakpoints", json!({ "filters": exceptions }))
                .await?;
        }
        session.request("configurationDone", json!({})).await?;
        if !answered {
            attached(attaching.await)?;
        }
        {
            let mut map = lock(&self.debug.map);
            // Those that nobody looks at any more, once their program is gone.
            map.retain(|_, s| !s.dap.is_over());
            map.insert(id.clone(), Arc::clone(&session));
        }
        // Windows show it, whoever began it.
        if let Some(ctx) = self.ctx.get() {
            let _ = ctx.emit(
                "lsp.debugging",
                json!({ "session": id, "root": session.root, "port": a.port }),
            );
        }
        Ok(json!({
            "session": id,
            "root": session.root,
            "port": a.port,
            "adapter_port": adapter_port,
            "language": lang,
            "breakpoints": set,
            "exceptions": exceptions,
            "attach_ms": millis(t0.elapsed()),
        }))
    }
}

/// The one project that all these main classes are of.
fn only_name(classes: &Value) -> Option<String> {
    let mut names = classes
        .as_array()?
        .iter()
        .map(|c| c["projectName"].as_str().unwrap_or_default());
    let first = names.next().filter(|n| !n.is_empty())?;
    names.all(|n| n == first).then(|| first.to_owned())
}

/// The breakpoints of a file once some were added or taken away. The new ones
/// come first, as they are told of by their place.
fn joined(held: Option<&Value>, new: Vec<Value>, beside: Beside) -> Vec<Value> {
    let held = held.and_then(Value::as_array).cloned().unwrap_or_default();
    let others: Vec<Value> = held
        .into_iter()
        .filter(|h| !new.iter().any(|n| n["line"] == h["line"]))
        .collect();
    let mut all = if beside == Beside::Added {
        new
    } else {
        Vec::new()
    };
    all.extend(others);
    all
}

async fn first_thread(s: &Session) -> Result<i64, PluginError> {
    let body = s.request("threads", json!({})).await?;
    let all = body
        .get("threads")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    choose_thread(&all).ok_or_else(|| fail("the debugged JVM has no threads"))
}

/// `Thread [main]` of the Java debugger and `"main"@1 in group "main": RUNNING`
/// of the Kotlin one are both `main`.
fn thread_name(n: &str) -> String {
    let plain = n
        .strip_prefix("Thread [")
        .and_then(|n| n.strip_suffix(']'))
        .or_else(|| {
            n.strip_prefix('"')
                .and_then(|n| n.split_once("\"@"))
                .map(|x| x.0)
        });
    plain.unwrap_or(n).to_owned()
}

/// Which thread a pause shows: the one that runs `main`, else a server's or a
/// pool's, and the JVM's own housekeeping only when nothing else is there.
fn choose_thread(all: &[Value]) -> Option<i64> {
    const JVM: &[&str] = &[
        "Reference Handler",
        "Finalizer",
        "Signal Dispatcher",
        "Common-Cleaner",
        "Notification Thread",
        "Attach Listener",
        "Service Thread",
        "Monitor Deflation Thread",
        "DestroyJavaVM",
    ];
    let name = |t: &Value| thread_name(t["name"].as_str().unwrap_or_default());
    all.iter()
        .find(|t| name(t) == "main")
        .or_else(|| {
            all.iter().find(|t| {
                let n = name(t);
                !JVM.contains(&n.as_str()) && !n.contains("Compiler")
            })
        })
        .or_else(|| all.first())
        .and_then(|t| t["id"].as_i64())
}

/// The top frame of the stopped thread, for evaluation.
async fn top_frame(s: &Session) -> Option<i64> {
    let thread = s.thread(None).ok()?;
    let body = s
        .request(
            "stackTrace",
            json!({ "threadId": thread, "startFrame": 0, "levels": 1 }),
        )
        .await
        .ok()?;
    body.pointer("/stackFrames/0/id").and_then(Value::as_i64)
}

/// Whether it is to stop in Kotlin code of its own. The breakpoints of every
/// project are sent; those of others say nothing about this one.
fn stops_in_kotlin<'a>(root: &Path, mut files: impl Iterator<Item = &'a Path>) -> bool {
    let real = root.canonicalize();
    files.any(|f| {
        f.extension().is_some_and(|e| e == "kt")
            && (f.starts_with(root) || real.as_ref().is_ok_and(|r| f.starts_with(r)))
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn breakpoints_of_other_projects_do_not_choose_the_debugger() {
        let kt = |p| stops_in_kotlin(Path::new("/w/orders"), [Path::new(p)].into_iter());
        assert!(kt("/w/orders/src/main/kotlin/A.kt"));
        assert!(!kt("/w/orders/src/main/java/A.java"));
        assert!(!kt("/w/payments/src/main/kotlin/A.kt"));
        assert!(!kt("/w/orders-api/src/A.kt"));
    }

    fn ev(n: u64, event: &str, body: Value) -> Event {
        Event {
            n,
            event: event.to_owned(),
            body,
        }
    }

    #[test]
    fn the_stopped_thread_follows_the_events() {
        let mut e = vec![ev(1, "stopped", json!({ "threadId": 3 }))];
        assert_eq!(last_stopped(&e), Some(3));
        e.push(ev(2, "continued", json!({ "threadId": 4 })));
        assert_eq!(last_stopped(&e), Some(3));
        e.push(ev(3, "continued", json!({ "threadId": 3 })));
        assert_eq!(last_stopped(&e), None);
        e.push(ev(4, "stopped", json!({ "threadId": 5 })));
        e.push(ev(
            5,
            "continued",
            json!({ "threadId": 1, "allThreadsContinued": true }),
        ));
        assert_eq!(last_stopped(&e), None);
        e.push(ev(6, "stopped", json!({ "threadId": 5 })));
        e.push(ev(7, "terminated", json!({})));
        assert_eq!(last_stopped(&e), None);
    }

    #[test]
    fn breakpoints_hosts_and_filters() {
        let b: Breakpoint = serde_json::from_value(
            json!({ "line": 7, "condition": "n == 3", "log_message": " ", "hit_condition": "2" }),
        )
        .unwrap();
        assert_eq!(
            b.to_dap(),
            json!({ "line": 7, "condition": "n == 3", "hitCondition": "2" })
        );
        assert!(serde_json::from_value::<Breakpoint>(json!({ "line": 1, "when": "x" })).is_err());
        assert_eq!(local_host(None).unwrap(), "127.0.0.1");
        assert!(local_host(Some("localhost")).is_ok());
        assert!(
            local_host(Some("10.0.0.5"))
                .unwrap_err()
                .to_string()
                .contains("localhost")
        );
        assert!(exception_filters(&["caught".into(), "uncaught".into()]).is_ok());
        assert!(exception_filters(&["all".into()]).is_err());
        let body = json!({ "breakpoints": [{ "id": 1, "line": 7, "verified": true }, { "line": 9, "verified": false, "message": "no code" }] });
        let v = verified(&body);
        assert_eq!(
            (v[0]["verified"].as_bool(), v[1]["message"].as_str()),
            (Some(true), Some("no code"))
        );
        let st = json!({ "stackFrames": [{ "id": 11, "name": "Loop.handle", "line": 7, "column": 1, "source": { "path": "/r/Loop.java", "name": "Loop.java" } }] });
        assert_eq!(frames(&st)[0]["path"], "/r/Loop.java");
        let st = json!({ "stackFrames": [{ "id": 1, "name": "x", "line": 7, "source": { "path": "file:///r/a%20b/Loop.kt" } }] });
        assert_eq!(frames(&st)[0]["path"], "/r/a b/Loop.kt");
        assert_eq!(thread_name("\"main\"@1 in group \"main\": RUNNING"), "main");
        assert_eq!(thread_name("Thread [pool-1]"), "pool-1");
        let vars = json!({ "variables": [{ "name": "n", "value": "3", "type": "int", "variablesReference": 0 }] });
        assert_eq!(variables(&vars)[0]["value"], "3");
    }

    #[test]
    fn a_method_is_entered_at_its_first_line() {
        let text = "fun a(x: Int): Int {\n\n    // note\n    return x\n}\nfun b(\n  x: Int,\n) {\n  go()\n}\nfun c() = 1\nval d = fun_()";
        let lines: Vec<&str> = text.lines().collect();
        let at = |n| body_line(&lines, n);
        let java = "public Till(int x) {\n  sold = x;\n}\nint add(Item a,\n    Item b) throws E {\n  return go(a, b);\n}\nif (x) {\nlist.forEach(x -> {\nstart(new Thing(1) {\nint c = f(1);\nabstract int d();";
        let lines: Vec<&str> = java.lines().collect();
        let to = |n| body_line(&lines, n);
        assert_eq!(
            [to(1), to(4), to(8), to(9), to(10), to(11), to(12)],
            [2, 6, 8, 9, 10, 11, 12]
        );
        assert_eq!(
            [at(1), at(4), at(6), at(11), at(12), at(99)],
            [4, 4, 9, 11, 12, 99]
        );
    }

    #[test]
    fn a_waiting_port_is_seen_without_a_knock() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.set_nonblocking(true).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(listening(port));
        assert!(l.accept().is_err(), "nothing connected");
        drop(l);
        assert!(!listening(port));
    }

    #[test]
    fn a_pause_shows_a_thread_of_the_application() {
        let t = |id: i64, name: &str| json!({ "id": id, "name": name });
        let pool = [
            t(1, "Thread [Reference Handler]"),
            t(2, "Thread [http-nio-1]"),
        ];
        assert_eq!(choose_thread(&pool), Some(2));
        let main = [t(2, "Thread [http-nio-1]"), t(3, "Thread [main]")];
        assert_eq!(choose_thread(&main), Some(3));
        assert_eq!(choose_thread(&pool[..1]), Some(1));
        assert_eq!(choose_thread(&[]), None);
    }

    #[test]
    fn one_project_or_none() {
        let c = |p: &str| json!({ "mainClass": "a.B", "projectName": p });
        assert_eq!(only_name(&json!([c("x"), c("x")])).as_deref(), Some("x"));
        assert_eq!(only_name(&json!([c("x"), c("y")])), None);
        assert_eq!(only_name(&json!([c("")])), None);
        assert_eq!(only_name(&json!([])), None);
        assert_eq!(only_name(&Value::Null), None);
    }

    #[test]
    fn breakpoints_beside_others() {
        let held = json!([{ "line": 3 }, { "line": 8, "condition": "n > 1" }]);
        let new = || vec![json!({ "line": 8 })];
        assert_eq!(
            joined(Some(&held), new(), Beside::Added),
            [json!({ "line": 8 }), json!({ "line": 3 })]
        );
        assert_eq!(
            joined(Some(&held), new(), Beside::Removed),
            [json!({ "line": 3 })]
        );
        assert_eq!(joined(None, new(), Beside::Added), new());
    }
}
