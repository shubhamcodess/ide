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

/// Writes the whole heap to a file; how big it is.
pub fn heap_dump(bin: &Path, pid: u32, to: &Path) -> Result<u64, String> {
    let said = ask(bin, pid, &["GC.heap_dump", &to.to_string_lossy()])?;
    std::fs::metadata(to)
        .map(|m| m.len())
        .map_err(|_| format!("the heap was not written: {}", said.trim()))
}

// ---------------------------------------------------------------------------
// Profile

/// Starts a recording.
pub fn record(bin: &Path, pid: u32) -> Result<(), String> {
    let name = format!("name={RECORDING}");
    let said = ask(bin, pid, &["JFR.start", &name, "settings=profile"])?;
    if said.contains("Started recording") {
        Ok(())
    } else {
        Err(format!("the recording did not start: {}", said.trim()))
    }
}

/// Ends the recording and writes it to a file.
pub fn finish(bin: &Path, pid: u32, to: &Path) -> Result<(), String> {
    let name = format!("name={RECORDING}");
    let file = format!("filename={}", to.to_string_lossy());
    let said = ask(bin, pid, &["JFR.stop", &name, &file])?;
    if to.is_file() {
        Ok(())
    } else {
        Err(format!("the recording was not written: {}", said.trim()))
    }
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

/// What a recording says.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Profile {
    pub samples: u64,
    pub hot: Vec<Hot>,
    pub calls: Vec<Call>,
    pub allocated: Vec<Allocated>,
    /// Samples of each thread.
    pub threads: BTreeMap<String, u64>,
}

type Method = (String, String);
/// Methods that asked for memory: a line of each and the bytes.
type Askers = HashMap<Method, (u32, u64)>;

/// Reads `jfr print` as it comes: a recording of a minute is tens of
/// megabytes of text, so only the sums are kept.
#[derive(Default)]
struct Reader {
    out: Profile,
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
    /// Innermost first.
    stack: Vec<(Method, u32)>,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Kind {
    #[default]
    Other,
    Time,
    Memory,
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

impl Reader {
    fn line(&mut self, line: &str) {
        if let Some(name) = line.strip_suffix(" {").filter(|l| !l.starts_with(' ')) {
            self.event = Event {
                kind: match name {
                    "jdk.ExecutionSample" => Kind::Time,
                    "jdk.ObjectAllocationSample" => Kind::Memory,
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
                self.event.stack.extend(sampled(l));
            }
        } else if l == "stackTrace = [" {
            self.in_stack = true;
        } else if let Some(t) = l.strip_prefix("sampledThread = \"") {
            t.rsplit_once('"')
                .map_or(t, |(n, _)| n)
                .clone_into(&mut self.event.thread);
        } else if let Some(c) = l.strip_prefix("objectClass = ") {
            self.event.class = plain_class(c.split(" (").next().unwrap_or(c));
        } else if let Some(w) = l.strip_prefix("weight = ") {
            self.event.weight = size(w);
        }
    }

    fn end(&mut self) {
        let e = std::mem::take(&mut self.event);
        self.in_stack = false;
        match e.kind {
            Kind::Time if !e.stack.is_empty() => {
                self.out.samples += 1;
                *self.out.threads.entry(e.thread).or_default() += 1;
                for (i, (m, line)) in e.stack.iter().enumerate() {
                    let h = self.hot.entry(m.clone()).or_insert_with(|| Hot {
                        class: m.0.clone(),
                        method: m.1.clone(),
                        line: *line,
                        ..Hot::default()
                    });
                    h.own += u64::from(i == 0);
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
                let a = self.allocated.entry(e.class).or_default();
                a.0 += e.weight;
                // The first of the person's own methods says more than the
                // library that made the object.
                if let Some((m, line)) = e
                    .stack
                    .iter()
                    .find(|(m, _)| !library(&m.0))
                    .or_else(|| e.stack.first())
                {
                    let by = a.1.entry(m.clone()).or_insert((*line, 0));
                    by.1 += e.weight;
                }
            }
            _ => {}
        }
    }

    fn done(mut self) -> Profile {
        let mut hot: Vec<Hot> = self.hot.into_values().collect();
        hot.sort_by(|a, b| {
            (b.own, b.total, &a.class, &a.method).cmp(&(a.own, a.total, &b.class, &b.method))
        });
        // The busiest themselves, and the person's own that call them.
        let mut kept: Vec<Hot> = Vec::new();
        for h in hot {
            if kept.len() < HOT_KEPT || (!library(&h.class) && kept.len() < HOT_KEPT * 2) {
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
pub fn read(bin: &Path, file: &Path, sources: &mut Sources) -> Result<Profile, String> {
    let mut child = tool(bin, "jfr")
        .args([
            "print",
            "--stack-depth",
            "64",
            "--events",
            "jdk.ExecutionSample,jdk.ObjectAllocationSample",
        ])
        .arg(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("the recording could not be read: {e}"))?;
    let mut reader = Reader::default();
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
        let deep = &p.calls[0].calls[0].calls;
        assert_eq!((deep.len(), deep[0].total), (2, 3));
        assert_eq!(p.allocated[0].bytes, 1536);
        assert_eq!(p.allocated[0].by.as_ref().unwrap().method, "price");
    }
}
