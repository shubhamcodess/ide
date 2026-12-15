#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Server lifecycle through the kernel with a tiny test server (no JVM):
//! start on open, diagnostics, requests, idle stop, restart after a crash,
//! the server cap and clean shutdown. Runs on every platform.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use core_kernel::{Kernel, KernelConfig};
use mod_lsp::LspModule;
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
    p
}

async fn kernel(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(LspModule::with_probes(
        mod_lsp::Probe::default(),
        mod_toolchains::Probe::default(),
    ))];
    let k = Kernel::start(c).await.unwrap();
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user(
            "lsp.java.command",
            json!([env!("CARGO_BIN_EXE_lsp-test-server")]),
        )
        .unwrap();
    k
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    k.handle().plugins().invoke(cmd, p).await.unwrap()
}

fn repo(t: &Path, name: &str) -> (PathBuf, PathBuf) {
    let root = t.join(name);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(
        &root,
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>a</artifactId><version>1</version></project>",
    );
    let f = write(
        &root,
        "src/main/java/a/A.java",
        "package a;\nclass A { ERROR }\n",
    );
    (root, f)
}

fn servers(status: &Value) -> Vec<Value> {
    status["servers"].as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn start_on_open_requests_idle_stop_and_warm_start() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    let (root, file) = repo(t.path(), "svc");

    let opened = call(&k, "lsp.open", json!({ "path": file })).await;
    assert_eq!(opened["server"]["state"], "running");
    assert_eq!(opened["server"]["detail"]["server"], "test-server");
    assert_eq!(opened["server"]["detail"]["classpath"], "none");
    // The Eclipse project files are in the cache, not the repository.
    let project = PathBuf::from(opened["server"]["detail"]["project"].as_str().unwrap());
    assert!(project.join(".classpath").is_file());
    assert!(!project.starts_with(&root));
    assert!(!root.join(".classpath").exists() && !root.join(".project").exists());

    let d = call(
        &k,
        "lsp.diagnostics",
        json!({ "path": file, "wait_ms": 5000 }),
    )
    .await;
    assert_eq!(d["current"], true);
    assert_eq!(d["diagnostics"].as_array().unwrap().len(), 1);
    call(
        &k,
        "lsp.change",
        json!({ "path": file, "text": "package a;\nclass A {}\n" }),
    )
    .await;
    let d = call(
        &k,
        "lsp.diagnostics",
        json!({ "path": file, "wait_ms": 5000 }),
    )
    .await;
    assert_eq!(d["diagnostics"], json!([]));

    let def = call(
        &k,
        "lsp.definition",
        json!({ "path": file, "line": 1, "character": 6 }),
    )
    .await;
    let loc = &def["locations"][0];
    assert!(
        loc["path"]
            .as_str()
            .unwrap()
            .replace('\\', "/")
            .ends_with("svc/src/main/java/a/A.java"),
        "{loc}"
    );
    let hover = call(
        &k,
        "lsp.hover",
        json!({ "path": file, "line": 1, "character": 6 }),
    )
    .await;
    assert_eq!(hover["text"], "hover 1:6");
    let comp = call(
        &k,
        "lsp.completion",
        json!({ "path": file, "line": 1, "character": 6, "limit": 2 }),
    )
    .await;
    assert_eq!(comp["items"].as_array().unwrap().len(), 2);
    assert_eq!(comp["total"], 3);
    assert_eq!(comp["incomplete"], true);

    // Idle stop.
    call(&k, "lsp.configure", json!({ "idle_ms": 300 })).await;
    let mut stopped = false;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let listed = servers(&call(&k, "lsp.status", json!({})).await);
        let procs = k.handle().supervisor().list();
        let exited = procs
            .iter()
            .filter(|p| p.kind == "service")
            .all(|p| p.state.is_terminal());
        if listed.is_empty() && exited {
            stopped = true;
            break;
        }
    }
    assert!(stopped, "idle server was not stopped");

    // Using the file again starts it again.
    call(&k, "lsp.configure", json!({ "idle_ms": 600_000 })).await;
    let h = call(
        &k,
        "lsp.hover",
        json!({ "path": file, "line": 0, "character": 1 }),
    )
    .await;
    assert_eq!(h["text"], "hover 0:1");
    assert_eq!(servers(&call(&k, "lsp.status", json!({})).await).len(), 1);

    let stop = call(&k, "lsp.stop", json!({})).await;
    assert_eq!(stop["stopped"].as_array().unwrap().len(), 1);
    // A graceful shutdown: the server exits 0 after `shutdown` + `exit`.
    let svc = k
        .handle()
        .supervisor()
        .list()
        .into_iter()
        .find(|p| p.kind == "service")
        .unwrap();
    assert_eq!(svc.last_exit.and_then(|e| e.code), Some(0));
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn cap_stops_least_recently_used_and_crash_restarts() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    call(&k, "lsp.configure", json!({ "max_servers": 2 })).await;
    let (_, a) = repo(t.path(), "a");
    let (_, b) = repo(t.path(), "b");
    let (_, c) = repo(t.path(), "c");
    call(&k, "lsp.open", json!({ "path": a })).await;
    call(&k, "lsp.open", json!({ "path": b })).await;
    // Touch `a` so `b` is the least recently used.
    tokio::time::sleep(Duration::from_millis(20)).await;
    call(
        &k,
        "lsp.hover",
        json!({ "path": a, "line": 0, "character": 0 }),
    )
    .await;
    call(&k, "lsp.open", json!({ "path": c })).await;
    let roots: Vec<String> = servers(&call(&k, "lsp.status", json!({})).await)
        .iter()
        .map(|s| s["root"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(roots.len(), 2);
    assert!(roots.iter().all(|r| !r.ends_with('b')), "{roots:?}");

    // Kill `a`'s server behind our back: the next request starts a new one.
    let status = call(&k, "lsp.status", json!({})).await;
    let svc_a = servers(&status)
        .into_iter()
        .find(|s| s["root"].as_str().unwrap().ends_with('a'))
        .unwrap();
    let id = format!("svc.dev.core.lsp.{}", svc_a["service"].as_str().unwrap());
    k.handle().supervisor().stop(&id).await.unwrap();
    let h = call(
        &k,
        "lsp.hover",
        json!({ "path": a, "line": 0, "character": 2 }),
    )
    .await;
    assert_eq!(h["text"], "hover 0:2");
    let svc_a2 = servers(&call(&k, "lsp.status", json!({})).await)
        .into_iter()
        .find(|s| s["root"].as_str().unwrap().ends_with('a'))
        .unwrap();
    assert_ne!(svc_a["pid"], svc_a2["pid"]);

    // Daemon shutdown stops every server.
    let pids: Vec<u64> = servers(&call(&k, "lsp.status", json!({})).await)
        .iter()
        .filter_map(|s| s["pid"].as_u64())
        .collect();
    assert_eq!(pids.len(), 2);
    k.shutdown().await.unwrap();
    #[cfg(target_os = "linux")]
    for pid in pids {
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists(),
            "server {pid} survived"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn servers_reports_what_is_missing() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    let s = call(&k, "lsp.servers", json!({})).await;
    assert_eq!(s["java"]["found"], true); // the configured command
    assert_eq!(s["kotlin"]["found"], false);
    assert!(s["kotlin"]["hint"].as_str().is_some());
    let err = k
        .handle()
        .plugins()
        .invoke("lsp.open", json!({ "path": t.path().join("x.txt") }))
        .await;
    assert!(err.is_err());
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn navigation_requests_and_hierarchies() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    let (_, f) = repo(t.path(), "nav");
    let at = |extra: Value| {
        let mut v = json!({ "path": f, "line": 1, "character": 3 });
        if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
            o.extend(e);
        }
        v
    };
    let imp = call(&k, "lsp.implementation", at(json!({}))).await;
    assert_eq!(imp["locations"][0]["range"]["start"]["line"], 1);
    assert_eq!(imp["total"], 1);
    let td = call(&k, "lsp.type_definition", at(json!({}))).await;
    assert_eq!(td["locations"][0]["range"]["start"]["line"], 2);

    let inc = call(&k, "lsp.call_hierarchy", at(json!({}))).await;
    assert_eq!(inc["direction"], "incoming");
    assert_eq!(inc["items"][0]["name"], "root");
    assert_eq!(inc["items"][0]["kind"], "method");
    assert_eq!(inc["results"][0]["item"]["name"], "caller");
    assert_eq!(inc["results"][0]["ranges"][0]["start"]["line"], 5);
    let out = call(
        &k,
        "lsp.call_hierarchy",
        at(json!({ "direction": "outgoing" })),
    )
    .await;
    assert_eq!(out["results"][0]["item"]["name"], "callee");
    // Expanding a result passes its item back; the server sees its data.
    let next = out["results"][0]["item"]["item"].clone();
    let deeper = call(
        &k,
        "lsp.call_hierarchy",
        json!({ "item": next, "direction": "outgoing" }),
    )
    .await;
    assert_eq!(deeper["of"]["name"], "callee");
    assert_eq!(deeper["results"][0]["item"]["detail"]["id"], 2);
    assert!(deeper["items"].as_array().unwrap().is_empty());

    let sup = call(&k, "lsp.type_hierarchy", at(json!({}))).await;
    assert_eq!(sup["results"][0]["name"], "Base");
    let sub = call(
        &k,
        "lsp.type_hierarchy",
        at(json!({ "direction": "subtypes" })),
    )
    .await;
    assert_eq!(sub["results"][0]["name"], "Impl");
    let bad = k
        .handle()
        .plugins()
        .invoke("lsp.type_hierarchy", at(json!({ "direction": "sideways" })))
        .await;
    assert!(bad.is_err());

    let sig = call(&k, "lsp.signature_help", at(json!({}))).await;
    assert_eq!(sig["active_signature"], 1);
    assert_eq!(sig["signatures"][1]["parameters"][1]["label"], "String b");
    k.shutdown().await.unwrap();
}
