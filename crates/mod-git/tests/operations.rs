#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Git operations through the real kernel and plugin host: staging parts of
//! files, commit and undo, branches, tags, stash, remotes and the views.

mod common;

use common::*;
use serde_json::json;
use std::path::Path;

#[tokio::test(flavor = "multi_thread")]
async fn stage_hunks_and_lines_commit_and_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("f.txt", &lines(20))]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    // Two separate changes: two hunks.
    let changed = lines(20)
        .replace("line 2\n", "line two\n")
        .replace("line 18\n", "line eighteen\n");
    write(&dir, "f.txt", &changed);
    let d = call(&k, "git.diff", json!({ "root": r, "path": "f.txt" })).await;
    let hunks = d["files"][0]["hunks"].as_array().unwrap();
    assert_eq!(hunks.len(), 2);
    let st = call(&k, "git.status", json!({ "root": r })).await;
    assert_eq!(st["unstaged"], 1);
    assert_eq!(st["staged"], 0);

    // Stage only the second hunk.
    call(
        &k,
        "git.stage",
        json!({ "root": r, "path": "f.txt", "hunks": [1] }),
    )
    .await;
    let index = git(&dir, &["show", ":f.txt"]);
    assert!(index.contains("line eighteen") && index.contains("line 2\n"));
    let staged = call(
        &k,
        "git.diff",
        json!({ "root": r, "path": "f.txt", "staged": true }),
    )
    .await;
    assert_eq!(staged["files"][0]["hunks"].as_array().unwrap().len(), 1);

    // Unstage it again, one line at a time: the removed line first.
    let h = &staged["files"][0]["hunks"][0]["lines"];
    let minus = h
        .as_array()
        .unwrap()
        .iter()
        .position(|l| l["kind"] == "-")
        .unwrap();
    call(
        &k,
        "git.unstage",
        json!({ "root": r, "path": "f.txt", "lines": [{ "hunk": 0, "line": minus }] }),
    )
    .await;
    let index = git(&dir, &["show", ":f.txt"]);
    assert!(index.contains("line 18\n") && index.contains("line eighteen\n"));
    call(&k, "git.unstage", json!({ "root": r, "paths": ["f.txt"] })).await;
    assert_eq!(git(&dir, &["show", ":f.txt"]), lines(20));

    // Stage just the added line of the first hunk.
    let d = call(&k, "git.diff", json!({ "root": r, "path": "f.txt" })).await;
    let first = d["files"][0]["hunks"][0]["lines"].as_array().unwrap();
    let plus = first.iter().position(|l| l["kind"] == "+").unwrap();
    call(
        &k,
        "git.stage",
        json!({ "root": r, "path": "f.txt", "lines": [{ "hunk": 0, "line": plus }] }),
    )
    .await;
    let index = git(&dir, &["show", ":f.txt"]);
    assert!(index.contains("line 2\nline two\n"), "{index}");

    // Discarding asks first, then can be undone from the ledger.
    call(&k, "git.unstage", json!({ "root": r })).await;
    let ask = call(
        &k,
        "git.discard",
        json!({ "root": r, "path": "f.txt", "hunks": [0] }),
    )
    .await;
    assert_eq!(ask["confirm_required"], true);
    assert_eq!(read(&dir, "f.txt"), changed);
    let done = call(
        &k,
        "git.discard",
        json!({ "root": r, "path": "f.txt", "hunks": [0], "confirm": true }),
    )
    .await;
    let discard_seq = done["seq"].as_u64().unwrap();
    assert!(read(&dir, "f.txt").contains("line 2\n"));
    assert!(read(&dir, "f.txt").contains("line eighteen"));
    call(&k, "git.undo", json!({ "seq": discard_seq })).await;
    assert_eq!(read(&dir, "f.txt"), changed);
    assert!(
        err(&k, "git.undo", json!({ "seq": discard_seq }))
            .await
            .contains("already undone")
    );

    // Commit, then undo the commit: the changes come back staged.
    let before = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    call(&k, "git.stage", json!({ "root": r, "paths": ["f.txt"] })).await;
    let c = call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "Rename two lines" }),
    )
    .await;
    assert_eq!(
        git(&dir, &["log", "-1", "--format=%an <%ae>"]).trim(),
        "Test Person <me@example.com>"
    );
    assert!(
        err(&k, "git.commit", json!({ "root": r, "message": "  " }))
            .await
            .contains("message")
    );
    let ops = call(&k, "git.ops", json!({ "root": r })).await;
    assert_eq!(ops["ops"][0]["type"], "git.committed");
    call(&k, "git.undo", json!({ "seq": c["seq"] })).await;
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), before);
    assert_eq!(git(&dir, &["show", ":f.txt"]), changed);

    // Amend asks first only when the commit is already on a remote.
    call(&k, "git.commit", json!({ "root": r, "message": "First" })).await;
    let a = call(
        &k,
        "git.commit",
        json!({ "root": r, "amend": true, "message": "First, amended" }),
    )
    .await;
    assert!(a.get("confirm_required").is_none());
    assert_eq!(subjects(&dir, "-1"), vec!["First, amended"]);

    // A new file, staged one line at a time.
    write(&dir, "new.txt", "a\nb\nc\n");
    let d = call(&k, "git.diff", json!({ "root": r, "path": "new.txt" })).await;
    assert_eq!(d["files"][0]["status"], "added");
    call(
        &k,
        "git.stage",
        json!({ "root": r, "path": "new.txt", "lines": [{ "hunk": 0, "line": 0 }, { "hunk": 0, "line": 2 }] }),
    )
    .await;
    assert_eq!(git(&dir, &["show", ":new.txt"]), "a\nc\n");

    // Untracked files are discarded too, after confirming, and come back.
    write(&dir, "scratch.log", "temp\n");
    let ask = call(
        &k,
        "git.discard",
        json!({ "root": r, "paths": ["scratch.log"] }),
    )
    .await;
    assert_eq!(ask["will_lose"][0]["untracked"], true);
    let d = call(
        &k,
        "git.discard",
        json!({ "root": r, "paths": ["scratch.log"], "confirm": true }),
    )
    .await;
    assert!(!dir.join("scratch.log").exists());
    call(&k, "git.undo", json!({ "seq": d["seq"] })).await;
    assert_eq!(read(&dir, "scratch.log"), "temp\n");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn branches_tags_and_stash_with_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    let created = call(
        &k,
        "git.branch.create",
        json!({ "root": r, "name": "feature/x" }),
    )
    .await;
    assert!(
        err(
            &k,
            "git.branch.create",
            json!({ "root": r, "name": "-bad" })
        )
        .await
        .contains("valid")
    );
    // Switching keeps work that the other branch does not touch, and refuses the rest.
    write(&dir, "new.txt", "mine\n");
    let on = call(
        &k,
        "git.branch.switch",
        json!({ "root": r, "name": "feature/x" }),
    )
    .await;
    assert_eq!(on["branch"], "feature/x", "{on}");
    assert!(dir.join("new.txt").exists());
    std::fs::remove_file(dir.join("new.txt")).unwrap();
    assert!(
        err(
            &k,
            "git.branch.switch",
            json!({ "root": r, "name": "nowhere/z" })
        )
        .await
        .contains("no branch")
    );
    call(
        &k,
        "git.branch.switch",
        json!({ "root": r, "name": on["from"] }),
    )
    .await;
    call(
        &k,
        "git.branch.rename",
        json!({ "root": r, "name": "feature/x", "to": "feature/y" }),
    )
    .await;
    let b = call(&k, "git.branches", json!({ "root": r })).await;
    let names: Vec<&str> = b["local"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect();
    assert!(names.contains(&"feature/y") && !names.contains(&"feature/x"));
    assert!(
        b["local"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["current"] == true && x["name"] == "main")
    );
    // Creating can be undone while the branch has not moved.
    let undo_created = err(&k, "git.undo", json!({ "seq": created["seq"] })).await;
    assert!(
        undo_created.contains("moved") || undo_created.contains("feature/x"),
        "{undo_created}"
    );

    // A branch with its own commit: deleting shows what is lost.
    git(&dir, &["checkout", "-q", "feature/y"]);
    let only = commit(&dir, "b.txt", "b\n", "Only on feature");
    git(&dir, &["checkout", "-q", "main"]);
    let ask = call(
        &k,
        "git.branch.delete",
        json!({ "root": r, "name": "feature/y" }),
    )
    .await;
    assert_eq!(ask["confirm_required"], true);
    assert_eq!(ask["will_lose"]["commits"][0]["sha"], only.as_str());
    let del = call(
        &k,
        "git.branch.delete",
        json!({ "root": r, "name": "feature/y", "confirm": true }),
    )
    .await;
    assert!(
        git(&dir, &["branch", "--list", "feature/y"])
            .trim()
            .is_empty()
    );
    call(&k, "git.undo", json!({ "seq": del["seq"] })).await;
    assert_eq!(git(&dir, &["rev-parse", "feature/y"]).trim(), only);
    assert!(
        err(
            &k,
            "git.branch.delete",
            json!({ "root": r, "name": "main" })
        )
        .await
        .contains("checked out")
    );

    // Tags: lightweight and annotated, delete and restore.
    call(&k, "git.tag.create", json!({ "root": r, "name": "v1" })).await;
    call(
        &k,
        "git.tag.create",
        json!({ "root": r, "name": "v1.1", "message": "Release 1.1" }),
    )
    .await;
    let tags = call(&k, "git.tags", json!({ "root": r })).await;
    let t11 = tags["tags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "v1.1")
        .unwrap()
        .clone();
    assert_eq!(t11["annotated"], true);
    let d = call(&k, "git.tag.delete", json!({ "root": r, "name": "v1.1" })).await;
    call(&k, "git.undo", json!({ "seq": d["seq"] })).await;
    assert_eq!(git(&dir, &["cat-file", "-t", "v1.1"]).trim(), "tag");

    // Stash: push, drop asks first, undo brings it back, pop restores.
    write(&dir, "a.txt", "changed\n");
    write(&dir, "u.txt", "untracked\n");
    let s = call(
        &k,
        "git.stash.push",
        json!({ "root": r, "message": "wip", "include_untracked": true }),
    )
    .await;
    assert_eq!(s["stashed"], true);
    assert_eq!(read(&dir, "a.txt"), "a\n");
    assert!(!dir.join("u.txt").exists());
    let list = call(&k, "git.stashes", json!({ "root": r })).await;
    assert!(
        list["stashes"][0]["message"]
            .as_str()
            .unwrap()
            .contains("wip")
    );
    let ask = call(&k, "git.stash.drop", json!({ "root": r, "index": 0 })).await;
    assert_eq!(ask["confirm_required"], true);
    let dropped = call(
        &k,
        "git.stash.drop",
        json!({ "root": r, "index": 0, "confirm": true }),
    )
    .await;
    assert_eq!(
        call(&k, "git.stashes", json!({ "root": r })).await["stashes"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    call(&k, "git.undo", json!({ "seq": dropped["seq"] })).await;
    call(&k, "git.stash.pop", json!({ "root": r, "index": 0 })).await;
    assert_eq!(read(&dir, "a.txt"), "changed\n");
    assert_eq!(read(&dir, "u.txt"), "untracked\n");
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "Keep"]);
    let nothing = call(&k, "git.stash.push", json!({ "root": r })).await;
    assert_eq!(nothing["stashed"], false);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn push_pull_and_force_with_lease() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let seed = repo(&base, "seed", &[("a.txt", "a\n")]);
    let remote = base.join("remote.git");
    git(
        &base,
        &["clone", "-q", "--bare", &root(&seed), &root(&remote)],
    );
    let url = core_git::fixture::file_url(&remote);
    git(&base, &["clone", "-q", &url, "one"]);
    git(&base, &["clone", "-q", &url, "two"]);
    let (one, two) = (base.join("one"), base.join("two"));
    let k = start(&base).await;
    me(&k, &one).await;
    call(
        &k,
        "git.identity.apply",
        json!({ "root": root(&two), "identity": "me" }),
    )
    .await;

    // A new branch is pushed with its upstream set.
    git(&one, &["checkout", "-q", "-b", "feature"]);
    call(
        &k,
        "git.commit",
        json!({ "root": root(&one), "message": "Feature work", "allow_empty": true }),
    )
    .await;
    let p = call(&k, "git.push", json!({ "root": root(&one) })).await;
    assert_eq!(p["pushed"], "feature");
    assert_eq!(
        git(&one, &["rev-parse", "--abbrev-ref", "@{u}"]).trim(),
        "origin/feature"
    );
    // Pushing again sends nothing and records nothing.
    let ops_before = call(&k, "git.ops", json!({ "root": root(&one) })).await["ops"]
        .as_array()
        .unwrap()
        .len();
    let again = call(&k, "git.push", json!({ "root": root(&one) })).await;
    assert_eq!(again["up_to_date"], true);
    let again = call(&k, "git.push", json!({ "root": root(&one), "force": true })).await;
    assert_eq!(again["up_to_date"], true);
    let ops_after = call(&k, "git.ops", json!({ "root": root(&one) })).await["ops"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(ops_before, ops_after);

    // The other clone pushes to main; the first pulls fast-forward.
    write(&two, "a.txt", "from two\n");
    call(&k, "git.stage", json!({ "root": root(&two) })).await;
    call(
        &k,
        "git.commit",
        json!({ "root": root(&two), "message": "From two" }),
    )
    .await;
    call(&k, "git.push", json!({ "root": root(&two) })).await;
    git(&one, &["checkout", "-q", "main"]);
    let f = call(&k, "git.fetch", json!({ "root": root(&one) })).await;
    assert!(f["updated"].as_u64().unwrap() >= 1);
    let pulled = call(&k, "git.pull", json!({ "root": root(&one), "mode": "ff" })).await;
    assert_eq!(pulled["changed"], true);
    assert_eq!(read(&one, "a.txt"), "from two\n");

    // Diverge: a plain push is rejected; force asks and names what goes.
    call(
        &k,
        "git.commit",
        json!({ "root": root(&two), "message": "Remote only", "allow_empty": true }),
    )
    .await;
    call(&k, "git.push", json!({ "root": root(&two) })).await;
    call(&k, "git.fetch", json!({ "root": root(&one) })).await;
    call(
        &k,
        "git.commit",
        json!({ "root": root(&one), "message": "Local only", "allow_empty": true }),
    )
    .await;
    let rej = call(&k, "git.push", json!({ "root": root(&one) })).await;
    assert_eq!(rej["rejected"], true);
    let ask = call(&k, "git.push", json!({ "root": root(&one), "force": true })).await;
    assert_eq!(ask["confirm_required"], true);
    assert_eq!(
        ask["will_lose"]["remote_commits"][0]["subject"],
        "Remote only"
    );
    // The remote moves again after the last fetch: the lease protects it.
    call(
        &k,
        "git.commit",
        json!({ "root": root(&two), "message": "Remote again", "allow_empty": true }),
    )
    .await;
    call(&k, "git.push", json!({ "root": root(&two) })).await;
    let stale = call(
        &k,
        "git.push",
        json!({ "root": root(&one), "force": true, "confirm": true }),
    )
    .await;
    assert_eq!(stale["rejected"], true, "{stale}");
    call(&k, "git.fetch", json!({ "root": root(&one) })).await;
    let forced = call(
        &k,
        "git.push",
        json!({ "root": root(&one), "force": true, "confirm": true }),
    )
    .await;
    assert_eq!(forced["forced"], true);
    assert_eq!(
        git(&remote, &["log", "-1", "--format=%s", "main"]).trim(),
        "Local only"
    );

    // Pull with rebase on a diverged branch.
    call(
        &k,
        "git.commit",
        json!({ "root": root(&two), "message": "Two again", "allow_empty": true }),
    )
    .await;
    let ask = call(&k, "git.push", json!({ "root": root(&two) })).await;
    assert_eq!(ask["rejected"], true);
    let rb = call(
        &k,
        "git.pull",
        json!({ "root": root(&two), "mode": "rebase" }),
    )
    .await;
    assert_eq!(rb["changed"], true);
    let after = subjects(&two, "-5");
    assert_eq!(after[0], "Two again");
    assert!(after.contains(&"Local only".to_owned()), "{after:?}");
    let ops = call(&k, "git.ops", json!({ "root": root(&one) })).await;
    let kinds: Vec<&str> = ops["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|o| o["type"].as_str())
        .collect();
    assert!(
        kinds.contains(&"git.pushed")
            && kinds.contains(&"git.pulled")
            && kinds.contains(&"git.fetched")
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_branch_that_is_not_checked_out_is_pulled_and_pushed() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let seed = repo(&base, "seed", &[("a.txt", "a\n")]);
    let remote = base.join("remote.git");
    git(
        &base,
        &["clone", "-q", "--bare", &root(&seed), &root(&remote)],
    );
    let url = core_git::fixture::file_url(&remote);
    git(&base, &["clone", "-q", &url, "one"]);
    git(&base, &["clone", "-q", &url, "two"]);
    let (one, two) = (base.join("one"), base.join("two"));
    let k = start(&base).await;
    me(&k, &one).await;
    let commit = |at: &std::path::Path, text: &str| {
        git(at, &["commit", "-q", "--allow-empty", "-m", text]);
        git(at, &["rev-parse", "HEAD"]).trim().to_owned()
    };
    let r = root(&one);
    git(&one, &["checkout", "-q", "-b", "work"]);

    // The server goes on with main while one is on another branch.
    let newer = commit(&two, "From two");
    git(&two, &["push", "-q"]);
    write(&one, "a.txt", "mine, not saved in Git\n");
    let got = call(&k, "git.pull", json!({ "root": r, "branch": "main" })).await;
    assert_eq!(
        (&got["changed"], &got["commits"]),
        (&json!(true), &json!(1))
    );
    assert_eq!(git(&one, &["rev-parse", "main"]).trim(), newer);
    assert_eq!(git(&one, &["branch", "--show-current"]).trim(), "work");
    assert!(git(&one, &["status", "--short"]).contains("a.txt"));
    git(&one, &["checkout", "-q", "--", "a.txt"]);

    // Its own commit is pushed from the other branch; nothing of that goes along.
    git(&one, &["checkout", "-q", "main"]);
    let mine = commit(&one, "Mine on main");
    git(&one, &["checkout", "-q", "work"]);
    commit(&one, "Mine on work");
    let sent = call(&k, "git.push", json!({ "root": r, "branch": "main" })).await;
    assert_eq!(
        (&sent["pushed"], &sent["sha"]),
        (&json!("main"), &json!(mine))
    );
    assert_eq!(git(&remote, &["rev-parse", "main"]).trim(), mine);
    assert!(
        git(&remote, &["branch", "--list", "work"])
            .trim()
            .is_empty()
    );

    // Both went on: nothing is moved, and it says so.
    git(&two, &["pull", "-q"]);
    commit(&two, "Two again");
    git(&two, &["push", "-q"]);
    git(&one, &["checkout", "-q", "main"]);
    let kept = commit(&one, "One again");
    git(&one, &["checkout", "-q", "work"]);
    let why = err(&k, "git.pull", json!({ "root": r, "branch": "main" })).await;
    assert!(why.contains("commits of its own"), "{why}");
    assert_eq!(git(&one, &["rev-parse", "main"]).trim(), kept);
}

#[tokio::test(flavor = "multi_thread")]
async fn how_a_branch_stands_with_the_server() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let seed = repo(&base, "seed", &[("a.txt", "a\n")]);
    let remote = base.join("remote.git");
    git(
        &base,
        &["clone", "-q", "--bare", &root(&seed), &root(&remote)],
    );
    let url = core_git::fixture::file_url(&remote);
    git(&base, &["clone", "-q", &url, "one"]);
    git(&base, &["clone", "-q", &url, "two"]);
    let (one, two) = (base.join("one"), base.join("two"));
    let k = start(&base).await;
    me(&k, &one).await;
    let at = |d: &std::path::Path| json!({ "root": root(d) });
    assert_eq!(call(&k, "git.status", at(&seed)).await["remote"], false);
    assert_eq!(call(&k, "git.status", at(&one)).await["remote"], true);

    // Somebody else goes on; a quiet look sees it and leaves no trace.
    commit(&two, "a.txt", "two\n", "From two");
    git(&two, &["push", "-q"]);
    git(&two, &["push", "-q", "origin", "HEAD:refs/heads/old"]);
    assert_eq!(call(&k, "git.status", at(&one)).await["behind"], 0);
    let quiet = json!({ "root": root(&one), "quiet": true });
    assert_eq!(call(&k, "git.fetch", quiet.clone()).await["updated"], 2);
    let st = call(&k, "git.status", at(&one)).await;
    assert_eq!(
        (st["behind"].clone(), st["ahead"].clone()),
        (json!(1), json!(0))
    );
    let ops = call(&k, "git.ops", at(&one)).await;
    assert!(ops["ops"].as_array().unwrap().is_empty(), "{ops}");
    // It takes nothing away either; asked aloud, what is gone goes here too.
    git(&two, &["push", "-q", "origin", "--delete", "old"]);
    assert_eq!(call(&k, "git.fetch", quiet).await["updated"], 0);
    assert_eq!(call(&k, "git.fetch", at(&one)).await["updated"], 1);

    // A narrow clone knows one branch; all of them come when they are asked for,
    // and a server that is gone does not stand in the way.
    git(&base, &["clone", "-q", "--single-branch", &url, "narrow"]);
    git(&two, &["push", "-q", "origin", "HEAD:refs/heads/team/far"]);
    let narrow = base.join("narrow");
    git(
        &narrow,
        &["remote", "add", "fork", "file:///nowhere/at/all.git"],
    );
    let got = call(
        &k,
        "git.fetch",
        json!({ "root": root(&narrow), "all": true }),
    )
    .await;
    assert_eq!(got["missed"], json!(["fork"]));
    let all = call(&k, "git.branches", at(&narrow)).await;
    assert!(
        all["remote"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["name"] == "origin/team/far"),
        "{all}"
    );

    // A folder nobody trusts yet may name a program: not run by the app itself.
    git(&one, &["config", "core.sshCommand", "never-run-this"]);
    let said = err(
        &k,
        "git.fetch",
        json!({ "root": root(&one), "quiet": true }),
    )
    .await;
    assert!(said.contains("trust the folder first"), "{said}");
    git(&one, &["config", "--unset", "core.sshCommand"]);

    // Pulled, taken back and gone another way: their commit is not ours.
    git(&one, &["pull", "-q"]);
    git(&one, &["reset", "-q", "--hard", "HEAD~1"]);
    commit(&one, "b.txt", "b\n", "Mine");
    let st = call(&k, "git.status", at(&one)).await;
    assert_eq!(
        (st["ahead"].clone(), st["behind"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(st["rewritten"], false);

    // A pushed commit that was changed here is.
    git(&one, &["pull", "-q", "--rebase"]);
    git(&one, &["push", "-q"]);
    git(&one, &["commit", "-q", "--amend", "-m", "Mine, better"]);
    let st = call(&k, "git.status", at(&one)).await;
    assert_eq!(
        (st["ahead"].clone(), st["behind"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(st["rewritten"], true);
    assert_eq!(st["gone"], false);

    // Its branch was removed on the server, as after a merge.
    git(&one, &["checkout", "-q", "-b", "done"]);
    git(&one, &["push", "-q", "-u", "origin", "done"]);
    git(&one, &["push", "-q", "origin", "--delete", "done"]);
    assert_eq!(call(&k, "git.status", at(&one)).await["gone"], true);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn views_log_show_blame_and_worktree_diff() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "one\n")]);
    commit(&dir, "a.txt", "one\ntwo\n", "Add two");
    git(&dir, &["checkout", "-q", "-b", "side", "HEAD~1"]);
    commit(&dir, "b.txt", "b\n", "Side file");
    git(&dir, &["checkout", "-q", "main"]);
    git(
        &dir,
        &["merge", "-q", "--no-ff", "-m", "Merge side", "side"],
    );
    let k = start(&base).await;
    let r = root(&dir);

    let log = call(&k, "git.log", json!({ "root": r, "limit": 10 })).await;
    let commits = log["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 4);
    assert_eq!(commits[0]["subject"], "Merge side");
    assert_eq!(commits[0]["parents"].as_array().unwrap().len(), 2);
    assert_eq!(commits[0]["parent_cols"], json!([0, 1]));
    let filtered = call(&k, "git.log", json!({ "root": r, "path": "b.txt" })).await;
    assert_eq!(filtered["commits"].as_array().unwrap().len(), 1);
    assert!(
        err(
            &k,
            "git.log",
            json!({ "root": r, "rev": "--output=/tmp/x" })
        )
        .await
        .contains("invalid")
    );

    let show = call(&k, "git.show", json!({ "root": r, "rev": "HEAD~1" })).await;
    assert!(show["files"].as_array().is_some());
    let first = call(&k, "git.show", json!({ "root": r, "rev": "main~2" })).await;
    assert_eq!(first["files"][0]["status"], "added");

    // A file at a revision, to compare with the working copy.
    let head = call(&k, "git.file", json!({ "root": r, "path": "a.txt" })).await;
    assert_eq!(head["text"], "one\ntwo\n");
    let older = call(
        &k,
        "git.file",
        json!({ "root": r, "path": "a.txt", "rev": "HEAD~2" }),
    )
    .await;
    assert_eq!(older["text"], "one\n");
    // From a folder inside the worktree, paths are that folder's.
    std::fs::create_dir_all(Path::new(&r).join("sub")).unwrap();
    let above = call(
        &k,
        "git.file",
        json!({ "root": Path::new(&r).join("sub"), "path": "a.txt" }),
    )
    .await;
    assert_eq!(above["exists"], false, "{above}");
    assert_eq!(above["repo"]["path"], "sub/a.txt", "{above}");
    let missing = call(&k, "git.file", json!({ "root": r, "path": "nope.txt" })).await;
    assert_eq!(missing["exists"], false);
    assert!(
        err(&k, "git.file", json!({ "root": r, "path": "../x" }))
            .await
            .contains("invalid")
    );

    let blame = call(&k, "git.blame", json!({ "root": r, "path": "a.txt" })).await;
    let lines = blame["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    let sha2 = lines[1]["sha"].as_str().unwrap();
    assert_eq!(blame["commits"][sha2]["summary"], "Add two");

    // Two worktrees of one repository, compared with uncommitted changes.
    let wt = base.join("svc-side");
    git(&dir, &["worktree", "add", "-q", &root(&wt), "side"]);
    write(&wt, "b.txt", "b changed\n");
    let d = call(
        &k,
        "git.diff",
        json!({ "root": r, "other_root": root(&wt) }),
    )
    .await;
    let paths: Vec<&str> = d["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["path"].as_str())
        .collect();
    assert!(
        paths.contains(&"a.txt") && paths.contains(&"b.txt"),
        "{paths:?}"
    );
    let other = repo(&base, "other", &[("x", "x")]);
    assert!(
        err(
            &k,
            "git.diff",
            json!({ "root": r, "other_root": root(&other) })
        )
        .await
        .contains("different")
    );

    // Range diff and the status of a clean tree.
    let d = call(
        &k,
        "git.diff",
        json!({ "root": r, "from": "side", "to": "main", "merge_base": true }),
    )
    .await;
    assert_eq!(d["files"][0]["path"], "a.txt");
    let st = call(&k, "git.status", json!({ "root": r })).await;
    assert_eq!(st["branch"], "main");
    assert_eq!(st["files"].as_array().unwrap().len(), 0);
    assert!(
        err(&k, "git.status", json!({ "root": root(&base) }))
            .await
            .contains("not inside")
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn submodules_listed_and_updated() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let lib = repo(&base, "lib", &[("l.txt", "l\n")]);
    let dir = repo(&base, "app", &[("a.txt", "a\n")]);
    git(
        &dir,
        &[
            "submodule",
            "add",
            "-q",
            &core_git::fixture::file_url(&lib),
            "libs/lib",
        ],
    );
    git(&dir, &["commit", "-q", "-m", "Add lib"]);
    let k = start(&base).await;
    let s = call(&k, "git.submodules", json!({ "root": root(&dir) })).await;
    assert_eq!(s["submodules"][0]["path"], "libs/lib");
    assert_eq!(s["submodules"][0]["state"], "current");
    assert!(
        s["submodules"][0]["url"]
            .as_str()
            .unwrap()
            .starts_with("file://")
    );
    // Already checked out: update needs no clone.
    let u = call(&k, "git.submodule.update", json!({ "root": root(&dir) })).await;
    assert_eq!(u["submodules"][0]["state"], "current");
    k.shutdown().await.unwrap();
}
