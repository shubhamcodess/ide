#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Conflicts, rebase tried beforehand, splitting and bisect (U4b), through
//! the kernel.

mod common;

use common::{call, commit, err, git, me, read, repo, root, start, subjects, write};
use serde_json::{Value, json};

fn todo(items: &[(&str, &str)]) -> Value {
    items
        .iter()
        .map(|(a, s)| json!({ "action": a, "sha": s }))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebase_is_tried_without_touching_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let d = repo(tmp.path(), "r", &[("a.txt", "one\n"), ("b.txt", "b\n")]);
    me(&k, &d).await;
    let r = root(&d);
    let base = git(&d, &["rev-parse", "HEAD"]).trim().to_owned();
    let two = commit(&d, "a.txt", "two\n", "two");
    let three = commit(&d, "a.txt", "three\n", "three");
    let other = commit(&d, "b.txt", "B\n", "other");
    let objects = || git(&d, &["count-objects"]);
    let before = (objects(), git(&d, &["status", "--porcelain"]));

    let ask = |t: Value| json!({ "root": r, "onto": base, "todo": t });
    let ok = call(
        &k,
        "git.rebase.preview",
        ask(todo(&[("pick", &other), ("pick", &two), ("fixup", &three)])),
    )
    .await;
    assert_eq!(ok["supported"], true);
    assert_eq!(ok["files_differ"], 0);
    assert!(
        ok["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["clash"] == json!([]))
    );

    // Three before two cannot apply; what follows it is only a guess.
    let bad = call(
        &k,
        "git.rebase.preview",
        ask(todo(&[("pick", &three), ("pick", &two), ("pick", &other)])),
    )
    .await;
    assert_eq!(bad["steps"][0]["clash"], json!(["a.txt"]));
    assert_eq!(bad["steps"][0]["sure"], true);
    assert_eq!(bad["steps"][1]["sure"], false);
    assert_eq!(bad["steps"][2]["clash"], json!([]));
    assert_eq!(bad["files_differ"], Value::Null);

    let less = call(
        &k,
        "git.rebase.preview",
        ask(todo(&[("pick", &two), ("pick", &three), ("drop", &other)])),
    )
    .await;
    assert_eq!(less["files_differ"], 1);
    assert_eq!(before, (objects(), git(&d, &["status", "--porcelain"])));
    assert!(!std::fs::read_dir(d.join(".git")).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("preview")
    }));
}

