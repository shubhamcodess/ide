#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Going to another place in the history and back (U4a), through the kernel.

mod common;

use common::{call, canonical, commit, err, git, me, read, repo, root, start, subjects, write};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn reset_and_its_undo_lose_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);
    let first = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let second = commit(&dir, "a.txt", "a2\n", "Second");
    write(&dir, "b.txt", "mine\n");
    write(&dir, "new.txt", "untracked\n");

    let ask = call(
        &k,
        "git.reset",
        json!({ "root": r, "to": first, "mode": "hard" }),
    )
    .await;
    assert_eq!(ask["confirm_required"], true);
    assert_eq!(ask["will_lose"]["files"], json!(["b.txt"]));
    assert_eq!(ask["will_lose"]["commits"][0]["subject"], "Second");
    assert_eq!(read(&dir, "b.txt"), "mine\n");

    let done = call(
        &k,
        "git.reset",
        json!({ "root": r, "to": first, "mode": "hard", "confirm": true }),
    )
    .await;
    assert_eq!(
        (read(&dir, "a.txt"), read(&dir, "b.txt")),
        ("a\n".into(), "b\n".into())
    );
    assert_eq!(read(&dir, "new.txt"), "untracked\n");
    call(&k, "git.undo", json!({ "root": r, "seq": done["seq"] })).await;
    assert_eq!(
        (read(&dir, "a.txt"), read(&dir, "b.txt")),
        ("a2\n".into(), "mine\n".into())
    );

    for mode in ["soft", "mixed"] {
        let done = call(
            &k,
            "git.reset",
            json!({ "root": r, "to": first, "mode": mode }),
        )
        .await;
        assert_eq!(read(&dir, "a.txt"), "a2\n", "{mode} keeps the work");
        call(&k, "git.undo", json!({ "root": r, "seq": done["seq"] })).await;
        assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), second);
        assert_eq!(read(&dir, "b.txt"), "mine\n");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_commit_is_looked_at_and_lone_commits_are_found_again() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);
    let main = git(&dir, &["branch", "--show-current"]).trim().to_owned();
    let first = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let second = commit(&dir, "a.txt", "a2\n", "[ABC-1] Second");

    // Only this branch holds it; typed text is searched as it is; a date cuts.
    let held = call(&k, "git.containing", json!({ "root": r, "rev": second })).await;
    assert_eq!(held, json!({ "local": [main], "remote": [] }));
    let count = |q: Value| {
        let k = &k;
        async move {
            let log = call(k, "git.log", q).await;
            log["commits"].as_array().unwrap().len()
        }
    };
    assert_eq!(count(json!({ "root": r, "grep": "[abc-1]" })).await, 1);
    assert_eq!(count(json!({ "root": r, "since": "2 days ago" })).await, 2);
    assert_eq!(
        count(json!({ "root": r, "since": "2099-01-01 00:00" })).await,
        0
    );
    assert_eq!(count(json!({ "root": r, "author": "NOBODY" })).await, 0);

    call(&k, "git.checkout", json!({ "root": r, "rev": first })).await;
    let st = call(&k, "git.state", json!({ "root": r })).await;
    assert!(st["branch"].is_null());
    assert_eq!(st["previous_branch"], main.as_str());
    assert_eq!(st["detached_only"], json!([]));

    let lone = commit(&dir, "c.txt", "c\n", "Lone work");
    let ask = call(&k, "git.branch.switch", json!({ "root": r, "name": main })).await;
    assert_eq!(ask["confirm_required"], true);
    assert_eq!(ask["will_lose"]["commits"][0]["subject"], "Lone work");
    call(
        &k,
        "git.branch.switch",
        json!({ "root": r, "name": main, "confirm": true }),
    )
    .await;
    let log = call(&k, "git.reflog", json!({ "root": r })).await;
    let lost: Vec<_> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["lost"] == true)
        .map(|e| e["sha"].as_str().unwrap())
        .collect();
    assert_eq!(lost, [lone.as_str()]);
    let patch = call(&k, "git.patch", json!({ "root": r, "rev": lone })).await;
    assert!(patch["patch"].as_str().unwrap().contains("Lone work"));
}

