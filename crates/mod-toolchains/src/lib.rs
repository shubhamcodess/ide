//! Built-in module for toolchains (northstar §10.2): finds installed JDKs
//! and picks the one each repository asks for. Detection reads files only
//! and runs nothing; downloading and installing JDKs come later.
//!
//! Commands: `jdk.list {refresh?}` and `jdk.for_repo {path, refresh?}`.

pub mod jdk;
pub mod pin;

use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use jdk::{Jdk, Probe, detect};
pub use pin::{Requirement, Strictness, requirements};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &["jdk.list", "jdk.for_repo"];

/// How well the chosen JDK fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// The version (and vendor, when asked) the repository asks for.
    Matched,
    /// A newer feature version than a minimum the repository states.
    Compatible,
    /// The repository states nothing: `JAVA_HOME`, else the newest JDK.
    Default,
    /// Nothing installed fits.
    Missing,
}

/// The JDK for a repository and why.
#[derive(Debug, Clone, Serialize)]
pub struct Choice {
    /// What decided (the strongest requirement), if anything.
    pub requirement: Option<Requirement>,
    /// The chosen JDK.
    pub jdk: Option<Jdk>,
    /// How well it fits.
    pub fit: Fit,
    /// Every requirement found, strongest first.
    pub requirements: Vec<Requirement>,
}

fn starts_with(have: &str, want: &str) -> bool {
    let (h, w) = (jdk::version_parts(have), jdk::version_parts(want));
    h.len() >= w.len() && h.iter().zip(&w).all(|(a, b)| a == b)
}

/// Picks a JDK from `jdks` for the stated `reqs` (strongest first).
#[must_use]
pub fn choose(jdks: &[Jdk], reqs: Vec<Requirement>) -> Choice {
    let usable: Vec<&Jdk> = jdks.iter().filter(|j| !j.jre_only).collect();
    let newest = |a: &&Jdk| Reverse(jdk::version_parts(&a.version));
    let Some(req) = reqs.first().cloned() else {
        let jdk = usable
            .iter()
            .find(|j| j.sources.iter().any(|s| s == "JAVA_HOME"))
            .or_else(|| usable.first())
            .map(|j| (*j).clone());
        let fit = if jdk.is_some() {
            Fit::Default
        } else {
            Fit::Missing
        };
        return Choice {
            requirement: None,
            jdk,
            fit,
            requirements: reqs,
        };
    };
    let rank = |j: &&Jdk| {
        (
            Reverse(
                req.version
                    .as_deref()
                    .is_some_and(|v| starts_with(&j.version, v)),
            ),
            Reverse(req.vendor.is_some() && j.vendor == req.vendor),
        )
    };
    let mut fits: Vec<&Jdk> = usable
        .into_iter()
        .filter(|j| match req.strictness {
            Strictness::Exact => j.major == req.major,
            Strictness::Minimum => j.major >= req.major,
        })
        .collect();
    // Same feature version first, then the closest newer one; within one,
    // the asked version and vendor first, then the newest update.
    fits.sort_by_key(|j| (j.major != req.major, j.major, rank(j), newest(j)));
    let jdk = fits.first().map(|j| (*j).clone());
    let fit = match &jdk {
        None => Fit::Missing,
        Some(j) if j.major == req.major => Fit::Matched,
        Some(_) => Fit::Compatible,
    };
    Choice {
        requirement: Some(req),
        jdk,
        fit,
        requirements: reqs,
    }
}

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

#[derive(Debug, Default, Deserialize)]
struct ListParams {
    #[serde(default)]
    refresh: bool,
}

#[derive(Debug, Deserialize)]
struct RepoParams {
    path: PathBuf,
    #[serde(default)]
    refresh: bool,
}

/// The toolchains module.
#[derive(Debug)]
pub struct ToolchainsModule {
    probe: Probe,
    cache: Mutex<Option<Arc<Vec<Jdk>>>>,
}

impl ToolchainsModule {
    /// A module that looks where `probe` says.
    #[must_use]
    pub fn with_probe(probe: Probe) -> Self {
        Self {
            probe,
            cache: Mutex::new(None),
        }
    }

    /// The module for this machine, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::with_probe(Probe::from_env()))
    }

    fn jdks(&self, refresh: bool) -> Arc<Vec<Jdk>> {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        match cache.as_ref() {
            Some(c) if !refresh => Arc::clone(c),
            _ => {
                let found = Arc::new(detect(&self.probe));
                tracing::info!(count = found.len(), "JDKs detected");
                *cache = Some(Arc::clone(&found));
                found
            }
        }
    }
}

fn params<T: serde::de::DeserializeOwned + Default>(v: Value) -> Result<T, PluginError> {
    if v.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

#[async_trait]
impl Module for ToolchainsModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.toolchains".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(1),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:jdk.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read", "toolchains:read"]),
                process: false,
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(
        &self,
        _ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "jdk.list" => {
                let ListParams { refresh } = params(p)?;
                Ok(json!({ "jdks": *self.jdks(refresh) }))
            }
            "jdk.for_repo" => {
                if p.is_null() {
                    return Err(fail("invalid parameters: missing `path`"));
                }
                let r: RepoParams = serde_json::from_value(p)
                    .map_err(|e| fail(format!("invalid parameters: {e}")))?;
                if !r.path.is_dir() {
                    return Err(fail(format!("{} is not a directory", r.path.display())));
                }
                let jdks = self.jdks(r.refresh);
                serde_json::to_value(choose(&jdks, requirements(&r.path)))
                    .map_err(|e| fail(e.to_string()))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}
