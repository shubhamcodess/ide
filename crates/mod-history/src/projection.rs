//! Projection behind the history: one line per piece of work any module
//! recorded, the work notes, and which repository each worktree holds.
//! Pure function of the event stream (ADR-0004).

use core_ledger::LedgerEvent;
use core_state::rusqlite::{OptionalExtension, Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

use crate::ticket::ticket;

fn s<'a>(d: &'a Value, k: &str) -> Option<&'a str> {
    d.get(k).and_then(Value::as_str).filter(|v| !v.is_empty())
}

fn seq(e: &LedgerEvent) -> i64 {
    i64::try_from(e.seq).unwrap_or(i64::MAX)
}

fn count(d: &Value, k: &str) -> u64 {
    d.get("counts")
        .and_then(|c| c.get(k))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// The line an event adds to the history, if any. Events that carry their
/// own `summary` use it; a few well-known ones without one get a line here.
fn summary(e: &LedgerEvent) -> Option<String> {
    let d = &e.data;
    let t = e.event_type.as_str();
    if t.starts_with("history.") || t.starts_with("git.identity.") || t.starts_with("git.rule.") {
        return None;
    }
    if let Some(text) = s(d, "summary") {
        return Some(text.to_owned());
    }
    let repo = s(d, "repo").unwrap_or("a repository");
    match t {
        "workspace.worktree.added" => Some(match s(d, "branch") {
            Some(b) => format!("Opened {repo} on {b}"),
            None => format!("Opened {repo}"),
        }),
        "workspace.worktree.removed" => Some(format!("Closed {repo}")),
        "workspace.store.cloned" => Some(format!("Cloned {repo}")),
        "review.note.added" => Some(
            match (s(d, "path"), d.get("line").and_then(Value::as_u64)) {
                (Some(p), Some(l)) => format!("Review note on {p}:{l}"),
                (Some(p), None) => format!("Review note on {p}"),
                _ => "Review note".to_owned(),
            },
        ),
        "test.finished" => {
            let state = s(d, "state").unwrap_or("finished");
            let (passed, failed) = (count(d, "passed"), count(d, "failed") + count(d, "errors"));
            Some(format!(
                "Test run {state}: {passed} passed, {failed} failed"
            ))
        }
        _ => None,
    }
}

/// Tables `history_entries`, `history_notes`, `history_roots`.
#[derive(Debug, Default)]
pub struct HistoryProjector;

impl Projector for HistoryProjector {
    fn namespace(&self) -> &str {
        "history"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE history_entries (seq INTEGER PRIMARY KEY, ts TEXT NOT NULL, ws TEXT, module TEXT NOT NULL,
                type TEXT NOT NULL, root TEXT, repo TEXT, branch TEXT, ticket TEXT, summary TEXT NOT NULL,
                undone_by INTEGER);
           CREATE INDEX history_entries_ts ON history_entries (ts);
           CREATE INDEX history_entries_ticket ON history_entries (ticket);
           CREATE TABLE history_notes (id INTEGER PRIMARY KEY, ts TEXT NOT NULL, ws TEXT, repo TEXT, ticket TEXT,
                kind TEXT NOT NULL, body TEXT NOT NULL);
           CREATE INDEX history_notes_ts ON history_notes (ts);
           CREATE TABLE history_roots (root TEXT PRIMARY KEY, repo TEXT NOT NULL, branch TEXT, ws TEXT);"]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        let t = e.event_type.as_str();
        match t {
            "history.note.added" => {
                let body = s(d, "body").unwrap_or_default();
                let kind = s(d, "kind").unwrap_or("note");
                let tk = s(d, "ticket").map(str::to_owned).or_else(|| ticket(body));
                tx.execute(
                    "INSERT OR REPLACE INTO history_notes (id, ts, ws, repo, ticket, kind, body)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        seq(e),
                        e.ts,
                        e.ws.as_deref().or(s(d, "ws")),
                        s(d, "repo"),
                        tk,
                        kind,
                        body
                    ],
                )?;
                return Ok(());
            }
            "history.note.deleted" => {
                if let Some(id) = d.get("id").and_then(Value::as_i64) {
                    tx.execute("DELETE FROM history_notes WHERE id = ?1", params![id])?;
                }
                return Ok(());
            }
            "workspace.worktree.added" => {
                if let (Some(path), Some(repo)) = (s(d, "path"), s(d, "repo")) {
                    tx.execute(
                        "INSERT OR REPLACE INTO history_roots (root, repo, branch, ws) VALUES (?1, ?2, ?3, ?4)",
                        params![path, repo, s(d, "branch"), e.ws.as_deref().or(s(d, "ws"))],
                    )?;
                }
            }
            _ => {}
        }
        // Remember what each worktree holds, so events that name only a
        // root (tests, review notes) still land on their repository.
        let root = s(d, "root").or_else(|| s(d, "path"));
        if t.starts_with("git.")
            && let (Some(r), Some(repo)) = (root, s(d, "repo"))
        {
            tx.execute(
                "INSERT INTO history_roots (root, repo, branch, ws) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (root) DO UPDATE SET repo = ?2, branch = COALESCE(?3, branch), ws = COALESCE(?4, ws)",
                params![r, repo, s(d, "branch"), e.ws.as_deref()],
            )?;
        }
        if t == "git.undone"
            && let Some(of) = d.get("of").and_then(Value::as_i64)
        {
            tx.execute(
                "UPDATE history_entries SET undone_by = ?1 WHERE seq = ?2",
                params![seq(e), of],
            )?;
        }
        let Some(line) = summary(e) else {
            return Ok(());
        };
        let known: Option<(String, Option<String>, Option<String>)> = match root {
            Some(r) => tx
                .query_row(
                    "SELECT repo, branch, ws FROM history_roots WHERE root = ?1",
                    params![r],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?,
            None => None,
        };
        let repo = s(d, "repo")
            .map(str::to_owned)
            .or_else(|| known.as_ref().map(|k| k.0.clone()));
        let branch = s(d, "branch")
            .map(str::to_owned)
            .or_else(|| known.as_ref().and_then(|k| k.1.clone()));
        let ws =
            e.ws.clone()
                .or_else(|| s(d, "ws").map(str::to_owned))
                .or_else(|| known.as_ref().and_then(|k| k.2.clone()));
        let tk = s(d, "ticket")
            .map(str::to_owned)
            .or_else(|| branch.as_deref().and_then(ticket))
            .or_else(|| ticket(&line));
        tx.execute(
            "INSERT OR REPLACE INTO history_entries
             (seq, ts, ws, module, type, root, repo, branch, ticket, summary, undone_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL)",
            params![seq(e), e.ts, ws, e.module, t, root, repo, branch, tk, line],
        )?;
        Ok(())
    }
}
