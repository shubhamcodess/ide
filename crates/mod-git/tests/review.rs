#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The review copy of a pull request, through the kernel with real git.

mod common;

use std::path::{Path, PathBuf};

use common::{call, err, git, read, start, write};
use serde_json::{Value, json};

struct Set {
    _tmp: tempfile::TempDir,
    author: PathBuf,
    mine: PathBuf,
}

/// A server, the author's clone with pull request 7 and the person's clone.
fn set() -> Set {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let (server, author, mine) = (
        base.join("server.git"),
        base.join("author"),
        base.join("shop"),
    );
    git(&base, &["init", "--quiet", "--bare", "server.git"]);
    git(&base, &["clone", "--quiet", "server.git", "author"]);
    write(&author, ".gitignore", ".env\n*.local.yml\n");
    write(&author, "pom.xml", "<project/>\n");
    write(&author, "src/A.java", "class A {}\n");
    write(&author, "src/Old.java", "class Old {}\n");
    git(&author, &["add", "-A"]);
    git(&author, &["commit", "--quiet", "-m", "start"]);
    git(&author, &["push", "--quiet", "origin", "main"]);
    git(
        &base,
        &["clone", "--quiet", server.to_str().unwrap(), "shop"],
    );
    git(&author, &["switch", "--quiet", "-c", "feature"]);
    write(&author, "src/A.java", "class A { int n; }\n");
    write(&author, "pom.xml", "<project><x/></project>\n");
    std::fs::remove_file(author.join("src/Old.java")).unwrap();
    write(&author, "src/b/B.java", "class B {}\n");
    git(&author, &["add", "-A"]);
    git(&author, &["commit", "--quiet", "-m", "change"]);
    git(
        &author,
        &["push", "--quiet", "origin", "HEAD:refs/pull/7/head"],
    );
    Set {
        _tmp: tmp,
        author,
        mine,
    }
}

async fn opened(k: &core_kernel::Kernel, s: &Set) -> (PathBuf, Value) {
    let got = call(
        k,
        "git.fetch.pull",
        json!({ "root": s.mine, "number": 7, "base": "main" }),
    )
    .await;
    let o = call(
        k,
        "git.review.open",
        json!({ "root": s.mine, "number": 7, "remote": "origin", "base": "main",
                "head": got["head"], "from": got["from"] }),
    )
    .await;
    (PathBuf::from(o["path"].as_str().unwrap()), o)
}

async fn review(k: &core_kernel::Kernel, at: &Path) -> Value {
    call(k, "git.review.get", json!({ "root": at })).await["review"].clone()
}

fn file<'a>(r: &'a Value, path: &str) -> &'a Value {
    r["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == path)
        .unwrap_or_else(|| panic!("{path} not in {r}"))
}

