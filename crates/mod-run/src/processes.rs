//! The JVMs that run on this computer, whoever started them, and whether a
//! debugger can join each one (ADR-0072).
//!
//! All of it is read from what the system tells: nothing is asked of the
//! JVMs, and no debug port is tried, as a JVM that waits for its debugger
//! would take the knock for it. Arguments and variables of a process can hold
//! secrets; they are looked through here and never answered.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

/// Whether a debugger can join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Debug {
    /// It waits for one at `port`.
    Ready,
    /// It took a port of its own choice, which is one of `ports`.
    Which,
    /// It opens its port when `jcmd` asks for it.
    Asleep,
    /// One is there already, or it calls one by itself.
    Taken,
    /// It was started without.
    Off,
}

/// A process as the system lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Raw {
    pub pid: u32,
    pub parent: u32,
    pub up_ms: Option<u64>,
    pub command: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Jvm {
    pub pid: u32,
    /// Main class or the name of its jar.
    pub name: String,
    pub up_ms: Option<u64>,
    pub debug: Debug,
    pub port: Option<u16>,
    /// What it listens on, when it is not said which is the debugger's; most
    /// likely it is the first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<u16>,
    /// The project its code is from, as far as that can be told.
    pub root: Option<String>,
    /// A build tool, a language server or an IDE.
    pub tool: bool,
    /// The run that is this process.
    pub run: Option<String>,
    /// All it listens on, without the debugger's port.
    #[serde(skip)]
    open: Vec<u16>,
    /// The build module its code is from: the name of its folder.
    #[serde(skip)]
    module: Option<String>,
    /// What started it, and what started that: a terminal is one of these.
    #[serde(skip)]
    above: Vec<u32>,
}

/// An application of a project that was not started here: in a terminal, by an
/// agent or by another program.
#[derive(Debug, Clone, Serialize)]
pub struct Outside {
    pub pid: u32,
    /// Main class or the name of its jar.
    pub name: String,
    pub root: String,
    pub module: Option<String>,
    pub up_ms: Option<u64>,
    pub ports: Vec<u16>,
    pub above: Vec<u32>,
    /// The run setting it is started by otherwise.
    pub run: Option<String>,
}

/// What a run setting starts.
#[derive(Debug, Clone, Default)]
pub struct Starts {
    pub run: String,
    pub root: String,
    pub main: Option<String>,
    pub module: Option<String>,
}

/// The run setting for a program: by its main class, or for a jar by its module.
fn setting_of<'a>(j: &Jvm, all: &'a [Starts]) -> Option<&'a Starts> {
    let mut mine = all.iter().filter(|s| j.root.as_ref() == Some(&s.root));
    if let Some(jar) = j.name.strip_suffix(".jar") {
        return mine.find(|s| {
            let Some(m) = s.module.as_deref() else {
                return false;
            };
            let m = m.rsplit([':', '/', '\\']).next().unwrap_or(m);
            // `payments-1.4`, but not `payments-api-1.4`.
            let versioned = jar.strip_prefix(m).is_some_and(|rest| {
                rest.is_empty()
                    || rest
                        .strip_prefix('-')
                        .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
            });
            j.module.as_deref() == Some(m) || versioned
        });
    }
    mine.find(|s| s.main.as_deref() == Some(&j.name))
}

/// The applications of these projects that run without having been started here.
/// One without a port counts only when a run setting knows it: a tool or a test
/// is none.
pub fn outside(
    runs: &[(u32, String, String)],
    roots: &[String],
    settings: &[Starts],
) -> Vec<Outside> {
    look(runs, roots, None, false)
        .into_iter()
        .filter(|j| j.run.is_none() && !j.tool && !is_test(&j.name))
        .filter_map(|j| {
            let run = setting_of(&j, settings).map(|s| s.run.clone());
            if run.is_none() && j.open.is_empty() {
                return None;
            }
            Some(Outside {
                pid: j.pid,
                name: j.name,
                root: j.root?,
                module: j.module,
                up_ms: j.up_ms,
                ports: j.open,
                above: j.above,
                run,
            })
        })
        .collect()
}

