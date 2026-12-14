//! The `dev.core.build` module: commands over the model, links and cache.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use mod_toolchains::{Jdk, Probe};
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::classpath::{self, Classpath};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &["build.model", "build.links", "build.classpath"];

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
    #[serde(default)]
    timeout_ms: Option<u64>,
}

/// The build-systems module.
#[derive(Debug)]
pub struct BuildModule {
    probe: Probe,
    jdks: OnceLock<Vec<Jdk>>,
}

impl BuildModule {
    /// A module that finds JDKs where `probe` says.
    #[must_use]
    pub fn with_probe(probe: Probe) -> Self {
        Self {
            probe,
            jdks: OnceLock::new(),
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

/// A stable short name for a worktree, used for its cache and job.
fn key(root: &Path) -> String {
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let full = sha1_smol::Sha1::from(canon.to_string_lossy().as_bytes())
        .digest()
        .to_string();
    full.get(..16).unwrap_or(&full).to_owned()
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
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read", "toolchains:read", "cache:write"]),
                process: true,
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
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

impl BuildModule {
    async fn classpath(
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
        if fresh || !cp.resolve {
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
            } else {
                "the build tool failed".to_owned()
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
