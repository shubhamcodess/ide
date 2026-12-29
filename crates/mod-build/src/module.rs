//! The `dev.core.build` module: commands over the model, links and cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use mod_toolchains::Probe;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::add::{Add, to_gradle, to_pom};
use crate::asked::{self, Question};
use crate::classpath::{self, Classpath};
use crate::holes;
use crate::local::{Local, finished};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "build.model",
    "build.links",
    "build.classpath",
    "build.check",
    "build.complete",
    "build.target",
    "build.libraries",
    "build.versions",
    "build.add",
    "build.holes",
    "build.panel",
    "build.ask",
    "build.structure",
    "build.folder",
    "build.level",
    "build.profiles",
];

/// What the last failed look at the libraries said, beside them.
const TROUBLE: &str = "trouble.json";

const DEFAULT_TIMEOUT_MS: u64 = 10 * 60 * 1000;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn err(e: crate::BuildError) -> PluginError {
    fail(e.to_string())
}

#[derive(Debug, Deserialize)]
struct PathParam {
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct HolesParams {
    path: PathBuf,
    /// Asks the database; else it is said what is known.
    #[serde(default)]
    ask: bool,
    /// Asks again about libraries that were asked about lately.
    #[serde(default)]
    again: bool,
}

#[derive(Debug, Default, Deserialize)]
struct LinksParams {
    #[serde(default)]
    paths: Vec<PathBuf>,
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    all: bool,
}

/// With which options the class path was resolved, beside it.
const OPTIONS: &str = "classpath.options";

#[derive(Debug, Deserialize)]
struct PanelParams {
    path: PathBuf,
}

/// The questions only the build tool can answer (`build.ask`).
#[derive(Debug, Deserialize)]
struct AskParams {
    path: PathBuf,
    /// `tasks`, `tree`, `effective`, `sources` or `docs` (sources too).
    what: String,
    /// Folder of the one module it is about.
    #[serde(default)]
    module: Option<String>,
    /// Asks although an answer is kept.
    #[serde(default)]
    refresh: bool,
    /// Only what is kept; the build tool is not started.
    #[serde(default)]
    kept: bool,
}

#[derive(Debug, Deserialize)]
struct ClasspathParams {
    path: PathBuf,
    #[serde(default)]
    resolve: bool,
    /// Resolves again although nothing changed (a snapshot may be newer).
    #[serde(default)]
    force: bool,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

/// Says for each library with holes where the build files name it.
fn name_places(root: &Path, out: &mut Value) {
    let Some(found) = out["found"].as_array_mut().filter(|f| !f.is_empty()) else {
        return;
    };
    let mut dirs: Vec<String> = match crate::read(root) {
        Ok(Some(p)) => p.modules.into_iter().map(|m| m.dir).collect(),
        _ => Vec::new(),
    };
    dirs.push("gradle".to_owned());
    let files: Vec<(String, String)> = dirs
        .iter()
        .flat_map(|d| {
            let names = [
                "pom.xml",
                "build.gradle.kts",
                "build.gradle",
                "libs.versions.toml",
            ];
            names.map(|n| {
                if d.is_empty() {
                    n.to_owned()
                } else {
                    format!("{d}/{n}")
                }
            })
        })
        .filter_map(|p| Some((std::fs::read_to_string(root.join(&p)).ok()?, p)))
        .map(|(text, p)| (p, text))
        .collect();
    for one in found {
        let name = one["name"].as_str().unwrap_or("").to_owned();
        let at: Vec<Value> = files
            .iter()
            .filter_map(|(path, text)| {
                let (line, col) = holes::named_at(text, path.ends_with(".xml"), &name)?;
                Some(json!({ "path": path, "line": line, "col": col }))
            })
            .collect();
        one["at"] = json!(at);
    }
}

/// The build-systems module.
#[derive(Debug)]
pub struct BuildModule {
    probe: Probe,
    local: Arc<Local>,
    fetch: OnceLock<Arc<core_fetch::Fetcher>>,
    /// What is known of the holes in libraries.
    holes: Arc<holes::Store>,
    /// One resolution at a time for each folder, with what the last one said.
    resolving: Mutex<HashMap<String, Turn>>,
    /// One question at a time for each folder.
    asking: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
}

/// When a resolution ended and its answer.
type Turn = Arc<tokio::sync::Mutex<Option<(Instant, Value)>>>;

impl BuildModule {
    /// A module that finds JDKs where `probe` says.
    #[must_use]
    pub fn with_probe(probe: Probe) -> Self {
        Self::with_local(probe, Local::from_env())
    }