/// Asks a process to end, or ends it.
///
/// # Errors
/// It cannot be told.
pub fn end(pid: u32, force: bool) -> Result<(), String> {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, kill};
        let s = if force {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        };
        let pid = i32::try_from(pid).map_err(|e| e.to_string())?;
        match kill(nix::unistd::Pid::from_raw(pid), s) {
            Ok(()) | Err(nix::errno::Errno::ESRCH) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
    #[cfg(not(unix))]
    {
        // A program without a window hears no request to end.
        let _ = force;
        let said = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output()
            .map_err(|e| e.to_string())?;
        if said.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&said.stderr).trim().to_owned())
        }
    }
}

/// Whether a process is there.
pub fn lives(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // One that ended and that nobody asked about yet is not there.
        let state = out("ps", &["-o", "stat=", "-p", &pid.to_string()]);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }
    #[cfg(not(unix))]
    {
        out("tasklist", &["/NH", "/FI", &format!("PID eq {pid}")]).contains(&pid.to_string())
    }
}

/// `…/shop/payments/target/classes`: the folder before what a build makes.
fn module_of(command: &str, cwd: Option<&Path>, root: &str) -> Option<String> {
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root));
    let real = real.to_string_lossy();
    let folder = |path: &str| {
        path.rsplit(['/', '\\'])
            .next()
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
    };
    for r in [root, &real] {
        for (i, _) in command.match_indices(r) {
            let rest = &command[i + r.len()..];
            let end = rest.find([':', ';', ' ', '"']).unwrap_or(rest.len());
            let rest = &rest[..end];
            let made = ["/target/", "/build/", "\\target\\", "\\build\\"]
                .iter()
                .filter_map(|m| rest.find(m))
                .min();
            if let Some(n) = made.and_then(|at| folder(&rest[..at])) {
                return Some(n);
            }
        }
    }
    let within = cwd?.strip_prefix(&*real).ok()?;
    folder(&within.to_string_lossy())
}

/// What the start of a JVM says of the debugger.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Agent {
    port: Option<u16>,
    server: bool,
    on_jcmd: bool,
}

/// Reads `-agentlib:jdwp=…` or the older `-Xrunjdwp:…`, on a command line or
/// in `JAVA_TOOL_OPTIONS`.
fn agent(text: &str) -> Option<Agent> {
    let options = ["-agentlib:jdwp=", "-Xrunjdwp:"]
        .iter()
        .find_map(|mark| text.split_once(mark))?
        .1;
    let options = options
        .split(|c: char| c.is_whitespace() || c == '"')
        .next()
        .unwrap_or_default();
    let mut a = Agent::default();
    for o in options.split(',') {
        match o.split_once('=') {
            Some(("address", at)) => {
                a.port = at
                    .rsplit(':')
                    .next()
                    .and_then(|p| p.parse().ok())
                    .filter(|p| *p != 0);
            }
            Some(("server", v)) => a.server = v == "y",
            Some(("onjcmd", v)) => a.on_jcmd = v == "y",
            _ => {}
        }
    }
    Some(a)
}

/// The Java program a command line starts with, and what follows it.
fn java(command: &str) -> Option<(&str, &str)> {
    let command = command.trim();
    let (program, rest) = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"')?
    } else {
        // A path may have blanks, so it ends at its own name.
        let end = ["java.exe", "javaw.exe", "java"].iter().find_map(|name| {
            command.match_indices(name).find_map(|(i, _)| {
                let end = i + name.len();
                let begins = i == 0 || command[..i].ends_with(['/', '\\']);
                let ends = command[end..].is_empty() || command[end..].starts_with(' ');
                (begins && ends).then_some(end)
            })
        })?;
        command.split_at(end)
    };
    let name = program.rsplit(['/', '\\']).next()?;
    // `sh -c /usr/bin/java`, `tail /opt/java`: another program named it.
    let other = program.contains(" -") || program.contains(" /");
    (matches!(name, "java" | "java.exe" | "javaw.exe") && !other).then_some((program, rest))
}

