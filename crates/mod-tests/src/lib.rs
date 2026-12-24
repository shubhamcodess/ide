//! Built-in module for tests (northstar §10.2, Phase 3).
//!
//! - **Discovery** (`test.discover`): the JUnit 5, JUnit 4, JUnit 3, TestNG
//!   and kotlin.test tests in a worktree's test sources, read with
//!   tree-sitter in milliseconds with no JVM. Annotation names are resolved
//!   through imports; tests inherited from base classes and JUnit 5
//!   `@Nested` classes are included. Parsed files are cached by size and
//!   modification time, so a second discovery reads only what changed.
//! - **Running** (`test.run`, `test.status`, `test.stop`): Maven or Gradle
//!   runs the selected modules, classes or methods as a supervised job with
//!   the repository's JDK; results come from the JUnit XML reports the build
//!   writes, per test, with the failure message, a trimmed stack trace and
//!   the line in the test class where it failed.

pub mod coverage;
mod coverage_commands;
pub mod coverage_tool;
pub mod discover;
pub mod lenses;
mod module;
pub mod parse;
pub mod report;
pub mod runner;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use mod_build::{RootKind, Tool};
use serde::{Deserialize, Serialize};

pub use discover::{Framework, TestClass, TestKind, TestMethod};
pub use module::TestsModule;
pub use report::{Counts, Outcome, TestResult};
pub use runner::Selector;

/// Errors of discovery and runs.
#[derive(Debug, thiserror::Error)]
pub enum TestError {
    /// File-system failure.
    #[error("{path}: {source}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Cause.
        source: std::io::Error,
    },
    /// The parser could not run.
    #[error("parse failed: {0}")]
    Parse(String),
    /// The build could not be read or has no tool to run.
    #[error("{0}")]
    Build(String),
    /// The selection cannot be run.
    #[error("{0}")]
    Select(String),
    /// A report could not be read.
    #[error("{path}: {message}")]
    Report {
        /// Report file.
        path: PathBuf,
        /// Reason.
        message: String,
    },
}

/// Largest test source parsed; larger files are reported as skipped.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// The tests of one build module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleTests {
    /// Module name (Maven artifactId or Gradle project path).
    pub module: String,
    /// Directory relative to the worktree.
    pub dir: String,
    /// Classes with tests.
    pub classes: Vec<TestClass>,
}

/// A file discovery could not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// File, relative to the worktree.
    pub file: String,
    /// Reason.
    pub reason: String,
}

/// The tests of a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discovery {
    /// The worktree.
    pub root: PathBuf,
    /// Build tool, `None` when the worktree has no Maven or Gradle build.
    pub tool: Option<Tool>,
    /// Modules with test sources.
    pub modules: Vec<ModuleTests>,
    /// Test source files looked at.
    pub files: usize,
    /// Files parsed in this call (the rest came from the cache).
    pub parsed: usize,
    /// Test methods found.
    pub tests: usize,
    /// Files left out.
    pub skipped: Vec<Skipped>,
    /// Wall time in milliseconds.
    pub elapsed_ms: u64,
}

impl Discovery {
    /// The module that declares class `id`, if any.
    #[must_use]
    pub fn module_of(&self, id: &str) -> Option<&str> {
        self.modules
            .iter()
            .find(|m| m.classes.iter().any(|c| c.id == id))
            .map(|m| m.module.as_str())
    }
}

/// A file and its path relative to the worktree.
type SourcePath = (PathBuf, String);

/// A parse result with the file's identity at the time.
type Parsed = (
    PathBuf,
    Option<SystemTime>,
    u64,
    Result<parse::Unit, Skipped>,
);

#[derive(Debug)]
struct Cached {
    modified: Option<SystemTime>,
    len: u64,
    unit: Arc<parse::Unit>,
}

/// Cache of parsed files across discoveries.
const MAX_CACHED_FILES: usize = 200_000;

/// Finds tests, keeping parsed files between calls.
#[derive(Debug, Default)]
pub struct Finder {
    cache: Mutex<HashMap<PathBuf, Cached>>,
}

