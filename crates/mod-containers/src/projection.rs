//! Projection of `containers.*` events: container profiles per workspace.
//! Pure function of the event stream.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

fn s<'a>(d: &'a Value, k: &str) -> &'a str {
    d.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Table `containers_profiles`.
#[derive(Debug, Default)]
pub struct ContainersProjector;

impl Projector for ContainersProjector {
    fn namespace(&self) -> &str {
        "containers"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE containers_profiles (ws TEXT NOT NULL, name TEXT NOT NULL, grp TEXT,
                body TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY (ws, name));
             CREATE INDEX containers_profiles_by_group ON containers_profiles (ws, grp);",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        match e.event_type.as_str() {
            "containers.profile.saved" => {
                let Some(body) = d.get("profile") else {
                    return Ok(());
                };
                let grp = body.get("group").and_then(Value::as_str);
                tx.execute(
                    "INSERT OR REPLACE INTO containers_profiles (ws, name, grp, body, seq)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        s(d, "ws"),
                        s(body, "name"),
                        grp,
                        body.to_string(),
                        i64::try_from(e.seq).unwrap_or(i64::MAX)
                    ],
                )?;
            }
            "containers.profile.removed" => {
                tx.execute(
                    "DELETE FROM containers_profiles WHERE ws = ?1 AND name = ?2",
                    params![s(d, "ws"), s(d, "name")],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}
