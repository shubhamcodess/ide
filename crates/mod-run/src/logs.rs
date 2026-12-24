//! A run's log: a bounded buffer of lines with their level, JSON fields
//! when the service logs JSON, and stack-trace frames linked to source.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

/// Lines kept per run.
pub const MAX_LINES: usize = 20_000;

/// Log levels, lowest first.
pub const LEVELS: [&str; 5] = ["TRACE", "DEBUG", "INFO", "WARN", "ERROR"];

/// One line of output.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    /// Line number since the run started (from 1).
    pub n: u64,
    /// Milliseconds since the Unix epoch when it was read.
    pub at_ms: u64,
    /// The line as written.
    pub text: String,
    /// Level found in the line, or carried over from the line it continues
    /// (stack traces).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<&'static str>,
    /// Message and logger of a JSON log line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logger: Option<String>,
    /// A stack frame: `class.method`, file name and line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
}

/// A stack-trace frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Frame {
    pub class: String,
    pub method: String,
    pub file: String,
    pub line: u32,
    /// The source file in the worktree, when found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// The buffer.
#[derive(Debug, Default)]
pub struct Log {
    lines: VecDeque<Line>,
    next: u64,
    last_level: Option<&'static str>,
    /// Milliseconds since the epoch of the last line, for idle time.
    pub last_at_ms: u64,
}

fn level_rank(l: &str) -> usize {
    LEVELS
        .iter()
        .position(|x| x.eq_ignore_ascii_case(l))
        .unwrap_or(0)
}

/// The level named in a plain text line: the first word that is a level.
fn plain_level(text: &str) -> Option<&'static str> {
    text.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .take(12)
        .find_map(|w| {
            let w = if w.eq_ignore_ascii_case("warning") {
                "WARN"
            } else {
                w
            };
            LEVELS
                .iter()
                .find(|l| l.eq_ignore_ascii_case(w) && w.chars().all(|c| c.is_ascii_uppercase()))
                .copied()
        })
}

/// `java.lang.IllegalStateException: no`: the head of a stack trace, which
/// belongs to the log line before it.
fn exception_header(text: &str) -> bool {
    let head = text.split([':', ' ']).next().unwrap_or_default();
    head.contains('.')
        && (head.ends_with("Exception") || head.ends_with("Error") || head.ends_with("Throwable"))
        && head
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '$' | '_'))
}

fn json_str<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| {
        k.split('.')
            .try_fold(v, |cur, part| cur.get(part))
            .and_then(Value::as_str)
    })
}

/// `at com.acme.Pay.run(Pay.java:42)`.
pub fn parse_frame(text: &str) -> Option<Frame> {
    let t = text.trim().strip_prefix("at ")?;
    let open = t.find('(')?;
    let inner = t.get(open + 1..)?.strip_suffix(')')?;
    // Module prefix (`java.base/`) and class loader prefix (`app//`).
    let call = t.get(..open)?.rsplit('/').next()?;
    let (class, method) = call.rsplit_once('.')?;
    let (file, line) = inner.rsplit_once(':')?;
    let line: u32 = line.parse().ok()?;
    Some(Frame {
        class: class.to_owned(),
        method: method.to_owned(),
        file: file.to_owned(),
        line,
        source: None,
    })
}

/// The port a server says it listens on: "Tomcat started on port 8080", or the
/// address that Quarkus, Micronaut and Ktor print.
#[must_use]
pub fn started_on(text: &str) -> Option<u16> {
    let words = |w: &str| text.find(w);
    if let Some(at) = words("Listening on: http://")
        .or_else(|| words("Server Running: http://"))
        .or_else(|| words("Responding at http://"))
    {
        let host = text[at..].split_once("://")?.1;
        let host = host.split([' ', '/', ',', '\u{1b}']).next()?;
        return host.rsplit_once(':')?.1.parse().ok().filter(|p| *p > 0);
    }
    let at = words("started on port").or_else(|| words("Netty started on"))?;
    let digits: String = text[at..]
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok().filter(|p| *p > 0)
}

