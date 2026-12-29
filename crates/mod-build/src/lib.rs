//! Built-in module for build systems (northstar §10.2).
//!
//! - **Model** (`build.model`): modules, coordinates, source roots and
//!   declared dependencies of a Maven or Gradle build, read from its files in
//!   milliseconds with no JVM.
//! - **Links** (`build.links`): where one worktree's build depends on an
//!   artifact another worktree builds, so navigation and runs can use the
//!   sources instead of a published jar.
//! - **Classpath** (`build.classpath`): the resolved classpath per module and
//!   source set, from Maven or Gradle run once as a supervised job and cached
//!   until a build file or the chosen JDK changes.
//! - **Editing** (`build.check`, `build.complete`, `build.target`, `build.libraries`,
//!   `build.versions`, `build.add`): help while a build file is written, from the checkout
//!   and the libraries this computer has; Maven Central only when asked for.

pub mod add;
pub mod asked;
pub mod central;
pub mod classpath;
pub mod folders;
mod gradle;
pub mod holes;
pub mod level;
pub mod links;
pub mod local;
mod maven;
pub mod model;
mod module;
pub mod options;
pub mod panel;
pub mod pom;
pub mod script;
pub mod structure;
pub mod trouble;
mod xml;

use std::path::{Path, PathBuf};

pub use classpath::{Classpath, SetClasspath};
pub use links::{Link, links};
pub use model::{BuildModule, Coords, Dependency, Project, RootKind, Scope, SourceRoot, Tool};
pub use module::BuildModule as BuildSystemModule;
pub use options::Options;

/// A stable short name for a worktree (16 hex characters of the SHA-1 of
/// its canonical path), used to key its caches.
#[must_use]
pub fn cache_key(root: &Path) -> String {
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let full = sha1_smol::Sha1::from(canon.to_string_lossy().as_bytes())
        .digest()
        .to_string();
    full.get(..16).unwrap_or(&full).to_owned()
}

/// Where the cached classpath of the worktree `root` lives under the host
/// cache directory.
#[must_use]
pub fn classpath_file(cache_root: &Path, root: &Path) -> PathBuf {
    cache_root
        .join("build")
        .join(cache_key(root))
        .join("classpath.json")
}

/// Errors raised while reading or resolving a build.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// File-system failure.
    #[error("{path}: {source}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Cause.
        source: std::io::Error,
    },
    /// A build file could not be read as expected.
    #[error("{path}: {message}")]
    Parse {
        /// Path.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// The build tool failed.
    #[error("{0}")]
    Tool(String),
}

/// Which tool builds `root`, if any. Maven wins when both are present only
/// if there is no Gradle settings file.
#[must_use]
pub fn detect_tool(root: &Path) -> Option<Tool> {
    let has = |n: &str| root.join(n).is_file();
    if has("settings.gradle.kts") || has("settings.gradle") {
        Some(Tool::Gradle)
    } else if has("pom.xml") {
        Some(Tool::Maven)
    } else if has("build.gradle.kts") || has("build.gradle") {
        Some(Tool::Gradle)
    } else {
        None
    }
}

/// Reads the build of a worktree; `None` when it has no Maven or Gradle build.
///
/// # Errors
/// The root build file cannot be read.
pub fn read(root: &Path) -> Result<Option<Project>, BuildError> {
    let Some(tool) = detect_tool(root) else {
        return Ok(None);
    };
    let (mut modules, mut build_files, notes) = match tool {
        Tool::Maven => maven::read(root)?,
        Tool::Gradle => gradle::read_build(root)?,
    };
    for m in &mut modules {
        for s in folders::declared(root, &m.dir, tool) {
            if !m.sources.iter().any(|x| x.path == s.path) {
                m.sources.push(s);
            }
        }
    }
    let wrapper = match tool {
        Tool::Maven => root.join("mvnw").is_file() || root.join("mvnw.cmd").is_file(),
        Tool::Gradle => root.join("gradlew").is_file() || root.join("gradlew.bat").is_file(),
    };
    build_files.sort();
    build_files.dedup();
    let fingerprint = fingerprint(root, tool, &build_files);
    Ok(Some(Project {
        root: root.to_path_buf(),
        tool,
        wrapper,
        modules,
        build_files,
        fingerprint,
        notes,
        options: Options::default(),
    }))
}

/// Hash of the build files' paths and contents.
fn fingerprint(root: &Path, tool: Tool, files: &[String]) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(format!("{tool:?}\n").as_bytes());
    for f in files {
        h.update(f.as_bytes());
        h.update(b"\0");
        // Line endings do not change the build.
        let bytes = std::fs::read(root.join(f)).unwrap_or_default();
        let normal: Vec<u8> = bytes.into_iter().filter(|b| *b != b'\r').collect();
        h.update(&normal);
        h.update(b"\0");
    }
    h.digest().to_string()
}

/// How deep builds are looked for in a repository that has none at its top.
const DEEPEST: usize = 3;

/// The folders with a build of their own: `path` itself, or else the topmost
/// ones inside it, by name.
#[must_use]
pub fn roots(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    const FILES: [&str; 5] = [
        "pom.xml",
        "settings.gradle.kts",
        "settings.gradle",
        "build.gradle.kts",
        "build.gradle",
    ];
    fn look(dir: &std::path::Path, left: usize, out: &mut Vec<std::path::PathBuf>) {
        if FILES.iter().any(|f| dir.join(f).is_file()) {
            out.push(dir.to_path_buf());
            return;
        }
        // Another repository is asked for by itself.
        let other = left < DEEPEST && dir.join(".git").exists();
        if left == 0 || other || out.len() >= 100 {
            return;
        }
        let mut inside: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                !n.starts_with('.')
                    && !matches!(
                        &*n,
                        "node_modules" | "target" | "build" | "out" | "dist" | "src"
                    )
            })
            .map(|e| e.path())
            .collect();
        inside.sort();
        for d in inside {
            look(&d, left - 1, out);
        }
    }
    let mut out = Vec::new();
    look(path, DEEPEST, &mut out);
    out
}
