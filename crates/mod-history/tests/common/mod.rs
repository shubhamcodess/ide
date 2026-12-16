#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
//! Shared helpers: a kernel with the git and history modules, and plain git
//! for setup.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

pub async fn start(root: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (git, mut projectors) = mod_git::GitModule::bundle();
    let (history, more) = mod_history::HistoryModule::bundle();
    projectors.extend(more);
    c.modules = vec![git, history];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}

pub async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

pub async fn err(k: &Kernel, cmd: &str, params: Value) -> String {
    match k.handle().plugins().invoke(cmd, params).await {
        Ok(v) => panic!("{cmd} should fail, got {v}"),
        Err(e) => e.to_string(),
    }
}

/// Plain git with a fixed, unsigned test identity.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Setup",
            "-c",
            "user.email=setup@example.com",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn write(dir: &Path, file: &str, text: &str) {
    let p = dir.join(file);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

pub fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

/// A repository with one commit holding `files`.
pub fn repo(base: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = base.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "core.autocrlf", "false"]);
    for (f, t) in files {
        write(&dir, f, t);
    }
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    dir
}

pub fn commit(dir: &Path, file: &str, text: &str, msg: &str) -> String {
    write(dir, file, text);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", msg]);
    git(dir, &["rev-parse", "HEAD"]).trim().to_owned()
}

pub fn root(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Saves an identity and pins it to a worktree, so the tests never depend
/// on the machine's global git config.
pub async fn me(k: &Kernel, dir: &Path) {
    call(
        k,
        "git.identity.save",
        json!({ "id": "me", "name": "Test Person", "email": "me@example.com" }),
    )
    .await;
    call(
        k,
        "git.identity.apply",
        json!({ "root": root(dir), "identity": "me" }),
    )
    .await;
}

pub fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

pub fn subjects(dir: &Path, range: &str) -> Vec<String> {
    git(dir, &["log", "--format=%s", range])
        .lines()
        .map(str::to_owned)
        .collect()
}

pub fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap()
}

/// Plain git with no identity on the command line, for reading config as the
/// repository itself has it.
pub fn git_plain(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}
