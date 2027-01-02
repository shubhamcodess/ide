//! Built-in module for workspaces and repositories (northstar §8, Phase 1).
//!
//! It uses only the public plugin contract (rule M2): every change is a
//! `workspace.*` or `catalog.*` ledger event recorded through the host, and
//! state is read back through read-only queries. Git work runs on blocking
//! threads through [`core_git`].
//!
//! Commands (all take and return JSON):
//! - `workspace.create|list|switch|remove`, `workspace.settings.get|set`
//! - `catalog.source.add`, `catalog.sync`, `catalog.list`,
//!   `catalog.pin|unpin|tag|untag`
//! - `repo.open` (the §8.3 decision flow), `repo.dashboard`, `repo.estate`
//! - `group.save|list|delete|open`
//! - `folder.look|home|make`, `project.clone|move`: an organisation is a folder
//! - `worktree.remove`, `ghost.list|check|restore`

mod catalog;
mod folder;
mod local;
mod projection;
mod removal;
mod repos;
mod spaces;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use catalog_github::CatalogRepo;
use core_git::{Git, GitError};
use plugin_sdk::{Manifest, Module, ModuleContext, Peek, PluginError, async_trait};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use projection::{CatalogProjector, WorkspaceProjector};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "workspace.create",
    "workspace.list",
    "workspace.switch",
    "workspace.remove",
    "workspace.settings.get",
    "workspace.settings.set",
    "catalog.source.add",
    "catalog.source.remove",
    "catalog.source.list",
    "catalog.source.from_cli",
    "catalog.sync",
    "catalog.list",
    "catalog.pin",
    "catalog.unpin",
    "catalog.tag",
    "catalog.untag",
    "repo.open",
    "repo.dashboard",
    "repo.scan",
    "repo.estate",
    "group.save",
    "group.list",
    "group.delete",
    "group.open",
    "folder.look",
    "folder.home",
    "folder.make",
    "project.clone",
    "project.move",
    "worktree.remove",
    "ghost.list",
    "ghost.check",
    "ghost.restore",
];

pub(crate) type R<T> = Result<T, PluginError>;

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

pub(crate) fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

/// Runs git work on a blocking thread.
pub(crate) async fn blocking<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, GitError> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(|e| fail(e.to_string()))
}

/// Lower-case slug of `[a-z0-9-]`, at most `max` characters.
pub(crate) fn slug(s: &str, max: usize) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let mut out: String = out.chars().take(max).collect();
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// The workspaces and repositories module.
#[derive(Debug, Default)]
pub struct WorkspacesModule {
    catalog: RwLock<HashMap<String, Arc<Vec<CatalogRepo>>>>,
    drift: Mutex<HashMap<i64, Value>>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl WorkspacesModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and the projectors it needs, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (
            Arc::new(Self::new()),
            vec![Box::new(WorkspaceProjector), Box::new(CatalogProjector)],
        )
    }

    /// Serialises git work per bare store.
    pub(crate) fn repo_lock(&self, repo: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(map.entry(repo.to_owned()).or_default())
    }
}

/// Reads rows.
pub(crate) async fn query(ctx: &ModuleContext, sql: &str, args: Vec<Value>) -> R<Vec<Value>> {
    ctx.query(sql, args).await
}

/// Records one of this module's events.
pub(crate) async fn record(
    ctx: &ModuleContext,
    event_type: &str,
    ws: Option<&str>,
    data: Value,
) -> R<u64> {
    ctx.record(event_type, ws.map(str::to_owned), data).await
}

/// A host data directory.
pub(crate) fn data_dir(ctx: &ModuleContext, kind: &str) -> R<PathBuf> {
    ctx.data_dir(kind)
        .ok_or_else(|| fail(format!("host provides no `{kind}` directory")))
}

/// Git with the key for a repository: what the access module chooses, else the
/// token of the catalog source it came from. `url` and `source` are given while
/// it is not cloned yet, otherwise its store says them.
/// Git that lets a folder start programs only where the person trusts it.
pub(crate) fn git_in(ctx: &ModuleContext) -> Git {
    Git::new().trusting_in(ctx.setting("trust.folders"))
}

