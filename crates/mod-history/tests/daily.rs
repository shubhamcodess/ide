#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Phase 4 exit check: a daily update generated from a day of real ledger
//! events (git operations through the git module, plus work notes).

mod common;

use common::*;
use serde_json::{Value, json};

async fn edit_and_commit(
    k: &core_kernel::Kernel,
    dir: &std::path::Path,
    file: &str,
    text: &str,
    msg: &str,
) -> Value {
    write(dir, file, text);
    let r = root(dir);
    call(k, "git.stage", json!({ "root": r, "paths": [file] })).await;
    call(k, "git.commit", json!({ "root": r, "message": msg })).await
}

fn texts(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["summary"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test]
async fn daily_update_from_a_day_of_ledger_events() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let pay = repo(&base, "pay", &[("Retry.java", "class Retry {}\n")]);
    git(&pay, &["checkout", "-q", "-b", "feature/PAY-142-retry"]);
    let ledger = repo(&base, "ledger", &[("Book.java", "class Book {}\n")]);

    let k = start(&base).await;
    me(&k, &pay).await;
    me(&k, &ledger).await;

    edit_and_commit(
        &k,
        &pay,
        "Retry.java",
        "class Retry { int tries = 3; }\n",
        "Retry on timeout",
    )
    .await;
    edit_and_commit(
        &k,
        &pay,
        "Backoff.java",
        "class Backoff {}\n",
        "Add backoff",
    )
    .await;
    let oops = edit_and_commit(&k, &pay, "Scratch.java", "x\n", "Oops, scratch file").await;
    let ops = call(&k, "git.ops", json!({ "root": root(&pay) })).await;
    let oops_seq = ops["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["after"] == oops["sha"])
        .map(|o| o["seq"].clone())
        .unwrap();
    call(&k, "git.undo", json!({ "seq": oops_seq })).await;
    edit_and_commit(
        &k,
        &ledger,
        "Book.java",
        "class Book { long id; }\n",
        "Book ids",
    )
    .await;

    call(
        &k,
        "history.note.add",
        json!({ "body": "Paired with Ravi on the retry rules", "repo": "pay" }),
    )
    .await;
    call(
        &k,
        "history.note.add",
        json!({ "body": "Get PAY-142 reviewed", "kind": "next" }),
    )
    .await;
    call(
        &k,
        "history.note.add",
        json!({ "body": "Waiting on staging Kafka access", "kind": "blocker" }),
    )
    .await;
    let gone = call(&k, "history.note.add", json!({ "body": "typo note" })).await;
    call(&k, "history.note.delete", json!({ "id": gone["id"] })).await;
    assert!(
        err(
            &k,
            "history.note.add",
            json!({ "body": "x", "kind": "todo" })
        )
        .await
        .contains("kind")
    );

    // The timeline: newest first, the undone commit left out unless asked.
    let tl = call(&k, "history.timeline", json!({})).await;
    let lines = texts(&tl, "entries");
    assert!(lines[0].contains("Book ids"), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains("Oops")), "{lines:?}");
    let with_undone = call(&k, "history.timeline", json!({ "include_undone": true })).await;
    assert!(
        texts(&with_undone, "entries")
            .iter()
            .any(|l| l.contains("Oops"))
    );

    // By ticket: the key comes from the branch name.
    let by_ticket = call(&k, "history.timeline", json!({ "ticket": "PAY-142" })).await;
    let t = texts(&by_ticket, "entries");
    assert_eq!(t.len(), 2, "{t:?}");
    assert!(
        by_ticket["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["repo"] == "pay")
    );
    assert_eq!(
        by_ticket["notes"].as_array().unwrap().len(),
        1,
        "the next note names PAY-142"
    );

    // By repository.
    let by_repo = call(&k, "history.timeline", json!({ "repo": "ledger" })).await;
    assert_eq!(texts(&by_repo, "entries").len(), 1);

    // The daily update for the day those events happened.
    let date = tl["entries"][0]["ts"].as_str().unwrap()[..10].to_owned();
    let daily = call(
        &k,
        "history.daily",
        json!({ "date": date, "utc_offset_minutes": 0 }),
    )
    .await;
    let text = daily["text"].as_str().unwrap();
    assert!(text.starts_with(&format!("Update for {date}\n")), "{text}");
    let pay_at = text.find("pay:\n").expect(text);
    let ledger_at = text.find("ledger:\n").expect(text);
    assert!(
        pay_at < ledger_at,
        "repositories in the order they were worked on:\n{text}"
    );
    assert!(
        text.contains(": Retry on timeout") && text.contains(": Add backoff"),
        "{text}"
    );
    assert!(!text.contains("Oops") && !text.contains("Undid"), "{text}");
    assert!(
        text.contains("Notes:\n- pay: Paired with Ravi on the retry rules"),
        "{text}"
    );
    assert!(text.contains("Next:\n- Get PAY-142 reviewed"), "{text}");
    assert!(
        text.contains("Blockers:\n- Waiting on staging Kafka access"),
        "{text}"
    );
    assert!(!text.contains("typo note"), "{text}");
    assert!(
        !text.contains("identity"),
        "identity changes are not work: {text}"
    );

    // A day with nothing recorded.
    let empty = call(&k, "history.daily", json!({ "date": "2001-01-01" })).await;
    assert!(empty["text"].as_str().unwrap().contains("Done:\n- None"));

    // The user's own template.
    let own = call(
        &k,
        "history.daily",
        json!({ "date": date, "template": "Standup {date}\n{done}\nBlocked by: {blockers}" }),
    )
    .await;
    let own = own["text"].as_str().unwrap();
    assert!(own.starts_with(&format!("Standup {date}\npay:\n")), "{own}");
    assert!(
        own.ends_with("Blocked by: - Waiting on staging Kafka access"),
        "{own}"
    );

    // The history is a projection of the ledger: a restart gives the same day.
    let before = text.to_owned();
    k.shutdown().await.unwrap();
    let k = start(&base).await;
    let again = call(
        &k,
        "history.daily",
        json!({ "date": date, "utc_offset_minutes": 0 }),
    )
    .await;
    assert_eq!(again["text"].as_str().unwrap(), before);
    k.shutdown().await.unwrap();
}
