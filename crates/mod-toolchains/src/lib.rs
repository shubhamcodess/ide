//! Built-in module for toolchains (northstar §10.2): finds installed JDKs,
//! picks the one each repository asks for, and installs Eclipse Temurin
//! JDKs per user when asked. Detection reads files (and, on Windows, the
//! registry) and runs nothing.
//!
//! Commands: `jdk.list {refresh?}`, `jdk.for_repo {path, refresh?}`,
//! `jdk.available`, `jdk.install {feature}` and `jdk.remove {home}`.

pub mod install;
pub mod jdk;
pub mod machine;
pub mod pin;
pub mod registry;
pub use core_git::trust;

use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use install::{Asset, Available, Platform};
pub use jdk::{Jdk, Probe, detect};
pub use pin::{Requirement, Strictness, gradle_runs_with, requirements};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "jdk.list",
    "jdk.for_repo",
    "jdk.available",
    "jdk.install",
    "jdk.remove",
    "jdk.choose",
];

/// Setting: `false` turns off every tool download (JDKs and language
/// servers). Org policy can lock it.
pub const DOWNLOADS_SETTING: &str = "toolchains.downloads";

/// Setting: the Adoptium API base, for a company mirror.
pub const API_SETTING: &str = "toolchains.jdk.api_url";

/// Largest JDK archive accepted.
pub const MAX_JDK_BYTES: u64 = 1024 * 1024 * 1024;

/// Fails when settings or org policy turn tool downloads off.
///
/// # Errors
/// Downloads are off.
pub fn downloads_allowed(ctx: &ModuleContext) -> Result<(), PluginError> {
    if ctx.setting(DOWNLOADS_SETTING) == Some(Value::Bool(false)) {
        let by = if ctx.setting_locked(DOWNLOADS_SETTING) {
            "your organization's policy"
        } else {
            "your settings"
        };
        return Err(fail(format!(
            "tool downloads are turned off by {by} (`{DOWNLOADS_SETTING}`)"
        )));
    }
    Ok(())
}

/// The network check for a download: the module's declared targets, plus
/// the host of a URL that settings configure (a mirror is configured by
/// the user or locked by their organization, which is the approval).
pub fn network_allow(
    ctx: &ModuleContext,
    configured: &str,
) -> impl Fn(&str) -> bool + Send + 'static {
    let mut patterns = ctx.manifest().permissions.network.clone();
    if let Ok((target, _)) = core_fetch::target_of(configured) {
        patterns.push(target);
    }
    move |t: &str| patterns.iter().any(|p| plugin_sdk::glob_match(p, t))
}

/// Runs blocking download work off the async runtime.
///
/// # Errors
/// The work's error, or a panic in it.
pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, core_fetch::FetchError> + Send + 'static,
) -> Result<T, PluginError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(format!("download task failed: {e}")))?
        .map_err(|e| fail(e.to_string()))
}

/// The user agent for downloads.
#[must_use]
pub fn user_agent() -> String {
    format!("toolchains/{}", env!("CARGO_PKG_VERSION"))
}

/// Reads a JDK home that may be a macOS bundle.
fn home_in(dir: &Path) -> Option<Jdk> {
    jdk::read_home(dir).or_else(|| jdk::read_home(&dir.join("Contents/Home")))
}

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
    /// The person chose it.
    Chosen,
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

/// Setting: folders of JDKs that are found nowhere else.
pub const JDK_HOMES: &str = "jdk.homes";

/// Setting: the JDK a person chose for a repository, by its folder.
pub const PROJECT_JDK: &str = "project.jdk";

fn probe_for(ctx: &ModuleContext, probe: &Probe) -> Probe {
    let mut probe = match ctx.data_dir("toolchains") {
        Some(tc) => probe.clone().with_managed(&tc),
        None => probe.clone(),
    };
    if let Some(Value::Array(own)) = ctx.setting(JDK_HOMES) {
        probe.own.extend(
            own.iter()
                .filter_map(Value::as_str)
                .filter(|h| !h.is_empty())
                .map(PathBuf::from),
        );
    }
    probe
}

