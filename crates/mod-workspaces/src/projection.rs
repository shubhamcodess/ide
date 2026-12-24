//! Projections of `workspace.*` and `catalog.*` events into state.
//! Pure functions of the event stream (ADR-0004): no clocks, no I/O.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

fn s<'a>(d: &'a Value, k: &str) -> Option<&'a str> {
    d.get(k).and_then(Value::as_str)
}

fn req<'a>(e: &'a LedgerEvent, k: &str) -> Result<&'a str, StateError> {
    s(&e.data, k).ok_or_else(|| StateError::Apply {
        namespace: e.module.clone(),
        seq: e.seq,
        reason: format!("{}: missing `{k}`", e.event_type),
    })
}

fn seq(e: &LedgerEvent) -> i64 {
    i64::try_from(e.seq).unwrap_or(i64::MAX)
}

/// Workspaces, bare stores, worktrees, service groups and ghost refs.
#[derive(Debug, Default)]
pub struct WorkspaceProjector;

impl Projector for WorkspaceProjector {
    fn namespace(&self) -> &str {
        "workspace"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE workspace_spaces (id TEXT PRIMARY KEY, name TEXT NOT NULL, seq INTEGER NOT NULL);
           CREATE TABLE workspace_active (one INTEGER PRIMARY KEY CHECK (one = 1), ws TEXT NOT NULL);
           CREATE TABLE workspace_settings (ws TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (ws, key));
           CREATE TABLE workspace_stores (repo TEXT PRIMARY KEY, url TEXT NOT NULL, path TEXT NOT NULL,
                default_branch TEXT, source TEXT, seq INTEGER NOT NULL);
           CREATE TABLE workspace_worktrees (ws TEXT NOT NULL, path TEXT NOT NULL, repo TEXT NOT NULL,
                branch TEXT NOT NULL, linked INTEGER NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY (ws, path));
           CREATE INDEX workspace_worktrees_repo ON workspace_worktrees (repo, branch);
           CREATE TABLE workspace_groups (name TEXT PRIMARY KEY, repos TEXT NOT NULL);
           CREATE TABLE workspace_ghosts (id INTEGER PRIMARY KEY, ws TEXT NOT NULL, repo TEXT NOT NULL,
                branch TEXT NOT NULL, path TEXT NOT NULL, last_sha TEXT, upstream TEXT, pushed INTEGER NOT NULL,
                ticket TEXT, notes TEXT, safe_ref TEXT, removed_at TEXT NOT NULL, restored_seq INTEGER);"]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        match e.event_type.as_str() {
            "workspace.created" => {
                tx.execute(
                    "INSERT OR REPLACE INTO workspace_spaces (id, name, seq) VALUES (?1, ?2, ?3)",
                    params![req(e, "id")?, req(e, "name")?, seq(e)],
                )?;
            }
            "workspace.removed" => {
                let id = req(e, "id")?;
                tx.execute("DELETE FROM workspace_spaces WHERE id = ?1", params![id])?;
                tx.execute("DELETE FROM workspace_active WHERE ws = ?1", params![id])?;
                tx.execute("DELETE FROM workspace_settings WHERE ws = ?1", params![id])?;
            }
            "workspace.switched" => {
                tx.execute(
                    "INSERT OR REPLACE INTO workspace_active (one, ws) VALUES (1, ?1)",
                    params![req(e, "id")?],
                )?;
            }
            "workspace.setting.set" => {
                let (ws, key) = (req(e, "ws")?, req(e, "key")?);
                match d.get("value") {
                    None | Some(Value::Null) => {
                        tx.execute(
                            "DELETE FROM workspace_settings WHERE ws = ?1 AND key = ?2",
                            params![ws, key],
                        )?;
                    }
                    Some(v) => {
                        tx.execute(
                            "INSERT OR REPLACE INTO workspace_settings (ws, key, value) VALUES (?1, ?2, ?3)",
                            params![ws, key, v.to_string()],
                        )?;
                    }
                }
            }
            "workspace.store.cloned" => {
                tx.execute(
                    "INSERT OR REPLACE INTO workspace_stores (repo, url, path, default_branch, source, seq)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![req(e, "repo")?, req(e, "url")?, req(e, "path")?, s(d, "default_branch"), s(d, "source"), seq(e)],
                )?;
            }
            "workspace.worktree.added" => {
                tx.execute(
                    "INSERT OR REPLACE INTO workspace_worktrees (ws, path, repo, branch, linked, seq)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        req(e, "ws")?,
                        req(e, "path")?,
                        req(e, "repo")?,
                        req(e, "branch")?,
                        d.get("linked").and_then(Value::as_bool).unwrap_or(false),
                        seq(e)
                    ],
                )?;
            }
            "workspace.worktree.removed" => {
                let (ws, path) = (req(e, "ws")?, req(e, "path")?);
                tx.execute(
                    "DELETE FROM workspace_worktrees WHERE ws = ?1 AND path = ?2",
                    params![ws, path],
                )?;
                if let Some(g) = d.get("ghost").filter(|g| g.is_object()) {
                    tx.execute(
                        "INSERT INTO workspace_ghosts (id, ws, repo, branch, path, last_sha, upstream, pushed,
                            ticket, notes, safe_ref, removed_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                        params![
                            seq(e),
                            ws,
                            req(e, "repo")?,
                            req(e, "branch")?,
                            path,
                            s(g, "last_sha"),
                            s(g, "upstream"),
                            g.get("pushed").and_then(Value::as_bool).unwrap_or(false),
                            s(g, "ticket"),
                            s(g, "notes"),
                            s(g, "safe_ref"),
                            e.ts
                        ],
                    )?;
                }
            }
            "workspace.ghost.restored" => {
                tx.execute(
                    "UPDATE workspace_ghosts SET restored_seq = ?2 WHERE id = ?1",
                    params![d.get("ghost").and_then(Value::as_i64).unwrap_or(-1), seq(e)],
                )?;
            }
            "workspace.group.saved" => {
                tx.execute(
                    "INSERT OR REPLACE INTO workspace_groups (name, repos) VALUES (?1, ?2)",
                    params![
                        req(e, "name")?,
                        d.get("repos").cloned().unwrap_or(Value::Null).to_string()
                    ],
                )?;
            }
            "workspace.group.deleted" => {
                tx.execute(
                    "DELETE FROM workspace_groups WHERE name = ?1",
                    params![req(e, "name")?],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Catalog sources (no secrets), pins and tags.
#[derive(Debug, Default)]
pub struct CatalogProjector;

impl Projector for CatalogProjector {
    fn namespace(&self) -> &str {
        "catalog"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE catalog_sources (id TEXT PRIMARY KEY, api_base TEXT NOT NULL, last_sync TEXT, repos INTEGER);
           CREATE TABLE catalog_pins (repo TEXT PRIMARY KEY);
           CREATE TABLE catalog_tags (repo TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY (repo, tag));"]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        match e.event_type.as_str() {
            "catalog.source.added" => {
                tx.execute(
                    "INSERT OR REPLACE INTO catalog_sources (id, api_base) VALUES (?1, ?2)",
                    params![req(e, "id")?, req(e, "api_base")?],
                )?;
            }
            "catalog.source.removed" => {
                tx.execute(
                    "DELETE FROM catalog_sources WHERE id = ?1",
                    params![req(e, "id")?],
                )?;
            }
            "catalog.synced" => {
                tx.execute(
                    "UPDATE catalog_sources SET last_sync = ?2, repos = ?3 WHERE id = ?1",
                    params![
                        req(e, "source")?,
                        e.ts,
                        d.get("repos").and_then(Value::as_i64)
                    ],
                )?;
            }
            "catalog.repo.pinned" => {
                tx.execute(
                    "INSERT OR IGNORE INTO catalog_pins (repo) VALUES (?1)",
                    params![req(e, "repo")?],
                )?;
            }
            "catalog.repo.unpinned" => {
                tx.execute(
                    "DELETE FROM catalog_pins WHERE repo = ?1",
                    params![req(e, "repo")?],
                )?;
            }
            "catalog.repo.tagged" => {
                tx.execute(
                    "INSERT OR IGNORE INTO catalog_tags (repo, tag) VALUES (?1, ?2)",
                    params![req(e, "repo")?, req(e, "tag")?],
                )?;
            }
            "catalog.repo.untagged" => {
                tx.execute(
                    "DELETE FROM catalog_tags WHERE repo = ?1 AND tag = ?2",
                    params![req(e, "repo")?, req(e, "tag")?],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}
