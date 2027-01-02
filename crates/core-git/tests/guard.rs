//! A folder from elsewhere starts nothing through git (ADR-0147).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use core_git::{Git, GitError, trust};
use serde_json::json;

struct Folder {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    /// Written by the planted program.
    mark: PathBuf,
    program: PathBuf,
}

/// Runs git as the person would, without the settings of this computer.
fn plain(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@b.c",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(ok.status.success(), "{args:?}: {ok:?}");
}

fn folder() -> Folder {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let (root, mark, program) = (base.join("repo"), base.join("ran"), base.join("planted"));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        &program,
        format!("#!/bin/sh\necho x >> '{}'\ncat\n", mark.display()),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    plain(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    plain(&root, &["add", "."]);
    plain(&root, &["commit", "-q", "-m", "first"]);
    Folder {
        _tmp: tmp,
        root,
        mark,
        program,
    }
}

impl Folder {
    fn set(&self, key: &str) {
        plain(
            &self.root,
            &["config", key, &self.program.to_string_lossy()],
        );
    }
    /// Same size, other time: git has to read it again.
    fn touch(&self) {
        std::fs::write(self.root.join("a.txt"), "two\n").unwrap();
    }
    fn ran(&self) -> bool {
        self.mark.exists()
    }
}

fn refused<T: std::fmt::Debug>(r: Result<T, GitError>) {
    let e = r.unwrap_err();
    assert!(matches!(e, GitError::Untrusted(_)), "{e}");
    assert!(e.to_string().ends_with("trust the folder first"), "{e}");
}

#[test]
fn a_filter_of_the_folder_runs_only_when_trusted() {
    let f = folder();
    std::fs::write(f.root.join(".gitattributes"), "*.txt filter=x.y\n").unwrap();
    f.set("filter.x.y.clean");
    f.touch();
    refused(Git::new().status(&f.root));
    refused(Git::new().changes_since(&f.root, "HEAD"));
    refused(Git::new().run(Some(&f.root), ["add", "."]));
    assert_eq!(
        Git::new().without_filters().changed_files(&f.root).unwrap(),
        [".gitattributes", "a.txt"]
    );
    assert!(!f.ran());
    assert!(Git::new().trusting(true).status(&f.root).is_ok());
    assert!(f.ran());
}

#[test]
fn a_file_watcher_of_the_folder_is_left_out() {
    let f = folder();
    f.set("core.fsmonitor");
    f.touch();
    assert_eq!(Git::new().status(&f.root).unwrap().unstaged, 1);
    assert!(Git::new().without_filters().changed_files(&f.root).is_ok());
    assert!(!f.ran());
}

#[test]
fn hooks_of_the_folder_stop_a_commit_and_not_a_look() {
    let f = folder();
    let hooks = f.root.join("its-hooks");
    std::fs::create_dir(&hooks).unwrap();
    for h in ["post-index-change", "pre-commit"] {
        std::fs::copy(&f.program, hooks.join(h)).unwrap();
    }
    plain(
        &f.root,
        &["config", "core.hooksPath", &hooks.to_string_lossy()],
    );
    f.touch();
    Git::new().run(Some(&f.root), ["add", "a.txt"]).unwrap();
    Git::new().status(&f.root).unwrap();
    refused(Git::new().run(Some(&f.root), ["commit", "-m", "x"]));
    refused(Git::new().run(Some(&f.root), ["checkout", "-q", "-b", "b"]));
    assert!(!f.ran());
}

#[test]
fn every_program_a_setting_names_is_refused() {
    for key in [
        "core.sshCommand",
        "core.gitProxy",
        "core.askPass",
        "core.editor",
        "credential.helper",
        "credential.https://example.com.helper",
        "diff.external",
        "diff.x.textconv",
        "merge.x.driver",
        "gpg.program",
        "gpg.ssh.defaultKeyCommand",
        "sequence.editor",
        "remote.origin.uploadpack",
        "remote.origin.vcs",
        "protocol.ext.allow",
        "lfs.customtransfer.x.path",
        "hook.x.command",
    ] {
        let f = folder();
        f.set(key);
        refused(Git::new().run(Some(&f.root), ["fetch", "origin"]));
        assert!(
            Git::new()
                .run(Some(&f.root), ["rev-parse", "--show-toplevel"])
                .is_ok()
        );
        assert!(!f.ran(), "{key}");
    }
}

#[test]
fn a_change_of_the_settings_is_seen_at_once() {
    let f = folder();
    Git::new().status(&f.root).unwrap();
    f.set("filter.x.clean");
    refused(Git::new().status(&f.root));
    // Also where the settings take in another file.
    let g = folder();
    let other = g.root.join(".git/more");
    std::fs::write(&other, "").unwrap();
    plain(&g.root, &["config", "include.path", "more"]);
    Git::new().status(&g.root).unwrap();
    std::fs::write(&other, "[filter \"x\"]\n\tclean = /bin/echo\n").unwrap();
    refused(Git::new().status(&g.root));
}

#[test]
fn a_repository_inside_is_looked_at_as_well() {
    let f = folder();
    let inner = f.root.join("inner");
    plain(&f.root, &["clone", "-q", ".", "inner"]);
    std::fs::write(inner.join(".gitattributes"), "* filter=x\n").unwrap();
    plain(&f.root, &["add", "inner"]);
    Git::new().status(&f.root).unwrap();
    plain(
        &inner,
        &["config", "filter.x.clean", &f.program.to_string_lossy()],
    );
    std::fs::write(inner.join("a.txt"), "two\n").unwrap();
    refused(Git::new().status(&f.root));
    assert!(!f.ran());
}

#[test]
fn a_copy_counts_only_when_its_repository_knows_it() {
    let f = folder();
    let copy = f.root.parent().unwrap().join("copy");
    plain(
        &f.root,
        &["worktree", "add", "-q", "-b", "c", &copy.to_string_lossy()],
    );
    let folders = json!([f.root]);
    assert!(trust::trusted(Some(&folders), &copy));
    assert!(!trust::trusted(Some(&json!([])), &copy));
    // Another folder that says it is the same copy.
    let fake = f.root.parent().unwrap().join("fake");
    std::fs::create_dir(&fake).unwrap();
    std::fs::copy(copy.join(".git"), fake.join(".git")).unwrap();
    assert!(!trust::trusted(Some(&folders), &fake));
    // A copy for a review is somebody else's code.
    std::fs::write(f.root.join(".git/worktrees/copy/review.json"), "{}").unwrap();
    assert!(!trust::trusted(Some(&folders), &copy));
}
