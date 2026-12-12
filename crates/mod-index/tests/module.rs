#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Search and navigation through the real kernel and plugin host.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use mod_index::IndexModule;
use serde_json::{Value, json};

async fn start(root: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![IndexModule::bundle()];
    Kernel::start(c).await.unwrap()
}

async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn search_and_resolve_through_the_kernel() {
    let tmp = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(tmp.path()).unwrap();
    let repo = base.join("svc");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(
        &repo,
        "src/a/Greeter.java",
        "package a;\n\npublic class Greeter {\n    public String hello() { return \"hi\"; }\n}\n",
    );
    write(
        &repo,
        "src/b/App.java",
        "package b;\n\nimport a.Greeter;\n\nclass App {\n    Greeter g = new Greeter();\n}\n",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let k = start(&base).await;
    let root = repo.to_string_lossy().into_owned();

    // Searching a root indexes it on first use.
    let r = call(
        &k,
        "search.text",
        json!({ "pattern": "return \"hi\"", "literal": true, "roots": [root] }),
    )
    .await;
    assert_eq!(r["total"], 1, "{r}");
    assert_eq!(r["files"][0]["path"], "src/a/Greeter.java");

    let r = call(
        &k,
        "search.symbols",
        json!({ "query": "greet", "roots": [root] }),
    )
    .await;
    assert_eq!(r["symbols"][0]["fqn"], "a.Greeter", "{r}");

    let r = call(
        &k,
        "search.files",
        json!({ "query": "app", "roots": [root] }),
    )
    .await;
    assert_eq!(r["files"][0]["path"], "src/b/App.java", "{r}");

    let r = call(
        &k,
        "nav.resolve",
        json!({ "root": root, "path": "src/b/App.java", "line": 5, "col": 5 }),
    )
    .await;
    assert_eq!(r["status"], "resolved", "{r}");
    assert_eq!(r["via"], "import");
    assert_eq!(
        r["targets"][0]["locations"][0]["path"],
        "src/a/Greeter.java"
    );

    let r = call(&k, "index.status", Value::Null).await;
    assert_eq!(r["worktrees"][0]["files"], 2, "{r}");

    // Bad input is an error, not a crash.
    let err = k
        .handle()
        .plugins()
        .invoke("search.text", json!({ "pattern": "(", "roots": [root] }))
        .await;
    assert!(err.is_err());

    // The watcher picks up a new file written outside the IDE.
    write(
        &repo,
        "src/a/Farewell.java",
        "package a;\n\nclass Farewell { String bye = \"later\"; }\n",
    );
    let t = Instant::now();
    loop {
        let r = call(
            &k,
            "search.symbols",
            json!({ "query": "Farewell", "roots": [root] }),
        )
        .await;
        if r["symbols"].as_array().is_some_and(|a| !a.is_empty()) {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "watcher did not pick up the new file"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let r = call(&k, "index.remove", json!({ "path": root })).await;
    assert_eq!(r["removed"], true);
}
