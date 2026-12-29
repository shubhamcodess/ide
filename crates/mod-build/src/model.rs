//! The project model: what a build declares, read without running it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The build tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    /// Apache Maven.
    Maven,
    /// Gradle.
    Gradle,
}

/// Maven-style coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coords {
    /// `groupId` / `group`.
    pub group: String,
    /// `artifactId` / project name.
    pub artifact: String,
    /// Version, when stated.
    pub version: Option<String>,
}

impl Coords {
    /// `group:artifact`.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}:{}", self.group, self.artifact)
    }
}

/// Where a dependency is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Compile and run.
    Compile,
    /// Run only.
    Runtime,
    /// Compile only (Maven `provided`, Gradle `compileOnly`).
    Provided,
    /// Tests only.
    Test,
    /// Annotation processors and compiler plugins.
    Processor,
    /// A platform / BOM that only sets versions.
    Platform,
    /// Maven `system`.
    System,
}

/// An external dependency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    /// Coordinates; the version may be missing (managed elsewhere).
    #[serde(flatten)]
    pub coords: Coords,
    /// Scope.
    pub scope: Scope,
}

/// What a source root holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootKind {
    /// Production sources.
    Main,
    /// Test sources.
    Test,
    /// Production resources.
    Resources,
    /// Test resources.
    TestResources,
    /// Generated production sources (codegen output).
    Generated,
    /// Generated test sources.
    TestGenerated,
}

/// A source root, relative to the worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRoot {
    /// Directory, relative to the worktree, with `/` separators.
    pub path: String,
    /// What it holds.
    pub kind: RootKind,
}

/// One module (Maven module or Gradle project).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildModule {
    /// Maven: the artifactId; Gradle: the project path (`:`, `:app`).
    pub name: String,
    /// Directory relative to the worktree (`""` for the root).
    pub dir: String,
    /// Coordinates it publishes under, when known.
    pub coords: Option<Coords>,
    /// Maven packaging (`jar`, `pom`, `war`).
    pub packaging: Option<String>,
    /// Source and resource roots that exist (or are declared).
    pub sources: Vec<SourceRoot>,
    /// Other modules of the same build it depends on (by name).
    pub depends_on: Vec<String>,
    /// External dependencies.
    pub dependencies: Vec<Dependency>,
}

/// A worktree's build, read statically.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    /// The worktree.
    pub root: PathBuf,
    /// Build tool.
    pub tool: Tool,
    /// The repository ships a wrapper (`mvnw`, `gradlew`).
    pub wrapper: bool,
    /// Modules, root first.
    pub modules: Vec<BuildModule>,
    /// Files that define the build, relative, `/` separators.
    pub build_files: Vec<String>,
    /// Hash of every build file; changes when the build may have changed.
    pub fingerprint: String,
    /// Things read only partly (included builds, `buildSrc`, BOM imports).
    pub notes: Vec<String>,
    /// How the tool is called; read from the settings by who calls it.
    #[serde(skip)]
    pub options: crate::Options,
}

/// Relative path with `/` separators.
pub(crate) fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn join(dir: &str, sub: &str) -> String {
    if dir.is_empty() {
        sub.to_owned()
    } else {
        format!("{dir}/{sub}")
    }
}

/// Conventional roots under `dir` that exist, plus generated ones from
/// `out` (`target` or `build`).
pub(crate) fn conventional_roots(root: &Path, dir: &str, tool: Tool) -> Vec<SourceRoot> {
    let mut out = Vec::new();
    let mut add = |path: String, kind: RootKind| {
        if root.join(&path).is_dir() && !out.iter().any(|r: &SourceRoot| r.path == path) {
            out.push(SourceRoot { path, kind });
        }
    };
    for lang in ["java", "kotlin"] {
        add(join(dir, &format!("src/main/{lang}")), RootKind::Main);
        add(join(dir, &format!("src/test/{lang}")), RootKind::Test);
    }
    add(join(dir, "src/main/resources"), RootKind::Resources);
    add(join(dir, "src/test/resources"), RootKind::TestResources);
    let subdirs = |p: &str| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(root.join(p))
            .map(|it| {
                it.filter_map(Result::ok)
                    .filter(|e| e.path().is_dir())
                    .map(|e| format!("{p}/{}", e.file_name().to_string_lossy()))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    };
    let test_or_main = |p: &str| {
        if p.ends_with("/test") || p.contains("/test/") {
            RootKind::TestGenerated
        } else {
            RootKind::Generated
        }
    };
    match tool {
        Tool::Maven => {
            for p in subdirs(&join(dir, "target/generated-sources")) {
                add(p, RootKind::Generated);
            }
            for p in subdirs(&join(dir, "target/generated-test-sources")) {
                add(p, RootKind::TestGenerated);
            }
        }
        Tool::Gradle => {
            // build/generated/sources/<tool>/<lang>/<set>, source/<tool>/<set>,
            // ksp/<set>/<lang>.
            for a in subdirs(&join(dir, "build/generated/sources")) {
                for b in subdirs(&a) {
                    for set in subdirs(&b) {
                        let k = test_or_main(&set);
                        add(set, k);
                    }
                }
            }
            for a in subdirs(&join(dir, "build/generated/source")) {
                for set in subdirs(&a) {
                    let k = test_or_main(&set);
                    add(set, k);
                }
            }
            for set in subdirs(&join(dir, "build/generated/ksp")) {
                for lang in subdirs(&set) {
                    let k = test_or_main(&lang);
                    add(lang, k);
                }
            }
        }
    }
    out
}

/// Modules, build files and notes, as a reader returns them.
pub(crate) type ReadBuild = (Vec<BuildModule>, Vec<String>, Vec<String>);
