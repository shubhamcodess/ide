#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Phase 4 exit check, end to end on local repositories: a commit as the
//! wrong identity is blocked with a one-command fix; identities stay per
//! worktree; interactive rebase and conflict resolution work through
//! merge, rebase and cherry-pick.

mod common;

use common::*;
use serde_json::{Value, json};

async fn save(k: &core_kernel::Kernel, id: &str, name: &str, email: &str) {
    call(
        k,
        "git.identity.save",
        json!({ "id": id, "name": name, "email": email }),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_identity_is_blocked_with_a_one_click_fix() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "payments", &[("a.txt", "a\n")]);
    let k = start(&base).await;
    let r = root(&dir);
    save(&k, "work", "Ann Work", "ann@corp.example").await;
    save(&k, "home", "Ann", "ann@home.example").await;
    call(
        &k,
        "git.rule.save",
        json!({ "scope": "repo", "value": "payments", "identity": "work" }),
    )
    .await;
    assert!(
        err(
            &k,
            "git.rule.save",
            json!({ "scope": "planet", "value": "x", "identity": "work" })
        )
        .await
        .contains("scope")
    );
    assert!(
        err(
            &k,
            "git.rule.save",
            json!({ "scope": "repo", "value": "x", "identity": "nobody" })
        )
        .await
        .contains("no identity")
    );

    // The repository's own config says the personal address.
    git(&dir, &["config", "user.name", "Ann"]);
    git(&dir, &["config", "user.email", "ann@home.example"]);
    write(&dir, "a.txt", "changed\n");
    git(&dir, &["add", "-A"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);

    let blocked = call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "Change a" }),
    )
    .await;
    assert_eq!(blocked["blocked"], "identity_mismatch", "{blocked}");
    assert_eq!(blocked["expected"]["email"], "ann@corp.example");
    assert_eq!(blocked["actual"]["email"], "ann@home.example");
    assert_eq!(blocked["rule"]["scope"], "repo");
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD"]),
        head,
        "nothing was committed"
    );
    let check = call(&k, "git.identity.check", json!({ "root": r })).await;
    assert_eq!(check["ok"], false);

    // The fix is one command, taken as given.
    let fix = &blocked["fix"];
    call(&k, fix["command"].as_str().unwrap(), fix["params"].clone()).await;
    let done = call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "Change a" }),
    )
    .await;
    assert!(done["sha"].is_string(), "{done}");
    assert_eq!(
        git(&dir, &["log", "-1", "--format=%an <%ae>|%cn <%ce>"]).trim(),
        "Ann Work <ann@corp.example>|Ann Work <ann@corp.example>"
    );
    // Written to this worktree's own config, never the global one.
    assert_eq!(
        git_plain(&dir, &["config", "--show-scope", "--get", "user.email"]).trim(),
        "worktree\tann@corp.example"
    );
    let check = call(&k, "git.identity.check", json!({ "root": r })).await;
    assert_eq!(check["ok"], true);
    assert_eq!(check["expected"]["id"], "work");

    // Merge, rebase, cherry-pick and annotated tags are guarded too.
    git(
        &dir,
        &["config", "--worktree", "user.email", "ann@home.example"],
    );
    for (cmd, params) in [
        ("git.merge", json!({ "root": r, "branch": "HEAD" })),
        ("git.rebase", json!({ "root": r, "onto": "HEAD" })),
        ("git.cherry_pick", json!({ "root": r, "commits": ["HEAD"] })),
        (
            "git.tag.create",
            json!({ "root": r, "name": "v1", "message": "Release" }),
        ),
    ] {
        let b = call(&k, cmd, params).await;
        assert_eq!(b["blocked"], "identity_mismatch", "{cmd}: {b}");
    }
    // A pinned choice for one worktree beats the rules.
    call(
        &k,
        "git.identity.apply",
        json!({ "root": r, "identity": "home" }),
    )
    .await;
    let check = call(&k, "git.identity.check", json!({ "root": r })).await;
    assert_eq!(check["expected"]["id"], "home");
    assert_eq!(check["rule"]["scope"], "worktree");
    assert_eq!(check["by_rule"]["id"], "work", "the way back is known");
    // Following the rules again unpins it.
    call(&k, "git.identity.apply", json!({ "root": r })).await;
    let check = call(&k, "git.identity.check", json!({ "root": r })).await;
    assert_eq!(check["expected"]["id"], "work");
    assert_eq!(check["ok"], true);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn push_blocks_commits_made_as_another_identity_and_rewrites_them() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let seed = repo(&base, "seed", &[("a.txt", "a\n")]);
    let remote = base.join("remote.git");
    git(
        &base,
        &["clone", "-q", "--bare", &root(&seed), &root(&remote)],
    );
    git(
        &base,
        &["clone", "-q", &core_git::fixture::file_url(&remote), "svc"],
    );
    let dir = base.join("svc");
    let k = start(&base).await;
    let r = root(&dir);
    save(&k, "work", "Ann Work", "ann@corp.example").await;
    save(&k, "home", "Ann", "ann@home.example").await;

    call(
        &k,
        "git.identity.apply",
        json!({ "root": r, "identity": "home" }),
    )
    .await;
    call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "Oops, personal", "allow_empty": true }),
    )
    .await;
    // A teammate's commit in the same push is not the user's to change.
    git(
        &dir,
        &["commit", "-q", "--allow-empty", "-m", "Teammate fix"],
    );
    call(
        &k,
        "git.identity.apply",
        json!({ "root": r, "identity": "work" }),
    )
    .await;
    call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "Proper work", "allow_empty": true }),
    )
    .await;

    let blocked = call(&k, "git.push", json!({ "root": r })).await;
    assert_eq!(blocked["blocked"], "author_mismatch", "{blocked}");
    let commits = blocked["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["subject"], "Oops, personal");
    let fix = &blocked["fix"];
    let rewritten = call(&k, fix["command"].as_str().unwrap(), fix["params"].clone()).await;
    assert_eq!(rewritten["rewritten"], 1);
    let authors = git(&dir, &["log", "--format=%s|%ae", "-3"]);
    assert_eq!(
        authors.trim(),
        "Proper work|ann@corp.example\nTeammate fix|setup@example.com\nOops, personal|ann@corp.example"
    );
    let pushed = call(&k, "git.push", json!({ "root": r })).await;
    assert_eq!(pushed["pushed"], "main", "{pushed}");
    // The rewrite is in the ledger and can be listed.
    let ops = call(&k, "git.ops", json!({ "root": r })).await;
    assert!(
        ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["type"] == "git.history.rewritten")
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn identities_are_per_worktree_of_a_bare_store() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let seed = repo(&base, "seed", &[("a.txt", "a\n")]);
    let store = base.join("store.git");
    git(
        &base,
        &["clone", "-q", "--bare", &root(&seed), &root(&store)],
    );
    git(
        &store,
        &[
            "worktree",
            "add",
            "-q",
            &root(&base.join("wt-main")),
            "main",
        ],
    );
    git(
        &store,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            &root(&base.join("wt-feature")),
        ],
    );
    let (a, b) = (base.join("wt-main"), base.join("wt-feature"));
    let k = start(&base).await;
    save(&k, "work", "Ann Work", "ann@corp.example").await;
    save(&k, "oss", "Ann OSS", "ann@oss.example").await;
    call(
        &k,
        "git.identity.apply",
        json!({ "root": root(&a), "identity": "work" }),
    )
    .await;
    call(
        &k,
        "git.identity.apply",
        json!({ "root": root(&b), "identity": "oss" }),
    )
    .await;
    assert_eq!(
        git_plain(&a, &["config", "user.email"]).trim(),
        "ann@corp.example"
    );
    assert_eq!(
        git_plain(&b, &["config", "user.email"]).trim(),
        "ann@oss.example"
    );
    // The bare store stays bare and its shared config holds no identity.
    assert_eq!(
        git(&store, &["rev-parse", "--is-bare-repository"]).trim(),
        "true"
    );
    assert_eq!(
        git(&a, &["rev-parse", "--is-bare-repository"]).trim(),
        "false"
    );
    let shared = std::fs::read_to_string(store.join("config")).unwrap();
    assert!(!shared.contains("ann@"), "{shared}");
    assert!(shared.contains("worktreeConfig = true"));
    call(
        &k,
        "git.commit",
        json!({ "root": root(&b), "message": "OSS work", "allow_empty": true }),
    )
    .await;
    assert_eq!(
        git(&b, &["log", "-1", "--format=%ae"]).trim(),
        "ann@oss.example"
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn ssh_signing_identity_signs_commits() {
    let Ok(out) = std::process::Command::new("ssh-keygen").arg("-?").output() else {
        eprintln!("ssh-keygen not found; skipped");
        return;
    };
    let _ = out;
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let key = base.join("key");
    let ok = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    let k = start(&base).await;
    let pubkey = format!("{}.pub", root(&key));
    call(
        &k,
        "git.identity.save",
        json!({ "id": "signed", "name": "Ann", "email": "ann@corp.example", "signing_format": "ssh", "signing_key": pubkey }),
    )
    .await;
    call(
        &k,
        "git.identity.apply",
        json!({ "root": root(&dir), "identity": "signed" }),
    )
    .await;
    // This machine may route signing through its own program; use the stock one,
    // which a folder may name only when it is trusted.
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("trust.folders", json!([root(&dir)]))
        .unwrap();
    git(
        &dir,
        &["config", "--worktree", "gpg.ssh.program", "ssh-keygen"],
    );
    call(
        &k,
        "git.commit",
        json!({ "root": root(&dir), "message": "Signed", "allow_empty": true }),
    )
    .await;
    let raw = git(&dir, &["cat-file", "commit", "HEAD"]);
    assert!(raw.contains("-----BEGIN SSH SIGNATURE-----"), "{raw}");
    // Signing off for this worktree is part of the identity check.
    git(&dir, &["config", "--worktree", "commit.gpgsign", "false"]);
    let b = call(
        &k,
        "git.commit",
        json!({ "root": root(&dir), "message": "Unsigned", "allow_empty": true }),
    )
    .await;
    assert_eq!(b["blocked"], "identity_mismatch");
    k.shutdown().await.unwrap();
}

fn shas(dir: &std::path::Path) -> Vec<String> {
    git(dir, &["log", "--format=%H", "--reverse", "main~5..main"])
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn interactive_rebase_reorders_squashes_rewords_and_drops() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("base.txt", "base\n")]);
    for n in ["A", "B", "C", "D", "E"] {
        commit(&dir, &format!("{n}.txt"), n, n);
    }
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);
    let s = shas(&dir);
    let original_head = s[4].clone();

    // Leaving a commit out is refused: nothing is dropped by omission.
    let todo: Vec<Value> = vec![json!({ "action": "pick", "sha": s[0] })];
    assert!(
        err(
            &k,
            "git.rebase",
            json!({ "root": r, "onto": "main~5", "todo": todo })
        )
        .await
        .contains("missing")
    );

    let todo = json!([
        { "action": "pick", "sha": s[2] },
        { "action": "reword", "sha": s[0], "message": "A, reworded" },
        { "action": "pick", "sha": s[1] },
        { "action": "squash", "sha": s[3], "message": "B and D together" },
        { "action": "drop", "sha": s[4] },
    ]);
    let done = call(
        &k,
        "git.rebase",
        json!({ "root": r, "onto": "main~5", "todo": todo }),
    )
    .await;
    assert_eq!(done["done"], true, "{done}");
    assert_eq!(
        subjects(&dir, "-4"),
        vec!["B and D together", "A, reworded", "C", "init"]
    );
    assert!(dir.join("D.txt").exists() && !dir.join("E.txt").exists());
    let ops = call(&k, "git.ops", json!({ "root": r })).await;
    assert_eq!(ops["ops"][0]["type"], "git.rebased");
    assert!(
        ops["ops"][0]["summary"]
            .as_str()
            .unwrap()
            .contains("reordered")
    );

    // The rebase comes undone in one step.
    call(&k, "git.undo", json!({ "seq": ops["ops"][0]["seq"] })).await;
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), original_head);

    // An `edit` stops; continue finishes and records the rebase.
    let s = shas(&dir);
    let todo: Vec<Value> = s
        .iter()
        .enumerate()
        .map(|(i, sha)| json!({ "action": if i == 1 { "edit" } else { "pick" }, "sha": sha }))
        .collect();
    let stopped = call(
        &k,
        "git.rebase",
        json!({ "root": r, "onto": "main~5", "todo": todo }),
    )
    .await;
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["state"], "rebase");
    write(&dir, "B.txt", "B edited");
    call(&k, "git.stage", json!({ "root": r, "paths": ["B.txt"] })).await;
    call(&k, "git.commit", json!({ "root": r, "amend": true })).await;
    let fin = call(&k, "git.continue", json!({ "root": r })).await;
    assert_eq!(fin["done"], true, "{fin}");
    assert_eq!(read(&dir, "B.txt"), "B edited");
    assert_eq!(subjects(&dir, "-1"), vec!["E"]);
    k.shutdown().await.unwrap();
}

