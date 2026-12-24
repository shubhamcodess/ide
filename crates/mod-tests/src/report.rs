//! Results from the JUnit XML reports Maven Surefire and Gradle write.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::TestError;

/// How one test ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Passed.
    Passed,
    /// An assertion failed.
    Failed,
    /// It threw something other than an assertion failure.
    Error,
    /// Skipped or disabled.
    Skipped,
}

/// Where in the test sources a failure happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// File name as the stack trace gives it (`FooTest.java`).
    pub file_name: String,
    /// 1-based line.
    pub line: u32,
}

/// The result of one test (one invocation for parameterized tests).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestResult {
    /// Class binary name.
    pub class: String,
    /// Method name, without the `()` or `[n]` a report may add.
    pub method: String,
    /// Name as reported (display names and invocation numbers included).
    pub name: String,
    /// Outcome.
    pub outcome: Outcome,
    /// Duration in milliseconds.
    pub time_ms: u64,
    /// Failure message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Exception type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception: Option<String>,
    /// Stack trace, trimmed to the frames that matter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<String>,
    /// The deepest frame in the test class.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    /// What the test itself wrote, when the report keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// Totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// All results.
    pub total: usize,
    /// Passed.
    pub passed: usize,
    /// Failed.
    pub failed: usize,
    /// Errors.
    pub errors: usize,
    /// Skipped.
    pub skipped: usize,
}

impl Counts {
    /// Totals of `results`.
    #[must_use]
    pub fn of(results: &[TestResult]) -> Self {
        let mut c = Self {
            total: results.len(),
            ..Self::default()
        };
        for r in results {
            match r.outcome {
                Outcome::Passed => c.passed += 1,
                Outcome::Failed => c.failed += 1,
                Outcome::Error => c.errors += 1,
                Outcome::Skipped => c.skipped += 1,
            }
        }
        c
    }
}

const MAX_TRACE_LINES: usize = 40;
const MAX_OUTPUT_CHARS: usize = 40_000;
const MAX_MESSAGE_CHARS: usize = 4000;
const MAX_REPORT_BYTES: u64 = 64 * 1024 * 1024;

/// Size and modification time of each report file under `dirs`, taken
/// before a run, so the run's own reports can be told from older ones.
pub type Snapshot = HashMap<PathBuf, (Option<SystemTime>, u64)>;

/// What is under `dirs` now.
#[must_use]
pub fn snapshot(dirs: &[PathBuf]) -> Snapshot {
    report_files(dirs)
        .into_iter()
        .filter_map(|p| {
            let m = std::fs::metadata(&p).ok()?;
            Some((p, (m.modified().ok(), m.len())))
        })
        .collect()
}

/// Report files under `dirs` that are new or changed since `before`.
#[must_use]
pub fn changed_since(dirs: &[PathBuf], before: &Snapshot) -> Vec<PathBuf> {
    snapshot(dirs)
        .into_iter()
        .filter(|(p, now)| before.get(p) != Some(now))
        .map(|(p, _)| p)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Report files (`TEST-*.xml`) under `dirs`.
#[must_use]
pub fn report_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = dirs.iter().map(|d| (d.clone(), 0)).collect();
    while let Some((d, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                if depth < 4 {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("TEST-") && name.ends_with(".xml") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Reads one report file.
///
/// # Errors
/// The file cannot be read, is too large or is not a JUnit report.
pub fn read_file(path: &Path) -> Result<Vec<TestResult>, TestError> {
    let io = |e| TestError::Io {
        path: path.to_path_buf(),
        source: e,
    };
    let len = std::fs::metadata(path).map_err(io)?.len();
    if len > MAX_REPORT_BYTES {
        return Err(TestError::Report {
            path: path.to_path_buf(),
            message: format!("{len} bytes is above the {MAX_REPORT_BYTES} byte limit"),
        });
    }
    let text = std::fs::read_to_string(path).map_err(io)?;
    parse(&text).map_err(|message| TestError::Report {
        path: path.to_path_buf(),
        message,
    })
}

/// Parses a JUnit XML report (`<testsuite>` or `<testsuites>`).
///
/// # Errors
/// Not XML.
pub fn parse(xml: &str) -> Result<Vec<TestResult>, String> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 5_000_000,
        },
    )
    .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for case in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "testcase")
    {
        let class = case.attribute("classname").unwrap_or_default().to_owned();
        let name = case.attribute("name").unwrap_or_default().to_owned();
        let time_ms = case
            .attribute("time")
            .and_then(|t| t.replace(',', "").parse::<f64>().ok())
            .map_or(0, |s| {
                // Rounded seconds from the report; fits easily.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let ms = (s * 1000.0).round().max(0.0) as u64;
                ms
            });
        let mut outcome = Outcome::Passed;
        let mut message = None;
        let mut exception = None;
        let mut trace = None;
        let mut output = String::new();
        for child in case.children().filter(roxmltree::Node::is_element) {
            if matches!(child.tag_name().name(), "system-out" | "system-err") {
                output.push_str(child.text().unwrap_or_default().trim_end());
                output.push('\n');
                continue;
            }
            let o = match child.tag_name().name() {
                "failure" => Outcome::Failed,
                "error" => Outcome::Error,
                "skipped" => Outcome::Skipped,
                _ => continue,
            };
            // The first verdict wins; reruns add more elements after it.
            if outcome != Outcome::Passed {
                continue;
            }
            outcome = o;
            message = child
                .attribute("message")
                .map(|m| clip(m, MAX_MESSAGE_CHARS));
            exception = child.attribute("type").map(str::to_owned);
            let text = child.text().unwrap_or_default().trim();
            if !text.is_empty() {
                trace = Some(trim_trace(text));
            }
        }
        let location = trace.as_deref().and_then(|t| locate(t, &class));
        out.push(TestResult {
            method: method_of(&name),
            class,
            name,
            outcome,
            time_ms,
            message: message.filter(|m| !m.is_empty()),
            exception,
            trace,
            location,
            output: Some(clip(output.trim_matches('\n'), MAX_OUTPUT_CHARS))
                .filter(|o| !o.is_empty()),
        });
    }
    Ok(out)
}