pub(crate) async fn git_for(
    ctx: &ModuleContext,
    repo: &str,
    fresh: Option<(&str, Option<&str>)>,
) -> R<Git> {
    let (url, source) = match fresh {
        Some((u, s)) => (u.to_owned(), s.map(str::to_owned)),
        None => {
            let rows = query(
                ctx,
                "SELECT url, source FROM workspace_stores WHERE repo = ?1",
                vec![Value::from(repo)],
            )
            .await?;
            let at = |k| {
                rows.first()
                    .and_then(|r| str_field(r, k))
                    .map(str::to_owned)
            };
            (at("url").unwrap_or_default(), at("source"))
        }
    };
    if core_git::remote_parts(&url).host.is_none() {
        return Ok(git_in(ctx));
    }
    let mut ssh = None;
    let key = match ctx
        .invoke(
            "access.for",
            serde_json::json!({ "url": url, "repo": repo }),
        )
        .await
    {
        Ok(a) if a["key"].is_null() => source.map(|s| format!("catalog/{s}")),
        Ok(a) => {
            ssh = str_field(&a, "ssh_path").map(PathBuf::from);
            str_field(&a, "secret").map(str::to_owned)
        }
        Err(PluginError::UnknownCommand(_)) => source.map(|s| format!("catalog/{s}")),
        Err(e) => return Err(e),
    };
    let token = match key {
        Some(k) => match ctx.peek_secret(&k)? {
            Peek::Here(s) => Some(s),
            _ => None,
        },
        None => None,
    };
    Ok(git_in(ctx).with_token(token, &url).with_ssh_key(ssh))
}

pub(crate) fn str_field<'a>(row: &'a Value, k: &str) -> Option<&'a str> {
    row.get(k).and_then(Value::as_str)
}

#[async_trait]
impl Module for WorkspacesModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.workspaces".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(7),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["panel:workspaces", "panel:catalog"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(&["*"]),
                secrets: strings(&["catalog/*", "gh/*"]),
                fs: strings(&["repos:write", "worktrees:write"]),
                process: true,
                commands: strings(&["access.for", "access.explain"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["workspace.*", "catalog.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        ctx.check_process()?;
        match command {
            "workspace.create" => spaces::create(ctx, p).await,
            "workspace.list" => spaces::list(ctx).await,
            "workspace.switch" => spaces::switch(ctx, p).await,
            "workspace.remove" => spaces::remove(ctx, p).await,
            "folder.look" => folder::look_at(p).await,
            "folder.home" => Ok(folder::home()),
            "folder.make" => folder::make(p),
            "project.clone" => folder::clone(self, ctx, p).await,
            "project.move" => folder::bring(p).await,
            "workspace.settings.get" => spaces::settings_get(ctx, p).await,
            "workspace.settings.set" => spaces::settings_set(ctx, p).await,
            "catalog.source.add" => catalog::source_add(ctx, p).await,
            "catalog.source.remove" => catalog::source_remove(self, ctx, p).await,
            "catalog.source.list" => catalog::source_list(self, ctx).await,
            "catalog.source.from_cli" => local::source_from_cli(ctx, p).await,
            "catalog.sync" => catalog::sync(self, ctx, p).await,
            "catalog.list" => catalog::list(self, ctx, p).await,
            "catalog.pin" | "catalog.unpin" | "catalog.tag" | "catalog.untag" => {
                catalog::mark(ctx, command, p).await
            }
            "repo.open" => repos::open(self, ctx, p).await,
            "repo.scan" => local::scan(ctx, p).await,
            "repo.dashboard" => repos::dashboard(ctx, p).await,
            "repo.estate" => repos::estate(ctx).await,
            "group.save" => repos::group_save(ctx, p).await,
            "group.list" => repos::group_list(ctx).await,
            "group.delete" => repos::group_delete(ctx, p).await,
            "group.open" => repos::group_open(self, ctx, p).await,
            "worktree.remove" => removal::remove(self, ctx, p).await,
            "ghost.list" => removal::ghost_list(self, ctx, p).await,
            "ghost.check" => removal::ghost_check(self, ctx, p).await,
            "ghost.restore" => removal::ghost_restore(self, ctx, p).await,
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_parses_and_slugs() {
        let m = WorkspacesModule::new().manifest();
        assert_eq!(m.id, "dev.core.workspaces");
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        m.validate().unwrap();
        assert_eq!(slug("Payments Q1 / Fraud!", 24), "payments-q1-fraud");
        assert_eq!(slug("feature/PAY-1423-retry", 64), "feature-pay-1423-retry");
    }
}
