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
    k.handle()
        .plugins()
        .invoke(cmd, p)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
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
    let hints = call(
        &k,
        "lsp.inlays",
        json!({ "path": file, "from": 0, "to": 5 }),
    )
    .await;
    assert_eq!(hints["hints"].as_array().unwrap().len(), 1, "{hints}");
    assert_eq!(hints["hints"][0]["line"], 1);
    assert_eq!(hints["hints"][0]["kind"], "type");
    assert_eq!(hints["hints"][0]["text"], "String");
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
    // The stop is recorded, so the editor's status line can say why.
    let mut recorded = false;
    for _ in 0..50 {
        let n: i64 = k
            .query(|s| {
                s.conn()
                    .query_row(
                        "SELECT count(*) FROM core_events WHERE type = 'lsp.stopped'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(Into::into)
            })
            .await
            .unwrap();
        if n > 0 {
            recorded = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(recorded, "the idle stop was not recorded");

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
async fn economy_mode_keeps_one_server() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    // A short idle makes the reaper tick every second; 4 s is longer than
    // the test waits, so nothing stops for being idle.
    call(&k, "lsp.configure", json!({ "idle_ms": 4000 })).await;
    let (_, a) = repo(t.path(), "a");
    let (_, b) = repo(t.path(), "b");
    call(&k, "lsp.open", json!({ "path": a })).await;
    call(&k, "lsp.open", json!({ "path": b })).await;
    let status = call(&k, "lsp.status", json!({})).await;
    assert_eq!(servers(&status).len(), 2);
    assert_eq!(status["economy"], false);

    // Turning economy on stops the least recently used server.
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("resources.economy", json!(true))
        .unwrap();
    let mut left = Vec::new();
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        left = servers(&call(&k, "lsp.status", json!({})).await);
        if left.len() == 1 {
            break;
        }
    }
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0]["root"].as_str().unwrap().ends_with('b'));
    let status = call(&k, "lsp.status", json!({})).await;
    assert_eq!(status["economy"], true);
    assert_eq!(status["max_servers"], 1);
    assert_eq!(status["idle_ms"], 4000);

    // Focusing the other worktree swaps the one server over.
    call(&k, "lsp.open", json!({ "path": a })).await;
    let left = servers(&call(&k, "lsp.status", json!({})).await);
    assert_eq!(left.len(), 1);
    assert!(left[0]["root"].as_str().unwrap().ends_with('a'));

    // Economy also shortens a long idle to 3 minutes.
    call(&k, "lsp.configure", json!({ "idle_ms": 3_600_000 })).await;
    let status = call(&k, "lsp.status", json!({})).await;
    assert_eq!(status["idle_ms"], 180_000);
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

async fn try_call(k: &Kernel, cmd: &str, p: Value) -> Result<Value, String> {
    k.handle()
        .plugins()
        .invoke(cmd, p)
        .await
        .map_err(|e| e.to_string())
}