fn diverge(base: &std::path::Path) -> std::path::PathBuf {
    let dir = repo(base, "svc", &[("f.txt", "one\ntwo\nthree\n")]);
    git(&dir, &["checkout", "-q", "-b", "feature"]);
    commit(
        &dir,
        "f.txt",
        "one\nTWO from feature\nthree\n",
        "Feature edit",
    );
    git(&dir, &["checkout", "-q", "main"]);
    commit(&dir, "f.txt", "one\nTWO from main\nthree\n", "Main edit");
    dir
}

#[tokio::test(flavor = "multi_thread")]
async fn merge_conflict_resolved_with_text_then_continued() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = diverge(&base);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    let stopped = call(&k, "git.merge", json!({ "root": r, "branch": "feature" })).await;
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["conflicts"], json!(["f.txt"]));
    let c = call(&k, "git.conflicts", json!({ "root": r })).await;
    let f = &c["files"][0];
    assert_eq!(f["kind"], "both_modified");
    assert_eq!(f["base"], "one\ntwo\nthree\n");
    assert_eq!(f["ours"], "one\nTWO from main\nthree\n");
    assert_eq!(f["theirs"], "one\nTWO from feature\nthree\n");
    assert!(f["merged"].as_str().unwrap().contains("<<<<<<<"));
    assert!(
        err(&k, "git.continue", json!({ "root": r }))
            .await
            .contains("conflicts remain")
    );
    assert!(
        !err(&k, "git.commit", json!({ "root": r, "message": "x" }))
            .await
            .is_empty()
    );

    let res = call(
        &k,
        "git.resolve",
        json!({ "root": r, "path": "f.txt", "text": "one\nTWO from both\nthree\n" }),
    )
    .await;
    assert_eq!(res["remaining"], json!([]));
    let done = call(&k, "git.continue", json!({ "root": r })).await;
    assert_eq!(done["done"], true);
    assert_eq!(read(&dir, "f.txt"), "one\nTWO from both\nthree\n");
    let ops = call(&k, "git.ops", json!({ "root": r })).await;
    assert_eq!(ops["ops"][0]["type"], "git.merged");
    assert_eq!(ops["ops"][0]["summary"], "Merged feature into main");
    let parents = git(&dir, &["log", "-1", "--format=%P"]);
    assert_eq!(parents.split_whitespace().count(), 2);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn rebase_conflict_resolved_by_taking_a_side() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = diverge(&base);
    git(&dir, &["checkout", "-q", "feature"]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);
    let before = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();

    let stopped = call(&k, "git.rebase", json!({ "root": r, "onto": "main" })).await;
    assert_eq!(stopped["state"], "rebase");
    let st = call(&k, "git.state", json!({ "root": r })).await;
    assert_eq!(st["conflicts"], json!(["f.txt"]));
    // During a rebase "theirs" is the commit being replayed.
    call(
        &k,
        "git.resolve",
        json!({ "root": r, "path": "f.txt", "take": "theirs" }),
    )
    .await;
    let done = call(&k, "git.continue", json!({ "root": r })).await;
    assert_eq!(done["done"], true, "{done}");
    assert_eq!(read(&dir, "f.txt"), "one\nTWO from feature\nthree\n");
    assert_eq!(subjects(&dir, "-2"), vec!["Feature edit", "Main edit"]);
    let ops = call(&k, "git.ops", json!({ "root": r })).await;
    assert_eq!(ops["ops"][0]["before"], before.as_str());
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn cherry_pick_skip_revert_and_abort_with_confirm() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = diverge(&base);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);
    let head = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();

    // Cherry-pick conflicts, then is skipped: nothing changes.
    let stopped = call(
        &k,
        "git.cherry_pick",
        json!({ "root": r, "commits": ["feature"] }),
    )
    .await;
    assert_eq!(stopped["state"], "cherry-pick");
    let skipped = call(&k, "git.skip", json!({ "root": r })).await;
    assert_eq!(skipped["changed"], false, "{skipped}");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), head);

    // A merge stopped on a conflict: abort shows what goes, then aborts.
    call(&k, "git.merge", json!({ "root": r, "branch": "feature" })).await;
    call(
        &k,
        "git.resolve",
        json!({ "root": r, "path": "f.txt", "take": "ours" }),
    )
    .await;
    let ask = call(&k, "git.abort", json!({ "root": r })).await;
    assert_eq!(ask["confirm_required"], true);
    assert_eq!(ask["operation"], "merge");
    let ab = call(&k, "git.abort", json!({ "root": r, "confirm": true })).await;
    assert_eq!(ab["aborted"], "merge");
    assert_eq!(
        call(&k, "git.state", json!({ "root": r })).await["state"],
        Value::Null
    );
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), head);

    // Revert records an undoable operation.
    let rv = call(&k, "git.revert", json!({ "root": r, "commits": ["HEAD"] })).await;
    assert_eq!(rv["done"], true);
    assert_eq!(read(&dir, "f.txt"), "one\ntwo\nthree\n");
    call(&k, "git.undo", json!({ "seq": rv["seq"] })).await;
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), head);
    assert!(
        err(&k, "git.continue", json!({ "root": r }))
            .await
            .contains("no merge")
    );
    k.shutdown().await.unwrap();
}
