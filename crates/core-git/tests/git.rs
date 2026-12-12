#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use core_git::fixture::{Fixture, commit_file};
use core_git::{Git, Start};

#[test]
fn partial_bare_clone_worktrees_status_and_drift() {
    let tmp = tempfile::tempdir().unwrap();
    let fx = Fixture::new(&tmp.path().join("fx"));
    let url = fx.create_remote("svc", &["feature/a"]).unwrap();
    let git = Git::new();
    let bare = tmp.path().join("repos/svc.git");

    git.clone_bare_partial(&url, &bare).unwrap();
    // Partial clone: a promisor remote with a blob filter, no local heads.
    let cfg = git
        .run(
            Some(&bare),
            ["config", "--get", "remote.origin.partialclonefilter"],
        )
        .unwrap();
    assert_eq!(cfg.trim(), "blob:none");
    assert!(!git.local_branch_exists(&bare, "main").unwrap());
    assert_eq!(git.default_branch(&bare).unwrap().as_deref(), Some("main"));
    assert!(git.remote_branch_exists(&bare, "feature/a").unwrap());

    let wt_main = tmp.path().join("ws/main");
    git.worktree_add(&bare, &wt_main, "main", &Start::Track)
        .unwrap();
    assert!(
        wt_main.join("README.md").exists(),
        "blobs fetched on demand"
    );
    let wt_new = tmp.path().join("ws/new");
    git.worktree_add(
        &bare,
        &wt_new,
        "feature/b",
        &Start::From("origin/main".into()),
    )
    .unwrap();

    let list = git.worktree_list(&bare).unwrap();
    assert_eq!(list.iter().filter(|e| !e.bare).count(), 2);
    assert!(
        list.iter()
            .any(|e| e.branch.as_deref() == Some("feature/b"))
    );

    let s = git.status(&wt_main).unwrap();
    assert_eq!(s.upstream.as_deref(), Some("origin/main"));
    assert!(!s.is_dirty());
    assert_eq!(git.unpushed(&wt_main).unwrap(), 0);

    // Local work: one commit, one untracked file.
    commit_file(&wt_new, "x.txt", "x", "local").unwrap();
    std::fs::write(wt_new.join("scratch.txt"), "y").unwrap();
    let s = git.status(&wt_new).unwrap();
    assert_eq!(s.untracked, 1);
    assert_eq!(git.unpushed(&wt_new).unwrap(), 1);
    assert!(
        git.worktree_remove(&bare, &wt_new, false).is_err(),
        "dirty worktree is protected"
    );

    let saved = git.stash_to_ref(&wt_new, "refs/safe/test/1").unwrap();
    assert!(saved.is_some());
    assert!(!git.status(&wt_new).unwrap().is_dirty());
    assert_eq!(git.stash_count(&wt_new).unwrap(), 0);

    // Remote moves: fast-forward a clean worktree.
    let sha = fx.push_commit("svc", "main", "b.txt", "b").unwrap();
    git.fetch(&bare).unwrap();
    assert_eq!(git.status(&wt_main).unwrap().behind, 1);
    assert!(git.fast_forward(&wt_main).unwrap());
    assert_eq!(
        git.rev_parse(&wt_main, "HEAD").unwrap().as_deref(),
        Some(sha.as_str())
    );

    // ls-remote drift.
    assert!(git.ls_remote_branch(&bare, "feature/a").unwrap().is_some());
    fx.delete_branch("svc", "feature/a").unwrap();
    assert!(git.ls_remote_branch(&bare, "feature/a").unwrap().is_none());
}