impl Finder {
    /// An empty finder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The tests of the worktree at `root`.
    ///
    /// # Errors
    /// The build files cannot be read.
    pub fn discover(&self, root: &Path) -> Result<Discovery, TestError> {
        let started = Instant::now();
        let project = mod_build::read(root).map_err(|e| TestError::Build(e.to_string()))?;
        let Some(project) = project else {
            return Ok(Discovery {
                root: root.to_path_buf(),
                tool: None,
                modules: Vec::new(),
                files: 0,
                parsed: 0,
                tests: 0,
                skipped: Vec::new(),
                elapsed_ms: elapsed(started),
            });
        };
        // Files per module; a nested module's sources are not its parent's.
        let mut per_module: Vec<(String, String, Vec<SourcePath>)> = Vec::new();
        for m in &project.modules {
            let dirs: Vec<PathBuf> = m
                .sources
                .iter()
                .filter(|s| matches!(s.kind, RootKind::Test | RootKind::TestGenerated))
                .map(|s| root.join(&s.path))
                .filter(|p| p.is_dir())
                .collect();
            if dirs.is_empty() {
                continue;
            }
            let files = discover::source_files(root, &dirs);
            per_module.push((m.name.clone(), m.dir.clone(), files));
        }
        let all: Vec<&(PathBuf, String)> = per_module.iter().flat_map(|(_, _, f)| f).collect();
        let (units, parsed, skipped) = self.units(&all);
        let mut modules = Vec::new();
        let mut tests = 0;
        for (name, dir, files) in &per_module {
            let sources: Vec<discover::SourceFile> = files
                .iter()
                .filter_map(|(p, rel)| {
                    units.get(p).map(|u| discover::SourceFile {
                        rel: rel.clone(),
                        unit: Arc::clone(u),
                    })
                })
                .collect();
            let classes = discover::discover(&sources);
            tests += classes.iter().map(|c| c.methods.len()).sum::<usize>();
            modules.push(ModuleTests {
                module: name.clone(),
                dir: dir.clone(),
                classes,
            });
        }
        Ok(Discovery {
            root: root.to_path_buf(),
            tool: Some(project.tool),
            modules,
            files: all.len(),
            parsed,
            tests,
            skipped,
            elapsed_ms: elapsed(started),
        })
    }

    /// Parsed units for `files`, from the cache where unchanged.
    fn units(
        &self,
        files: &[&(PathBuf, String)],
    ) -> (HashMap<PathBuf, Arc<parse::Unit>>, usize, Vec<Skipped>) {
        let mut out = HashMap::new();
        let mut todo: Vec<(PathBuf, String, Option<SystemTime>, u64)> = Vec::new();
        let mut skipped = Vec::new();
        {
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            for (p, rel) in files {
                let Ok(meta) = std::fs::metadata(p) else {
                    continue;
                };
                let modified = meta.modified().ok();
                if meta.len() > MAX_FILE_BYTES {
                    skipped.push(Skipped {
                        file: rel.clone(),
                        reason: format!(
                            "{} bytes is above the {MAX_FILE_BYTES} byte limit",
                            meta.len()
                        ),
                    });
                    continue;
                }
                match cache.get(p) {
                    Some(c)
                        if c.modified == modified && c.len == meta.len() && modified.is_some() =>
                    {
                        out.insert(p.clone(), Arc::clone(&c.unit));
                    }
                    _ => todo.push((p.clone(), rel.clone(), modified, meta.len())),
                }
            }
        }
        let parsed = todo.len();
        if todo.is_empty() {
            return (out, 0, skipped);
        }
        let workers = std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .clamp(1, 8)
            .min(todo.len());
        let chunk = todo.len().div_ceil(workers);
        let results: Vec<Vec<Parsed>> = std::thread::scope(|s| {
            let handles: Vec<_> = todo
                .chunks(chunk)
                .map(|part| {
                    s.spawn(move || {
                        let mut parser = tree_sitter::Parser::new();
                        part.iter()
                            .map(|(p, rel, m, len)| {
                                let r = parse_file(&mut parser, p).map_err(|reason| Skipped {
                                    file: rel.clone(),
                                    reason,
                                });
                                (p.clone(), *m, *len, r)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() > MAX_CACHED_FILES {
            cache.clear();
        }
        for (p, modified, len, r) in results.into_iter().flatten() {
            match r {
                Ok(unit) => {
                    let unit = Arc::new(unit);
                    cache.insert(
                        p.clone(),
                        Cached {
                            modified,
                            len,
                            unit: Arc::clone(&unit),
                        },
                    );
                    out.insert(p, unit);
                }
                Err(s) => skipped.push(s),
            }
        }
        (out, parsed, skipped)
    }
}

fn parse_file(parser: &mut tree_sitter::Parser, p: &Path) -> Result<parse::Unit, String> {
    let lang = parse::Lang::of(p).ok_or_else(|| "not a Java or Kotlin file".to_owned())?;
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    parse::parse(parser, lang, &text).map_err(|e| e.to_string())
}

fn elapsed(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}
