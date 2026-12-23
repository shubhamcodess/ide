//! Projection of `access.*` events: organisations, their keys (never the key
//! itself) and which key is used where. Pure function of the event stream.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};

/// Tables `access_orgs`, `access_keys`, `access_bindings`.
#[derive(Debug, Default)]
pub struct AccessProjector;

impl Projector for AccessProjector {
    fn namespace(&self) -> &str {
        "access"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE access_orgs (id TEXT PRIMARY KEY, name TEXT NOT NULL);
           CREATE TABLE access_keys (id TEXT PRIMARY KEY, org TEXT NOT NULL, data TEXT NOT NULL);
           CREATE TABLE access_bindings (scope TEXT NOT NULL, server TEXT NOT NULL, value TEXT NOT NULL,
                way TEXT NOT NULL, key TEXT NOT NULL, by TEXT NOT NULL,
                PRIMARY KEY (scope, server, value, way));",
            "ALTER TABLE access_orgs ADD COLUMN owners TEXT NOT NULL DEFAULT '[]';"]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let text = |k: &str| {
            e.data
                .get(k)
                .and_then(|v| v.as_str())
                .ok_or_else(|| StateError::Apply {
                    namespace: "access".to_owned(),
                    seq: e.seq,
                    reason: format!("{}: missing `{k}`", e.event_type),
                })
        };
        match e.event_type.as_str() {
            "access.org.saved" => {
                // Events from before owners belonged to one say nothing of them.
                let owners = e.data.get("owners").map(ToString::to_string);
                tx.execute(
                    "INSERT INTO access_orgs (id, name, owners) VALUES (?1, ?2, coalesce(?3, '[]'))
                     ON CONFLICT (id) DO UPDATE SET name = ?2, owners = coalesce(?3, owners)",
                    params![text("id")?, text("name")?, owners],
                )?;
            }
            "access.org.removed" => {
                tx.execute("DELETE FROM access_orgs WHERE id = ?1", [text("id")?])?;
            }
            "access.key.saved" => {
                tx.execute(
                    "INSERT OR REPLACE INTO access_keys (id, org, data) VALUES (?1, ?2, ?3)",
                    params![text("id")?, text("org")?, e.data.to_string()],
                )?;
            }
            "access.key.removed" => {
                tx.execute("DELETE FROM access_keys WHERE id = ?1", [text("id")?])?;
                tx.execute("DELETE FROM access_bindings WHERE key = ?1", [text("id")?])?;
            }
            "access.bound" => {
                tx.execute(
                    "INSERT OR REPLACE INTO access_bindings (scope, server, value, way, key, by)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        text("scope")?,
                        text("server")?,
                        text("value")?,
                        text("way")?,
                        text("key")?,
                        text("by")?
                    ],
                )?;
            }
            "access.unbound" => {
                tx.execute(
                    "DELETE FROM access_bindings WHERE scope = ?1 AND server = ?2 AND value = ?3 AND way = ?4",
                    params![text("scope")?, text("server")?, text("value")?, text("way")?],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}