fn titles(v: &Value) -> Vec<String> {
    v["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["title"].as_str().unwrap().to_owned())
        .collect()
}

/// A path as the edits name it: the real folder (`/private/var/...` on
/// macOS) joined with the file name, which may not exist yet.
fn real(path: &Path) -> std::path::PathBuf {
    match (path.parent().map(std::fs::canonicalize), path.file_name()) {
        (Some(Ok(dir)), Some(name)) => dir.join(name),
        _ => path.to_owned(),
    }
}

/// The text an edit leaves in `path`.
async fn after(k: &Kernel, edit: &Value, path: &Path) -> String {
    let out = call(k, "lsp.apply_edit", json!({ "edit": edit })).await;
    // Edits name files by their real path (`/private/var/...` on macOS).
    let want = real(path);
    out["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == want.to_string_lossy().as_ref())
        .and_then(|f| f["text"].as_str())
        .unwrap_or_else(|| panic!("{path:?} not in {out}"))
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn code_changes_come_back_as_edits() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    let (root, f) = repo(t.path(), "edits");
    let original = std::fs::read_to_string(&f).unwrap();
    let d = call(&k, "lsp.diagnostics", json!({ "path": f, "wait_ms": 5000 })).await;
    assert_eq!(d["diagnostics"].as_array().unwrap().len(), 1);
    let at = |extra: Value| {
        let mut v = json!({ "path": f, "line": 1, "character": 10 });
        if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
            o.extend(e);
        }
        v
    };

    // Code actions: the diagnostic on the line is sent, so a quick fix comes.
    let all = call(&k, "lsp.code_actions", at(json!({}))).await;
    let names = titles(&all);
    assert!(names.contains(&"Fix ERROR".to_owned()), "{all}");
    let find = |title: &str| {
        all["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["title"] == title)
            .cloned()
            .unwrap()
    };
    let fix = find("Fix ERROR");
    assert_eq!(
        (
            fix["kind"].as_str(),
            fix["preferred"].as_bool(),
            fix["has_edit"].as_bool()
        ),
        (Some("quickfix"), Some(true), Some(true))
    );
    assert_eq!(find("Nope")["disabled"], "not here");
    let quick = call(&k, "lsp.code_actions", at(json!({ "only": ["quickfix"] }))).await;
    assert_eq!(titles(&quick), vec!["Fix ERROR"]);

    let r = call(
        &k,
        "lsp.resolve_action",
        json!({ "path": f, "action": fix["action"] }),
    )
    .await;
    assert_eq!(r["edit"]["edits"], 1);
    assert_eq!(
        after(&k, &r["edit"], &f).await,
        "package a;\nFIXED A { ERROR }\n"
    );
    // A server command: the edit it sends back is captured, not applied.
    let cmd = call(
        &k,
        "lsp.resolve_action",
        json!({ "path": f, "action": find("Run server command")["action"] }),
    )
    .await;
    assert_eq!(cmd["result"]["applied"], true);
    assert!(
        after(&k, &cmd["edit"], &f)
            .await
            .starts_with("// by command\npackage a;")
    );
    let client = call(
        &k,
        "lsp.resolve_action",
        json!({ "path": f, "action": find("Client only")["action"] }),
    )
    .await;
    assert_eq!(client["client_command"]["command"], "client.only");
    assert_eq!(client["edit"]["edits"], 0);
    let nope = try_call(
        &k,
        "lsp.resolve_action",
        json!({ "path": f, "action": find("Nope")["action"] }),
    )
    .await;
    assert!(nope.unwrap_err().contains("not here"));

    // Extract: all occurrences by default, the single one on request; the
    // edit is resolved lazily.
    let ex = call(
        &k,
        "lsp.extract",
        at(json!({ "end_character": 15, "what": "variable" })),
    )
    .await;
    assert!(ex["title"].as_str().unwrap().contains("all occurrences"));
    assert_eq!(ex["alternatives"].as_array().unwrap().len(), 1);
    assert!(after(&k, &ex["edit"], &f).await.contains("var all = 1;"));
    let one = call(
        &k,
        "lsp.extract",
        at(json!({ "what": "variable", "all": false })),
    )
    .await;
    assert!(after(&k, &one["edit"], &f).await.contains("var one = 1;"));
    assert!(
        try_call(&k, "lsp.extract", at(json!({ "what": "loop" })))
            .await
            .is_err()
    );
    assert!(
        try_call(&k, "lsp.extract", at(json!({ "what": "method" })))
            .await
            .unwrap_err()
            .contains("no extract method")
    );

    let imports = call(&k, "lsp.organize_imports", json!({ "path": f })).await;
    assert_eq!(
        after(&k, &imports["edit"], &f).await,
        "package a;\nimport a.B;\nclass A { ERROR }\n"
    );

    // Rename: refused where the server says so; asks for the placeholder
    // without a name; with one, the text edit and the file rename come back
    // in the server's order.
    assert!(
        try_call(
            &k,
            "lsp.rename",
            json!({ "path": f, "line": 0, "character": 0, "new_name": "B" })
        )
        .await
        .is_err()
    );
    let prep = call(
        &k,
        "lsp.rename",
        json!({ "path": f, "line": 1, "character": 6 }),
    )
    .await;
    assert_eq!(prep["placeholder"], "A");
    let ren = call(
        &k,
        "lsp.rename",
        json!({ "path": f, "line": 1, "character": 6, "new_name": "B" }),
    )
    .await;
    assert_eq!(ren["edit"]["changes"][1]["kind"], "rename");
    assert_eq!(ren["edit"]["files"], 2);
    let moved = f.with_file_name("B.java");
    let out = call(&k, "lsp.apply_edit", json!({ "edit": ren["edit"] })).await;
    assert_eq!(out["deleted"][0], real(&f).to_string_lossy().as_ref());
    assert_eq!(
        after(&k, &ren["edit"], &moved).await,
        "package a;\nclass B { ERROR }\n"
    );
    // Unsaved text wins over the file on disk.
    let unsaved = "package a;\nclass A { ERROR } // unsaved\n";
    let out = call(
        &k,
        "lsp.apply_edit",
        json!({ "edit": ren["edit"], "texts": { f.to_string_lossy(): unsaved } }),
    )
    .await;
    assert_eq!(
        out["files"][0]["text"],
        "package a;\nclass B { ERROR } // unsaved\n"
    );

    // Formatting options come from the repository's EditorConfig.
    write(
        &root,
        ".editorconfig",
        "root = true\n[*.java]\nindent_style = tab\nindent_size = 8\ninsert_final_newline = true\n",
    );
    // A file without code yet is typed as the repository says.
    let new = call(&k, "lsp.indent", json!({ "path": f })).await;
    assert_eq!(
        (&new["insertSpaces"], &new["tabSize"]),
        (&json!(false), &json!(8))
    );
    let fmt = call(&k, "lsp.format", json!({ "path": f })).await;
    assert_eq!(fmt["options_from"]["tabSize"], "editorconfig");
    assert!(
        after(&k, &fmt["edit"], &f)
            .await
            .starts_with("// all tab=8 spaces=false final=true\n")
    );
    let rng = call(&k, "lsp.format", json!({ "path": f, "line": 1 })).await;
    assert!(after(&k, &rng["edit"], &f).await.starts_with("// range "));

    // Nothing above wrote a file.
    assert_eq!(std::fs::read_to_string(&f).unwrap(), original);
    assert!(!moved.exists());
}
