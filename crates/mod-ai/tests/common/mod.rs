#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
//! Shared helpers: a kernel with the git, editor and AI modules, the fake
//! Copilot/ACP server wired in through settings, and plain git for setup.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

pub const SERVER: &str = env!("CARGO_BIN_EXE_ai-test-server");

pub fn canonical(p: &Path) -> PathBuf {
    PathBuf::from(core_lsp::strip_verbatim(
        &std::fs::canonicalize(p).unwrap().to_string_lossy(),
    ))
}

pub fn toml_str(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

/// Writes the org policy: the fake server as Copilot and as agent `test`,
/// plus `extra` TOML at the top (for example locks).
pub fn policy(base: &Path, delay_ms: u64, extra: &str) -> PathBuf {
    let dir = base.join("home").join("settings");
    std::fs::create_dir_all(&dir).unwrap();
    let log = base.join("server.log");
    let text = format!(
        r#"{extra}

[settings.ai.copilot]
command = [{server}]
env = {{ AI_TEST_LOG = {log}, AI_TEST_DELAY_MS = "{delay_ms}" }}

[settings.ai.agents.test]
command = [{server}, "acp"]
env = {{ AI_TEST_LOG = {log} }}
"#,
        server = toml_str(SERVER),
        log = toml_str(&log.to_string_lossy()),
    );
    std::fs::write(dir.join("policy.toml"), text).unwrap();
    log
}

pub async fn start(base: &Path) -> Kernel {
    start_with(base, Vec::new()).await
}

pub async fn start_with(base: &Path, extra: Vec<Arc<dyn plugin_sdk::Module>>) -> Kernel {
    start_more(base, extra, Vec::new()).await
}

/// With modules that keep tables of their own.
pub async fn start_more(
    base: &Path,
    extra: Vec<Arc<dyn plugin_sdk::Module>>,
    tables: Vec<Box<dyn core_state::Projector>>,
) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(base.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (git, mut projectors) = mod_git::GitModule::bundle();
    let (editor, more) = mod_editor::EditorModule::bundle();
    projectors.extend(more);
    projectors.extend(tables);
    c.modules = vec![
        git,
        editor,
        mod_terminal::TerminalModule::bundle(),
        mod_ai::AiModule::bundle(),
    ];
    c.modules.extend(extra);
    c.projectors = projectors;
    let k = Kernel::start(c).await.unwrap();
    set(&k, "trust.folders", json!([base]));
    k
}

pub async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// As the person sets it.
pub fn set(k: &Kernel, key: &str, value: Value) {
    let h = k.handle();
    h.settings().write().unwrap().set_user(key, value).unwrap();
}

pub async fn err(k: &Kernel, cmd: &str, params: Value) -> String {
    match k.handle().plugins().invoke(cmd, params).await {
        Ok(v) => panic!("{cmd} should fail, got {v}"),
        Err(e) => e.to_string(),
    }
}

/// Messages the fake server received, in order.
pub fn received(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn methods(log: &Path) -> Vec<String> {
    received(log)
        .iter()
        .filter_map(|m| m["method"].as_str().map(str::to_owned))
        .collect()
}

/// Ledger rows `(type, actor, corr)` whose type starts with `module.`
/// (`ai`, `git`), oldest first.
pub async fn events(k: &Kernel, module: &str) -> Vec<(String, String, Option<String>)> {
    let module = module.to_owned();
    k.query(move |s| {
        let mut st = s
            .conn()
            .prepare("SELECT type, actor, corr FROM core_events WHERE module = ?1 ORDER BY seq")?;
        let rows = st
            .query_map([module], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<Vec<_>, rusqlite::Error>>()?;
        Ok(rows)
    })
    .await
    .unwrap()
}

/// Waits until `f` gives `Some`, up to 10 s.
pub async fn wait_for<T, F, Fut>(what: &str, mut f: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    for _ in 0..1000 {
        if let Some(v) = f().await {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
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

pub fn commit(dir: &Path, file: &str, text: &str, msg: &str) {
    write(dir, file, text);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", msg]);
}

/// A repository with one commit.
pub fn repo(base: &Path, name: &str) -> PathBuf {
    let dir = base.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    commit(&dir, "README.md", "hello\n", "init");
    canonical(&dir)
}

/// Saves an identity and pins it to a worktree.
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
        json!({ "root": dir, "identity": "me" }),
    )
    .await;
}