async fn push_more(k: &core_kernel::Kernel, s: &Set, at: &Path, path: &str, text: &str) {
    write(&s.author, path, text);
    git(&s.author, &["add", "-A"]);
    git(&s.author, &["commit", "--quiet", "-m", "more"]);
    git(
        &s.author,
        &["push", "--quiet", "origin", "HEAD:refs/pull/7/head"],
    );
    call(
        k,
        "git.fetch.pull",
        json!({ "root": at, "number": 7, "base": "main" }),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_copy_leaves_the_persons_work_alone() {
    let s = set();
    let k = start(s._tmp.path()).await;
    write(&s.mine, "src/A.java", "class A { /* mine */ }\n");
    // A hook of the repository must not run for somebody else's code.
    write(
        &s.mine,
        ".git/hooks/post-checkout",
        "#!/bin/sh\ntouch \"$(git rev-parse --git-common-dir)/ran\"\n",
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            s.mine.join(".git/hooks/post-checkout"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let (at, o) = opened(&k, &s).await;
    assert_eq!(o["created"], true);
    assert!(at.ends_with("shop.worktrees/pr-7"), "{at:?}");
    assert!(!s.mine.join(".git/ran").exists(), "a hook ran");
    assert_eq!(read(&s.mine, "src/A.java"), "class A { /* mine */ }\n");
    assert_eq!(opened(&k, &s).await.1["created"], false);

    let r = review(&k, &at).await;
    assert_eq!(r["number"], 7);
    assert_eq!(file(&r, "src/A.java")["status"], "modified");
    assert_eq!(file(&r, "src/b/B.java")["status"], "added");
    assert_eq!(file(&r, "src/Old.java")["status"], "deleted");
    assert_eq!(file(&r, "pom.xml")["risky"], true);
    assert_eq!(file(&r, "src/A.java")["risky"], false);
    assert_eq!(r["changed"], 0);
    assert_eq!(r["home"], json!(s.mine));
    assert_eq!(review(&k, &s.mine).await, Value::Null);
    let list = call(&k, "git.worktrees", json!({ "root": s.mine })).await;
    assert_eq!(list["worktrees"][1]["review"], 7);
}

#[tokio::test(flavor = "multi_thread")]
async fn new_commits_are_offered_and_ticks_and_edits_stay() {
    let s = set();
    let k = start(s._tmp.path()).await;
    let (at, _) = opened(&k, &s).await;
    call(
        &k,
        "git.review.viewed",
        json!({ "root": at, "paths": ["src/A.java", "src/b/B.java", "src/Old.java"], "viewed": true }),
    )
    .await;
    assert_eq!(file(&review(&k, &at).await, "src/Old.java")["viewed"], true);

    push_more(&k, &s, &at, "src/b/B.java", "class B { int m; }\n").await;
    let r = review(&k, &at).await;
    assert_eq!(r["new_commits"], 1, "{r}");
    assert_eq!(r["newer_risky"], false);
    assert_eq!(read(&at, "src/b/B.java"), "class B {}\n", "never forced");

    // Text of the person's in the way of the new commit: nothing moves.
    write(&at, "src/b/B.java", "class B { /* try */ }\n");
    let e = err(&k, "git.review.update", json!({ "root": at })).await;
    assert!(e.contains("in the way"), "{e}");
    assert_eq!(read(&at, "src/b/B.java"), "class B { /* try */ }\n");

    git(&at, &["checkout", "--quiet", "--", "src/b/B.java"]);
    write(&at, "src/A.java", "class A { /* debug */ }\n");
    let moved = call(&k, "git.review.update", json!({ "root": at })).await;
    assert_eq!(moved["moved"], true);
    assert_eq!(read(&at, "src/A.java"), "class A { /* debug */ }\n");
    let r = review(&k, &at).await;
    assert_eq!(r["new_commits"], 0);
    assert_eq!(file(&r, "src/A.java")["viewed"], true);
    assert_eq!(file(&r, "src/b/B.java")["viewed"], false, "it changed");
    assert_eq!(file(&r, "src/b/B.java")["since"], true);
    assert_eq!(file(&r, "src/A.java")["since"], false);
    assert_eq!(r["changed"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_are_copied_by_choice_and_removal_keeps_what_is_own() {
    let s = set();
    let k = start(s._tmp.path()).await;
    write(&s.mine, ".env", "A=1\n");
    write(&s.mine, "src/app.local.yml", "password: x\n");
    write(&s.mine, "notes.txt", "not a setting\n");
    let (at, _) = opened(&k, &s).await;
    let q = call(&k, "git.review.settings", json!({ "root": at })).await;
    let names: Vec<&str> = q["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(names, [".env", "src/app.local.yml"]);
    assert_eq!(q["files"][0]["secret"], true);
    assert_eq!(q["files"][0]["state"], "new");
    assert!(!q.to_string().contains("A=1"), "contents are not read out");

    let c = call(
        &k,
        "git.review.copy",
        json!({ "root": at, "from": q["from"], "files": [".env", "../notes.txt", "notes.txt"] }),
    )
    .await;
    assert_eq!(c["copied"], json!([".env"]));
    assert_eq!(c["left"].as_array().unwrap().len(), 2);
    assert_eq!(review(&k, &at).await["changed"], 0);

    // What is there is never written over.
    write(&at, ".env", "A=2\n");
    let again = call(
        &k,
        "git.review.copy",
        json!({ "root": at, "from": q["from"], "files": [".env"] }),
    )
    .await;
    assert_eq!(again["copied"], json!([]));
    assert_eq!(read(&at, ".env"), "A=2\n");

    write(&at, "mine.txt", "x\n");
    let e = err(&k, "git.review.remove", json!({ "root": at })).await;
    assert!(e.contains("mine.txt"), "{e}");
    assert!(at.join(".env").exists(), "nothing was taken away");
    std::fs::remove_file(at.join("mine.txt")).unwrap();

    // An ignored file changed here is the person's own too, however it is removed.
    let e = err(
        &k,
        "git.worktree.remove",
        json!({ "root": s.mine, "path": at }),
    )
    .await;
    assert!(e.contains(".env"), "{e}");
    write(&at, ".env", "A=1\n");

    git(&at, &["commit", "--quiet", "--allow-empty", "-m", "own"]);
    let e = err(&k, "git.review.remove", json!({ "root": at })).await;
    assert!(e.contains("no branch"), "{e}");
    git(&at, &["reset", "--quiet", "--hard", "HEAD~1"]);

    call(&k, "git.review.remove", json!({ "root": at })).await;
    assert!(!at.exists());
    // The fetched commits stay: it opens again.
    assert_eq!(opened(&k, &s).await.1["created"], true);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_link_in_the_pull_request_is_never_written_through() {
    let s = set();
    let k = start(s._tmp.path()).await;
    let outside = s.mine.parent().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, s.author.join("conf")).unwrap();
    git(&s.author, &["add", "-A"]);
    git(&s.author, &["commit", "--quiet", "-m", "link"]);
    git(
        &s.author,
        &["push", "--quiet", "origin", "HEAD:refs/pull/7/head"],
    );
    write(&s.mine, "conf/app.local.yml", "a: 1\n");
    let (at, _) = opened(&k, &s).await;
    let q = call(&k, "git.review.settings", json!({ "root": at })).await;
    assert_eq!(q["files"][0]["state"], "link", "{q}");
    let c = call(
        &k,
        "git.review.copy",
        json!({ "root": at, "from": q["from"], "files": ["conf/app.local.yml"] }),
    )
    .await;
    assert_eq!(c["copied"], json!([]));
    assert!(!outside.join("app.local.yml").exists());
}
