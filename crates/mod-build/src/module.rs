//! The `dev.core.build` module: commands over the model, links and cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use mod_toolchains::{Jdk, Probe};
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::add::{Add, to_gradle, to_pom};
use crate::classpath::{self, Classpath};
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
];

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

#[derive(Debug, Default, Deserialize)]
struct LinksParams {
    #[serde(default)]
    paths: Vec<PathBuf>,
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    all: bool,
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

/// The build-systems module.
#[derive(Debug)]
pub struct BuildModule {
    probe: Probe,
    jdks: OnceLock<Vec<Jdk>>,
    local: Arc<Local>,
    fetch: OnceLock<Arc<core_fetch::Fetcher>>,
    /// One resolution at a time for each folder, with what the last one said.
    resolving: Mutex<HashMap<String, Turn>>,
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
            jdks: OnceLock::new(),
            local: Arc::new(local),
            fetch: OnceLock::new(),
            resolving: Mutex::default(),
        }
    }

    /// The module for this machine, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::with_probe(Probe::from_env()))
    }

    fn java_home(&self, root: &Path) -> Option<PathBuf> {
        let jdks = self
            .jdks
            .get_or_init(|| mod_toolchains::detect(&self.probe));
        mod_toolchains::choose(jdks, mod_toolchains::requirements(root))
            .jdk
            .map(|j| j.home)
    }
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
            let found: Vec<Value> = found
                .into_iter()
                .map(|p| {
                    json!({ "from": units(text, p.from), "to": units(text, p.to), "message": p.message,
                        "severity": if p.warning { "warning" } else { "error" } })
                })
                .collect();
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
                network: strings(&crate::central::HOSTS),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read", "toolchains:read", "cache:write"]),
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
                    match crate::read(&path) {
                        Ok(Some(p)) => projects.push(p),
                        Ok(None) => {}
                        Err(e) => skipped.push(json!({ "root": path, "error": e.to_string() })),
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
                off(move || in_build_file(&what, &q, &local, cache.as_deref())).await?
            }
            "build.libraries" => self.libraries(ctx, params(p)?).await,
            "build.versions" => self.versions(ctx, params(p)?).await,
            "build.add" => add(&params(p)?),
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

    async fn resolve(
        &self,
        ctx: &ModuleContext,
        cp: ClasspathParams,
    ) -> Result<Value, PluginError> {
        let root = dir(&cp.path)?;
        let project = crate::read(&root)
            .map_err(err)?
            .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
        let java_home = self.java_home(&root);
        let cache_root = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?;
        let k = key(&root);
        let work = cache_root.join("build").join(&k);
        let file = work.join("classpath.json");
        let cached = classpath::load(&file);
        let fresh = cached
            .as_ref()
            .is_some_and(|c| c.fingerprint == project.fingerprint && c.java_home == java_home);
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
        let failed = |why: String| {
            json!({
                "status": "failed",
                "reason": why,
                "exit_code": result.exit_code,
                "timed_out": result.timed_out,
                "output": result.output,
                "fingerprint": project.fingerprint,
                "java_home": java_home,
                "classpath": cached,
            })
        };
        if !result.success() {
            let why = if result.timed_out {
                format!("stopped after {timeout_ms} ms")
            } else if result.exit_code.is_none() {
                "it was stopped before it was done".to_owned()
            } else {
                classpath::reason(&result.output)
                    .unwrap_or_else(|| "the build tool failed".to_owned())
            };
            return Ok(failed(why));
        }
        let modules = match classpath::collect(&collect) {
            Ok(m) => m,
            Err(e) => return Ok(failed(e.to_string())),
        };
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
