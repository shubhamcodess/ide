//! Projection of `db.*` events: what the person said about each connection.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

/// Table `db_connections`.
#[derive(Debug, Default)]
pub struct DbProjector;

impl Projector for DbProjector {
    fn namespace(&self) -> &str {
        "db"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE db_connections (id TEXT NOT NULL PRIMARY KEY, body TEXT NOT NULL, seq INTEGER NOT NULL);",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        match e.event_type.as_str() {
            "db.connection.saved" => {
                if let Some(id) = d["connection"]["id"].as_str() {
                    tx.execute(
                        "INSERT OR REPLACE INTO db_connections (id, body, seq) VALUES (?1, ?2, ?3)",
                        params![
                            id,
                            d["connection"].to_string(),
                            i64::try_from(e.seq).unwrap_or(i64::MAX)
                        ],
                    )?;
                }
            }
            "db.connection.removed" => {
                if let Some(id) = d.get("id").and_then(Value::as_str) {
                    tx.execute("DELETE FROM db_connections WHERE id = ?1", params![id])?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