/// The JDKs there are now: those of the computer, those installed here and
/// those a person added. Asked each time, since one may have been installed
/// a moment ago; it reads a few small files.
#[must_use]
pub fn jdks_now(ctx: &ModuleContext, probe: &Probe) -> Vec<Jdk> {
    detect(&probe_for(ctx, probe))
}

/// The home of the JDK that was chosen for `root`, if one was.
#[must_use]
pub fn pinned(ctx: &ModuleContext, root: &Path) -> Option<PathBuf> {
    let all = ctx.setting(PROJECT_JDK)?;
    all[root.to_string_lossy().as_ref()]
        .as_str()
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The JDK for a repository: the one that was chosen for it, else the one that
/// fits what its files ask for.
#[must_use]
pub fn for_repo(ctx: &ModuleContext, jdks: &[Jdk], root: &Path) -> Choice {
    let mut out = choose(jdks, requirements(root));
    if let Some(home) = pinned(ctx, root) {
        let jdk = jdks
            .iter()
            .find(|j| j.home == home)
            .cloned()
            .or_else(|| jdk::read_home(&home));
        out.fit = if jdk.is_some() {
            Fit::Chosen
        } else {
            Fit::Missing
        };
        out.jdk = jdk;
    }
    out
}

/// The JDK the build tool itself runs with: the one of the repository, unless
/// the Gradle of its wrapper cannot run with that; then the closest that it can.
#[must_use]
pub fn for_build(ctx: &ModuleContext, jdks: &[Jdk], root: &Path) -> Option<Jdk> {
    let own = for_repo(ctx, jdks, root).jdk;
    within(jdks, own, gradle_runs_with(root))
}

fn within(jdks: &[Jdk], own: Option<Jdk>, range: Option<(u32, u32)>) -> Option<Jdk> {
    let Some((oldest, newest)) = range else {
        return own;
    };
    let runs = |j: &Jdk| (oldest..=newest).contains(&j.major);
    if own.as_ref().is_some_and(runs) {
        return own;
    }
    let far = |j: &&Jdk| own.as_ref().map_or(0, |o| o.major.abs_diff(j.major));
    jdks.iter()
        .filter(|j| !j.jre_only && runs(j))
        .min_by_key(|j| (far(j), Reverse(jdk::version_parts(&j.version))))
        .cloned()
        .or(own)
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
struct InstallParams {
    feature: u32,
}

#[derive(Debug, Deserialize)]
struct RemoveParams {
    home: PathBuf,
}

#[derive(Debug, Deserialize)]
struct ChooseParams {
    path: PathBuf,
    /// The folder of a JDK, a major version, or `fits` for none in particular.
    jdk: String,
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
    fetcher: OnceLock<Arc<core_fetch::Fetcher>>,
    busy: Arc<Mutex<HashSet<u32>>>,
}

impl ToolchainsModule {
    /// Chooses the JDK of a repository and answers which one it has now.
    async fn choose(&self, ctx: &ModuleContext, p: ChooseParams) -> Result<Value, PluginError> {
        if !p.path.is_dir() {
            return Err(fail(format!("{} is not a directory", p.path.display())));
        }
        let jdks = jdks_now(ctx, &self.probe);
        let want = p.jdk.trim();
        let home = if matches!(want, "" | "fits") {
            None
        } else if let Ok(major) = want.parse::<u32>() {
            let best = jdks
                .iter()
                .filter(|j| j.major == major && !j.jre_only)
                .max_by_key(|j| jdk::version_parts(&j.version));
            let there: Vec<String> = jdks.iter().map(|j| j.version.clone()).collect();
            Some(best.map(|j| j.home.clone()).ok_or_else(|| {
                fail(format!(
                    "there is no JDK {major} on this computer; there is: {}",
                    there.join(", ")
                ))
            })?)
        } else {
            let home = PathBuf::from(want);
            let is = jdk::read_home(&home).is_some_and(|j| !j.jre_only);
            Some(
                is.then_some(home)
                    .ok_or_else(|| fail(format!("there is no JDK in {want}")))?,
            )
        };
        let mut all = ctx
            .setting(PROJECT_JDK)
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let root = p.path.to_string_lossy().into_owned();
        match home {
            Some(h) => all.insert(root, json!(h)),
            None => all.remove(&root),
        };
        ctx.set_setting(PROJECT_JDK, Value::Object(all)).await?;
        let own = for_repo(ctx, &jdks, &p.path);
        serde_json::to_value(own).map_err(|e| fail(e.to_string()))
    }
}

/// Marks a feature version as being installed until dropped.
struct Busy {
    set: Arc<Mutex<HashSet<u32>>>,
    feature: u32,
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.set
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.feature);
    }
}

