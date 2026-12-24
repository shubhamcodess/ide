//! What a running application does with its time and memory, asked of the
//! JDK's own tools: threads (`Thread.print`), objects (`GC.class_histogram`,
//! `GC.heap_dump`) and a profile (Java Flight Recorder). Nothing is added to
//! the application and nothing runs until it is asked for.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::logs::{Frame, Sources};

/// The recording's name inside the JVM.
const RECORDING: &str = "ide";
/// Parts of the call tree below this share of all samples are left out.
const LEAST: f64 = 0.004;
const HOT_KEPT: usize = 200;
/// A request through the usual frameworks is deeper than the 64 frames the
/// JDK keeps, and one's own code is at the far end of it.
const DEPTH: &str = "256";
const EVENTS: &str = "jdk.ExecutionSample,jdk.ObjectAllocationSample,jdk.SocketRead,\
jdk.SocketWrite,jdk.FileRead,jdk.FileWrite,jdk.JavaMonitorEnter,jdk.ThreadPark,\
jdk.ThreadSleep,jdk.GarbageCollection,jdk.GCHeapSummary,jdk.CPULoad,jdk.ExceptionStatistics";

fn tool(bin: &Path, name: &str) -> Command {
    Command::new(bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

/// Asks the JVM one thing; its answer, without the line that repeats the pid.
fn ask(bin: &Path, pid: u32, args: &[&str]) -> Result<String, String> {
    let out = tool(bin, "jcmd")
        .arg(pid.to_string())
        .args(args)
        .output()
        .map_err(|e| format!("jcmd could not run: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let why = format!("{text}{err}");
        return Err(format!("the JVM did not answer: {}", why.trim()));
    }
    Ok(text
        .split_once('\n')
        .map_or(String::new(), |(_, rest)| rest.to_owned()))
}

// ---------------------------------------------------------------------------
// Threads

/// A thread as it stood.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Thread {
    pub name: String,
    /// `RUNNABLE`, `WAITING`, …; empty for the JVM's own.
    pub state: String,
    pub daemon: bool,
    pub cpu_ms: u64,
    pub frames: Vec<Frame>,
    /// Locks it holds, by address.
    pub holds: Vec<String>,
    /// The lock it cannot get, by address.
    pub blocked_on: Option<String>,
    /// Who holds that lock.
    pub blocked_by: Option<String>,
}

fn frame_of(at: &str) -> Option<Frame> {
    let (what, place) = at.strip_suffix(')')?.split_once('(')?;
    let (class, method) = what.rsplit_once('.')?;
    // `java.base@21.0.10/Reference.java:246` or `Hot.java:1`.
    let place = place.rsplit_once('/').map_or(place, |(_, p)| p);
    let (file, line) = place.split_once(':').unwrap_or((place, "0"));
    Some(Frame {
        class: class.to_owned(),
        method: method.to_owned(),
        file: file.to_owned(),
        line: line.parse().unwrap_or(0),
        source: None,
    })
}

fn lock_in(line: &str) -> Option<String> {
    let (_, rest) = line.split_once('<')?;
    rest.split_once('>').map(|(a, _)| a.to_owned())
}

/// Reads a thread dump; also what it says about a deadlock.
#[must_use]
pub fn parse_threads(text: &str) -> (Vec<Thread>, bool) {
    let mut out: Vec<Thread> = Vec::new();
    let mut deadlock = false;
    let mut inside = false;
    for line in text.lines() {
        // What follows repeats the stacks of the threads in it.
        if line.starts_with("Found ") && line.contains("deadlock") {
            deadlock = true;
            break;
        }
        if line.starts_with('"') {
            let Some(end) = line.rfind("\" ") else {
                continue;
            };
            let rest = &line[end + 2..];
            let cpu = rest
                .split_once("cpu=")
                .and_then(|(_, r)| r.split_once("ms"))
                .and_then(|(n, _)| n.split('.').next()?.parse().ok());
            out.push(Thread {
                name: line[1..end].to_owned(),
                daemon: rest.contains(" daemon "),
                cpu_ms: cpu.unwrap_or(0),
                ..Thread::default()
            });
            inside = true;
            continue;
        }
        let Some(t) = out.last_mut().filter(|_| inside) else {
            continue;
        };
        let l = line.trim();
        if let Some(s) = l.strip_prefix("java.lang.Thread.State: ") {
            s.split(' ').next().unwrap_or(s).clone_into(&mut t.state);
        } else if let Some(at) = l.strip_prefix("at ") {
            t.frames.extend(frame_of(at));
        } else if l.starts_with("- locked") {
            t.holds.extend(lock_in(l));
        } else if l.starts_with("- waiting to lock") {
            t.blocked_on = lock_in(l);
        } else if l.starts_with("Locked ownable") {
            inside = false;
        }
    }
    let holders: HashMap<String, String> = out
        .iter()
        .flat_map(|t| t.holds.iter().map(|h| (h.clone(), t.name.clone())))
        .collect();
    for t in &mut out {
        t.blocked_by = t
            .blocked_on
            .as_ref()
            .and_then(|l| holders.get(l))
            .filter(|n| **n != t.name)
            .cloned();
    }
    (out, deadlock)
}

/// All threads of the process.
pub fn threads(bin: &Path, pid: u32) -> Result<(Vec<Thread>, bool), String> {
    Ok(parse_threads(&ask(bin, pid, &["Thread.print", "-l"])?))
}

// ---------------------------------------------------------------------------
// Memory

/// Objects of one class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Objects {
    pub class: String,
    pub count: u64,
    pub bytes: u64,
}

/// `[B` and `[Ljava.lang.String;` as people write them.
fn plain_class(raw: &str) -> String {
    let dims = raw.chars().take_while(|c| *c == '[').count();
    if dims == 0 {
        return raw.to_owned();
    }
    let rest = &raw[dims..];
    let name = match rest {
        "B" => "byte",
        "C" => "char",
        "D" => "double",
        "F" => "float",
        "I" => "int",
        "J" => "long",
        "S" => "short",
        "Z" => "boolean",
        _ => rest.trim_start_matches('L').trim_end_matches(';'),
    };
    format!("{name}{}", "[]".repeat(dims))
}

/// Reads a class histogram.
#[must_use]
pub fn parse_histogram(text: &str) -> Vec<Objects> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            w.next()?.strip_suffix(':')?.parse::<u32>().ok()?;
            Some(Objects {
                count: w.next()?.parse().ok()?,
                bytes: w.next()?.parse().ok()?,
                class: plain_class(w.next()?),
            })
        })
        .collect()
}

