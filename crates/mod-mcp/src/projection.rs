//! Projection of `mcp.*` events: servers by name, and the last calls.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};
use serde_json::Value;

/// So many calls are kept for looking back; the ledger has all.
const CALLS: i64 = 5_000;

/// Tables `mcp_servers` and `mcp_calls`.
#[derive(Debug, Default)]
pub struct McpProjector;

impl Projector for McpProjector {
    fn namespace(&self) -> &str {
        "mcp"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE mcp_servers (name TEXT PRIMARY KEY COLLATE NOCASE, body TEXT NOT NULL,
                seq INTEGER NOT NULL);
             CREATE TABLE mcp_calls (seq INTEGER PRIMARY KEY, at TEXT NOT NULL, server TEXT NOT NULL,
                what TEXT NOT NULL, agent TEXT NOT NULL, chat TEXT, ms INTEGER NOT NULL,
                failed INTEGER NOT NULL, why TEXT NOT NULL);
             CREATE INDEX mcp_calls_server ON mcp_calls (server, seq);",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_owned();
        let of = |k: &str| text(e.data.get(k));
        let seq = i64::try_from(e.seq).unwrap_or(i64::MAX);
        match e.event_type.as_str() {
            "mcp.server.saved" => {
                let Some(body) = e.data.get("server") else {
                    return Ok(());
                };
                // One that was renamed gives its place away in the same step,
                // and takes what it did along.
                if let Some(was) = e.data.get("was").and_then(Value::as_str) {
                    tx.execute("DELETE FROM mcp_servers WHERE name = ?1", params![was])?;
                    tx.execute(
                        "UPDATE mcp_calls SET server = ?2 WHERE server = ?1",
                        params![was, text(body.get("name"))],
                    )?;
                }
                tx.execute(
                    "INSERT OR REPLACE INTO mcp_servers (name, body, seq) VALUES (?1, ?2, ?3)",
                    params![text(body.get("name")), body.to_string(), seq],
                )?;
            }
            "mcp.server.removed" => {
                tx.execute(
                    "DELETE FROM mcp_servers WHERE name = ?1",
                    params![of("name")],
                )?;
            }
            "mcp.called" => {
                tx.execute(
                    "INSERT OR REPLACE INTO mcp_calls (seq, at, server, what, agent, chat, ms, failed, why)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        seq,
                        e.ts,
                        of("server"),
                        of("what"),
                        of("agent"),
                        e.data.get("chat").and_then(Value::as_str),
                        e.data.get("ms").and_then(Value::as_i64).unwrap_or(0),
                        e.data.get("failed").and_then(Value::as_bool).unwrap_or(false),
                        of("why"),
                    ],
                )?;
                tx.execute(
                    "DELETE FROM mcp_calls WHERE seq <= (SELECT seq FROM mcp_calls ORDER BY seq DESC LIMIT 1 OFFSET ?1)",
                    params![CALLS],
                )?;
            }
            _ => {}
        }
        Ok(())
    }
}
