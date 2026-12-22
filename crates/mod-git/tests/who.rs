#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Histories of files and lines, timelines and what the log marks (U4c),
//! through the kernel.

mod common;

use common::{call, commit, err, git, repo, root, start, write};
use serde_json::{Value, json};
use std::path::Path;

fn subjects(v: &Value) -> Vec<&str> {
    v["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["subject"].as_str().unwrap())
        .collect()
}

/// A commit of everything by somebody else, at a given time.
fn by(d: &Path, name: &str, mail: &str, date: &str, msg: &str) {
    git(d, &["add", "-A"]);
    git(
        d,
        &[
            "-c",
            &format!("user.name={name}"),
            "-c",
            &format!("user.email={mail}"),
            "commit",
            "-q",
            "--date",
            date,
            "-m",
            msg,
        ],
    );
}

const CODE: &str = "class Pay {\n  int total() {\n    int sum = 0;\n    return sum;\n  }\n\n  int tax() {\n    return 1;\n  }\n}\n";

#[tokio::test(flavor = "multi_thread")]
async fn a_file_and_its_lines_are_followed_through_a_rename() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    // The brackets would be a pattern to git.
    let d = repo(
        tmp.path(),
        "r",
        &[("[id].java", CODE), ("i.java", "other\n")],
    );
    let r = root(&d);
    commit(
        &d,
        "[id].java",
        &CODE.replace("return 1", "return 2"),
        "tax is 2",
    );
    commit(&d, "i.java", "another\n", "not this file");
    std::fs::create_dir(d.join("src")).unwrap();
    git(&d, &["mv", "[id].java", "src/Bill now.java"]);
    git(&d, &["commit", "-q", "-m", "moved"]);
    let last = CODE
        .replace("return 1", "return 2")
        .replace("sum = 0", "sum = 7");
    commit(&d, "src/Bill now.java", &last, "sum is 7");

    let ask = |more: Value| {
        let mut p = json!({ "root": r, "path": "src/Bill now.java" });
        p.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        p
    };
    let h = call(&k, "git.history", ask(json!({}))).await;
    assert_eq!(subjects(&h), ["sum is 7", "moved", "tax is 2", "init"]);
    let c = &h["commits"];
    assert_eq!((&c[0]["added"], &c[0]["removed"]), (&json!(1), &json!(1)));
    assert_eq!(c[1]["status"], "renamed");
    assert_eq!(c[1]["old_path"], "[id].java");
    assert_eq!(c[2]["path"], "[id].java");
    assert_eq!(c[3]["status"], "added");
    let some = call(&k, "git.history", ask(json!({ "limit": 2 }))).await;
    assert_eq!(
        (some["commits"].as_array().unwrap().len(), &some["more"]),
        (2, &json!(true))
    );

    let b = call(
        &k,
        "git.blame",
        json!({ "root": r, "path": "src/Bill now.java" }),
    )
    .await;
    let sha = b["lines"][7]["sha"].as_str().unwrap();
    assert_eq!(b["commits"][sha]["summary"], "tax is 2");
    assert_eq!(b["commits"][sha]["path"], "[id].java");
    assert_eq!(b["commits"][sha]["previous_path"], "[id].java");
    let s = call(
        &k,
        "git.show",
        json!({ "root": r, "rev": sha, "files": false }),
    )
    .await;
    assert_eq!(
        (&s["message"], &s["files"]),
        (&json!("tax is 2"), &Value::Null)
    );

    // `tax`, lines 7 to 9: what happened to `total` is not part of it.
    let m = call(&k, "git.history", ask(json!({ "from": 7, "to": 9 }))).await;
    let names = subjects(&m);
    assert!(
        names.contains(&"tax is 2") && names.contains(&"init"),
        "{names:?}"
    );
    assert!(!names.contains(&"sum is 7") && !names.contains(&"not this file"));
    let tax = m["commits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["subject"] == "tax is 2")
        .unwrap();
    assert_eq!(tax["path"], "[id].java");
    assert_eq!(tax["part"]["hunks"][0]["new_start"], 7);
    assert_eq!(
        tax["part"]["hunks"][0]["lines"].as_array().unwrap().len(),
        4
    );

    // Moved, but not committed yet: the history is that of the old name.
    git(&d, &["mv", "src/Bill now.java", "Again.java"]);
    let h = call(
        &k,
        "git.history",
        json!({ "root": r, "path": "Again.java" }),
    )
    .await;
    assert_eq!(h["path"], "src/Bill now.java");
    assert_eq!(subjects(&h).len(), 4);
    // A new file has none, and lines that are not there are said to be missing.
    write(&d, "new.txt", "x\n");
    let h = call(&k, "git.history", json!({ "root": r, "path": "new.txt" })).await;
    assert_eq!(h["commits"], json!([]));
    err(
        &k,
        "git.history",
        json!({ "root": r, "path": "i.java", "from": 90, "to": 99 }),
    )
    .await;
    err(
        &k,
        "git.history",
        json!({ "root": r, "path": "i.java", "rev": "--all" }),
    )
    .await;
    err(&k, "git.history", json!({ "root": r, "path": "../x" })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timeline_says_who_and_which_files() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let d = repo(
        tmp.path(),
        "r",
        &[("src/a.txt", "1\n2\n3\n4\n"), ("b.txt", "b\n")],
    );
    let r = root(&d);
    write(&d, "src/a.txt", "1\n2\n3\n4\n5\n");
    by(
        &d,
        "Asha Rao",
        "a@work.example",
        "2026-01-10T10:00:00Z",
        "five",
    );
    git(&d, &["mv", "src/a.txt", "src/z.txt"]);
    by(
        &d,
        "asha rao",
        "asha@home.example",
        "2026-02-10T10:00:00Z",
        "renamed",
    );
    write(&d, "src/z.txt", "1\n2\n3\n4\n5\n6\n7\n");
    write(&d, "gone.txt", "g\n");
    by(
        &d,
        "Ben Ito",
        "ben@work.example",
        "2026-03-10T10:00:00Z",
        "two more",
    );
    std::fs::remove_file(d.join("gone.txt")).unwrap();
    by(
        &d,
        "Ben Ito",
        "ben@work.example",
        "2026-03-11T10:00:00Z",
        "tidy",
    );

    let t = call(&k, "git.timeline", json!({ "root": r })).await;
    assert_eq!(
        subjects(&t),
        ["tidy", "two more", "renamed", "five", "init"]
    );
    let asha = t["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "asha rao")
        .unwrap();
    assert_eq!((&asha["commits"], &asha["added"]), (&json!(2), &json!(1)));
    assert_eq!(asha["emails"].as_array().unwrap().len(), 2);
    // The renamed file counts as one, a deleted one not at all.
    let files: Vec<_> = t["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["path"].as_str().unwrap(), f["commits"].as_u64().unwrap()))
        .collect();
    assert_eq!(files, [("src/z.txt", 4), ("b.txt", 1)]);
    assert_eq!(t["files"][0]["by"], json!([[0, 1], [1, 2], [2, 1]]));

    let one = call(
        &k,
        "git.timeline",
        json!({ "root": r, "path": "src/z.txt" }),
    )
    .await;
    assert_eq!(subjects(&one), ["two more", "renamed", "five", "init"]);
    let dir = call(&k, "git.timeline", json!({ "root": r, "path": "src" })).await;
    assert_eq!(subjects(&dir), ["two more", "renamed", "five", "init"]);
    err(
        &k,
        "git.timeline",
        json!({ "root": r, "path": "../../etc" }),
    )
    .await;

    let empty = tmp.path().join("e");
    std::fs::create_dir(&empty).unwrap();
    git(&empty, &["init", "-q"]);
    let t = call(&k, "git.timeline", json!({ "root": root(&empty) })).await;
    assert_eq!(t["commits"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_finds_code_and_marks_what_is_not_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let server = repo(tmp.path(), "server", &[("a.txt", "one\n")]);
    git(&server, &["config", "receive.denyCurrentBranch", "ignore"]);
    let alone = call(&k, "git.log", json!({ "root": root(&server), "all": true })).await;
    assert_eq!(alone["unpushed"], Value::Null);
    assert_eq!(
        call(&k, "git.web", json!({ "root": root(&server) })).await["web"],
        Value::Null
    );

    git(tmp.path(), &["clone", "-q", &root(&server), "mine"]);
    let d = tmp.path().join("mine");
    let r = root(&d);
    commit(&server, "b.txt", "theirs\n", "theirs");
    git(&d, &["fetch", "-q"]);
    let mine = commit(&d, "a.txt", "one\nretryCount(3)\n", "adds a retry");
    let after = commit(&d, "a.txt", "one\nretryCount(3)\nx\n", "something else");

    let l = call(&k, "git.log", json!({ "root": r, "all": true })).await;
    assert_eq!(l["unpushed"], json!([after, mine]));
    assert_eq!(l["incoming"].as_array().unwrap().len(), 1);
    assert_eq!(l["ahead"], 2);
    let found = call(
        &k,
        "git.log",
        json!({ "root": r, "changed": "retryCount(" }),
    )
    .await;
    assert_eq!(subjects(&found), ["adds a retry"]);
    let none = call(
        &k,
        "git.log",
        json!({ "root": r, "until": "2001-01-01 00:00" }),
    )
    .await;
    assert_eq!(none["commits"], json!([]));

    git(
        &d,
        &[
            "remote",
            "set-url",
            "origin",
            "git@git.example.com:pay/core.git",
        ],
    );
    assert_eq!(
        call(&k, "git.web", json!({ "root": r })).await["web"],
        "https://git.example.com/pay/core"
    );
}
