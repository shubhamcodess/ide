//! Built-in module for search and Tier 0 navigation (northstar §11, §10.1).
//!
//! Worktrees are indexed lazily: the first search that covers a worktree
//! indexes it, and a file watcher keeps it current from then on. Scopes
//! name worktree roots, workspaces, or everything; workspace membership is
//! read from the workspaces module's derived state (`workspace_worktrees`).
//!
//! Commands (JSON in, JSON out):
//! - `index.add {path}`, `index.refresh {path}`, `index.remove {path}`,
//!   `index.status`
//! - `search.text {pattern, literal, case_sensitive, whole_word, include,
//!   exclude, max_results, max_per_file, <scope>}`
//! - `search.symbols {query, limit, <scope>}`
//! - `search.files {query, limit, <scope>}`
//! - `search.named {root, names}`: names as they are, and only where the
//!   folder is indexed already; `ready` says whether it is
//! - `nav.resolve {root, path, line, col, text?}`
//!
//! `<scope>` is `roots: [path]`, `workspaces: [id]` or `all: true`; with
//! none, the active workspace (or every indexed worktree when there is no
//! workspace).

mod watch;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use core_index::{IndexConfig, Indexer, TextQuery, canonical};
use core_syntax::{Pos, Registry};
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "index.add",
    "index.refresh",
    "index.remove",
    "index.status",
    "search.text",
    "search.symbols",
    "search.files",
    "search.named",
    "nav.resolve",
    "nav.members",
];

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

fn to_json<T: serde::Serialize>(v: &T) -> R<Value> {
    serde_json::to_value(v).map_err(|e| fail(e.to_string()))
}

/// Languages known to the daemon.
///
/// # Errors
/// A language whose queries do not compile.
pub fn languages() -> Result<Registry, core_syntax::SyntaxError> {
    Registry::new()
        .with(&mod_lang_java::spec())?
        .with(&mod_lang_kotlin::spec())
}

/// Folders the person marked as excluded (`folders.marks`).
fn excluded(marks: Option<&Value>) -> Vec<PathBuf> {
    marks
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m["as"] == "excluded")
        .filter_map(|m| Some(canonical(Path::new(m["path"].as_str()?))))
        .collect()
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Scope {
    roots: Vec<PathBuf>,
    workspaces: Vec<String>,
    all: bool,
}

#[derive(Debug, Deserialize)]
struct PathParam {
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct TextParams {
    #[serde(flatten)]
    query: TextQuery,
    #[serde(flatten)]
    scope: Scope,
}

#[derive(Debug, Deserialize)]
struct NameParams {
    query: String,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(flatten)]
    scope: Scope,
}

fn default_limit() -> usize {
    50
}

#[derive(Debug, Deserialize)]
struct NamedParams {
    root: PathBuf,
    names: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ResolveParams {
    root: PathBuf,
    path: String,
    line: u32,
    col: u32,
    #[serde(default)]
    text: Option<String>,
}

/// The search and navigation module.
#[derive(Debug, Default)]
pub struct IndexModule {
    indexer: OnceLock<Arc<Indexer>>,
    watcher: watch::Watchers,
    indexing: tokio::sync::Mutex<()>,
}

impl IndexModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::new())
    }

    fn indexer(&self) -> R<Arc<Indexer>> {
        self.indexer
            .get()
            .cloned()
            .ok_or_else(|| fail("search index is not active"))
    }

    /// Indexes `root` unless it already is, and starts watching it.
    async fn ensure(
        &self,
        ctx: &ModuleContext,
        root: &Path,
        force: bool,
    ) -> R<Option<core_index::IndexReport>> {
        let ix = self.indexer()?;
        let root = canonical(root);
        if !root.is_dir() {
            return Err(fail(format!("{} is not a directory", root.display())));
        }
        let _guard = self.indexing.lock().await;
        if !force && ix.worktrees().contains(&root) {
            return Ok(None);
        }
        // Big folders take a while the first time; the status line says so.
        let _ = ctx.emit("index.started", json!({ "root": root }));
        let report = blocking({
            let ix = Arc::clone(&ix);
            let root = root.clone();
            move || {
                let rep = ix.index_worktree(&root)?;
                ix.flush()?;
                Ok(rep)
            }
        })
        .await;
        let _ = ctx.emit(
            "index.finished",
            json!({ "root": root, "ok": report.is_ok() }),
        );
        let report = report?;
        self.watcher.watch(&ix, &root, history(ctx));
        Ok(Some(report))
    }

    /// Resolves a scope to worktree roots, indexing any not yet indexed.
    async fn roots(&self, ctx: &ModuleContext, scope: &Scope) -> R<Vec<PathBuf>> {
        let ix = self.indexer()?;
        let mut roots: Vec<PathBuf> = if !scope.roots.is_empty() {
            scope.roots.clone()
        } else if scope.all {
            let mut v = workspace_paths(ctx, None, true).await;
            v.extend(ix.worktrees());
            v
        } else if !scope.workspaces.is_empty() {
            let mut v = Vec::new();
            for ws in &scope.workspaces {
                v.extend(workspace_paths(ctx, Some(ws), false).await);
            }
            v
        } else {
            let v = workspace_paths(ctx, None, false).await;
            if v.is_empty() { ix.worktrees() } else { v }
        };
        roots = roots.iter().map(|p| canonical(p)).collect();
        roots.sort();
        roots.dedup();
        let mut out = Vec::with_capacity(roots.len());
        for r in roots {
            match self.ensure(ctx, &r, false).await {
                Ok(_) => out.push(r),
                Err(e) => tracing::warn!(root = %r.display(), error = %e, "worktree skipped"),
            }
        }
        Ok(out)
    }
}