    /// The same, with libraries kept in `local`.
    #[must_use]
    pub fn with_local(probe: Probe, local: Local) -> Self {
        Self {
            probe,
            local: Arc::new(local),
            fetch: OnceLock::new(),
            holes: Arc::default(),
            resolving: Mutex::default(),
            asking: Mutex::default(),
        }
    }

    /// The module for this machine, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::with_probe(Probe::from_env()))
    }

    fn java_home(&self, ctx: &ModuleContext, root: &Path) -> Option<PathBuf> {
        let jdks = mod_toolchains::jdks_now(ctx, &self.probe);
        mod_toolchains::for_build(ctx, &jdks, root).map(|j| j.home)
    }

    /// What a failed run says, in the plainest words there are for it.
    fn why(
        tool: crate::Tool,
        home: Option<&Path>,
        output: &[String],
    ) -> (String, Option<crate::trouble::Act>) {
        let java = home
            .and_then(mod_toolchains::jdk::read_home)
            .map(|j| j.major);
        match crate::trouble::explain(output, tool, java) {
            Some(t) => (t.text, t.act),
            None => (
                classpath::reason(output).unwrap_or_else(|| "the build tool failed".to_owned()),
                None,
            ),
        }
    }
}

/// The person's file where the build tool looks for sign-ins, if there is one.
fn keeps_sign_ins(
    ctx: &ModuleContext,
    tool: crate::Tool,
    act: crate::trouble::Act,
) -> Option<PathBuf> {
    if act != crate::trouble::Act::SignIn {
        return None;
    }
    let set = |k: &str| {
        ctx.setting(k)
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home = || std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let file = match tool {
        crate::Tool::Maven => set("build.maven.settings_file")
            .or_else(|| Some(PathBuf::from(home()?).join(".m2/settings.xml"))),
        crate::Tool::Gradle => set("build.gradle.user_home")
            .or_else(|| std::env::var_os("GRADLE_USER_HOME").map(PathBuf::from))
            .or_else(|| Some(PathBuf::from(home()?).join(".gradle")))
            .map(|d| d.join("gradle.properties")),
    }?;
    file.is_file().then_some(file)
}

fn dir(p: &Path) -> Result<PathBuf, PluginError> {
    if p.is_dir() {
        Ok(p.to_path_buf())
    } else {
        Err(fail(format!("{} is not a directory", p.display())))
    }
}

fn params<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, PluginError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

fn key(root: &Path) -> String {
    crate::cache_key(root)
}

async fn workspace_paths(ctx: &ModuleContext, ws: Option<&str>, all: bool) -> Vec<PathBuf> {
    let rows = if all {
        ctx.query("SELECT DISTINCT path FROM workspace_worktrees", vec![])
            .await
    } else if let Some(ws) = ws {
        ctx.query(
            "SELECT path FROM workspace_worktrees WHERE ws = ?1",
            vec![json!(ws)],
        )
        .await
    } else {
        ctx.query(
            "SELECT w.path FROM workspace_worktrees w JOIN workspace_active a ON a.ws = w.ws",
            vec![],
        )
        .await
    };
    rows.unwrap_or_default()
        .iter()
        .filter_map(|r| r.get("path").and_then(Value::as_str))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .collect()
}

/// A build file as it is on screen.
#[derive(Debug, Deserialize)]
struct TextParams {
    root: PathBuf,
    path: String,
    text: String,
    /// Offset in UTF-16 units.
    #[serde(default)]
    at: usize,
}

#[derive(Debug, Deserialize)]
struct LibrariesParams {
    words: String,
    /// Asks Maven Central; else only this computer.
    #[serde(default)]
    online: bool,
}

#[derive(Debug, Deserialize)]
struct VersionsParams {
    group: String,
    artifact: String,
    #[serde(default)]
    online: bool,
    /// The build file it is for: a parent may give the version.
    #[serde(default)]
    root: Option<PathBuf>,
    #[serde(default)]
    path: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
struct AddParams {
    path: String,
    text: String,
    group: String,
    artifact: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    scope: String,
}

/// UTF-16 units before a byte.
fn units(text: &str, byte: usize) -> usize {
    text.get(..byte)
        .map_or(0, |t| t.chars().map(char::len_utf16).sum())
}

/// The byte at a number of UTF-16 units.
fn byte_at(text: &str, at: usize) -> usize {
    let mut n = 0;
    for (i, c) in text.char_indices() {
        if n >= at {
            return i;
        }
        n += c.len_utf16();
    }
    text.len()
}

/// Reads files off the async runtime.
/// Puts a whole POM among the files that are only read, and says where it is.
fn kept_text(
    ctx: &ModuleContext,
    root: &Path,
    module: Option<&str>,
    text: &str,
) -> Result<Value, PluginError> {
    let library = ctx
        .data_dir("cache")
        .ok_or_else(|| fail("the host has no cache directory"))?
        .join("build/library");
    let of = module
        .filter(|m| !m.is_empty())
        .map_or_else(|| root.to_path_buf(), |m| root.join(m));
    let name = of.file_name().map_or_else(
        || "project".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let path = format!("{name}-{}/effective-pom.xml", key(&of));
    let file = library.join(&path);
    let io = |e: std::io::Error| fail(format!("cannot write {}: {e}", file.display()));
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(io)?;
    }
    std::fs::write(&file, text).map_err(io)?;
    Ok(json!({ "root": library, "path": path }))
}

async fn off<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, PluginError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))
}

