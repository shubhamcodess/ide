#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The shelf and what lies in the stashes, through the real kernel.

mod common;

use common::*;
use serde_json::{Value, json};

fn paths(v: &Value) -> Vec<String> {
    let mut l: Vec<String> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            format!(
                "{} {}",
                f["status"].as_str().unwrap(),
                f["path"].as_str().unwrap()
            )
        })
        .collect();
    l.sort();
    l
}

#[tokio::test(flavor = "multi_thread")]
async fn chosen_files_go_to_the_shelf_and_come_back() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(
        &base,
        "svc",
        &[
            ("src/A.java", &lines(20)),
            ("src/B.kt", "b\n"),
            ("gone.txt", "g\n"),
        ],
    );
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    write(
        &dir,
        "src/A.java",
        &lines(20).replace("line 2\n", "line two\n"),
    );
    write(&dir, "src/B.kt", "other\n");
    write(&dir, "new/dir/N [1].kt", "n\n");
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    // B is ticked for a commit and must stay so.
    call(&k, "git.stage", json!({ "root": r, "paths": ["src/B.kt"] })).await;
    let put = call(
        &k,
        "git.shelve",
        json!({ "root": r, "name": "half  done", "paths": ["src/A.java", "new/", "gone.txt"] }),
    )
    .await;
    assert_eq!(put["files"], 3);
    assert_eq!(read(&dir, "src/A.java"), lines(20));
    assert_eq!(read(&dir, "gone.txt"), "g\n");
    assert!(!dir.join("new").exists());
    let st = call(&k, "git.status", json!({ "root": r })).await;
    assert_eq!(st["files"].as_array().unwrap().len(), 1);
    assert_eq!(st["files"][0]["index"], "M");

    let kept = call(&k, "git.kept", json!({ "root": r })).await;
    let one = &kept["shelves"][0];
    assert_eq!(one["name"], "half done");
    assert_eq!(one["branch"], "main");
    assert_eq!(
        paths(one),
        ["A new/dir/N [1].kt", "D gone.txt", "M src/A.java"]
    );
    // It is not in the log of everything.
    let log = call(&k, "git.log", json!({ "root": r, "all": true })).await;
    assert!(!log.to_string().contains("half done"));

    // One file, over a change in another place of it that is committed since.
    write(
        &dir,
        "src/A.java",
        &lines(20).replace("line 18\n", "line eighteen\n"),
    );
    call(
        &k,
        "git.stage",
        json!({ "root": r, "paths": ["src/A.java"] }),
    )
    .await;
    call(&k, "git.commit", json!({ "root": r, "message": "more" })).await;
    let id = one["id"].clone();
    let back = call(
        &k,
        "git.unshelve",
        json!({ "root": r, "id": id, "paths": ["src/A.java"] }),
    )
    .await;
    assert_eq!(back["conflicts"], json!([]));
    let now = read(&dir, "src/A.java");
    assert!(now.contains("line two\n") && now.contains("line eighteen\n"));
    let kept = call(&k, "git.kept", json!({ "root": r })).await;
    assert_eq!(
        paths(&kept["shelves"][0]),
        ["A new/dir/N [1].kt", "D gone.txt"]
    );
    assert_eq!(kept["shelves"][1]["done"], true);

    // The rest; new files are not ticked by it.
    call(&k, "git.unshelve", json!({ "root": r, "id": id })).await;
    assert_eq!(read(&dir, "new/dir/N [1].kt"), "n\n");
    assert!(!dir.join("gone.txt").exists());
    let st = call(&k, "git.status", json!({ "root": r })).await;
    assert!(
        st["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["untracked"] == true)
    );
    let kept = call(&k, "git.kept", json!({ "root": r })).await;
    assert!(
        kept["shelves"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["done"] == true)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shelf_clashes_is_renamed_removed_and_undone() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("A.kt", "a\n"), ("B.java", "b\n")]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    let none = call(&k, "git.shelve", json!({ "root": r, "paths": ["A.kt"] })).await;
    assert_eq!(none["shelved"], false);
    write(&dir, "A.kt", "mine\n");
    let put = call(
        &k,
        "git.shelve",
        json!({ "root": r, "paths": ["A.kt"], "name": "x" }),
    )
    .await;
    // Undo brings it back at once.
    call(&k, "git.undo", json!({ "seq": put["seq"] })).await;
    assert_eq!(read(&dir, "A.kt"), "mine\n");

    let put = call(
        &k,
        "git.shelve",
        json!({ "root": r, "paths": ["A.kt"], "name": "x" }),
    )
    .await;
    let id = put["id"].clone();
    // Work that is not committed is never written over.
    write(&dir, "A.kt", "now\n");
    let no = err(&k, "git.unshelve", json!({ "root": r, "id": id })).await;
    assert!(no.contains("changed since"), "{no}");
    assert_eq!(read(&dir, "A.kt"), "now\n");
    call(&k, "git.stage", json!({ "root": r, "paths": ["A.kt"] })).await;
    call(&k, "git.commit", json!({ "root": r, "message": "theirs" })).await;
    let back = call(&k, "git.unshelve", json!({ "root": r, "id": id })).await;
    assert_eq!(back["conflicts"], json!(["A.kt"]));
    assert_eq!(back["kept"], true);
    git(&dir, &["checkout", "-q", "HEAD", "--", "A.kt"]);

    call(
        &k,
        "git.shelf.rename",
        json!({ "root": r, "id": id, "name": "better" }),
    )
    .await;
    let gone = call(&k, "git.shelf.remove", json!({ "root": r, "id": id })).await;
    let kept = call(&k, "git.kept", json!({ "root": r })).await;
    let went = kept["shelves"].as_array().unwrap();
    assert!(went.iter().all(|s| s["done"] == true));
    assert!(went.iter().any(|s| s["name"] == "better"));
    call(&k, "git.undo", json!({ "seq": gone["seq"] })).await;
    let kept = call(&k, "git.kept", json!({ "root": r })).await;
    let open = kept["shelves"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["done"] == false)
        .unwrap()
        .clone();
    assert_eq!(open["name"], "better");
    assert_eq!(open["branch"], "main");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stash_of_some_files_leaves_the_others_and_gives_back_one() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("A.kt", "a\n"), ("B.java", "b\n")]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    write(&dir, "A.kt", "a2\n");
    write(&dir, "B.java", "b2\n");
    call(&k, "git.stage", json!({ "root": r, "paths": ["B.java"] })).await;
    call(
        &k,
        "git.stash.push",
        json!({ "root": r, "paths": ["A.kt"], "message": "only a" }),
    )
    .await;
    assert_eq!(read(&dir, "A.kt"), "a\n");
    assert_eq!(read(&dir, "B.java"), "b2\n");
    let kept = call(&k, "git.kept", json!({ "root": r })).await;
    assert_eq!(kept["stashes"][0]["name"], "only a");
    assert_eq!(kept["stashes"][0]["branch"], "main");
    assert_eq!(paths(&kept["stashes"][0]), ["M A.kt"]);

    // A new file comes back as it was: not ticked.
    write(&dir, "L.kt", "l\n");
    let q = json!({ "root": r, "paths": ["L.kt"], "message": "new" });
    call(&k, "git.stash.push", q).await;
    assert!(!dir.join("L.kt").exists());
    call(&k, "git.stash.pop", json!({ "root": r })).await;
    let st = call(&k, "git.status", json!({ "root": r })).await;
    let l = st["files"].as_array().unwrap();
    assert!(
        l.iter()
            .any(|f| f["path"] == "L.kt" && f["untracked"] == true)
    );
    std::fs::remove_file(dir.join("L.kt")).unwrap();

    // Everything, with a new file, which git keeps apart.
    write(&dir, "N.kt", "n\n");
    call(
        &k,
        "git.stash.push",
        json!({ "root": r, "include_untracked": true }),
    )
    .await;
    let kept = call(&k, "git.kept", json!({ "root": r })).await;
    let top = &kept["stashes"][0];
    assert_eq!(paths(top), ["A N.kt", "M B.java"]);
    assert_eq!(top["files"][1]["untracked"], true);
    call(
        &k,
        "git.stash.apply",
        json!({ "root": r, "index": 0, "sha": top["sha"], "paths": ["N.kt"] }),
    )
    .await;
    assert_eq!(read(&dir, "N.kt"), "n\n");
    assert_eq!(read(&dir, "B.java"), "b\n");
    // Another number than the one that was looked at.
    let no = err(
        &k,
        "git.stash.drop",
        json!({ "root": r, "index": 1, "sha": top["sha"], "confirm": true }),
    )
    .await;
    assert!(no.contains("meanwhile"), "{no}");
}
