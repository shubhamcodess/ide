#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;

use core_ledger::{Actor, Durability, EventDraft, Ledger, LedgerConfig, LedgerEvent};
use core_state::rusqlite::{Transaction, params};
use core_state::{CoreProjector, Projector, RebuildSource, StateError, StateStore};
use serde_json::json;

/// A test projection: a key/value table driven by `kv.set` / `kv.deleted`.
struct KvProjector {
    version: u32,
}

impl Projector for KvProjector {
    fn namespace(&self) -> &str {
        "kv"
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE kv_items (k TEXT PRIMARY KEY, v TEXT NOT NULL, seq INTEGER NOT NULL);"]
    }
    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        let key = e.data.get("k").and_then(|v| v.as_str()).unwrap_or_default();
        match e.event_type.as_str() {
            "kv.set" => {
                let value = e.data.get("v").map(ToString::to_string).unwrap_or_default();
                tx.execute(
                    "INSERT INTO kv_items (k, v, seq) VALUES (?1, ?2, ?3)
                     ON CONFLICT(k) DO UPDATE SET v = excluded.v, seq = excluded.seq",
                    params![key, value, e.seq as i64],
                )?;
            }
            "kv.deleted" => {
                tx.execute("DELETE FROM kv_items WHERE k = ?1", params![key])?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn projectors(version: u32) -> Vec<Box<dyn Projector>> {
    vec![Box::new(CoreProjector), Box::new(KvProjector { version })]
}

fn dump(store: &StateStore) -> Vec<(String, String, i64)> {
    let mut stmt = store
        .conn()
        .prepare("SELECT k, v, seq FROM kv_items ORDER BY k")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn write_events(ledger: &mut Ledger, range: std::ops::RangeInclusive<u32>) {
    for i in range {
        let draft = if i % 7 == 0 {
            EventDraft::new(
                Actor::user(),
                "kv",
                "kv.deleted",
                json!({ "k": format!("k{}", i - 3) }),
            )
        } else {
            EventDraft::new(
                Actor::user(),
                "kv",
                "kv.set",
                json!({ "k": format!("k{}", i % 13), "v": i }),
            )
        };
        ledger.append(draft).unwrap();
    }
}

fn cfg() -> LedgerConfig {
    LedgerConfig {
        segment_max_bytes: 4096,
        durability: Durability::OsBuffered,
        snapshots_kept: 2,
    }
}

#[test]
fn deleting_state_db_rebuilds_identical_state() {
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("state.db");
    let mut ledger = Ledger::open(root.path().join("ledger"), cfg()).unwrap();
    write_events(&mut ledger, 1..=300);

    let (store, report) = StateStore::open_synced(&db, &ledger, projectors(1)).unwrap();
    assert_eq!(report.source, RebuildSource::FullReplay);
    assert_eq!(report.replayed, 300);
    let before = dump(&store);
    assert!(!before.is_empty());
    drop(store);

    // Incremental catch-up on an existing db.
    write_events(&mut ledger, 301..=320);
    let (store, report) = StateStore::open_synced(&db, &ledger, projectors(1)).unwrap();
    assert_eq!(report.source, RebuildSource::Existing);
    assert_eq!(report.replayed, 20);
    let expected = dump(&store);
    drop(store);

    // The Phase 0 exit criterion: delete state.db, everything comes back.
    for f in ["state.db", "state.db-wal", "state.db-shm"] {
        let _ = fs::remove_file(root.path().join(f));
    }
    let (store, report) = StateStore::open_synced(&db, &ledger, projectors(1)).unwrap();
    assert_eq!(report.source, RebuildSource::FullReplay);
    assert_eq!(dump(&store), expected);
    let indexed: i64 = store
        .conn()
        .query_row("SELECT count(*) FROM core_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(indexed, 320);
}

#[test]
fn snapshot_shortens_rebuild_and_version_bump_forces_full_replay() {
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("state.db");
    let mut ledger = Ledger::open(root.path().join("ledger"), cfg()).unwrap();
    write_events(&mut ledger, 1..=200);
    let (store, _) = StateStore::open_synced(&db, &ledger, projectors(1)).unwrap();
    assert_eq!(store.snapshot(&ledger).unwrap(), 200);
    drop(store);
    write_events(&mut ledger, 201..=250);

    fs::remove_file(&db).unwrap();
    let (store, report) = StateStore::open_synced(&db, &ledger, projectors(1)).unwrap();
    assert_eq!(report.source, RebuildSource::Snapshot(200));
    assert_eq!(report.replayed, 50);
    let via_snapshot = dump(&store);
    drop(store);

    // New projection logic: existing db and snapshot are both ignored.
    let (store, report) = StateStore::open_synced(&db, &ledger, projectors(2)).unwrap();
    assert_eq!(report.source, RebuildSource::FullReplay);
    assert_eq!(report.replayed, 250);
    assert_eq!(dump(&store), via_snapshot);
}

#[test]
fn corrupt_state_db_is_rebuilt() {
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("state.db");
    let mut ledger = Ledger::open(root.path().join("ledger"), cfg()).unwrap();
    write_events(&mut ledger, 1..=10);
    fs::write(&db, b"this is not a database").unwrap();
    let (store, report) = StateStore::open_synced(&db, &ledger, projectors(1)).unwrap();
    assert_eq!(report.source, RebuildSource::FullReplay);
    assert_eq!(store.cursor().unwrap(), 10);
}

struct Trespasser;
impl Projector for Trespasser {
    fn namespace(&self) -> &str {
        "bad"
    }
    fn version(&self) -> u32 {
        1
    }
    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE core_stolen (x INTEGER);"]
    }
    fn apply(&self, _: &Transaction<'_>, _: &LedgerEvent) -> Result<(), StateError> {
        Ok(())
    }
}

#[test]
fn projectors_cannot_create_tables_outside_their_namespace() {
    let root = tempfile::tempdir().unwrap();
    let ledger = Ledger::open(root.path().join("ledger"), cfg()).unwrap();
    let err = StateStore::open_synced(
        root.path().join("state.db"),
        &ledger,
        vec![Box::new(Trespasser)],
    )
    .unwrap_err();
    assert!(matches!(err, StateError::Projector { .. }), "{err}");
    let dup: Vec<Box<dyn Projector>> = vec![Box::new(CoreProjector), Box::new(CoreProjector)];
    assert!(StateStore::open_synced(root.path().join("s2.db"), &ledger, dup).is_err());
}