#[tokio::test(flavor = "multi_thread")]
async fn sides_are_named_and_answers_remembered() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let d = repo(tmp.path(), "r", &[("a.txt", "one\n")]);
    me(&k, &d).await;
    let r = root(&d);
    git(&d, &["switch", "-qc", "work"]);
    let mine = commit(&d, "a.txt", "mine\n", "my change");
    git(&d, &["switch", "-q", "main"]);
    commit(&d, "a.txt", "theirs\n", "their change");
    git(&d, &["switch", "-q", "work"]);

    call(&k, "git.merge", json!({ "root": r, "branch": "main" })).await;
    let c = call(&k, "git.conflicts", json!({ "root": r })).await;
    assert_eq!(c["sides"]["ours"]["name"], "work");
    assert_eq!(c["sides"]["ours"]["mine"], true);
    assert_eq!(c["sides"]["theirs"]["name"], "main");
    call(&k, "git.abort", json!({ "root": r, "confirm": true })).await;

    let s = call(&k, "git.rebase", json!({ "root": r, "onto": "main" })).await;
    assert_eq!(s["stopped"], true);
    assert_eq!(s["stopped_subject"], "my change");
    let c = call(&k, "git.conflicts", json!({ "root": r })).await;
    // Git's "theirs" is the person's own commit here.
    assert_eq!(c["sides"]["theirs"]["mine"], true);
    assert_eq!(c["sides"]["theirs"]["rev"], mine);
    assert_eq!(c["sides"]["ours"]["name"], "main");
    let merged = c["files"][0]["merged"].as_str().unwrap().to_owned();
    assert!(merged.contains("<<<<<<<"));

    // Changed behind the editor's back: nothing is overwritten.
    write(&d, "a.txt", "typed elsewhere\n");
    let e = err(
        &k,
        "git.resolve",
        json!({ "root": r, "path": "a.txt", "text": "both\n", "expect": merged }),
    )
    .await;
    assert!(e.contains("changed on disk"), "{e}");
    assert_eq!(read(&d, "a.txt"), "typed elsewhere\n");
    call(
        &k,
        "git.resolve",
        json!({ "root": r, "path": "a.txt", "text": "both\n", "expect": "typed elsewhere\n" }),
    )
    .await;

    // Settled, and opened again.
    call(&k, "git.reopen", json!({ "root": r, "path": "a.txt" })).await;
    let c = call(&k, "git.conflicts", json!({ "root": r })).await;
    assert!(
        c["files"][0]["merged"]
            .as_str()
            .unwrap()
            .contains("<<<<<<<")
    );
    call(
        &k,
        "git.resolve",
        json!({ "root": r, "path": "a.txt", "text": "both\n" }),
    )
    .await;
    call(&k, "git.continue", json!({ "root": r })).await;
    assert_eq!(read(&d, "a.txt"), "both\n");

    // The same clash again is answered by itself, and still waits for a yes.
    git(&d, &["reset", "-q", "--hard", &mine]);
    let s = call(&k, "git.rebase", json!({ "root": r, "onto": "main" })).await;
    assert_eq!(s["conflicts"], json!(["a.txt"]));
    assert_eq!(read(&d, "a.txt"), "both\n");
    call(
        &k,
        "git.reopen",
        json!({ "root": r, "path": "a.txt", "forget": true }),
    )
    .await;
    assert!(read(&d, "a.txt").contains("<<<<<<<"));
    call(&k, "git.abort", json!({ "root": r, "confirm": true })).await;
    let s = call(&k, "git.rebase", json!({ "root": r, "onto": "main" })).await;
    assert_eq!(s["stopped"], true);
    assert!(read(&d, "a.txt").contains("<<<<<<<"), "forgotten");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_in_another_encoding_is_not_taken_as_text() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let d = repo(tmp.path(), "r", &[("a.txt", "one\n")]);
    me(&k, &d).await;
    let r = root(&d);
    let put = |bytes: &[u8], msg: &str| {
        std::fs::write(d.join("a.txt"), bytes).unwrap();
        git(&d, &["commit", "-qam", msg]);
    };
    git(&d, &["switch", "-qc", "work"]);
    put(b"caf\xe9 mine\n", "mine");
    git(&d, &["switch", "-q", "main"]);
    put(b"caf\xe9 theirs\n", "theirs");
    call(&k, "git.merge", json!({ "root": r, "branch": "work" })).await;
    let c = call(&k, "git.conflicts", json!({ "root": r })).await;
    assert_eq!(c["files"][0]["binary"], true);
    call(
        &k,
        "git.resolve",
        json!({ "root": r, "path": "a.txt", "take": "theirs" }),
    )
    .await;
    assert_eq!(std::fs::read(d.join("a.txt")).unwrap(), b"caf\xe9 mine\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_is_split_during_a_rebase() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let d = repo(tmp.path(), "r", &[("a.txt", "a\n")]);
    me(&k, &d).await;
    let r = root(&d);
    let base = git(&d, &["rev-parse", "HEAD"]).trim().to_owned();
    write(&d, "x.txt", "x\n");
    write(&d, "y.txt", "y\n");
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "x and y"]);
    let both = git(&d, &["rev-parse", "HEAD"]).trim().to_owned();
    let last = commit(&d, "z.txt", "z\n", "z");

    let e = err(&k, "git.rebase.split", json!({ "root": r })).await;
    assert!(e.contains("not standing"), "{e}");
    let s = call(
        &k,
        "git.rebase",
        json!({ "root": r, "onto": base, "todo": todo(&[("edit", &both), ("pick", &last)]) }),
    )
    .await;
    assert_eq!(s["can_split"], true);
    let done = call(&k, "git.rebase.split", json!({ "root": r })).await;
    assert_eq!(done["message"], "x and y");
    for f in ["x", "y"] {
        let file = format!("{f}.txt");
        call(&k, "git.stage", json!({ "root": r, "paths": [file] })).await;
        call(
            &k,
            "git.commit",
            json!({ "root": r, "message": format!("only {f}") }),
        )
        .await;
    }
    call(&k, "git.continue", json!({ "root": r })).await;
    assert_eq!(subjects(&d, "HEAD")[..3], ["z", "only y", "only x"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn bisect_finds_the_commit_that_broke_it() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let d = repo(tmp.path(), "r", &[("n.txt", "0\n")]);
    me(&k, &d).await;
    let r = root(&d);
    let shas: Vec<String> = (1..=10)
        .map(|i| commit(&d, "n.txt", &format!("{i}\n"), &format!("n is {i}")))
        .collect();
    let e = err(
        &k,
        "git.bisect.start",
        json!({ "root": r, "good": shas[9], "bad": shas[0] }),
    )
    .await;
    assert!(e.contains("older"), "{e}");
    assert_eq!(
        call(&k, "git.state", json!({ "root": r })).await["bisect"],
        Value::Null
    );

    let mut s = call(
        &k,
        "git.bisect.start",
        json!({ "root": r, "good": shas[0] }),
    )
    .await;
    assert_eq!(s["bisect"]["from"], "main");
    assert!(s["bisect"]["left"].as_u64().unwrap() > 1);
    // Broken since 7.
    for _ in 0..6 {
        if !s["bisect"]["first_bad"].is_null() {
            break;
        }
        let n: u32 = read(&d, "n.txt").trim().parse().unwrap();
        let verdict = if n >= 7 { "bad" } else { "good" };
        s = call(
            &k,
            "git.bisect.mark",
            json!({ "root": r, "verdict": verdict }),
        )
        .await;
    }
    assert_eq!(s["bisect"]["first_bad"]["sha"], shas[6]);
    assert_eq!(s["bisect"]["first_bad"]["subject"], "n is 7");
    call(&k, "git.bisect.stop", json!({ "root": r })).await;
    assert_eq!(git(&d, &["branch", "--show-current"]).trim(), "main");

    // Everything in between skipped: the answer is a few commits.
    call(
        &k,
        "git.bisect.start",
        json!({ "root": r, "good": shas[0], "bad": shas[2] }),
    )
    .await;
    let s = call(
        &k,
        "git.bisect.mark",
        json!({ "root": r, "verdict": "skip" }),
    )
    .await;
    assert_eq!(s["bisect"]["possible"].as_array().unwrap().len(), 2);
    call(&k, "git.bisect.stop", json!({ "root": r })).await;
    err(
        &k,
        "git.bisect.mark",
        json!({ "root": r, "verdict": "good" }),
    )
    .await;
}
