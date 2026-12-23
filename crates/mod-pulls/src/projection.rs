//! Projection of `pulls.draft.*` events: what a person wrote about a pull
//! request and has not sent. Pure function of the event stream.

use core_ledger::LedgerEvent;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, StateError};

/// Table `pulls_drafts`: one row for each comment, reply or summary.
#[derive(Debug, Default)]
pub struct PullsProjector;

impl Projector for PullsProjector {
    fn namespace(&self) -> &str {
        "pulls"
    }

    fn version(&self) -> u32 {
        1
    }

    fn migrations(&self) -> &[&str] {
        &[
            "CREATE TABLE pulls_drafts (place TEXT NOT NULL, id TEXT NOT NULL, seq INTEGER NOT NULL,
                data TEXT NOT NULL, PRIMARY KEY (place, id));",
        ]
    }

    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let wrong = |k: &str| StateError::Apply {
            namespace: "pulls".to_owned(),
            seq: e.seq,
            reason: format!("{}: missing `{k}`", e.event_type),
        };
        let place = || e.data["place"].as_str().ok_or_else(|| wrong("place"));
        match e.event_type.as_str() {
            "pulls.draft.kept" => {
                let item = &e.data["item"];
                let id = item["id"].as_str().ok_or_else(|| wrong("item"))?;
                // A comment that is changed stays where it was among the others.
                tx.execute(
                    "INSERT INTO pulls_drafts (place, id, seq, data) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (place, id) DO UPDATE SET data = excluded.data",
                    params![place()?, id, e.seq, item.to_string()],
                )?;
            }
            "pulls.draft.dropped" => {
                for id in e.data["ids"].as_array().ok_or_else(|| wrong("ids"))? {
                    tx.execute(
                        "DELETE FROM pulls_drafts WHERE place = ?1 AND id = ?2",
                        params![place()?, id.as_str().unwrap_or_default()],
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