impl ToolchainsModule {
    /// A module that looks where `probe` says.
    #[must_use]
    pub fn with_probe(probe: Probe) -> Self {
        Self {
            probe,
            cache: Mutex::new(None),
            fetcher: OnceLock::new(),
            busy: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// The module for this machine, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::with_probe(Probe::from_env()))
    }

    fn probe(&self, ctx: &ModuleContext) -> Probe {
        probe_for(ctx, &self.probe)
    }

    fn fetcher(&self) -> Arc<core_fetch::Fetcher> {
        Arc::clone(
            self.fetcher
                .get_or_init(|| Arc::new(core_fetch::Fetcher::new(&user_agent()))),
        )
    }

    fn busy(&self, feature: u32) -> Result<Busy, PluginError> {
        if !self
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(feature)
        {
            return Err(fail(format!("JDK {feature} is already being installed")));
        }
        Ok(Busy {
            set: Arc::clone(&self.busy),
            feature,
        })
    }

    fn forget(&self) {
        *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn jdks(&self, ctx: &ModuleContext, refresh: bool) -> Arc<Vec<Jdk>> {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        match cache.as_ref() {
            Some(c) if !refresh => Arc::clone(c),
            _ => {
                let found = Arc::new(detect(&self.probe(ctx)));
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
                    minor: Some(3),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:jdk.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(&[
                    "api.adoptium.net:443",
                    "github.com:443",
                    "*.githubusercontent.com:443",
                ]),
                secrets: Vec::new(),
                fs: strings(&[
                    "worktrees:read",
                    "toolchains:write",
                    "settings:project.jdk:write",
                ]),
                process: false,
                commands: Vec::new(),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["jdk.installed", "jdk.removed"]),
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
            "jdk.list" => {
                let ListParams { refresh } = params(p)?;
                Ok(json!({ "jdks": *self.jdks(ctx, refresh) }))
            }
            "jdk.available" => self.available(ctx).await,
            "jdk.install" => {
                let r: InstallParams = serde_json::from_value(p)
                    .map_err(|e| fail(format!("invalid parameters: {e}")))?;
                self.install(ctx, r.feature).await
            }
            "jdk.remove" => {
                let r: RemoveParams = serde_json::from_value(p)
                    .map_err(|e| fail(format!("invalid parameters: {e}")))?;
                self.remove(ctx, &r.home)
            }
            "jdk.choose" => {
                let c: ChooseParams = serde_json::from_value(p)
                    .map_err(|e| fail(format!("invalid parameters: {e}")))?;
                self.choose(ctx, c).await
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
                let jdks = self.jdks(ctx, r.refresh);
                let own = for_repo(ctx, &jdks, &r.path);
                let build = for_build(ctx, &jdks, &r.path).filter(|b| {
                    own.jdk
                        .as_ref()
                        .is_none_or(|o| o.home != b.home && o.major != b.major)
                });
                let mut out = serde_json::to_value(own).map_err(|e| fail(e.to_string()))?;
                out["build_jdk"] = json!(build);
                Ok(out)
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

fn api_url(ctx: &ModuleContext) -> String {
    ctx.setting(API_SETTING)
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| install::DEFAULT_API.to_owned())
}

fn toolchains_dir(ctx: &ModuleContext) -> Result<PathBuf, PluginError> {
    ctx.data_dir("toolchains")
        .ok_or_else(|| fail("this host has no toolchains directory"))
}

impl ToolchainsModule {
    async fn available(&self, ctx: &ModuleContext) -> Result<Value, PluginError> {
        let api = api_url(ctx);
        let allow = network_allow(ctx, &api);
        let fetcher = self.fetcher();
        let url = install::releases_url(&api);
        let answer =
            blocking(move || fetcher.get_json(&url, core_fetch::MAX_JSON_BYTES, &allow)).await?;
        let mut out =
            serde_json::to_value(install::available(&answer)).map_err(|e| fail(e.to_string()))?;
        if let Some(o) = out.as_object_mut() {
            o.insert("vendor".into(), json!("temurin"));
            o.insert("platform".into(), json!(Platform::current()));
            o.insert(
                "downloads_allowed".into(),
                json!(downloads_allowed(ctx).is_ok()),
            );
        }
        Ok(out)
    }

    async fn install(&self, ctx: &ModuleContext, feature: u32) -> Result<Value, PluginError> {
        downloads_allowed(ctx)?;
        if !(8..100).contains(&feature) {
            return Err(fail(format!("{feature} is not a Java feature version")));
        }
        let platform = Platform::current()
            .ok_or_else(|| fail("Temurin has no JDK builds for this OS and CPU"))?;
        let tc = toolchains_dir(ctx)?;
        let _busy = self.busy(feature)?;
        let api = api_url(ctx);
        let allow = Arc::new(network_allow(ctx, &api));
        let fetcher = self.fetcher();
        let url = install::assets_url(&api, feature, platform);
        let (f2, a2) = (Arc::clone(&fetcher), Arc::clone(&allow));
        let answer =
            blocking(move || f2.get_json(&url, core_fetch::MAX_JSON_BYTES, &|t: &str| a2(t)))
                .await?;
        let asset = install::pick(&answer, platform).ok_or_else(|| {
            fail(format!(
                "no Temurin {feature} JDK archive for {}/{}",
                platform.os, platform.arch
            ))
        })?;
        let dest = install::jdk_dir(&tc).join(asset.dir_name());
        if let Some(jdk) = home_in(&dest) {
            return Ok(json!({ "installed": false, "jdk": jdk }));
        }
        let format = core_fetch::Format::of(&asset.name)
            .ok_or_else(|| fail(format!("unknown archive type: {}", asset.name)))?;
        // The archive name comes from the API: keep its last component only.
        let file = Path::new(&asset.name)
            .file_name()
            .ok_or_else(|| fail(format!("bad archive name: {}", asset.name)))?;
        let archive = install::downloads_dir(&tc).join(file);
        tracing::info!(release = %asset.release, size = asset.size, "installing JDK");
        let (link, sha, d2) = (asset.link.clone(), asset.sha256.clone(), dest.clone());
        blocking(move || {
            let r = fetcher
                .download(&link, &archive, &sha, MAX_JDK_BYTES, &|t: &str| allow(t))
                .and_then(|_| {
                    core_fetch::install(&archive, format, &d2, core_fetch::Limits::default())
                });
            let _ = std::fs::remove_file(&archive);
            r
        })
        .await?;
        let Some(jdk) = home_in(&dest) else {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(fail(format!(
                "{} did not contain a JDK; nothing was installed",
                asset.name
            )));
        };
        self.forget();
        ctx.emit(
            "jdk.installed",
            json!({
                "home": jdk.home,
                "version": jdk.version,
                "release": asset.release,
                "vendor": "temurin",
                "sha256": asset.sha256,
                "bytes": asset.size,
            }),
        )?;
        Ok(json!({ "installed": true, "jdk": jdk }))
    }

    fn remove(&self, ctx: &ModuleContext, home: &Path) -> Result<Value, PluginError> {
        let root = install::jdk_dir(&toolchains_dir(ctx)?);
        let only = || fail("only JDKs installed with `jdk.install` can be removed");
        let (root, home) = (
            root.canonicalize().map_err(|_| only())?,
            home.canonicalize().map_err(|_| only())?,
        );
        let first = home
            .strip_prefix(&root)
            .ok()
            .and_then(|rel| rel.components().next())
            .ok_or_else(only)?;
        let dir = root.join(first);
        std::fs::remove_dir_all(&dir)
            .map_err(|e| fail(format!("cannot remove {}: {e}", dir.display())))?;
        self.forget();
        ctx.emit("jdk.removed", json!({ "home": dir }))?;
        Ok(json!({ "removed": dir }))
    }
}
