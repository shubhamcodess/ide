#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs::{self, OpenOptions};
use std::io::Write;

use core_ledger::{Actor, Durability, EventDraft, Ledger, LedgerConfig, LedgerError};
use serde_json::json;

fn cfg() -> LedgerConfig {
    LedgerConfig {
        segment_max_bytes: 600,
        durability: Durability::OsBuffered,
        snapshots_kept: 2,
    }
}

fn draft(i: u64) -> EventDraft {
    EventDraft::new(Actor::user(), "test", "test.happened", json!({ "i": i })).in_workspace("ws_a")
}

#[test]
fn appends_rotate_and_replay_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(dir.path(), cfg()).unwrap();
    for i in 1..=50 {
        let e = ledger.append(draft(i)).unwrap();
        assert_eq!(e.seq, i);
    }
    assert!(ledger.segment_count() > 3, "small segments must rotate");
    assert_eq!(ledger.verify().unwrap(), 50);

    let seqs: Vec<u64> = ledger.replay_from(37).map(|e| e.unwrap().seq).collect();
    assert_eq!(seqs, (37..=50).collect::<Vec<_>>());

    drop(ledger);
    let mut reopened = Ledger::open(dir.path(), cfg()).unwrap();
    assert_eq!(reopened.head(), 50);
    assert_eq!(reopened.append(draft(51)).unwrap().seq, 51);
    let all: Vec<_> = reopened.replay_from(0).map(Result::unwrap).collect();
    assert_eq!(all.len(), 51);
    assert_eq!(all[10].data, json!({ "i": 11 }));
}

#[test]
fn torn_tail_is_truncated_and_ledger_keeps_working() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(dir.path(), LedgerConfig::default()).unwrap();
    for i in 1..=3 {
        ledger.append(draft(i)).unwrap();
    }
    let seg = ledger.dir().join("000001.jsonl");
    drop(ledger);
    // Simulate a crash mid-write.
    let mut f = OpenOptions::new().append(true).open(&seg).unwrap();
    f.write_all(b"{\"v\":1,\"seq\":4,\"ts\":\"2026").unwrap();
    drop(f);

    let mut ledger = Ledger::open(dir.path(), LedgerConfig::default()).unwrap();
    assert_eq!(ledger.head(), 3);
    assert_eq!(ledger.append(draft(4)).unwrap().seq, 4);
    assert_eq!(ledger.verify().unwrap(), 4);
}

#[test]
fn damage_before_the_tail_is_reported_not_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(dir.path(), LedgerConfig::default()).unwrap();
    for i in 1..=3 {
        ledger.append(draft(i)).unwrap();
    }
    let seg = ledger.dir().join("000001.jsonl");
    drop(ledger);
    let text = fs::read_to_string(&seg)
        .unwrap()
        .replacen("\"i\":2", "\"i\":9", 1);
    fs::write(&seg, text).unwrap();
    match Ledger::open(dir.path(), LedgerConfig::default()) {
        Err(LedgerError::Corrupt { line, .. }) => assert_eq!(line, 2),
        other => panic!("expected corruption error, got {other:?}"),
    }
}

#[test]
fn snapshots_are_atomic_verified_and_pruned() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(dir.path(), cfg()).unwrap();
    for i in 1..=10 {
        ledger.append(draft(i)).unwrap();
    }
    assert!(ledger.latest_snapshot().unwrap().is_none());
    for seq in [4, 7, 10] {
        ledger
            .write_snapshot(seq, "state.db", json!({"schema": 1}), |p| {
                fs::write(p, format!("state@{seq}"))
            })
            .unwrap();
    }
    assert_eq!(
        ledger.list_snapshots().unwrap().len(),
        2,
        "keeps only the newest two"
    );
    let latest = ledger.latest_snapshot().unwrap().unwrap();
    assert_eq!(latest.manifest.seq, 10);
    assert_eq!(
        fs::read_to_string(latest.payload_path()).unwrap(),
        "state@10"
    );

    // Damage the newest: the older intact one is used instead.
    fs::write(latest.payload_path(), "garbage").unwrap();
    assert_eq!(ledger.latest_snapshot().unwrap().unwrap().manifest.seq, 7);

    // A failing producer leaves nothing behind.
    let err = ledger.write_snapshot(10, "state.db", json!({}), |_| Err::<(), _>("boom"));
    assert!(err.is_err());
    assert!(
        ledger
            .write_snapshot(99, "state.db", json!({}), |p| fs::write(p, "x"))
            .is_err()
    );
    assert!(
        ledger
            .write_snapshot(5, "../evil", json!({}), |p| fs::write(p, "x"))
            .is_err()
    );
}

#[test]
fn invalid_drafts_commit_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = Ledger::open(dir.path(), cfg()).unwrap();
    let bad = EventDraft::new(Actor::user(), "git", "run.started", json!({}));
    assert!(matches!(
        ledger.append(bad),
        Err(LedgerError::InvalidEvent(_))
    ));
    assert_eq!(ledger.head(), 0);
}