/// The path all addresses of a server begin with: "… with context path '/shop'".
#[must_use]
pub fn context_path(text: &str) -> &str {
    text.split_once("with context path '")
        .and_then(|(_, rest)| rest.split_once('\''))
        .map_or("", |(path, _)| path.trim_end_matches('/'))
}

/// Where a Spring application answers about itself:
/// "Exposing 3 endpoints beneath base path '/actuator'".
#[must_use]
pub fn actuator_base(text: &str) -> Option<&str> {
    let (before, rest) = text.split_once(" beneath base path '")?;
    before.contains("Exposing ").then_some(())?;
    Some(rest.split_once('\'')?.0.trim_end_matches('/'))
}

/// The text without the colours a program writes: they hide its level.
fn colourless(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl Log {
    /// Adds one line.
    pub fn push(&mut self, text: String, at_ms: u64) {
        self.next += 1;
        let mut line = Line {
            n: self.next,
            at_ms,
            text,
            level: None,
            message: None,
            logger: None,
            frame: None,
        };
        let shown = colourless(&line.text);
        let trimmed = shown.trim_start();
        if trimmed.starts_with('{')
            && let Ok(v) = serde_json::from_str::<Value>(trimmed)
        {
            line.level =
                json_str(&v, &["level", "severity", "log.level", "levelname"]).and_then(|l| {
                    let l = if l.eq_ignore_ascii_case("warning") {
                        "WARN"
                    } else {
                        l
                    };
                    LEVELS.iter().find(|x| x.eq_ignore_ascii_case(l)).copied()
                });
            line.message = json_str(&v, &["message", "msg", "@message"]).map(str::to_owned);
            line.logger = json_str(&v, &["logger_name", "logger", "log.logger", "loggerName"])
                .map(str::to_owned);
            if let Some(st) = json_str(&v, &["stack_trace", "exception", "error.stack_trace"]) {
                line.frame = st.lines().find_map(parse_frame);
            }
        } else if let Some(frame) = parse_frame(&shown) {
            line.frame = Some(frame);
            line.level = self.last_level;
        } else if shown.starts_with(char::is_whitespace)
            || shown.starts_with("Caused by:")
            || shown.trim_start().starts_with("...")
        {
            line.level = self.last_level;
        } else {
            line.level = plain_level(&shown).or_else(|| {
                exception_header(&shown)
                    .then_some(self.last_level)
                    .flatten()
            });
        }
        if line.frame.is_none() || line.level.is_some() {
            self.last_level = line.level.or(self.last_level);
        }
        self.last_at_ms = at_ms;
        if self.lines.len() >= MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// Number of the newest line.
    #[must_use]
    pub fn last(&self) -> u64 {
        self.next
    }

    /// Lines after `after`, at or above `min_level`, containing `query`
    /// (case-insensitive), at most `limit` of the newest that match.
    #[must_use]
    pub fn select(
        &self,
        after: u64,
        min_level: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> Vec<Line> {
        let q = query.map(str::to_lowercase).filter(|q| !q.is_empty());
        let min = min_level.map(level_rank);
        let mut out: Vec<Line> = self
            .lines
            .iter()
            .rev()
            .filter(|l| l.n > after)
            .filter(|l| min.is_none_or(|m| l.level.is_some_and(|lv| level_rank(lv) >= m)))
            .filter(|l| q.as_ref().is_none_or(|q| l.text.to_lowercase().contains(q)))
            .take(limit)
            .cloned()
            .collect();
        out.reverse();
        out
    }
}

impl Log {
    /// The first `limit` lines after `after`: read again from the last of
    /// them, nothing is missed however fast the program writes.
    #[must_use]
    pub fn next_after(&self, after: u64, limit: usize) -> Vec<Line> {
        let first = self.lines.front().map_or(0, |l| l.n);
        let skip = usize::try_from((after + 1).saturating_sub(first)).unwrap_or(usize::MAX);
        self.lines.iter().skip(skip).take(limit).cloned().collect()
    }
}

/// Finds the source file of a frame inside the given source roots, caching
/// answers per class.
#[derive(Debug, Default)]
pub struct Sources {
    roots: Vec<PathBuf>,
    cache: HashMap<(String, String), Option<String>>,
}

impl Sources {
    /// Source roots of a worktree: from the build model when there is one,
    /// else the usual Maven/Gradle layout.
    #[must_use]
    pub fn of(root: &Path) -> Self {
        let mut roots = Vec::new();
        if let Ok(Some(project)) = mod_build::read(root) {
            for m in &project.modules {
                for s in &m.sources {
                    roots.push(root.join(&s.path));
                }
            }
        }
        if roots.is_empty() {
            for d in [
                "src/main/java",
                "src/main/kotlin",
                "src/test/java",
                "src/test/kotlin",
                "src",
            ] {
                roots.push(root.join(d));
            }
        }
        roots.retain(|r| r.is_dir());
        Self {
            roots,
            cache: HashMap::new(),
        }
    }

    /// Fills `frame.source` when the file is found.
    pub fn link(&mut self, frame: &mut Frame) {
        let outer = frame.class.split('$').next().unwrap_or(&frame.class);
        let pkg = outer.rsplit_once('.').map_or("", |(p, _)| p);
        let key = (pkg.to_owned(), frame.file.clone());
        if let Some(hit) = self.cache.get(&key) {
            frame.source.clone_from(hit);
            return;
        }
        let rel: PathBuf = pkg.split('.').filter(|s| !s.is_empty()).collect();
        let found = self
            .roots
            .iter()
            .map(|r| r.join(&rel).join(&frame.file))
            .find(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned());
        frame.source.clone_from(&found);
        self.cache.insert(key, found);
    }

    /// The file a class is written in, when only its name is known.
    pub fn of_class(&mut self, class: &str) -> Option<String> {
        // Made at run time around a class: nobody wrote those.
        if ["$$Spring", "$$Fast", "$$Enhancer", "$$Lambda", "$Hibernate"]
            .iter()
            .any(|m| class.contains(m))
        {
            return None;
        }
        let outer = class.split('$').next().unwrap_or(class);
        let name = outer.rsplit_once('.').map_or(outer, |(_, n)| n);
        // Kotlin puts functions of a file into `<File>Kt`.
        let files = [
            format!("{name}.java"),
            format!("{name}.kt"),
            format!("{}.kt", name.strip_suffix("Kt").unwrap_or(name)),
        ];
        files.into_iter().find_map(|file| {
            let mut f = Frame {
                class: outer.to_owned(),
                method: String::new(),
                file,
                line: 0,
                source: None,
            };
            self.link(&mut f);
            f.source
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn reads_on_without_a_gap() {
        let mut log = Log::default();
        for i in 1..=(MAX_LINES as u64 + 5) {
            log.push(format!("l{i}"), i);
        }
        let ns = |after, limit| {
            log.next_after(after, limit)
                .iter()
                .map(|l| l.n)
                .collect::<Vec<_>>()
        };
        assert_eq!(ns(0, 2), [6, 7]);
        assert_eq!(ns(7, 2), [8, 9]);
        assert_eq!(ns(log.last() - 1, 9), [log.last()]);
        assert!(ns(log.last(), 9).is_empty());
        log.push("\u{1b}[31mERROR\u{1b}[0m no".into(), 1);
        assert_eq!(log.next_after(log.last() - 1, 1)[0].level, Some("ERROR"));
    }

    #[test]
    fn levels_json_and_frames() {
        let mut log = Log::default();
        log.push(
            "2026-12-16 10:00:01.123  INFO 4242 --- [main] c.a.Pay : Started".into(),
            1,
        );
        log.push(
            "2026-12-16 10:00:02.000 ERROR 4242 --- [main] c.a.Pay : boom".into(),
            2,
        );
        log.push("java.lang.IllegalStateException: no".into(), 3);
        log.push("\tat com.acme.pay.Retry$Inner.run(Retry.java:42)".into(), 4);
        log.push(
            "\tat java.base/java.lang.Thread.run(Thread.java:1583)".into(),
            5,
        );
        log.push(r#"{"@timestamp":"x","level":"WARN","logger_name":"c.a.L","message":"slow","stack_trace":"e\n\tat a.B.c(B.java:7)"}"#.into(), 6);
        log.push("plain words".into(), 7);
        let all = log.select(0, None, None, 100);
        assert_eq!(all[0].level, Some("INFO"));
        assert_eq!(all[1].level, Some("ERROR"));
        assert_eq!(
            all[3].level,
            Some("ERROR"),
            "stack frames keep the error's level"
        );
        let f = all[3].frame.as_ref().unwrap();
        assert_eq!(
            (f.class.as_str(), f.method.as_str(), f.file.as_str(), f.line),
            ("com.acme.pay.Retry$Inner", "run", "Retry.java", 42)
        );
        assert_eq!(all[4].frame.as_ref().unwrap().class, "java.lang.Thread");
        assert_eq!(all[5].level, Some("WARN"));
        assert_eq!(all[5].message.as_deref(), Some("slow"));
        assert_eq!(all[5].frame.as_ref().unwrap().line, 7);
        assert_eq!(all[6].level, None);
        let errors = log.select(0, Some("warn"), None, 100);
        assert_eq!(errors.len(), 5);
        assert_eq!(log.select(0, None, Some("BOOM"), 100).len(), 1);
        assert_eq!(log.select(5, None, None, 100).len(), 2);
        assert_eq!(
            log.select(0, None, None, 2)
                .iter()
                .map(|l| l.n)
                .collect::<Vec<_>>(),
            vec![6, 7]
        );
        assert!(parse_frame("at nothing").is_none());
        assert!(parse_frame("\tat a.B.c(Native Method)").is_none());
    }

    #[test]
    fn links_frames_to_source() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("src/main/java/com/acme/pay");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Retry.java"), "class Retry {}").unwrap();
        let mut s = Sources::of(tmp.path());
        let mut f = parse_frame("at com.acme.pay.Retry$Inner.run(Retry.java:42)").unwrap();
        s.link(&mut f);
        assert!(f.source.unwrap().ends_with("com/acme/pay/Retry.java"));
        let mut g = parse_frame("at java.lang.Thread.run(Thread.java:1)").unwrap();
        s.link(&mut g);
        assert!(g.source.is_none());
    }

    #[test]
    fn spring_says_where_it_answers() {
        assert_eq!(
            context_path("Tomcat started on port 8080 (http) with context path '/shop'"),
            "/shop"
        );
        assert_eq!(
            context_path("Tomcat started on port 8080 (http) with context path '/'"),
            ""
        );
        assert_eq!(context_path("Netty started on port 8080 (http)"), "");
        assert_eq!(
            actuator_base("Exposing 13 endpoints beneath base path '/actuator'"),
            Some("/actuator")
        );
        assert_eq!(
            actuator_base("Exposing 1 endpoint(s) beneath base path '/manage'"),
            Some("/manage")
        );
        assert_eq!(actuator_base("a file beneath base path 'x'"), None);
    }

    #[test]
    fn servers_say_their_port_each_in_their_way() {
        for (text, port) in [
            (
                "Tomcat started on port 8080 (http) with context path '/'",
                Some(8080),
            ),
            ("Tomcat started on port(s): 8081 (http)", Some(8081)),
            ("Netty started on port 9000", Some(9000)),
            (
                "shop 1.0 started in 1.2s. Listening on: http://0.0.0.0:8082",
                Some(8082),
            ),
            (
                "Startup completed in 500ms. Server Running: http://localhost:8083",
                Some(8083),
            ),
            ("Responding at http://127.0.0.1:8084", Some(8084)),
            ("Responding at http://[::1]:8085/", Some(8085)),
            ("Listening on: http://localhost", None),
            ("nothing started on port zero", None),
        ] {
            assert_eq!(started_on(text), port, "{text}");
        }
    }
}
