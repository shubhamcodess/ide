//! Projection of `kube.*` events: connections by name.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

/// Table `kube_connections`.
#[derive(Debug, Default)]
pub struct KubeProjector;

impl Projector for KubeProjector {
    fn namespace(&self) -> &str {
        "kube"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE kube_connections (name TEXT PRIMARY KEY, body TEXT NOT NULL,
                seq INTEGER NOT NULL);",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let name = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_owned();
        match e.event_type.as_str() {
            "kube.connection.saved" => {
                let Some(body) = e.data.get("connection") else {
                    return Ok(());
                };
                // One that was renamed gives its place away in the same step.
                if let Some(was) = e.data.get("was").and_then(Value::as_str) {
                    tx.execute("DELETE FROM kube_connections WHERE name = ?1", params![was])?;
                }
                tx.execute(
                    "INSERT OR REPLACE INTO kube_connections (name, body, seq) VALUES (?1, ?2, ?3)",
                    params![
                        name(body.get("name")),
                        body.to_string(),
                        i64::try_from(e.seq).unwrap_or(i64::MAX)
                    ],
                )?;
            }
            "kube.connection.removed" => {
                tx.execute(
                    "DELETE FROM kube_connections WHERE name = ?1",
                    params![name(e.data.get("name"))],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}