#[tokio::test(flavor = "multi_thread")]
async fn commits_move_to_another_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);
    let main = git(&dir, &["branch", "--show-current"]).trim().to_owned();
    git(&dir, &["branch", "other"]);
    git(&dir, &["branch", "clash"]);
    let one = commit(&dir, "b.txt", "1\n", "One");
    commit(&dir, "b.txt", "2\n", "Two");
    write(&dir, "a.txt", "not committed\n");

    // To a new branch, with uncommitted work in place.
    let done = call(
        &k,
        "git.move_commits",
        json!({ "root": r, "first": one, "to": "new" }),
    )
    .await;
    assert_eq!(done["moved"], 2);
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "new");
    assert_eq!(subjects(&dir, &main).len(), 1);
    assert_eq!(read(&dir, "a.txt"), "not committed\n");
    call(&k, "git.undo", json!({ "root": r, "seq": done["seq"] })).await;
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), main);
    assert_eq!(subjects(&dir, &main).len(), 3);
    assert!(git(&dir, &["branch", "--list", "new"]).trim().is_empty());

    // To an existing one.
    let e = err(
        &k,
        "git.move_commits",
        json!({ "root": r, "first": one, "to": "other" }),
    )
    .await;
    assert!(e.contains("commit or stash"), "{e}");
    git(&dir, &["checkout", "--", "a.txt"]);
    let done = call(
        &k,
        "git.move_commits",
        json!({ "root": r, "first": one, "to": "other" }),
    )
    .await;
    assert_eq!(subjects(&dir, "other").len(), 3);
    assert_eq!(subjects(&dir, &main).len(), 1);
    call(&k, "git.undo", json!({ "root": r, "seq": done["seq"] })).await;
    assert_eq!(subjects(&dir, "other").len(), 1);
    assert_eq!(subjects(&dir, &main).len(), 3);

    // A clash changes nothing.
    git(&dir, &["switch", "-q", "clash"]);
    commit(&dir, "b.txt", "theirs\n", "Theirs");
    git(&dir, &["switch", "-q", &main]);
    let e = err(
        &k,
        "git.move_commits",
        json!({ "root": r, "first": one, "to": "clash" }),
    )
    .await;
    assert!(e.contains("nothing was changed"), "{e}");
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), main);
    assert_eq!(
        (subjects(&dir, "clash").len(), subjects(&dir, &main).len()),
        (2, 3)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn worktrees_and_tags() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    let bare = base.join("remote.git");
    git(&base, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    git(&dir, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    let w = call(
        &k,
        "git.worktree.add",
        json!({ "root": r, "branch": "feature/x" }),
    )
    .await;
    let path = w["path"].as_str().unwrap().to_owned();
    assert!(path.ends_with("feature-x"));
    let list = call(&k, "git.worktrees", json!({ "root": r })).await;
    assert_eq!(list["worktrees"][0]["main"], true);
    assert_eq!(list["worktrees"][1]["branch"], "feature/x");
    std::fs::write(format!("{path}/n.txt"), "n").unwrap();
    let e = err(
        &k,
        "git.worktree.remove",
        json!({ "root": r, "path": path }),
    )
    .await;
    assert!(e.contains("not committed"), "{e}");
    let e = err(&k, "git.worktree.remove", json!({ "root": r, "path": r })).await;
    assert!(e.contains("own folder"), "{e}");
    std::fs::remove_file(format!("{path}/n.txt")).unwrap();
    call(
        &k,
        "git.worktree.remove",
        json!({ "root": r, "path": path }),
    )
    .await;
    assert!(!std::path::Path::new(&path).exists());
    assert!(
        !git(&dir, &["branch", "--list", "feature/x"])
            .trim()
            .is_empty()
    );

    call(&k, "git.tag.create", json!({ "root": r, "name": "v1" })).await;
    call(&k, "git.push", json!({ "root": r, "tag": "v1" })).await;
    assert_eq!(git(&bare, &["tag"]).trim(), "v1");
}

#[tokio::test(flavor = "multi_thread")]
async fn protected_branches_ask_and_finished_ones_are_known() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    let settings = base.join("home").join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(
        settings.join("policy.toml"),
        "[settings.git.branch_rules]\nprotected = [\"release/*\"]\n",
    )
    .unwrap();
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);
    let main = git(&dir, &["branch", "--show-current"]).trim().to_owned();
    git(&dir, &["branch", "done"]);
    git(&dir, &["switch", "-q", "-c", "release/1"]);
    write(&dir, "a.txt", "b\n");
    call(&k, "git.stage", json!({ "root": r, "paths": ["a.txt"] })).await;
    let ask = call(&k, "git.commit", json!({ "root": r, "message": "Fix" })).await;
    assert_eq!(ask["protected"], "release/1");
    assert_eq!(subjects(&dir, "release/1").len(), 1);
    call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "Fix", "protected_ok": true }),
    )
    .await;
    assert_eq!(subjects(&dir, "release/1").len(), 2);
    let b = call(&k, "git.branches", json!({ "root": r })).await;
    assert_eq!(b["default"], main.as_str());
    let merged = |n: &str| {
        b["local"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == n)
            .unwrap()["merged"]
            .clone()
    };
    assert_eq!(
        (merged("done"), merged("release/1")),
        (json!(true), json!(false))
    );
}
