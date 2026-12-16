//! Projection of `kafka.*` events: cluster profiles and saved messages per
//! workspace. Pure function of the event stream.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

fn s<'a>(d: &'a Value, k: &str) -> &'a str {
    d.get(k).and_then(Value::as_str).unwrap_or("")
}

fn seq(e: &LedgerEvent) -> i64 {
    i64::try_from(e.seq).unwrap_or(i64::MAX)
}

/// Tables `kafka_clusters`, `kafka_collections`.
#[derive(Debug, Default)]
pub struct KafkaProjector;

impl Projector for KafkaProjector {
    fn namespace(&self) -> &str {
        "kafka"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE kafka_clusters (ws TEXT NOT NULL, name TEXT NOT NULL, body TEXT NOT NULL,
                seq INTEGER NOT NULL, PRIMARY KEY (ws, name));
           CREATE TABLE kafka_collections (ws TEXT NOT NULL, name TEXT NOT NULL, body TEXT NOT NULL,
                seq INTEGER NOT NULL, PRIMARY KEY (ws, name));",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        let (table, item) = match e.event_type.as_str() {
            "kafka.cluster.saved" | "kafka.cluster.removed" => ("kafka_clusters", "cluster"),
            "kafka.collection.saved" | "kafka.collection.removed" => {
                ("kafka_collections", "collection")
            }
            _ => return Ok(()),
        };
        if e.event_type.ends_with(".saved") {
            let Some(body) = d.get(item) else {
                return Ok(());
            };
            tx.execute(
                &format!(
                    "INSERT OR REPLACE INTO {table} (ws, name, body, seq) VALUES (?1, ?2, ?3, ?4)"
                ),
                params![s(d, "ws"), s(body, "name"), body.to_string(), seq(e)],
            )?;
        } else {
            tx.execute(
                &format!("DELETE FROM {table} WHERE ws = ?1 AND name = ?2"),
                params![s(d, "ws"), s(d, "name")],
            )?;
        }
        Ok(())
    }
}
