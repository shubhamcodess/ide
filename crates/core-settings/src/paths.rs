//! The data directory layout (northstar §6.2). Paths are derived from the
//! product identity in `core-product`; no product name appears here.

use std::path::{Path, PathBuf};

/// Every well-known location under the data root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Data root.
    pub root: PathBuf,
    /// Ledger segments and snapshots (source of truth).
    pub ledger: PathBuf,
    /// Derived state database (rebuildable).
    pub state_db: PathBuf,
    /// User settings, policy, identities (no secrets).
    pub settings: PathBuf,
    /// Bare partial clones.
    pub repos: PathBuf,
    /// Worktrees.
    pub worktrees: PathBuf,
    /// Disposable caches (rule L5).
    pub cache: PathBuf,
    /// Tools installed per user: JDKs and language servers. Not a cache:
    /// deleting it removes installed tools.
    pub toolchains: PathBuf,
    /// Versions of files (local history): not a cache, it cannot be made again.
    pub history: PathBuf,
    /// Files that sign in to clusters, kept under a name; readable by their owner only.
    pub clusters: PathBuf,
    /// Accounts of agents and what was said and done with them; for their owner only.
    pub agents: PathBuf,
    /// Notes that agents are told of (ADR-0144); for their owner only. Not a cache.
    pub memory: PathBuf,
    /// Installed plugins.
    pub plugins: PathBuf,
    /// Rotating logs.
    pub logs: PathBuf,
    /// Runtime files: lock, PID files, API endpoint.
    pub run: PathBuf,
}

/// Why the data root could not be determined.
#[derive(Debug, thiserror::Error)]
#[error("cannot determine a per-user data directory; set {0}")]
pub struct NoDataDir(pub String);

impl Paths {
    /// Layout under an explicit root.
    #[must_use]
    pub fn under(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        // Child processes (language servers, builds) run in other folders, so a
        // relative data home must not leak into the paths they are given.
        let root = std::path::absolute(&root).unwrap_or(root);
        let j = |p: &str| root.join(p);
        Self {
            ledger: j("ledger"),
            state_db: j("state.db"),
            settings: j("settings"),
            repos: j("repos"),
            worktrees: j("ws"),
            cache: j("cache"),
            toolchains: j("toolchains"),
            history: j("history"),
            clusters: j("clusters"),
            agents: j("agents"),
            memory: j("memory"),
            plugins: j("plugins"),
            logs: j("logs"),
            run: j("run"),
            root,
        }
    }

    /// Resolves the root: `<ENV_PREFIX>_HOME` if set, otherwise the
    /// per-user local data directory (`%LOCALAPPDATA%`,
    /// `~/Library/Application Support`, `$XDG_DATA_HOME`) joined with the
    /// product id. No admin rights needed (rule D2).
    ///
    /// # Errors
    /// When neither is available.
    pub fn resolve() -> Result<Self, NoDataDir> {
        let var = core_product::env_var("HOME");
        if let Some(root) = std::env::var_os(&var).filter(|v| !v.is_empty()) {
            return Ok(Self::under(PathBuf::from(root)));
        }
        dirs::data_local_dir()
            .map(|base| Self::under(base.join(core_product::ID)))
            .ok_or(NoDataDir(var))
    }

    /// Creates every directory of the layout.
    ///
    /// # Errors
    /// The first directory that cannot be created.
    pub fn create_all(&self) -> std::io::Result<()> {
        for dir in [
            &self.root,
            &self.ledger,
            &self.settings,
            &self.repos,
            &self.worktrees,
            &self.cache,
            &self.toolchains,
            &self.plugins,
            &self.logs,
            &self.run,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// A path inside the disposable cache.
    #[must_use]
    pub fn cache_dir(&self, name: &str) -> PathBuf {
        self.cache.join(name)
    }

    /// The root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[cfg(test)]
mod relative_home {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::Paths;

    #[test]
    fn a_relative_home_becomes_absolute() {
        let p = Paths::under("some/relative/home");
        assert!(p.ledger.is_absolute(), "{}", p.ledger.display());
        assert!(p.ledger.ends_with("some/relative/home/ledger"));
    }
}