fn in_build_file(
    command: &str,
    q: &TextParams,
    local: &Local,
    cache: Option<&Path>,
    holes: &holes::Store,
) -> Result<Value, PluginError> {
    let file = q.root.join(&q.path);
    let text = q.text.as_str();
    let at = byte_at(text, q.at);
    let gradle = crate::script::is_gradle(&file);
    match command {
        "build.check" => {
            let found = if gradle {
                crate::script::check(&file, text)
            } else {
                crate::pom::check(&file, text, local)
            };
            let mut found: Vec<Value> = found
                .into_iter()
                .map(|p| {
                    json!({ "from": units(text, p.from), "to": units(text, p.to), "message": p.message,
                        "severity": if p.warning { "warning" } else { "error" } })
                })
                .collect();
            if let Some(dir) = cache.map(holes::folder) {
                let k = holes.known(&dir);
                // The project may lie deeper than the folder that is open.
                let folder = file.ancestors().skip(1).map(key).find(|f| k.has(f));
                for (p, change) in holes::marks(&k, &folder.unwrap_or_default(), text, !gradle) {
                    let change = change.map(|(from, to, v)| {
                        json!({ "from": units(text, from), "to": units(text, to), "insert": v })
                    });
                    found.push(
                        json!({ "from": units(text, p.from), "to": units(text, p.to),
                        "message": p.message, "severity": "warning", "security": true,
                        "change": change }),
                    );
                }
            }
            Ok(json!({ "problems": found }))
        }
        "build.complete" => {
            let (from, to, choices) = if gradle {
                crate::script::complete(&file, text, at, local)
            } else {
                crate::pom::complete(&file, text, at, local)
            };
            Ok(json!({ "from": units(text, from), "to": units(text, to), "choices": choices }))
        }
        _ => {
            let found = if gradle {
                crate::script::target(&file, text, at, local)
            } else {
                crate::pom::target(&q.root, &file, text, at, local)
            };
            let Some(t) = found else {
                return Ok(json!({ "target": null }));
            };
            let there = if t.file == file {
                text.to_owned()
            } else {
                std::fs::read_to_string(&t.file).map_err(|e| fail(e.to_string()))?
            };
            let before = there.get(..t.at).unwrap_or_default();
            let line = before.matches('\n').count();
            let start = before.rfind('\n').map_or(0, |i| i + 1);
            let col = units(
                before.get(start..).unwrap_or_default(),
                before.len() - start,
            );
            let root = q.root.canonicalize().unwrap_or_else(|_| q.root.clone());
            let real = t.file.canonicalize().unwrap_or_else(|_| t.file.clone());
            let (root, path) = if let Ok(rel) = real.strip_prefix(&root) {
                (q.root.clone(), rel.to_path_buf())
            } else {
                // A published pom is shown as a copy, so nobody edits the repository's own.
                let dir = cache
                    .ok_or_else(|| fail("the host has no cache directory"))?
                    .join("build/library");
                let name = PathBuf::from(real.file_name().unwrap_or_default());
                keep_copy(&dir.join(&name), &there).map_err(|e| fail(e.to_string()))?;
                (dir, name)
            };
            Ok(json!({ "target": { "root": root, "line": line, "col": col,
                "path": path.to_string_lossy().replace('\\', "/") } }))
        }
    }
}