/// Changes by whatever hand go to local history (ADR-0086).
fn history(ctx: &ModuleContext) -> watch::Told {
    let ctx = ctx.clone();
    let here = tokio::runtime::Handle::current();
    Arc::new(move |root, news| {
        // Whoever shows Git's view of the files reads it again.
        let _ = ctx.tell("index.changed", json!({ "root": root, "git": news.git }));
        let (new, old): (Vec<_>, Vec<_>) = news.files.into_iter().partition(|(_, new)| *new);
        let (ctx, root) = (ctx.clone(), root.to_path_buf());
        here.spawn(async move {
            for (list, cause) in [(old, "outside"), (new, "created")] {
                if list.is_empty() {
                    continue;
                }
                let paths: Vec<String> = list.into_iter().map(|(p, _)| p).collect();
                let what = json!({ "root": root, "paths": paths, "cause": cause });
                if let Err(e) = ctx.invoke("localhistory.keep", what).await {
                    tracing::debug!(error = %e, "no local history");
                }
            }
        });
    })
}

/// Worktree paths of a workspace (the active one when `ws` is `None`), or
/// of every workspace when `all`. Empty when the workspaces module is not
/// installed.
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

async fn blocking<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, core_index::IndexError> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(|e| match e {
            core_index::IndexError::BadPattern(m) => {
                PluginError::Failed(format!("invalid pattern: {m}"))
            }
            other => fail(other.to_string()),
        })
}

#[async_trait]
impl Module for IndexModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.index".to_owned(),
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
                on: strings(&["panel:search", "command:search.*", "command:nav.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read", "cache:write"]),
                process: false,
                commands: vec!["localhistory.keep".to_owned()],
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: vec![
                    "index.started".to_owned(),
                    "index.finished".to_owned(),
                    "index.changed".to_owned(),
                ],
            },
        }
    }

    async fn activate(&self, ctx: &ModuleContext) -> Result<(), PluginError> {
        if self.indexer.get().is_some() {
            return Ok(());
        }
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("host provides no cache directory"))?;
        let registry = languages().map_err(|e| fail(e.to_string()))?;
        let ix = Indexer::new(IndexConfig::new(cache.join("index")), registry);
        let _ = self.indexer.set(Arc::new(ix));
        Ok(())
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        self.activate(ctx).await?;
        let ix = self.indexer()?;
        ix.leave_out(excluded(ctx.setting("folders.marks").as_ref()));
        match command {
            "index.add" | "index.refresh" => {
                let PathParam { path } = params(p)?;
                let rep = self.ensure(ctx, &path, command == "index.refresh").await?;
                Ok(json!({ "root": canonical(&path), "report": rep }))
            }
            "index.remove" => {
                let PathParam { path } = params(p)?;
                let root = canonical(&path);
                self.watcher.unwatch(&root);
                let removed = blocking(move || {
                    let r = ix.remove_worktree(&root)?;
                    ix.flush()?;
                    Ok(r)
                })
                .await?;
                Ok(json!({ "removed": removed }))
            }
            "index.status" => Ok(json!({
                "worktrees": ix.status(),
                "pools": ix.pools(),
                "languages": ix.registry().ids(),
            })),
            "search.text" => {
                let TextParams { query, scope } = params(p)?;
                let roots = self.roots(ctx, &scope).await?;
                let res = blocking(move || ix.search_text(&query, &roots)).await?;
                to_json(&res)
            }
            "search.symbols" => {
                let NameParams {
                    query,
                    limit,
                    scope,
                } = params(p)?;
                let roots = self.roots(ctx, &scope).await?;
                let res = blocking(move || ix.search_symbols(&query, &roots, limit)).await?;
                to_json(&json!({ "symbols": res }))
            }
            "search.files" => {
                let NameParams {
                    query,
                    limit,
                    scope,
                } = params(p)?;
                let roots = self.roots(ctx, &scope).await?;
                let res = blocking(move || Ok(ix.find_files(&query, &roots, limit))).await?;
                to_json(&json!({ "files": res }))
            }
            "search.named" => {
                let q: NamedParams = params(p)?;
                let found = blocking(move || ix.named(&q.root, &q.names)).await?;
                let mut out = to_json(&found.clone().unwrap_or_default())?;
                out["ready"] = json!(found.is_some());
                Ok(out)
            }
            "nav.resolve" | "nav.members" => {
                let members = command == "nav.members";
                let rp: ResolveParams = params(p)?;
                self.ensure(ctx, &rp.root, false).await?;
                blocking(move || {
                    let text = match rp.text {
                        Some(t) => t,
                        None => {
                            let full = rp
                                .path
                                .split('/')
                                .fold(canonical(&rp.root), |a, s| a.join(s));
                            std::fs::read_to_string(&full).map_err(|e| {
                                core_index::IndexError::Io {
                                    path: full,
                                    source: e,
                                }
                            })?
                        }
                    };
                    let pos = Pos {
                        line: rp.line,
                        col: rp.col,
                    };
                    if members {
                        let m = ix.members(&rp.root, &rp.path, &text, pos)?;
                        return Ok(to_json(&json!({ "members": m })));
                    }
                    Ok(to_json(&ix.resolve(&rp.root, &rp.path, &text, pos)?))
                })
                .await?
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn deactivate(&self) {
        self.watcher.stop_all();
        if let Some(ix) = self.indexer.get()
            && let Err(e) = ix.flush()
        {
            tracing::warn!(error = %e, "search index not saved");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = IndexModule::new().manifest();
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
        assert!(languages().is_ok());
    }
}
