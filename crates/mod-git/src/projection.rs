//! Projection of `git.*` events: identities, rules, which identity each
//! worktree was given, and the operation log behind undo. Pure function of
//! the event stream (ADR-0004).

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

/// Tables `git_identities`, `git_rules`, `git_applied`, `git_ops`.
#[derive(Debug, Default)]
pub struct GitProjector;

impl Projector for GitProjector {
    fn namespace(&self) -> &str {
        "git"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE git_identities (id TEXT PRIMARY KEY, label TEXT, name TEXT NOT NULL, email TEXT NOT NULL,
                signing_format TEXT, signing_key TEXT, credential TEXT, seq INTEGER NOT NULL);
           CREATE TABLE git_rules (scope TEXT NOT NULL, value TEXT NOT NULL, identity TEXT NOT NULL,
                seq INTEGER NOT NULL, PRIMARY KEY (scope, value));
           CREATE TABLE git_applied (root TEXT PRIMARY KEY, identity TEXT NOT NULL, seq INTEGER NOT NULL);
           CREATE TABLE git_ops (seq INTEGER PRIMARY KEY, ts TEXT NOT NULL, ws TEXT, type TEXT NOT NULL,
                root TEXT NOT NULL, repo TEXT, branch TEXT, before TEXT, after TEXT, summary TEXT,
                undo TEXT, undone_by INTEGER);
           CREATE INDEX git_ops_root ON git_ops (root, seq);"]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        let t = e.event_type.as_str();
        if !t.starts_with("git.") {
            return Ok(());
        }
        match t {
            "git.identity.saved" => {
                tx.execute(
                    "INSERT OR REPLACE INTO git_identities
                     (id, label, name, email, signing_format, signing_key, credential, seq)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        req(e, "id")?,
                        s(d, "label"),
                        req(e, "name")?,
                        req(e, "email")?,
                        s(d, "signing_format"),
                        s(d, "signing_key"),
                        s(d, "credential"),
                        seq(e)
                    ],
                )?;
            }
            "git.identity.removed" => {
                let id = req(e, "id")?;
                tx.execute("DELETE FROM git_identities WHERE id = ?1", params![id])?;
                tx.execute("DELETE FROM git_rules WHERE identity = ?1", params![id])?;
            }
            "git.rule.saved" => {
                tx.execute(
                    "INSERT OR REPLACE INTO git_rules (scope, value, identity, seq) VALUES (?1, ?2, ?3, ?4)",
                    params![req(e, "scope")?, req(e, "value")?, req(e, "identity")?, seq(e)],
                )?;
            }
            "git.rule.removed" => {
                tx.execute(
                    "DELETE FROM git_rules WHERE scope = ?1 AND value = ?2",
                    params![req(e, "scope")?, req(e, "value")?],
                )?;
            }
            "git.identity.applied" => {
                // Only an explicit choice pins a worktree; otherwise the
                // rules keep deciding.
                if d.get("explicit").and_then(Value::as_bool) == Some(true) {
                    tx.execute(
                        "INSERT OR REPLACE INTO git_applied (root, identity, seq) VALUES (?1, ?2, ?3)",
                        params![req(e, "root")?, req(e, "identity")?, seq(e)],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM git_applied WHERE root = ?1",
                        params![req(e, "root")?],
                    )?;
                }
            }
            _ => {}
        }
        // Every operation on a worktree goes into the log behind undo.
        if let Some(root) = s(d, "root")
            && !t.starts_with("git.identity.")
            && !t.starts_with("git.rule.")
        {
            tx.execute(
                "INSERT OR REPLACE INTO git_ops
                 (seq, ts, ws, type, root, repo, branch, before, after, summary, undo, undone_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL)",
                params![
                    seq(e),
                    e.ts,
                    e.ws,
                    t,
                    root,
                    s(d, "repo"),
                    s(d, "branch"),
                    s(d, "before"),
                    s(d, "after"),
                    s(d, "summary"),
                    d.get("undo").map(Value::to_string)
                ],
            )?;
            if t == "git.undone"
                && let Some(of) = d.get("of").and_then(Value::as_i64)
            {
                tx.execute(
                    "UPDATE git_ops SET undone_by = ?1 WHERE seq = ?2",
                    params![seq(e), of],
                )?;
            }
        }
        Ok(())
    }
}