/// What lives on the heap, by class. The JVM collects garbage first.
pub fn histogram(bin: &Path, pid: u32) -> Result<Vec<Objects>, String> {
    Ok(parse_histogram(&ask(bin, pid, &["GC.class_histogram"])?))
}

/// A path as `jcmd` reads it: it splits what it gets at blanks.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy())
}

/// Writes the whole heap to a file; how big it is.
pub fn heap_dump(bin: &Path, pid: u32, to: &Path) -> Result<u64, String> {
    let said = ask(bin, pid, &["GC.heap_dump", &quoted(to)])?;
    std::fs::metadata(to)
        .map(|m| m.len())
        .map_err(|_| format!("the heap was not written: {}", said.trim()))
}

// ---------------------------------------------------------------------------
// Profile

/// Starts a recording. If the application ends before it is stopped, it is
/// written to `to` all the same.
pub fn record(bin: &Path, pid: u32, to: &Path) -> Result<(), String> {
    // Only heard before the first recording; without it stacks are shorter.
    let _ = ask(bin, pid, &["JFR.configure", &format!("stackdepth={DEPTH}")]);
    let name = format!("name={RECORDING}");
    let file = format!("filename={}", quoted(to));
    let start = [
        "JFR.start",
        &name,
        "settings=profile",
        "dumponexit=true",
        &file,
    ];
    let said = ask(bin, pid, &start)?;
    if said.contains("Started recording") {
        Ok(())
    } else {
        Err(format!("the recording did not start: {}", said.trim()))
    }
}

/// The JVM options that record from its very start.
#[must_use]
pub fn from_start(to: &Path) -> Vec<String> {
    vec![
        format!("-XX:FlightRecorderOptions=stackdepth={DEPTH}"),
        format!(
            "-XX:StartFlightRecording=name={RECORDING},settings=profile,dumponexit=true,filename={}",
            to.to_string_lossy()
        ),
    ]
}

/// Ends the recording and writes it to a file.
pub fn finish(bin: &Path, pid: u32, to: &Path) -> Result<(), String> {
    let name = format!("name={RECORDING}");
    let file = format!("filename={}", quoted(to));
    let said = ask(bin, pid, &["JFR.stop", &name, &file])?;
    if to.is_file() {
        Ok(())
    } else {
        Err(format!("the recording was not written: {}", said.trim()))
    }
}

/// Ends the recording; nothing of it is kept.
pub fn discard(bin: &Path, pid: u32, file: &Path) -> Result<(), String> {
    finish(bin, pid, file)?;
    std::fs::remove_file(file).map_err(|e| e.to_string())
}

/// A method in the call tree, with what it called.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Call {
    pub class: String,
    pub method: String,
    pub line: u32,
    pub total: u64,
    /// Samples in the method itself.
    pub own: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub calls: Vec<Call>,
}

/// A method over the whole recording.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Hot {
    pub class: String,
    pub method: String,
    pub line: u32,
    pub own: u64,
    pub total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Memory asked for, by class.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Allocated {
    pub class: String,
    pub bytes: u64,
    /// The method that asked for most of it.
    pub by: Option<Hot>,
}

