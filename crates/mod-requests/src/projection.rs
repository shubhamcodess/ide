//! Projection of `requests.*` events: kept requests and environments.
//! Pure function of the event stream.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

fn s<'a>(d: &'a Value, k: &str) -> &'a str {
    d.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Tables `requests_kept` and `requests_envs`.
#[derive(Debug, Default)]
pub struct RequestsProjector;

impl Projector for RequestsProjector {
    fn namespace(&self) -> &str {
        "requests"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE requests_kept (id TEXT PRIMARY KEY, place TEXT NOT NULL, seq INTEGER NOT NULL,
                body TEXT NOT NULL);
              CREATE INDEX requests_kept_place ON requests_kept (place, seq);
              CREATE TABLE requests_envs (id TEXT PRIMARY KEY, place TEXT NOT NULL, seq INTEGER NOT NULL,
                body TEXT NOT NULL);
              CREATE INDEX requests_envs_place ON requests_envs (place, seq);",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let d = &e.data;
        // Saved again, one keeps its place in the list.
        let keep = |table: &str, body: &Value| {
            tx.execute(
                &format!(
                    "INSERT INTO {table} (id, place, seq, body) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (id) DO UPDATE SET place = ?2, body = ?4"
                ),
                params![
                    s(body, "id"),
                    s(body, "place"),
                    i64::try_from(e.seq).unwrap_or(i64::MAX),
                    body.to_string()
                ],
            )
        };
        match (e.event_type.as_str(), d.get("request"), d.get("env")) {
            ("requests.saved", Some(r), _) => {
                keep("requests_kept", r)?;
            }
            ("requests.env.saved", _, Some(v)) => {
                keep("requests_envs", v)?;
            }
            ("requests.removed", ..) => {
                tx.execute(
                    "DELETE FROM requests_kept WHERE id = ?1",
                    params![s(d, "id")],
                )?;
            }
            ("requests.env.removed", ..) => {
                tx.execute(
                    "DELETE FROM requests_envs WHERE id = ?1",
                    params![s(d, "id")],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}
