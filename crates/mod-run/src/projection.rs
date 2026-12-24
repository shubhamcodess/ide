//! Projection of `run.*` events: profiles and layers per workspace, and the
//! last state each run was seen in. Pure function of the event stream.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

fn s<'a>(d: &'a Value, k: &str) -> Option<&'a str> {
    d.get(k).and_then(Value::as_str)
}

fn seq(e: &LedgerEvent) -> i64 {
    i64::try_from(e.seq).unwrap_or(i64::MAX)
}

/// Tables `run_profiles`, `run_layers`, `run_groups`.
#[derive(Debug, Default)]
pub struct RunProjector;

impl Projector for RunProjector {
    fn namespace(&self) -> &str {
        "run"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE run_profiles (ws TEXT NOT NULL, name TEXT NOT NULL, root TEXT NOT NULL,
                grp TEXT, body TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY (ws, name));
           CREATE TABLE run_layers (scope TEXT NOT NULL, name TEXT NOT NULL, body TEXT NOT NULL,
                seq INTEGER NOT NULL, PRIMARY KEY (scope, name));",
            "CREATE TABLE run_groups (ws TEXT NOT NULL, name TEXT NOT NULL, body TEXT NOT NULL,
                seq INTEGER NOT NULL, PRIMARY KEY (ws, name));",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        match e.event_type.as_str() {
            "run.profile.saved" => {
                let Some(p) = d.get("profile") else {
                    return Ok(());
                };
                let ws = s(p, "ws").unwrap_or("");
                tx.execute(
                    "INSERT OR REPLACE INTO run_profiles (ws, name, root, grp, body, seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![ws, s(p, "name").unwrap_or(""), s(p, "root").unwrap_or(""), s(p, "group"), p.to_string(), seq(e)],
                )?;
            }
            "run.profile.removed" => {
                tx.execute(
                    "DELETE FROM run_profiles WHERE ws = ?1 AND name = ?2",
                    params![s(d, "ws").unwrap_or(""), s(d, "name").unwrap_or("")],
                )?;
            }
            "run.layer.saved" => {
                if let Some(l) = d.get("layer") {
                    tx.execute(
                        "INSERT OR REPLACE INTO run_layers (scope, name, body, seq) VALUES (?1, ?2, ?3, ?4)",
                        params![s(l, "scope").unwrap_or(""), s(l, "name").unwrap_or(""), l.to_string(), seq(e)],
                    )?;
                }
            }
            "run.layer.removed" => {
                tx.execute(
                    "DELETE FROM run_layers WHERE scope = ?1 AND name = ?2",
                    params![s(d, "scope").unwrap_or(""), s(d, "name").unwrap_or("")],
                )?;
            }
            "run.group.saved" => {
                if let Some(g) = d.get("group") {
                    tx.execute(
                        "INSERT OR REPLACE INTO run_groups (ws, name, body, seq) VALUES (?1, ?2, ?3, ?4)",
                        params![s(g, "ws").unwrap_or(""), s(g, "name").unwrap_or(""), g.to_string(), seq(e)],
                    )?;
                }
            }
            "run.group.removed" => {
                tx.execute(
                    "DELETE FROM run_groups WHERE ws = ?1 AND name = ?2",
                    params![s(d, "ws").unwrap_or(""), s(d, "name").unwrap_or("")],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}