/// Something threads stood still for.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Wait {
    /// `network`, `file`, `lock`, `queue` or `sleep`.
    pub kind: &'static str,
    /// The address, the file or the class of the lock.
    pub what: String,
    pub count: u64,
    pub ms: f64,
    pub longest_ms: f64,
    /// The person's own method that waited, or else the library's.
    pub by: Option<Hot>,
    /// The library in between, as a driver.
    pub through: Option<String>,
}

/// One line of the person's own code.
#[derive(Debug, Clone, Default, Serialize)]
pub struct HotLine {
    pub line: u32,
    /// Samples in it and in what it calls.
    pub samples: u64,
    pub wait_ms: f64,
}

/// How the application did over the whole recording.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Facts {
    pub seconds: f64,
    /// Percent of the whole computer.
    pub cpu: Option<f64>,
    pub cpu_most: Option<f64>,
    pub collections: u64,
    pub pauses_ms: f64,
    pub longest_pause_ms: f64,
    pub heap_most: u64,
    pub exceptions: u64,
}

/// What a recording says.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Profile {
    pub samples: u64,
    pub facts: Facts,
    pub waits: Vec<Wait>,
    /// By source file.
    pub lines: BTreeMap<String, Vec<HotLine>>,
    pub hot: Vec<Hot>,
    pub calls: Vec<Call>,
    pub allocated: Vec<Allocated>,
    /// Samples of each thread, those of a pool together; all of them, also
    /// when only one was asked for.
    pub threads: BTreeMap<String, u64>,
}

type Method = (String, String);
/// Methods that asked for memory: a line of each and the bytes.
type Askers = HashMap<Method, (u32, u64)>;

/// Reads `jfr print` as it comes: a recording of a minute is tens of
/// megabytes of text, so only the sums are kept.
#[derive(Default)]
struct Reader<'a> {
    out: Profile,
    /// Where the person's own code is; told by the package without it.
    sources: Option<&'a mut Sources>,
    own: HashMap<String, bool>,
    /// Only this thread, or pool.
    only: Option<String>,
    waits: HashMap<(&'static str, String, Option<Method>), Wait>,
    lines: HashMap<String, HashMap<u32, HotLine>>,
    /// Which line of a method was seen how often.
    seen: HashMap<Method, HashMap<u32, u64>>,
    /// First and last second of the day, and the first throwable count.
    clock: Option<(f64, f64)>,
    thrown: Option<u64>,
    cpu: (f64, u64),
    hot: HashMap<Method, Hot>,
    allocated: HashMap<String, (u64, Askers)>,
    event: Event,
    in_stack: bool,
}

