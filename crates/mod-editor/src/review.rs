//! Review notes: comments on lines of a branch, kept in the ledger so they
//! survive restarts and follow the code when lines move.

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

/// Projects `review.note.*` events into `review_notes`.
#[derive(Debug, Default)]
pub struct ReviewProjector;

impl Projector for ReviewProjector {
    fn namespace(&self) -> &str {
        "review"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE review_notes (id TEXT PRIMARY KEY, root TEXT NOT NULL, branch TEXT NOT NULL,
             path TEXT NOT NULL, line INTEGER NOT NULL, anchor TEXT NOT NULL, body TEXT NOT NULL,
             resolved INTEGER NOT NULL DEFAULT 0, ts TEXT NOT NULL, seq INTEGER NOT NULL);
           CREATE INDEX review_notes_place ON review_notes (root, path);"]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        match e.event_type.as_str() {
            "review.note.added" => {
                tx.execute(
                    "INSERT OR REPLACE INTO review_notes (id, root, branch, path, line, anchor, body, resolved, ts, seq)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9)",
                    params![
                        req(e, "id")?,
                        req(e, "root")?,
                        s(d, "branch").unwrap_or_default(),
                        req(e, "path")?,
                        d.get("line").and_then(Value::as_i64).unwrap_or(0),
                        s(d, "anchor").unwrap_or_default(),
                        req(e, "body")?,
                        e.ts,
                        i64::try_from(e.seq).unwrap_or(i64::MAX),
                    ],
                )?;
            }
            "review.note.resolved" => {
                tx.execute(
                    "UPDATE review_notes SET resolved = 1 WHERE id = ?1",
                    params![req(e, "id")?],
                )?;
            }
            "review.note.reopened" => {
                tx.execute(
                    "UPDATE review_notes SET resolved = 0 WHERE id = ?1",
                    params![req(e, "id")?],
                )?;
            }
            "review.note.deleted" => {
                tx.execute(
                    "DELETE FROM review_notes WHERE id = ?1",
                    params![req(e, "id")?],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Where a note's line is now: its old line if the text is unchanged,
/// else the nearest line with the same text, else `None` (outdated).
pub(crate) fn reanchor(lines: &[&str], line: usize, anchor: &str) -> Option<usize> {
    let anchor = anchor.trim();
    if lines.get(line).is_some_and(|l| l.trim() == anchor) {
        return Some(line);
    }
    if anchor.is_empty() {
        return None;
    }
    (1..=lines.len()).find_map(|d| {
        let up = line
            .checked_sub(d)
            .filter(|i| lines.get(*i).is_some_and(|l| l.trim() == anchor));
        let down = Some(line + d).filter(|i| lines.get(*i).is_some_and(|l| l.trim() == anchor));
        up.or(down)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_moved_lines() {
        let lines = ["a", "  int x = 1;", "b", "c"];
        assert_eq!(reanchor(&lines, 1, "int x = 1;"), Some(1));
        assert_eq!(reanchor(&lines, 3, "int x = 1;"), Some(1));
        assert_eq!(reanchor(&lines, 0, "gone"), None);
    }
}