/// The command line with what its `@files` hold: build tools and IDEs put a
/// long class path there, and the main class with it.
fn unfolded(command: String) -> String {
    const LONGEST: u64 = 4 << 20;
    if !command.contains(" @") {
        return command;
    }
    command
        .split(' ')
        .map(|w| {
            w.strip_prefix('@')
                .map(Path::new)
                .filter(|p| p.is_absolute())
                .filter(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() < LONGEST))
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map_or_else(
                    || w.to_owned(),
                    |t| {
                        t.replace(['"', '\n', '\r'], " ")
                            .replace("\\\\", "\\")
                            .trim()
                            .to_owned()
                    },
                )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Options of `java` whose value is a word of its own.
const WITH_VALUE: &[&str] = &[
    "-cp",
    "-classpath",
    "--class-path",
    "-p",
    "--module-path",
    "--upgrade-module-path",
    "--add-modules",
    "--add-exports",
    "--add-opens",
    "--add-reads",
    "--patch-module",
    "--limit-modules",
    "--enable-native-access",
];

/// The main class, or the file name of the jar.
fn main_of(rest: &str) -> Option<String> {
    let mut words = rest.split_whitespace();
    while let Some(w) = words.next() {
        match w {
            "-jar" => {
                let after = rest.split_once("-jar")?.1.trim_start();
                let jar = after.find(".jar").map_or(after, |i| &after[..i + 4]);
                let jar = jar.trim_matches('"');
                return Some(jar.rsplit(['/', '\\']).next().unwrap_or(jar).to_owned());
            }
            "-m" | "--module" => {
                let m = words.next()?;
                return Some(m.split_once('/').map_or(m, |(_, class)| class).to_owned());
            }
            w if WITH_VALUE.contains(&w) => {
                words.next();
            }
            w if w.starts_with('-') || w.starts_with('@') => {}
            w => return Some(w.to_owned()),
        }
    }
    None
}

/// Programs one works with, not on.
fn is_tool(name: &str) -> bool {
    [
        "org.gradle.launcher.",
        "org.gradle.wrapper.",
        "gradle-wrapper.jar",
        "org.codehaus.plexus.classworlds.",
        "org.apache.maven.wrapper.",
        "maven-wrapper.jar",
        "org.eclipse.equinox.launcher",
        "org.jetbrains.kotlin.daemon.",
        "org.jetbrains.jps.",
        "com.intellij.",
        "com.jetbrains.",
        "jdk.jcmd",
        "sun.tools.",
    ]
    .iter()
    .any(|t| name.starts_with(t))
}

/// What tests run in; their ports are their own.
fn is_test(name: &str) -> bool {
    [
        "surefire",
        "worker.org.gradle.",
        "org.junit.",
        "JUnitStarter",
    ]
    .iter()
    .any(|t| name.contains(t))
}

/// A Java that an extension of an editor brought along runs that extension.
fn of_editor(program: &str) -> bool {
    program.replace('\\', "/").contains("/extensions/")
}

/// The project whose classes come first on the command line, else the one the
/// process was started in.
fn root_of(command: &str, cwd: Option<&Path>, roots: &[(String, String)]) -> Option<String> {
    let at = |root: &str| {
        command
            .match_indices(root)
            .find(|(i, _)| {
                let after = command[i + root.len()..].chars().next();
                after.is_none_or(|c| matches!(c, '/' | '\\' | ':' | ';' | ' ' | '"'))
            })
            .map(|(i, _)| i)
    };
    roots
        .iter()
        .filter_map(|(as_given, real)| {
            let i = at(as_given).into_iter().chain(at(real)).min()?;
            Some((i, usize::MAX - real.len(), as_given))
        })
        .min()
        .map(|(_, _, r)| r.clone())
        .or_else(|| {
            let cwd = cwd?;
            roots
                .iter()
                .filter(|(given, real)| cwd.starts_with(real) || cwd.starts_with(given))
                .max_by_key(|(_, real)| real.len())
                .map(|(given, _)| given.clone())
        })
}

fn out(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// `pid ppid etime args` rows.
fn parse_ps(text: &str) -> Vec<Raw> {
    text.lines()
        .filter_map(|l| {
            let mut rest = l.trim_start();
            let mut word = || {
                let (w, r) = rest.split_once(char::is_whitespace)?;
                rest = r.trim_start();
                Some(w)
            };
            let (pid, parent) = (word()?.parse().ok()?, word()?.parse().ok()?);
            let up_ms = crate::sys::parse_time(word()?);
            Some(Raw {
                pid,
                parent,
                up_ms,
                command: rest.to_owned(),
            })
        })
        .collect()
}

/// What `Get-CimInstance Win32_Process | ConvertTo-Json` says.
fn parse_cim(text: &str) -> Vec<Raw> {
    let id = |v: &serde_json::Value, k: &str| {
        v.get(k)
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    serde_json::from_str::<Vec<serde_json::Value>>(text)
        .unwrap_or_default()
        .iter()
        .filter_map(|v| {
            Some(Raw {
                pid: id(v, "ProcessId")?,
                parent: id(v, "ParentProcessId")?,
                up_ms: None,
                command: v.get("CommandLine")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

/// One's own processes.
fn all() -> Vec<Raw> {
    if cfg!(windows) {
        return parse_cim(&out(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "[Console]::OutputEncoding=[Text.Encoding]::UTF8; @(Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,CommandLine) | ConvertTo-Json -Compress",
            ],
        ));
    }
    parse_ps(&out("ps", &["xww", "-o", "pid=,ppid=,etime=,args="]))
}

/// `p<pid>` and `n<name>` lines of `lsof -Fpn`.
fn parse_lsof(text: &str) -> Vec<(u32, String)> {
    let mut pid = 0;
    let mut found = Vec::new();
    for l in text.lines() {
        if let Some(p) = l.strip_prefix('p') {
            pid = p.parse().unwrap_or(0);
        } else if let Some(n) = l.strip_prefix('n') {
            found.push((pid, n.to_owned()));
        }
    }
    found
}

/// `TCP address:port 0.0.0.0:0 STATE pid`; the word for the state is in the
/// language of the system, so what listens is known by its far end.
fn parse_netstat(text: &str) -> Vec<(u32, u16)> {
    text.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let far = *w.get(2)?;
            if w.len() < 5 || !(far == "0.0.0.0:0" || far == "[::]:0") {
                return None;
            }
            Some((
                w.last()?.parse().ok()?,
                w[1].rsplit(':').next()?.parse().ok()?,
            ))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn sockets(pids: &[u32]) -> Vec<(u32, u16)> {
    // inode → port of what listens (state 0A).
    let mut open = HashMap::new();
    for f in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for l in std::fs::read_to_string(f).unwrap_or_default().lines() {
            let w: Vec<&str> = l.split_whitespace().collect();
            if let (Some(at), Some(&"0A"), Some(inode)) = (w.get(1), w.get(3), w.get(9))
                && let Some(port) = at
                    .rsplit(':')
                    .next()
                    .and_then(|p| u16::from_str_radix(p, 16).ok())
            {
                open.insert(format!("socket:[{inode}]"), port);
            }
        }
    }
    let mut found = Vec::new();
    for &pid in pids {
        let mut mine: Vec<(u32, u16)> = std::fs::read_dir(format!("/proc/{pid}/fd"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| {
                let to = std::fs::read_link(f.path()).ok()?;
                let port = open.get(to.to_string_lossy().as_ref())?;
                Some((f.file_name().to_str()?.parse().ok()?, *port))
            })
            .collect();
        mine.sort_unstable();
        found.extend(mine.into_iter().map(|(_, port)| (pid, port)));
    }
    found
}

#[cfg(not(target_os = "linux"))]
fn sockets(pids: &[u32]) -> Vec<(u32, u16)> {
    if cfg!(windows) {
        return parse_netstat(&out("netstat", &["-ano", "-p", "TCP"]))
            .into_iter()
            .chain(parse_netstat(&out("netstat", &["-ano", "-p", "TCPv6"])))
            .filter(|(p, _)| pids.contains(p))
            .collect();
    }
    let list = joined(pids);
    parse_lsof(&out(
        "/usr/sbin/lsof",
        &["-nP", "-a", "-iTCP", "-sTCP:LISTEN", "-Fpn", "-p", &list],
    ))
    .into_iter()
    .filter_map(|(p, n)| Some((p, n.rsplit(':').next()?.parse().ok()?)))
    .collect()
}

/// What each listens on, in the order it was opened: the port of the debugger
/// is open before the application begins.
fn listens(pids: &[u32]) -> BTreeMap<u32, Vec<u16>> {
    let mut m: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    if pids.is_empty() {
        return m;
    }
    for (pid, port) in sockets(pids) {
        let ports = m.entry(pid).or_default();
        if !ports.contains(&port) {
            ports.push(port);
        }
    }
    m
}

fn joined(pids: &[u32]) -> String {
    pids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// The folder each was started in. Windows does not tell.
fn folders(pids: &[u32]) -> HashMap<u32, PathBuf> {
    if pids.is_empty() || cfg!(windows) {
        return HashMap::new();
    }
    if cfg!(target_os = "linux") {
        return pids
            .iter()
            .filter_map(|p| Some((*p, std::fs::read_link(format!("/proc/{p}/cwd")).ok()?)))
            .collect();
    }
    parse_lsof(&out(
        "/usr/sbin/lsof",
        &["-nP", "-a", "-d", "cwd", "-Fpn", "-p", &joined(pids)],
    ))
    .into_iter()
    .map(|(p, n)| (p, PathBuf::from(n)))
    .collect()
}

/// A debugger given by `JAVA_TOOL_OPTIONS` or `JDK_JAVA_OPTIONS`.
fn agents_of_variables(pids: &[u32]) -> HashMap<u32, Agent> {
    let of = |text: &str| {
        ["JAVA_TOOL_OPTIONS=", "JDK_JAVA_OPTIONS="]
            .iter()
            .find_map(|name| agent(text.split_once(name)?.1))
    };
    if pids.is_empty() || cfg!(windows) {
        return HashMap::new();
    }
    if cfg!(target_os = "linux") {
        return pids
            .iter()
            .filter_map(|p| {
                let t = std::fs::read(format!("/proc/{p}/environ")).ok()?;
                Some((*p, of(&String::from_utf8_lossy(&t))?))
            })
            .collect();
    }
    out("ps", &["-Eww", "-o", "pid=,command=", "-p", &joined(pids)])
        .lines()
        .filter_map(|l| {
            let (pid, text) = l.trim_start().split_once(' ')?;
            Some((pid.parse().ok()?, of(text)?))
        })
        .collect()
}

/// In a container of this computer: its files and ports are others.
fn elsewhere(pid: u32) -> bool {
    let space = |p: &str| std::fs::read_link(format!("/proc/{p}/ns/mnt")).ok();
    cfg!(target_os = "linux")
        && matches!((space("self"), space(&pid.to_string())), (Some(a), Some(b)) if a != b)
}

fn state(agent: Option<Agent>, ports: &[u16]) -> (Debug, Option<u16>) {
    let Some(a) = agent else {
        return (Debug::Off, None);
    };
    let open = a.port.is_some_and(|p| ports.contains(&p));
    match a.port {
        Some(_) if a.server && open => (Debug::Ready, a.port),
        // It opens only once it is asked, and then on the port it was given.
        _ if a.on_jcmd => (Debug::Asleep, a.port),
        // Even an only port may be the application's: while a debugger is there
        // its own is closed.
        None if a.server && !ports.is_empty() => (Debug::Which, None),
        _ => (Debug::Taken, a.port),
    }
}

/// Every JVM of the person on this computer. `runs` are the processes of the
/// run manager, each with its project.
pub fn list(runs: &[(u32, String, String)], roots: &[String], jcmd: Option<&Path>) -> Vec<Jvm> {
    look(runs, roots, jcmd, true)
}

/// Without `tools`, build tools and IDEs are passed over before more is asked of the system.
fn look(
    runs: &[(u32, String, String)],
    roots: &[String],
    jcmd: Option<&Path>,
    tools: bool,
) -> Vec<Jvm> {
    let mut all = all();
    for r in &mut all {
        if java(&r.command).is_some() {
            r.command = unfolded(std::mem::take(&mut r.command));
        }
    }
    let parents: HashMap<u32, u32> = all.iter().map(|r| (r.pid, r.parent)).collect();
    let above = |pid: u32| {
        std::iter::successors(Some(pid), |p| parents.get(p).copied().filter(|n| n != p)).take(32)
    };
    let found: Vec<(&Raw, &str, &str)> = all
        .iter()
        .filter(|r| !elsewhere(r.pid))
        .filter_map(|r| java(&r.command).map(|(program, rest)| (r, program, rest)))
        .filter(|(_, program, rest)| {
            tools || !(of_editor(program) || main_of(rest).is_some_and(|n| is_tool(&n)))
        })
        .collect();
    if found.is_empty() {
        return Vec::new();
    }
    let pids: Vec<u32> = found.iter().map(|(r, _, _)| r.pid).collect();
    let quiet: Vec<u32> = found
        .iter()
        .filter(|(r, _, _)| agent(&r.command).is_none())
        .map(|(r, _, _)| r.pid)
        .collect();
    let (mut ports, mut cwds, mut hidden) = (BTreeMap::new(), HashMap::new(), HashMap::new());
    std::thread::scope(|s| {
        s.spawn(|| ports = listens(&pids));
        s.spawn(|| cwds = folders(&pids));
        s.spawn(|| hidden = agents_of_variables(&quiet));
    });
    let named = |rest: &str| main_of(rest).filter(|n| !n.contains(['/', '\\', ':']));
    // Of a class path with blanks the list does not say where it ends.
    let names = match jcmd {
        Some(jcmd) if found.iter().any(|(_, _, rest)| named(rest).is_none()) => {
            parse_jcmd(&out(&jcmd.to_string_lossy(), &["-l"]))
        }
        _ => HashMap::new(),
    };
    let roots: Vec<(String, String)> = roots
        .iter()
        .map(|r| {
            let real = std::fs::canonicalize(r)
                .map_or_else(|_| r.clone(), |p| p.to_string_lossy().into_owned());
            (r.clone(), real)
        })
        .collect();
    let mut jvms: Vec<Jvm> = found
        .into_iter()
        .map(|(r, program, rest)| {
            let run = runs.iter().find(|(p, _, _)| above(r.pid).any(|x| x == *p));
            let name = named(rest)
                .or_else(|| names.get(&r.pid).cloned())
                .unwrap_or_else(|| "java".to_owned());
            let agent = agent(&r.command).or_else(|| hidden.get(&r.pid).copied());
            let mine = ports.get(&r.pid).map_or(&[][..], Vec::as_slice);
            let (debug, port) = state(agent, mine);
            let tool = is_tool(&name) || of_editor(program);
            let cwd = cwds.get(&r.pid).map(PathBuf::as_path);
            let root = run
                .map(|(_, _, root)| root.clone())
                .or_else(|| root_of(&r.command, cwd, &roots));
            Jvm {
                open: mine.iter().copied().filter(|p| Some(*p) != port).collect(),
                module: root
                    .as_ref()
                    .and_then(|root| module_of(&r.command, cwd, root)),
                above: above(r.pid).skip(1).collect(),
                pid: r.pid,
                up_ms: r.up_ms,
                debug,
                port,
                ports: if debug == Debug::Which {
                    mine.to_vec()
                } else {
                    Vec::new()
                },
                root,
                // The build tool above an application is not that application.
                run: run.filter(|_| !tool).map(|(_, key, _)| key.clone()),
                tool,
                name,
            }
        })
        .collect();
    jvms.sort_by_key(|j| (j.up_ms.unwrap_or(u64::MAX), j.pid));
    jvms
}

/// `pid main arguments` rows; a jar is named by its path.
fn parse_jcmd(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter_map(|l| {
            let (pid, rest) = l.split_once(' ')?;
            let main = match rest.find(".jar") {
                Some(i) if rest.starts_with(['/', '\\']) || rest.get(1..2) == Some(":") => {
                    &rest[..i + 4]
                }
                _ => rest.split_whitespace().next()?,
            };
            let main = main.rsplit(['/', '\\']).next()?;
            Some((pid.parse().ok()?, main.to_owned()))
        })
        .collect()
}

/// Asks a JVM that was started with `onjcmd=y` to open its debug port.
///
/// # Errors
/// It cannot be asked, or opened none.
pub fn wake(jcmd: &Path, pid: u32) -> Result<u16, String> {
    let said = Command::new(jcmd)
        .args([&pid.to_string(), "VM.start_java_debugging"])
        .output()
        .map_err(|e| format!("jcmd could not run: {e}"))?;
    let text = String::from_utf8_lossy(&said.stdout).into_owned();
    parse_wake(&text).ok_or_else(|| {
        let all = format!("{text}{}", String::from_utf8_lossy(&said.stderr));
        let last = all.lines().map(str::trim).rfind(|l| !l.is_empty());
        format!(
            "the application opened no debug port: {}",
            last.unwrap_or("it did not answer")
        )
    })
}

/// `Transport : dt_socket`, `Address : *:5005`.
fn parse_wake(text: &str) -> Option<u16> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("Address"))?
        .rsplit(':')
        .next()?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_debugger_is_read_in_every_spelling() {
        let port = |t: &str| agent(t).unwrap().port;
        assert_eq!(
            port("java -agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005 A"),
            Some(5005)
        );
        assert_eq!(
            port("-Xdebug -Xrunjdwp:transport=dt_socket,address=8000,server=y A"),
            Some(8000)
        );
        assert_eq!(
            port("-agentlib:jdwp=server=y,address=[::1]:8001 A"),
            Some(8001)
        );
        assert_eq!(port("-agentlib:jdwp=transport=dt_socket,server=y A"), None);
        assert_eq!(port("-agentlib:jdwp=server=y,address=127.0.0.1:0 A"), None);
        assert!(agent("java -Xmx1g A address=5005").is_none());
    }

    #[test]
    fn who_can_join() {
        let of = |t: &str, ports: &[u16]| state(agent(t), ports);
        let server = "-agentlib:jdwp=transport=dt_socket,server=y,address=5005";
        assert_eq!(of(server, &[5005, 8080]), (Debug::Ready, Some(5005)));
        // It closes the port while a debugger is there.
        assert_eq!(of(server, &[8080]), (Debug::Taken, Some(5005)));
        let calls = "-agentlib:jdwp=transport=dt_socket,address=127.0.0.1:60123";
        assert_eq!(of(calls, &[8080]).0, Debug::Taken);
        let free = "-agentlib:jdwp=transport=dt_socket,server=y";
        assert_eq!(of(free, &[8080]), (Debug::Which, None));
        assert_eq!(of(free, &[52000, 8080]), (Debug::Which, None));
        let asleep = "-agentlib:jdwp=server=y,onjcmd=y,address=5005";
        assert_eq!(of(asleep, &[8080]).0, Debug::Asleep);
        assert_eq!(of(asleep, &[5005]), (Debug::Ready, Some(5005)));
        assert_eq!(of("-Xmx1g", &[8080]).0, Debug::Off);
    }

    #[test]
    fn java_programs_and_their_names() {
        let name = |c: &str| java(c).and_then(|(_, rest)| main_of(rest));
        assert_eq!(
            name("/opt/jdk 21/bin/java -Xmx1g -cp /a:/b shop.Till --x=1").unwrap(),
            "shop.Till"
        );
        assert_eq!(
            name("java -jar /srv/my app/shop.jar --port=1").unwrap(),
            "shop.jar"
        );
        assert_eq!(
            name("java --add-opens java.base/java.lang=ALL-UNNAMED -m shop/shop.Main").unwrap(),
            "shop.Main"
        );
        assert_eq!(
            name("\"C:\\Program Files\\Java\\bin\\java.exe\" -cp x a.B").unwrap(),
            "a.B"
        );
        for other in [
            "/bin/zsh -c /usr/bin/java -version",
            "tail /opt/java x",
            "/opt/javac A.java",
            "node java.js",
        ] {
            assert!(java(other).is_none(), "{other}");
        }
        assert!(is_tool("org.gradle.launcher.daemon.bootstrap.GradleDaemon"));
        assert!(!is_tool("shop.Till"));
        assert!(of_editor("/home/a/.vscode/extensions/x-1/jre/bin/java"));
    }

    #[test]
    fn a_file_of_arguments_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("spring.args");
        std::fs::write(&file, "\"/w/shop/target/classes:/m2/a.jar\"\n").unwrap();
        let c = unfolded(format!("java -cp @{} shop.App @none", file.display()));
        assert_eq!(main_of(java(&c).unwrap().1).unwrap(), "shop.App");
        assert!(c.contains("/w/shop/target/classes") && c.ends_with("@none"));
    }

    #[test]
    fn the_project_is_that_of_the_first_classes() {
        let roots: Vec<(String, String)> = ["/w/shop", "/w/shop/api", "/w/lib"]
            .map(|r| (r.to_owned(), r.to_owned()))
            .to_vec();
        let of = |c: &str, cwd: Option<&str>| root_of(c, cwd.map(Path::new), &roots);
        assert_eq!(
            of(
                "java -cp /w/shop/api/target/classes:/w/lib/x.jar A",
                Some("/w/lib")
            )
            .unwrap(),
            "/w/shop/api"
        );
        assert_eq!(
            of("java -cp out A", Some("/w/shop/web")).unwrap(),
            "/w/shop"
        );
        assert!(of("java -cp /w/shopping/out A", Some("/tmp")).is_none());
    }

    #[test]
    fn what_the_system_tells() {
        let ps = parse_ps("  12     1    01-02:03:04 /bin/java -cp a b\n 7 1 00:05 /sbin/x\n");
        assert_eq!(ps[0].command, "/bin/java -cp a b");
        assert_eq!(ps[0].up_ms, Some(93_784_000));
        assert_eq!(ps[1].up_ms, Some(5000));
        let cim = parse_cim(
            r#"[{"ProcessId":4,"ParentProcessId":0,"CommandLine":null},{"ProcessId":9,"ParentProcessId":4,"CommandLine":"java A"}]"#,
        );
        assert_eq!(cim.len(), 1);
        assert_eq!(
            parse_lsof("p12\nf5\nn127.0.0.1:5005\nn*:8080\np13\nn/w"),
            [
                (12, "127.0.0.1:5005".to_owned()),
                (12, "*:8080".to_owned()),
                (13, "/w".to_owned())
            ]
        );
        assert_eq!(
            parse_netstat(
                "  TCP    0.0.0.0:135  0.0.0.0:0   ABHÖREN  900\n  TCP  [::]:8080  [::]:0  LISTENING  12\n  TCP  1.1.1.1:5  2.2.2.2:443 ESTABLISHED 3"
            ),
            [(900, 135), (12, 8080)]
        );
        let jcmd = parse_jcmd("12 shop.Till --token abc\n13 /srv/my app/shop.jar x\n");
        assert_eq!(jcmd[&12], "shop.Till");
        assert_eq!(jcmd[&13], "shop.jar");
        assert_eq!(
            parse_wake(
                "12:\nDebugging has been started.\nTransport : dt_socket\nAddress : *:5005\n"
            ),
            Some(5005)
        );
        assert_eq!(parse_wake("12:\nNo debug option specified"), None);
    }

    #[test]
    fn a_program_from_elsewhere_finds_its_run_setting() {
        let jvm = |name: &str, module: Option<&str>| Jvm {
            pid: 1,
            name: name.into(),
            up_ms: None,
            debug: Debug::Off,
            port: None,
            ports: Vec::new(),
            root: Some("/pretend/shop".into()),
            tool: false,
            run: None,
            open: Vec::new(),
            module: module.map(Into::into),
            above: Vec::new(),
        };
        let one = |run: &str, root: &str, main: &str, module: &str| Starts {
            run: run.into(),
            root: root.into(),
            main: Some(main.into()),
            module: Some(module.into()),
        };
        let all = [
            one("other", "/pretend/bank", "shop.App", "payments"),
            one("pay", "/pretend/shop", "shop.App", ":payments"),
            one("till", "/pretend/shop", "shop.till.TillKt", "till"),
        ];
        let is = |j: Jvm| setting_of(&j, &all).map(|s| s.run.clone());
        assert_eq!(is(jvm("shop.App", None)).as_deref(), Some("pay"));
        assert_eq!(is(jvm("shop.till.TillKt", None)).as_deref(), Some("till"));
        assert_eq!(is(jvm("app.jar", Some("till"))).as_deref(), Some("till"));
        assert_eq!(is(jvm("payments-1.4.jar", None)).as_deref(), Some("pay"));
        assert_eq!(is(jvm("payments-api-1.4.jar", None)), None);
        assert_eq!(is(jvm("shop.Other", None)), None);
        assert!(is_test("surefirebooter-2026.jar"));
        assert!(is_test(
            "worker.org.gradle.process.internal.worker.GradleWorkerMain"
        ));
        assert!(!is_test("shop.App"));
    }

    #[test]
    fn the_module_is_the_folder_before_what_a_build_makes() {
        let of = |c: &str| module_of(c, None, "/pretend/shop");
        let maven = "java -cp /pretend/lib.jar:/pretend/shop/svc/pay/target/classes:/x shop.App";
        assert_eq!(of(maven).as_deref(), Some("pay"));
        let gradle = "java -jar /pretend/shop/till/build/libs/till.jar";
        assert_eq!(of(gradle).as_deref(), Some("till"));
        assert_eq!(of("java -jar /pretend/shop/target/shop.jar"), None);
        let at = Path::new("/pretend/shop/till");
        assert_eq!(
            module_of("java App", Some(at), "/pretend/shop").as_deref(),
            Some("till")
        );
    }
}