#[derive(Default)]
struct Event {
    kind: Kind,
    thread: String,
    class: String,
    weight: u64,
    ms: f64,
    /// Of what it waited for: a host, a port, a path.
    place: String,
    port: String,
    /// Innermost first.
    stack: Vec<(Method, u32)>,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Kind {
    #[default]
    Other,
    Time,
    Memory,
    Wait(&'static str),
    Collection,
    Heap,
    Load,
    Thrown,
}

/// `55.5 ms`, `1.65 s`, `1 m 3 s`: in milliseconds.
fn time(text: &str) -> f64 {
    let words: Vec<&str> = text.split_whitespace().collect();
    words
        .chunks(2)
        .map(|c| {
            let n: f64 = number(c[0]);
            n * match c.get(1).copied().unwrap_or("ms") {
                "ns" => 0.000_001,
                "us" => 0.001,
                "s" => 1000.0,
                "m" | "min" => 60_000.0,
                "h" => 3_600_000.0,
                _ => 1.0,
            }
        })
        .sum()
}

fn number(text: &str) -> f64 {
    text.trim_end_matches('%')
        .replace(',', ".")
        .parse()
        .unwrap_or(0.0)
}

/// `17:56:53.552 (2026-12-24)`: the second of the day.
fn second(text: &str) -> Option<f64> {
    let mut at = 0.0;
    for part in text.split_whitespace().next()?.split(':') {
        at = at * 60.0 + part.replace(',', ".").parse::<f64>().ok()?;
    }
    Some(at)
}

/// `http-nio-8080-exec-7` is one of `http-nio-8080-exec`.
fn pool(thread: &str) -> &str {
    let bare = thread.trim_end_matches(|c: char| c.is_ascii_digit());
    let bare = bare.trim_end_matches(['-', '#', ' ', '_']);
    if bare.is_empty() {
        if thread.is_empty() {
            "virtual threads"
        } else {
            thread
        }
    } else {
        bare
    }
}

/// `1.2 MB`, `96 bytes`.
fn size(text: &str) -> u64 {
    let mut w = text.split_whitespace();
    let n: f64 = w
        .next()
        .and_then(|n| n.replace(',', ".").parse().ok())
        .unwrap_or(0.0);
    let times = match w.next().unwrap_or_default() {
        "kB" => 1024.0,
        "MB" => 1024.0 * 1024.0,
        "GB" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let bytes = (n * times).max(0.0) as u64;
    bytes
}

/// `com.corp.A.price(int, String) line: 12`.
fn sampled(line: &str) -> Option<(Method, u32)> {
    let (what, rest) = line.split_once('(')?;
    let (class, method) = what.rsplit_once('.')?;
    let at = rest
        .rsplit_once("line:")
        .and_then(|(_, n)| n.split_whitespace().next()?.parse().ok());
    Some(((class.to_owned(), method.to_owned()), at.unwrap_or(0)))
}

impl Reader<'_> {
    /// Whether the class is written in the project itself.
    fn is_own(&mut self, class: &str) -> bool {
        if let Some(own) = self.own.get(class) {
            return *own;
        }
        let own = !library(class)
            && self
                .sources
                .as_mut()
                .is_none_or(|s| s.of_class(class).is_some());
        self.own.insert(class.to_owned(), own);
        own
    }

    fn line(&mut self, line: &str) {
        if let Some(name) = line.strip_suffix(" {").filter(|l| !l.starts_with(' ')) {
            self.event = Event {
                kind: match name {
                    "jdk.ExecutionSample" => Kind::Time,
                    "jdk.ObjectAllocationSample" => Kind::Memory,
                    "jdk.SocketRead" | "jdk.SocketWrite" => Kind::Wait("network"),
                    "jdk.FileRead" | "jdk.FileWrite" => Kind::Wait("file"),
                    "jdk.JavaMonitorEnter" => Kind::Wait("lock"),
                    "jdk.ThreadPark" => Kind::Wait("queue"),
                    "jdk.ThreadSleep" => Kind::Wait("sleep"),
                    "jdk.GarbageCollection" => Kind::Collection,
                    "jdk.GCHeapSummary" => Kind::Heap,
                    "jdk.CPULoad" => Kind::Load,
                    "jdk.ExceptionStatistics" => Kind::Thrown,
                    _ => Kind::Other,
                },
                ..Event::default()
            };
            return;
        }
        if line == "}" {
            self.end();
            return;
        }
        let l = line.trim();
        if self.in_stack {
            if l == "]" {
                self.in_stack = false;
            } else {
                let frame = sampled(l);
                // Kotlin's `main()` is called by a hidden `main(args)`.
                let hidden = matches!((&frame, self.event.stack.last()),
                    (Some((m, _)), Some((last, _))) if m == last && m.1 == "main");
                if !hidden {
                    self.event.stack.extend(frame);
                }
            }
        } else if l == "stackTrace = [" {
            self.in_stack = true;
        } else if let Some((field, value)) = l.split_once(" = ") {
            self.field(field, value);
        }
    }

    fn field(&mut self, field: &str, value: &str) {
        let e = &mut self.event;
        match field {
            "sampledThread" | "eventThread" => value
                .trim_start_matches('"')
                .rsplit_once('"')
                .map_or("", |(n, _)| n)
                .clone_into(&mut e.thread),
            "objectClass" | "monitorClass" | "parkedClass" => {
                e.class = plain_class(value.split(" (").next().unwrap_or(value));
            }
            "weight" | "heapUsed" => e.weight = size(value),
            "duration" => e.ms = time(value),
            "sumOfPauses" => e.ms = time(value),
            "longestPause" => {
                let f = &mut self.out.facts;
                f.longest_pause_ms = f.longest_pause_ms.max(time(value));
            }
            "host" | "path" => value.trim_matches('"').clone_into(&mut e.place),
            "address" if e.place.is_empty() => {
                value.trim_matches('"').clone_into(&mut e.place);
            }
            "port" => value.clone_into(&mut e.port),
            "jvmUser" | "jvmSystem" => e.ms += number(value),
            "throwables" => e.weight = value.parse().unwrap_or(0),
            "startTime" => {
                if let Some(mut at) = second(value) {
                    let (from, to) = self.clock.unwrap_or((at, at));
                    // Past midnight.
                    if at + 43_200.0 < from {
                        at += 86_400.0;
                    }
                    self.clock = Some((from.min(at), to.max(at)));
                }
            }
            _ => {}
        }
    }

    /// The lines of one's own code that a stack goes through.
    fn mark(&mut self, stack: &[(Method, u32)], samples: u64, wait_ms: f64) {
        for (i, ((class, _), line)) in stack.iter().enumerate() {
            if *line == 0
                || !self.is_own(class)
                || stack[..i].iter().any(|((c, _), l)| (c, l) == (class, line))
            {
                continue;
            }
            let l = self
                .lines
                .entry(class.clone())
                .or_default()
                .entry(*line)
                .or_default();
            l.line = *line;
            l.samples += samples;
            l.wait_ms += wait_ms;
        }
    }

    fn waited(&mut self, kind: &'static str, e: Event) {
        let own = e.stack.iter().position(|((c, _), _)| self.is_own(c));
        // Threads of a pool with nothing to do wait as well: only what one's
        // own code waits for counts. A lock or an address says enough itself.
        if own.is_none() && matches!(kind, "queue" | "sleep" | "file") {
            return;
        }
        // Compared with what the JDK itself does, a driver says more.
        let outside = |c: &str| {
            !["java.", "javax.", "jdk.", "sun."]
                .iter()
                .any(|p| c.starts_with(p))
        };
        let through = e
            .stack
            .iter()
            .take(own.unwrap_or(usize::MAX))
            .find(|((c, _), _)| outside(c))
            .map(|((c, _), _)| c.clone());
        let by = own
            .and_then(|i| e.stack.get(i))
            .or_else(|| e.stack.iter().find(|((c, _), _)| outside(c)));
        let what = match kind {
            "network" if e.port.is_empty() => e.place.clone(),
            "network" => format!("{}:{}", e.place, e.port),
            "file" => e.place.clone(),
            "sleep" => String::new(),
            _ => e.class.clone(),
        };
        let w = self
            .waits
            .entry((kind, what.clone(), by.map(|(m, _)| m.clone())))
            .or_insert_with(|| Wait {
                kind,
                what,
                through,
                by: by.map(|((class, method), line)| Hot {
                    class: class.clone(),
                    method: method.clone(),
                    line: *line,
                    ..Hot::default()
                }),
                ..Wait::default()
            });
        w.count += 1;
        w.ms += e.ms;
        w.longest_ms = w.longest_ms.max(e.ms);
        self.mark(&e.stack, 0, e.ms);
    }

    fn end(&mut self) {
        let e = std::mem::take(&mut self.event);
        self.in_stack = false;
        if e.kind == Kind::Time && !e.stack.is_empty() {
            let of = self.out.threads.entry(pool(&e.thread).to_owned());
            *of.or_default() += 1;
        }
        if matches!(e.kind, Kind::Time | Kind::Memory | Kind::Wait(_))
            && self.only.as_ref().is_some_and(|o| pool(&e.thread) != o)
        {
            return;
        }
        match e.kind {
            Kind::Wait(kind) => self.waited(kind, e),
            Kind::Collection => {
                self.out.facts.collections += 1;
                self.out.facts.pauses_ms += e.ms;
            }
            Kind::Heap => {
                self.out.facts.heap_most = self.out.facts.heap_most.max(e.weight);
            }
            Kind::Load => {
                let most = self.out.facts.cpu_most.unwrap_or(0.0);
                self.out.facts.cpu_most = Some(most.max(e.ms));
                self.cpu = (self.cpu.0 + e.ms, self.cpu.1 + 1);
            }
            Kind::Thrown => {
                let first = *self.thrown.get_or_insert(e.weight);
                self.out.facts.exceptions = e.weight.saturating_sub(first);
            }
            Kind::Time if !e.stack.is_empty() => {
                self.out.samples += 1;
                self.mark(&e.stack, 1, 0.0);
                for (i, (m, line)) in e.stack.iter().enumerate() {
                    let h = self.hot.entry(m.clone()).or_insert_with(|| Hot {
                        class: m.0.clone(),
                        method: m.1.clone(),
                        line: *line,
                        ..Hot::default()
                    });
                    h.own += u64::from(i == 0);
                    let lines = self.seen.entry(m.clone()).or_default();
                    *lines.entry(*line).or_default() += 1;
                    // A method that calls itself counts once.
                    if !e.stack[..i].iter().any(|(x, _)| x == m) {
                        h.total += 1;
                    }
                }
                let mut at = &mut self.out.calls;
                for (i, (m, line)) in e.stack.iter().enumerate().rev() {
                    let n = at
                        .iter()
                        .position(|c| c.class == m.0 && c.method == m.1)
                        .unwrap_or_else(|| {
                            at.push(Call {
                                class: m.0.clone(),
                                method: m.1.clone(),
                                line: *line,
                                ..Call::default()
                            });
                            at.len() - 1
                        });
                    let c = &mut at[n];
                    c.total += 1;
                    c.own += u64::from(i == 0);
                    at = &mut c.calls;
                }
            }
            // What the recording itself needs is not the application's.
            Kind::Memory if e.stack.iter().any(|((c, _), _)| c.starts_with("jdk.jfr.")) => {}
            Kind::Memory if !e.class.is_empty() => {
                // The first of the person's own methods says more than the
                // library that made the object.
                let own = e.stack.iter().position(|(m, _)| self.is_own(&m.0));
                let by = own
                    .and_then(|i| e.stack.get(i))
                    .or_else(|| e.stack.iter().find(|(m, _)| !library(&m.0)))
                    .or_else(|| e.stack.first());
                let a = self.allocated.entry(e.class).or_default();
                a.0 += e.weight;
                if let Some((m, line)) = by {
                    let by = a.1.entry(m.clone()).or_insert((*line, 0));
                    by.1 += e.weight;
                }
            }
            _ => {}
        }
    }

    fn done(mut self) -> Profile {
        if let Some((from, to)) = self.clock {
            self.out.facts.seconds = to - from;
        }
        if self.cpu.1 > 0 {
            #[allow(clippy::cast_precision_loss)]
            let mean = self.cpu.0 / self.cpu.1 as f64;
            self.out.facts.cpu = Some(mean);
        }
        let mut waits: Vec<Wait> = self.waits.into_values().collect();
        waits.sort_by(|a, b| b.ms.total_cmp(&a.ms).then_with(|| a.what.cmp(&b.what)));
        waits.truncate(HOT_KEPT);
        self.out.waits = waits;
        // By class for now: the files are looked up after.
        self.out.lines = self
            .lines
            .into_iter()
            .map(|(class, lines)| (class, lines.into_values().collect()))
            .collect();
        let mut hot: Vec<Hot> = self.hot.into_values().collect();
        for h in &mut hot {
            // A click leads to the line where most of its time goes.
            let lines = self.seen.get(&(h.class.clone(), h.method.clone()));
            let most =
                lines.and_then(|l| l.iter().max_by_key(|(l, n)| (**n, std::cmp::Reverse(**l))));
            if let Some((line, _)) = most {
                h.line = *line;
            }
        }
        hot.sort_by(|a, b| {
            (b.own, b.total, &a.class, &a.method).cmp(&(a.own, a.total, &b.class, &b.method))
        });
        // The busiest themselves, and the person's own that call them.
        let mut kept: Vec<Hot> = Vec::new();
        for h in hot {
            let own = self.own.get(&h.class) == Some(&true);
            if kept.len() < HOT_KEPT || (own && kept.len() < HOT_KEPT * 2) {
                kept.push(h);
            }
        }
        self.out.hot = kept;
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let least = (self.out.samples as f64 * LEAST).ceil() as u64;
        prune(&mut self.out.calls, least);
        let mut allocated: Vec<Allocated> = self
            .allocated
            .into_iter()
            .map(|(class, (bytes, by))| Allocated {
                class,
                bytes,
                by: by
                    .into_iter()
                    .max_by(|a, b| (a.1.1, &b.0).cmp(&(b.1.1, &a.0)))
                    .map(|((class, method), (line, _))| Hot {
                        class,
                        method,
                        line,
                        ..Hot::default()
                    }),
            })
            .collect();
        allocated.sort_by(|a, b| (b.bytes, &a.class).cmp(&(a.bytes, &b.class)));
        allocated.truncate(HOT_KEPT);
        self.out.allocated = allocated;
        self.out
    }
}

/// Code of the JDK and of the frameworks everyone uses.
fn library(class: &str) -> bool {
    const KNOWN: &[&str] = &[
        "java.",
        "javax.",
        "jakarta.",
        "jdk.",
        "sun.",
        "com.sun.",
        "kotlin.",
        "kotlinx.",
        "org.springframework.",
        "org.apache.",
        "org.hibernate.",
        "com.fasterxml.",
        "io.netty.",
        "ch.qos.",
        "org.slf4j.",
        "com.zaxxer.",
        "org.postgresql.",
        "com.mysql.",
        "org.mariadb.",
        "oracle.",
        "com.mongodb.",
        "io.lettuce.",
        "redis.clients.",
        "io.grpc.",
        "reactor.",
        "io.micrometer.",
    ];
    KNOWN.iter().any(|p| class.starts_with(p))
}

fn prune(calls: &mut Vec<Call>, least: u64) {
    calls.retain(|c| c.total >= least.max(1));
    calls.sort_by_key(|c| std::cmp::Reverse(c.total));
    for c in calls {
        prune(&mut c.calls, least);
    }
}

/// Reads a recording file.
pub fn read(
    bin: &Path,
    file: &Path,
    only: Option<String>,
    sources: &mut Sources,
) -> Result<Profile, String> {
    let mut child = tool(bin, "jfr")
        .args(["print", "--stack-depth", DEPTH, "--events", EVENTS])
        .arg(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("the recording could not be read: {e}"))?;
    let mut reader = Reader {
        only,
        sources: Some(&mut *sources),
        ..Reader::default()
    };
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines() {
            match line {
                Ok(l) => reader.line(&l),
                Err(_) => break,
            }
        }
    }
    let ended = child.wait().map_err(|e| e.to_string())?;
    if !ended.success() {
        return Err("the recording could not be read by the JDK's `jfr`".to_owned());
    }
    let mut p = reader.done();
    for h in &mut p.hot {
        h.source = sources.of_class(&h.class);
    }
    for h in p.allocated.iter_mut().filter_map(|a| a.by.as_mut()) {
        h.source = sources.of_class(&h.class);
    }
    for h in p.waits.iter_mut().filter_map(|w| w.by.as_mut()) {
        h.source = sources.of_class(&h.class);
    }
    let mut files: BTreeMap<String, BTreeMap<u32, HotLine>> = BTreeMap::new();
    for (class, lines) in std::mem::take(&mut p.lines) {
        let Some(file) = sources.of_class(&class) else {
            continue;
        };
        // Lambdas and inner classes are in the file of the outer one.
        let all = files.entry(file).or_default();
        for l in lines {
            let to = all.entry(l.line).or_default();
            to.line = l.line;
            to.samples += l.samples;
            to.wait_ms += l.wait_ms;
        }
    }
    p.lines = files
        .into_iter()
        .map(|(f, l)| (f, l.into_values().collect()))
        .collect();
    link(&mut p.calls, sources);
    Ok(p)
}

fn link(calls: &mut [Call], sources: &mut Sources) {
    for c in calls {
        c.source = sources.of_class(&c.class);
        link(&mut c.calls, sources);
    }
}

/// A free file name for something taken from a run.
#[must_use]
pub fn file_for(dir: &Path, run: &str, what: &str) -> PathBuf {
    let clean: String = run
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    dir.join(format!("{clean}-{}.{what}", crate::now_ms()))
}

/// A recording or a heap that was kept.
#[derive(Debug, Clone, Serialize)]
pub struct Kept {
    pub file: PathBuf,
    /// The name of what ran, as far as a file name can hold it.
    pub name: String,
    pub at_ms: u64,
    pub bytes: u64,
    pub heap: bool,
}

/// What was kept, the newest first.
#[must_use]
pub fn kept(dir: &Path) -> Vec<Kept> {
    let mut out: Vec<Kept> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.path();
            let heap = match file.extension()?.to_str()? {
                "jfr" => false,
                "hprof" => true,
                _ => return None,
            };
            let (name, at) = file.file_stem()?.to_str()?.rsplit_once('-')?;
            Some(Kept {
                name: name.to_owned(),
                at_ms: at.parse().ok()?,
                bytes: e.metadata().ok()?.len(),
                heap,
                file,
            })
        })
        .collect();
    out.sort_by_key(|k| std::cmp::Reverse(k.at_ms));
    out
}

