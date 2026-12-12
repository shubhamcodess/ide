//! The kernel's own projection: an index of every ledger event, used for
//! timelines and ledger search (northstar §9.4) without re-reading segments.

use core_ledger::LedgerEvent;
use rusqlite::{Transaction, params};

use crate::{Projector, StateError};

/// Indexes event metadata (not payloads) by seq, module, type and workspace.
#[derive(Debug, Default, Clone, Copy)]
pub struct CoreProjector;

const MIGRATIONS: &[&str] = &["CREATE TABLE core_events (
        seq    INTEGER PRIMARY KEY,
        ts     TEXT NOT NULL,
        ws     TEXT,
        actor  TEXT NOT NULL,
        module TEXT NOT NULL,
        type   TEXT NOT NULL,
        corr   TEXT
     );
     CREATE INDEX core_events_by_type ON core_events (module, type);
     CREATE INDEX core_events_by_ws ON core_events (ws, seq);
     CREATE INDEX core_events_by_corr ON core_events (corr) WHERE corr IS NOT NULL;"];

impl Projector for CoreProjector {
    fn namespace(&self) -> &str {
        "core"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        MIGRATIONS
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        tx.execute(
            "INSERT INTO core_events (seq, ts, ws, actor, module, type, corr) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                i64::try_from(e.seq).unwrap_or(i64::MAX),
                e.ts,
                e.ws,
                e.actor.as_str(),
                e.module,
                e.event_type,
                e.corr
            ],
        )?;
        Ok(())
    }
}