/// The method part of a reported test name: `one()` → `one`,
/// `p(int)[2]` → `p`, `p[2]` → `p`.
#[must_use]
pub fn method_of(name: &str) -> String {
    let end = name.find(['(', '[']).unwrap_or(name.len());
    name.get(..end).unwrap_or(name).trim().to_owned()
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    }
}

/// Keeps the message and the frames up to the last one in non-framework
/// code, at most [`MAX_TRACE_LINES`].
fn trim_trace(trace: &str) -> String {
    let lines: Vec<&str> = trace.lines().collect();
    let framework = |l: &str| {
        let l = l.trim_start();
        let Some(frame) = l.strip_prefix("at ") else {
            return false;
        };
        [
            "org.junit.",
            "junit.",
            "org.testng.",
            "org.apache.maven.",
            "org.gradle.",
            "java.base/jdk.internal.",
            "jdk.internal.",
            "sun.reflect.",
            "java.lang.reflect.",
            "java.base/java.lang.reflect.",
            "java.base/java.util.",
            "java.util.",
            "worker.org.gradle.",
            "kotlin.test.",
        ]
        .iter()
        .any(|p| frame.starts_with(p))
    };
    let mut keep = lines.len();
    // Drop the trailing run of framework frames.
    while keep > 1 && lines.get(keep - 1).is_some_and(|l| framework(l)) {
        keep -= 1;
    }
    let mut out: Vec<&str> = lines.into_iter().take(keep.min(MAX_TRACE_LINES)).collect();
    if keep > MAX_TRACE_LINES {
        out.push("\t...");
    }
    out.join("\n")
}

/// The deepest frame of `class` (or a class nested in it) in `trace`.
fn locate(trace: &str, class: &str) -> Option<Location> {
    let outer = class.split('$').next().unwrap_or(class);
    trace.lines().find_map(|l| {
        let frame = l.trim_start().strip_prefix("at ")?;
        // Module prefixes: `app//a.B.m(B.java:3)`.
        let frame = frame.rsplit("//").next().unwrap_or(frame);
        let (qualified, src) = frame.split_once('(')?;
        let (owner, _) = qualified.rsplit_once('.')?;
        let owner_outer = owner.split('$').next().unwrap_or(owner);
        if owner_outer != outer {
            return None;
        }
        let src = src.strip_suffix(')')?;
        let (file_name, line) = src.rsplit_once(':')?;
        Some(Location {
            file_name: file_name.to_owned(),
            line: line.parse().ok()?,
        })
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::parse;

    #[test]
    fn keeps_what_a_test_wrote() {
        let all = parse(
            r#"<testsuite name="a.B"><testcase classname="a.B" name="x" time="0.01"><system-out><![CDATA[one
two]]></system-out><system-err>three</system-err></testcase><testcase classname="a.B" name="y" time="0"/></testsuite>"#,
        )
        .unwrap();
        let said = all[0].output.as_deref().unwrap();
        assert!(
            said.contains("one\ntwo") && said.contains("three"),
            "{said}"
        );
        assert!(all[1].output.is_none());
    }
}