/// Removes all but the newest files of a kind.
pub fn keep_newest(dir: &Path, kind: &str, keep: usize) {
    let mut files: Vec<(Option<std::time::SystemTime>, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.path()))
        .filter(|(_, p)| p.extension().is_some_and(|x| x == kind))
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    for (_, p) in files.into_iter().skip(keep) {
        // One that stays is only a file too many.
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn threads_say_who_waits_for_whom() {
        let text = r#"Full thread dump:

"pay "x" 1" #21 [5] prio=5 os_prio=31 cpu=12.48ms elapsed=1.44s tid=0x1 nid=5 waiting for monitor entry  [0x1]
   java.lang.Thread.State: BLOCKED (on object monitor)
	at com.corp.Pay.a(Pay.java:12)
	- waiting to lock <0xaa> (a java.lang.Object)
	- locked <0xbb> (a java.lang.Object)
	at java.lang.Thread.run(java.base@21.0.10/Thread.java:1583)

   Locked ownable synchronizers:
	- None

"other" #22 [6] daemon prio=5 cpu=0.10ms nid=6 waiting on condition
   java.lang.Thread.State: TIMED_WAITING (sleeping)
	- locked <0xaa> (a java.lang.Object)

Found one Java-level deadlock:
=============================
"pay":
"#;
        let (t, dead) = parse_threads(text);
        assert!(dead);
        assert_eq!(t.len(), 2);
        assert_eq!(
            (t[0].name.as_str(), t[0].state.as_str(), t[0].cpu_ms),
            ("pay \"x\" 1", "BLOCKED", 12)
        );
        assert_eq!(t[0].blocked_by.as_deref(), Some("other"));
        assert_eq!(t[0].frames[1].file, "Thread.java");
        assert_eq!(t[0].frames[1].line, 1583);
        assert!(t[1].daemon && !t[0].daemon);
    }

    #[test]
    fn a_histogram_is_read_in_plain_names() {
        let h = parse_histogram(
            " num     #instances         #bytes  class name (module)\n---\n   1:         15297         967440  [B (java.base@21.0.10)\n   2:  50  298208  [[Lcom.corp.Price;\nTotal  1 2\n",
        );
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].class, "byte[]");
        assert_eq!(h[1].class, "com.corp.Price[][]");
        assert_eq!(h[1].bytes, 298_208);
    }

    #[test]
    fn times_and_pools_are_read_as_written() {
        for (text, ms) in [
            ("55.5 ms", 55.5),
            ("1,65 s", 1650.0),
            ("250 us", 0.25),
            ("1 m 3 s", 63_000.0),
        ] {
            assert!((time(text) - ms).abs() < 0.001, "{text}");
        }
        assert_eq!(pool("http-nio-8080-exec-7"), "http-nio-8080-exec");
        assert_eq!(
            pool("DefaultDispatcher-worker-1"),
            "DefaultDispatcher-worker"
        );
        assert_eq!(
            (pool("main"), pool("7"), pool("")),
            ("main", "7", "virtual threads")
        );
    }

    #[test]
    fn waits_name_what_and_who() {
        let wait = |kind: &str, fields: &str, stack: &str| {
            format!(
                "jdk.{kind} {{\n  startTime = 23:59:59.500 (2026-12-24)\n  duration = 40.0 ms\n{fields}  eventThread = \"exec-1\" (javaThreadId = 1)\n  stackTrace = [\n{stack}  ]\n}}\n"
            )
        };
        let own = "    java.net.Socket.read() line: 1\n    org.postgresql.Driver.q() line: 2\n    com.corp.Dao.find(int) line: 9\n";
        let idle = "    java.util.concurrent.LinkedBlockingQueue.take() line: 4\n    java.lang.Thread.run() line: 1\n";
        let net = "  host = \"db\"\n  address = \"10.0.0.1\"\n  port = 5432\n";
        let text = wait("SocketRead", net, own).repeat(2)
            + &wait(
                "ThreadPark",
                "  parkedClass = java.util.X (classLoader = bootstrap)\n",
                idle,
            )
            + "jdk.GarbageCollection {\n  startTime = 00:00:01.500 (2026-12-25)\n  sumOfPauses = 4.0 ms\n  longestPause = 3.0 ms\n}\n"
            + "jdk.CPULoad {\n  startTime = 00:00:01.500 (2026-12-25)\n  jvmUser = 20.00%\n  jvmSystem = 5.00%\n  machineTotal = 60.00%\n}\n";
        let mut r = Reader::default();
        text.lines().for_each(|l| r.line(l));
        let p = r.done();
        assert_eq!(p.waits.len(), 1, "an idle pool is no wait");
        let w = &p.waits[0];
        assert_eq!(
            (w.kind, w.what.as_str(), w.count),
            ("network", "db:5432", 2)
        );
        assert_eq!(w.by.as_ref().unwrap().method, "find");
        assert_eq!(w.through.as_deref(), Some("org.postgresql.Driver"));
        assert!((p.lines["com.corp.Dao"][0].wait_ms - 80.0).abs() < 0.01);
        let f = &p.facts;
        assert!((f.seconds - 2.0).abs() < 0.01, "over midnight");
        assert_eq!((f.collections, f.cpu), (1, Some(25.0)));
        // Of another thread there is nothing.
        let mut r = Reader {
            only: Some("main".into()),
            ..Reader::default()
        };
        text.lines().for_each(|l| r.line(l));
        assert!(r.done().waits.is_empty());
    }

    #[test]
    fn samples_become_hot_methods_and_a_tree() {
        let mut r = Reader::default();
        let one = |leaf: &str| {
            format!(
                "jdk.ExecutionSample {{\n  sampledThread = \"main\" (javaThreadId = 1)\n  stackTrace = [\n    {leaf}\n    com.corp.A.run() line: 7\n    com.corp.A.run() line: 9\n  ]\n}}\n\n"
            )
        };
        let text = one("com.corp.A.price(int, String) line: 12").repeat(3)
            + &one("java.util.HashMap.get(Object) line: 5")
            + "jdk.ObjectAllocationSample {\n  objectClass = byte[] (classLoader = bootstrap)\n  weight = 1.5 kB\n  stackTrace = [\n    java.lang.String.x() line: 1\n    com.corp.A.price(int, String) line: 12\n  ]\n}\n";
        for l in text.lines() {
            r.line(l);
        }
        let p = r.done();
        assert_eq!(p.samples, 4);
        assert_eq!(p.threads["main"], 4);
        assert_eq!((p.hot[0].method.as_str(), p.hot[0].own), ("price", 3));
        let run = p.hot.iter().find(|h| h.method == "run").unwrap();
        assert_eq!((run.own, run.total), (0, 4));
        assert_eq!(p.lines["com.corp.A"].len(), 3);
        let deep = &p.calls[0].calls[0].calls;
        assert_eq!((deep.len(), deep[0].total), (2, 3));
        assert_eq!(p.allocated[0].bytes, 1536);
        assert_eq!(p.allocated[0].by.as_ref().unwrap().method, "price");
    }
}