fn keep_copy(at: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(at).is_ok_and(|t| t == text) {
        return Ok(());
    }
    if let Some(d) = at.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(at, text)
}

#[derive(Debug, Deserialize)]
struct ProfilesParams {
    path: PathBuf,
    /// Those that are on; `!name` is off.
    profiles: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct FolderParams {
    path: PathBuf,
    /// The module's folder; empty for the root.
    #[serde(default)]
    dir: String,
    /// From the module's folder.
    folder: String,
    kind: crate::RootKind,
}

/// One more folder of sources or resources, as the text of the build file.
fn add_folder(p: &FolderParams) -> Result<Value, PluginError> {
    let root = dir(&p.path)?;
    let project = crate::read(&root)
        .map_err(err)?
        .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
    let module = project
        .modules
        .iter()
        .find(|m| m.dir == p.dir)
        .ok_or_else(|| fail(format!("there is no module in `{}`", p.dir)))?;
    let r = crate::folders::add(&project, module, &p.folder, p.kind).map_err(fail)?;
    serde_json::to_value(r).map_err(|e| fail(e.to_string()))
}

#[derive(Debug, Deserialize)]
struct LevelParams {
    path: PathBuf,
    /// The module's folder; empty for the root.
    #[serde(default)]
    dir: String,
    release: u32,
}

/// Another language level, as the text of the build file that says it; nothing is written.
fn set_level(p: &LevelParams, local: &crate::local::Local) -> Result<Value, PluginError> {
    let root = dir(&p.path)?;
    if !(6..100).contains(&p.release) {
        return Err(fail(format!("{} is not a Java version", p.release)));
    }
    let project = crate::read(&root)
        .map_err(err)?
        .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
    let module = project
        .modules
        .iter()
        .find(|m| m.dir == p.dir)
        .ok_or_else(|| fail(format!("there is no module in `{}`", p.dir)))?;
    let r = crate::level::set(&project, module, p.release, local).map_err(fail)?;
    serde_json::to_value(r).map_err(|e| fail(e.to_string()))
}

fn add(p: &AddParams) -> Result<Value, PluginError> {
    let lib = Add {
        group: p.group.clone(),
        artifact: p.artifact.clone(),
        version: p.version.clone().filter(|v| !v.is_empty()),
        scope: p.scope.clone(),
    };
    let made = if p.path.ends_with(".xml") {
        to_pom(&p.text, &lib)
            .map_err(fail)?
            .ok_or_else(|| fail("this pom.xml has no place for dependencies"))?
    } else {
        to_gradle(&p.text, p.path.ends_with(".kts"), &lib).map_err(fail)?
    };
    Ok(json!({ "at": units(&p.text, made.at), "text": made.text,
        "cursor": units(&made.text, made.cursor) }))
}

#[async_trait]
impl Module for BuildModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.build".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(2),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:build.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(&[&crate::central::HOSTS[..], &[holes::HOST]].concat()),
                secrets: Vec::new(),
                fs: strings(&[
                    "worktrees:read",
                    "toolchains:read",
                    "cache:write",
                    "settings:build.maven.profiles:write",
                ]),
                process: true,
                commands: Vec::new(),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "build.model" => {
                let PathParam { path } = params(p)?;
                let project = crate::read(&dir(&path)?).map_err(err)?;
                Ok(project.map_or_else(|| json!({ "tool": null }), |p| json!(p)))
            }
            "build.links" => {
                let lp: LinksParams = params(p)?;
                let paths = if lp.paths.is_empty() {
                    workspace_paths(ctx, lp.workspace.as_deref(), lp.all).await
                } else {
                    lp.paths
                };
                let mut projects = Vec::new();
                let mut skipped = Vec::new();
                for path in paths {
                    let roots = crate::roots(&path);
                    for path in roots {
                        match crate::read(&path) {
                            Ok(Some(p)) => projects.push(p),
                            Ok(None) => {}
                            Err(e) => {
                                skipped.push(json!({ "root": path, "error": e.to_string() }));
                            }
                        }
                    }
                }
                let summary: Vec<Value> = projects
                    .iter()
                    .map(|p| json!({ "root": p.root, "tool": p.tool, "modules": p.modules.len() }))
                    .collect();
                Ok(
                    json!({ "links": crate::links(&projects), "projects": summary, "skipped": skipped }),
                )
            }
            "build.classpath" => self.classpath(ctx, params(p)?).await,
            "build.check" | "build.complete" | "build.target" => {
                let q: TextParams = params(p)?;
                let local = Arc::clone(&self.local);
                let cache = ctx.data_dir("cache");
                let what = command.to_owned();
                let holes = Arc::clone(&self.holes);
                off(move || in_build_file(&what, &q, &local, cache.as_deref(), &holes)).await?
            }
            "build.libraries" => self.libraries(ctx, params(p)?).await,
            "build.versions" => self.versions(ctx, params(p)?).await,
            "build.add" => add(&params(p)?),
            "build.holes" => self.find_holes(ctx, params(p)?).await,
            "build.panel" => self.panel(ctx, params(p)?).await,
            "build.ask" => self.ask(ctx, params(p)?).await,
            "build.structure" => self.structure(ctx, params(p)?).await,
            "build.profiles" => {
                let p: ProfilesParams = params(p)?;
                let root = dir(&p.path)?;
                let key = "build.maven.profiles";
                let mut all = ctx
                    .setting(key)
                    .and_then(|v| v.as_object().cloned())
                    .unwrap_or_default();
                all.insert(root.to_string_lossy().into_owned(), json!(p.profiles));
                ctx.set_setting(key, Value::Object(all)).await?;
                Ok(json!({ "ok": true }))
            }
            "build.folder" => {
                let p: FolderParams = params(p)?;
                off(move || add_folder(&p)).await?
            }
            "build.level" => {
                let p: LevelParams = params(p)?;
                let local = Arc::clone(&self.local);
                off(move || set_level(&p, &local)).await?
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

impl BuildModule {
    fn fetcher(&self) -> Arc<core_fetch::Fetcher> {
        Arc::clone(
            self.fetch
                .get_or_init(|| Arc::new(core_fetch::Fetcher::new(&mod_toolchains::user_agent()))),
        )
    }

    /// Libraries whose names hold every word.
    async fn libraries(
        &self,
        ctx: &ModuleContext,
        q: LibrariesParams,
    ) -> Result<Value, PluginError> {
        if q.online {
            let f = self.fetcher();
            let local = Arc::clone(&self.local);
            let allow = mod_toolchains::network_allow(ctx, "");
            let hits = mod_toolchains::blocking(move || {
                let all = local.libraries();
                let used = |g: &str| all.iter().any(|l| l.group == g);
                crate::central::search(&f, &q.words, &used, &allow)
            })
            .await?;
            return Ok(json!({ "libraries": hits }));
        }
        let local = Arc::clone(&self.local);
        off(move || {
            let low = q.words.to_lowercase();
            let words: Vec<&str> = low
                .split(|c: char| c == ':' || c.is_whitespace())
                .filter(|w| !w.is_empty())
                .collect();
            let all = local.libraries();
            let mut found: Vec<_> = all
                .iter()
                .filter(|l| {
                    let name = format!("{}:{}", l.group, l.artifact).to_lowercase();
                    words.iter().all(|w| name.contains(w))
                })
                .collect();
            // The name itself before names that only hold the word.
            found.sort_by_key(|l| {
                let a = l.artifact.to_lowercase();
                let last = words.last().copied().unwrap_or_default();
                (a != last, !a.starts_with(last), a.len())
            });
            let list: Vec<Value> = found
                .into_iter()
                .take(60)
                .map(|l| {
                    json!({ "group": l.group, "artifact": l.artifact,
                        "version": l.versions.first(), "versions": l.versions.len() })
                })
                .collect();
            json!({ "libraries": list })
        })
        .await
    }

    /// Known holes of the libraries of a folder. Asks the database only when told to
    /// and allowed; else it says what is known already.
    async fn find_holes(&self, ctx: &ModuleContext, q: HolesParams) -> Result<Value, PluginError> {
        let root = dir(&q.path)?;
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?;
        let on = ctx.setting(holes::SETTING).and_then(|v| v.as_bool()) == Some(true);
        let locked = ctx.setting_locked(holes::SETTING);
        if q.ask && !on {
            return Err(fail(if locked {
                "Your organisation does not allow asking about libraries."
            } else {
                "Asking about libraries is not switched on."
            }));
        }
        let (used, resolved, declared) = off({
            let (root, file) = (root.clone(), crate::classpath_file(&cache, &root));
            move || {
                let project = crate::read(&root).map_err(err)?;
                let Some(project) = project else {
                    return Err(fail(format!(
                        "{} has no Maven or Gradle build",
                        root.display()
                    )));
                };
                let own: std::collections::BTreeMap<_, _> = project
                    .modules
                    .iter()
                    .flat_map(|m| &m.dependencies)
                    .filter_map(|d| {
                        let version = d.coords.version.clone().filter(|v| !v.contains('$'))?;
                        let test = d.scope == crate::Scope::Test;
                        let name = d.coords.key();
                        Some((holes::Used { name, version }, test))
                    })
                    .collect();
                let declared = project
                    .modules
                    .iter()
                    .flat_map(|m| &m.dependencies)
                    .map(|d| d.coords.key())
                    .collect::<std::collections::BTreeSet<_>>();
                let all = classpath::load(&file).map(|c| holes::of_classpath(&c));
                let resolved = all.as_ref().is_some_and(|a| !a.is_empty());
                let used = all.filter(|a| !a.is_empty()).unwrap_or(own);
                Ok((used, resolved, declared))
            }
        })
        .await??;
        let dir = holes::folder(&cache);
        let store = Arc::clone(&self.holes);
        let names: Vec<holes::Used> = used.keys().cloned().collect();
        let known = if q.ask {
            let base = ctx
                .setting(holes::ADDRESS)
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let allow = mod_toolchains::network_allow(ctx, &base);
            let f = self.fetcher();
            let folder = key(&root);
            mod_toolchains::blocking(move || {
                let k = (*store.known(&dir)).clone();
                let mut k = holes::ask(&f, &base, k, &names, q.again, &allow)?;
                k.uses(&folder, names);
                Ok(store.keep(&dir, k))
            })
            .await?
        } else {
            off(move || store.known(&dir)).await?
        };
        let mut out = off(move || {
            let mut out = holes::answer(&known, &used, &declared);
            name_places(&root, &mut out);
            out
        })
        .await?;
        out["on"] = json!(on);
        out["locked"] = json!(locked);
        out["resolved"] = json!(resolved);
        Ok(out)
    }

    async fn versions(&self, ctx: &ModuleContext, q: VersionsParams) -> Result<Value, PluginError> {
        let local = Arc::clone(&self.local);
        let (g, a) = (q.group.clone(), q.artifact.clone());
        let (here, given) = off(move || {
            let given = q.root.filter(|_| q.path.ends_with(".xml")).and_then(|r| {
                let file = r.join(&q.path);
                crate::pom::managed(
                    &file,
                    &q.text,
                    &local,
                    &format!("{}:{}", q.group, q.artifact),
                )
            });
            (local.versions(&q.group, &q.artifact), given)
        })
        .await?;
        let mut all = here.clone();
        if q.online {
            let f = self.fetcher();
            let allow = mod_toolchains::network_allow(ctx, "");
            let found =
                mod_toolchains::blocking(move || crate::central::list(&f, &g, &a, &allow)).await?;
            all.extend(found);
            all.sort_by(|a, b| crate::local::newer(a, b));
            all.dedup();
        }
        let list: Vec<Value> = all
            .iter()
            .map(|v| json!({ "version": v, "finished": finished(v), "here": here.contains(v) }))
            .collect();
        Ok(json!({ "versions": list, "managed": given }))
    }

    /// The classpath. The editor and a start often want it at the same moment:
    /// who comes second waits and gets the answer of the first.
    async fn classpath(
        &self,
        ctx: &ModuleContext,
        cp: ClasspathParams,
    ) -> Result<Value, PluginError> {
        if !cp.resolve {
            return self.resolve(ctx, cp).await;
        }
        let asked = Instant::now();
        let turn = Arc::clone(
            self.resolving
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(key(&cp.path))
                .or_default(),
        );
        let mut last = turn.lock().await;
        if let Some((ended, said)) = last.as_ref()
            && *ended >= asked
        {
            return Ok(said.clone());
        }
        let said = self.resolve(ctx, cp).await?;
        *last = Some((Instant::now(), said.clone()));
        Ok(said)
    }

    async fn panel(&self, ctx: &ModuleContext, p: PanelParams) -> Result<Value, PluginError> {
        let root = dir(&p.path)?;
        let ctx = ctx.clone();
        let local = Arc::clone(&self.local);
        off(move || {
            let mut project = crate::read(&root)
                .map_err(err)?
                .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
            project.options = crate::Options::of(&ctx, &root, project.tool);
            Ok(asked::still(&project, &local))
        })
        .await?
    }

    async fn structure(&self, ctx: &ModuleContext, p: PanelParams) -> Result<Value, PluginError> {
        let root = dir(&p.path)?;
        let local = Arc::clone(&self.local);
        let said_file = ctx
            .data_dir("cache")
            .map(|c| c.join("build").join(key(&root)).join(TROUBLE));
        let kept = self
            .classpath(ctx, params(json!({ "path": root, "resolve": false }))?)
            .await;
        off(move || {
            let project = crate::read(&root)
                .map_err(err)?
                .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
            let cp = kept.as_ref().ok().and_then(|v| {
                serde_json::from_value::<crate::classpath::Classpath>(v["classpath"].clone()).ok()
            });
            let mut out = crate::structure::of(&project, cp.as_ref(), &local);
            let said = said_file
                .and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .filter(|t| t["fingerprint"] == json!(project.fingerprint));
            out["trouble"] = said.unwrap_or(Value::Null);
            out["status"] = kept.map_or(Value::Null, |v| v["status"].clone());
            Ok(out)
        })
        .await?
    }

    async fn ask(&self, ctx: &ModuleContext, p: AskParams) -> Result<Value, PluginError> {
        let q = match p.what.as_str() {
            "tasks" => Question::Tasks,
            "tree" => Question::Tree,
            "effective" => Question::Effective,
            "sources" => Question::Sources { docs: false },
            "docs" => Question::Sources { docs: true },
            other => return Err(fail(format!("`{other}` is not something to ask a build"))),
        };
        let root = dir(&p.path)?;
        let mut project = crate::read(&root)
            .map_err(err)?
            .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
        project.options = crate::Options::of(ctx, &root, project.tool);
        let java_home = self.java_home(ctx, &root);
        let work = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?
            .join("build")
            .join(key(&root));
        let keeps = matches!(q, Question::Tasks | Question::Tree);
        let file = work.join(format!("{}.json", q.name()));
        let of = json!([project.fingerprint, project.options.mark(), java_home]);
        if keeps && !p.refresh {
            let kept = std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok());
            if let Some(k) = kept
                && (k["of"] == of || p.kept)
            {
                let status = if k["of"] == of { "fresh" } else { "stale" };
                return Ok(json!({ "status": status, "answer": k["answer"] }));
            }
        }
        if p.kept {
            return Ok(json!({ "status": "none" }));
        }
        let turn = {
            let mut all = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(all.entry(root.clone()).or_default())
        };
        let _turn = turn.lock().await;
        let spec = asked::plan(
            &project,
            q,
            p.module.as_deref(),
            java_home.as_deref(),
            &work,
        )
        .map_err(err)?;
        let result = ctx.run_job(spec).await?;
        let answer = match q {
            Question::Tasks => json!(asked::tasks(&work)),
            Question::Tree => json!(asked::trees(&project, &work)),
            Question::Effective => match asked::effective(&work) {
                Some(text) => kept_text(ctx, &root, p.module.as_deref(), &text)?,
                None => Value::Null,
            },
            Question::Sources { .. } => Value::Null,
        };
        // A part is better than nothing: one broken module does not hide the others.
        let empty = answer.is_null() || answer.as_object().is_some_and(serde_json::Map::is_empty);
        if !result.success() && (empty || !keeps) {
            let (why, act) = if result.timed_out {
                ("the build tool took too long".to_owned(), None)
            } else {
                Self::why(project.tool, java_home.as_deref(), &result.output)
            };
            return Ok(json!({
                "status": "failed",
                "reason": why,
                "act": act,
                "file": act.and_then(|a| keeps_sign_ins(ctx, project.tool, a)),
                "output": result.output,
            }));
        }
        if keeps && result.success() {
            let text = json!({ "of": of, "answer": answer }).to_string();
            if let Err(e) = std::fs::write(&file, text) {
                tracing::warn!(error = %e, "the answer of the build tool was not kept");
            }
        }
        Ok(json!({
            "status": "asked",
            "answer": answer,
            "reason": if result.success() { None } else { classpath::reason(&result.output) },
        }))
    }

    async fn resolve(
        &self,
        ctx: &ModuleContext,
        cp: ClasspathParams,
    ) -> Result<Value, PluginError> {
        let root = dir(&cp.path)?;
        let mut project = crate::read(&root)
            .map_err(err)?
            .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
        project.options = crate::Options::of(ctx, &root, project.tool);
        let java_home = self.java_home(ctx, &root);
        let cache_root = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?;
        let k = key(&root);
        let work = cache_root.join("build").join(&k);
        let file = work.join("classpath.json");
        let mark = project.options.mark();
        let cached = classpath::load(&file);
        let fresh = cached
            .as_ref()
            .is_some_and(|c| c.fingerprint == project.fingerprint && c.java_home == java_home)
            // Another profile or another `settings.xml` is another answer.
            && std::fs::read_to_string(work.join(OPTIONS)).unwrap_or_default() == mark;
        if (fresh && !cp.force) || !cp.resolve {
            let status = match (&cached, fresh) {
                (_, true) => "fresh",
                (Some(_), false) => "stale",
                (None, _) => "none",
            };
            return Ok(
                json!({ "status": status, "fingerprint": project.fingerprint, "java_home": java_home, "classpath": cached }),
            );
        }
        let timeout_ms = cp.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
        let (spec, collect) = classpath::plan(
            &project,
            java_home.as_deref(),
            &work,
            &format!("classpath-{k}"),
            timeout_ms,
        )
        .map_err(err)?;
        tracing::info!(root = %root.display(), tool = ?project.tool, "resolving classpath");
        let result = ctx.run_job(spec).await?;
        let trouble = work.join(TROUBLE);
        let failed = |why: String, act: Option<crate::trouble::Act>| {
            // Project structure says it as long as the build files stay the same.
            let kept = json!({
                "fingerprint": project.fingerprint,
                "reason": why,
                "act": act,
                "file": act.and_then(|a| keeps_sign_ins(ctx, project.tool, a)),
            });
            let written = std::fs::create_dir_all(&work)
                .and_then(|()| std::fs::write(&trouble, kept.to_string()));
            if let Err(e) = written {
                tracing::debug!(error = %e, "the failure was not kept");
            }
            json!({
                "status": "failed",
                "reason": why,
                "act": act,
                "file": act.and_then(|a| keeps_sign_ins(ctx, project.tool, a)),
                "exit_code": result.exit_code,
                "timed_out": result.timed_out,
                "output": result.output,
                "fingerprint": project.fingerprint,
                "java_home": java_home,
                "classpath": cached,
            })
        };
        if !result.success() {
            let (why, act) = if result.timed_out {
                (format!("stopped after {timeout_ms} ms"), None)
            } else if result.exit_code.is_none() {
                ("it was stopped before it was done".to_owned(), None)
            } else {
                Self::why(project.tool, java_home.as_deref(), &result.output)
            };
            return Ok(failed(why, act));
        }
        let modules = match classpath::collect(&collect) {
            Ok(m) => m,
            Err(e) => return Ok(failed(e.to_string(), None)),
        };
        let _ = std::fs::remove_file(&trouble);
        let fresh = Classpath {
            tool: project.tool,
            fingerprint: project.fingerprint.clone(),
            java_home: java_home.clone(),
            resolved_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
            elapsed_ms: result.elapsed_ms,
            modules,
        };
        classpath::save(&file, &fresh).map_err(err)?;
        if let Err(e) = std::fs::write(work.join(OPTIONS), &mark) {
            tracing::warn!(error = %e, "the options of the build were not kept");
        }
        Ok(
            json!({ "status": "resolved", "fingerprint": project.fingerprint, "java_home": java_home, "classpath": fresh }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = BuildModule::with_probe(Probe::default()).manifest();
        assert!(m.validate().is_ok());
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
    }
}
