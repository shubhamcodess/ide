#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Versions of files through the real kernel: the editor and the watcher
//! say what happens, local history gives it back.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

async fn start(root: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (editor, projectors) = mod_editor::EditorModule::bundle();
    c.modules = vec![
        editor,
        mod_index::IndexModule::bundle(),
        mod_localhistory::LocalHistoryModule::bundle(),
    ];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}

async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// Cause and text of each version, newest first.
async fn story(k: &Kernel, path: &Path) -> Vec<(String, String)> {
    let t = call(k, "localhistory.timeline", json!({ "path": path })).await;
    let mut out = Vec::new();
    for v in t["versions"].as_array().unwrap() {
        let text = call(k, "localhistory.version", json!({ "id": v["id"] })).await;
        out.push((
            v["cause"].as_str().unwrap().to_owned(),
            text["text"].as_str().unwrap_or("gone").to_owned(),
        ));
    }
    out
}

fn is(story: &[(String, String)], want: &[(&str, &str)]) {
    let got: Vec<_> = story
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(got, want);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_editor_does_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/A.java"), "one\n").unwrap();
    // Not UTF-8, as old property files are.
    std::fs::write(root.join("old.properties"), b"name=caf\xe9\n").unwrap();
    let k = start(tmp.path()).await;
    let at = |p: &str| json!({ "root": root, "path": p });

    let open = call(&k, "doc.open", at("src/A.java")).await;
    let id = open["id"].clone();
    let edit = json!({ "id": id, "version": 1, "edits": [{ "range": { "start": { "line": 0, "col": 0 },
        "end": { "line": 0, "col": 3 } }, "text": "two" }] });
    call(&k, "doc.edit", edit).await;
    call(&k, "doc.save", json!({ "id": id })).await;
    let edit = json!({ "id": id, "version": 2, "edits": [{ "range": { "start": { "line": 0, "col": 0 },
        "end": { "line": 0, "col": 3 } }, "text": "three" }] });
    call(&k, "doc.edit", edit).await;
    // Closed without a save: the text is not lost.
    call(&k, "doc.close", json!({ "id": id })).await;
    is(
        &story(&k, &root.join("src/A.java")).await[..2],
        &[("unsaved", "three\n"), ("saved", "two\n")],
    );

    let write = json!({ "root": root, "path": "old.properties", "text": "name=thé\n" });
    call(&k, "file.write", write).await;
    is(
        &story(&k, &root.join("old.properties")).await,
        &[("changed", "name=thé\n"), ("before", "name=café\n")],
    );

    // A folder gets another name and goes: all of it is found again.
    let rename = json!({ "root": root, "from": "src", "to": "main" });
    call(&k, "file.rename", rename).await;
    let now = story(&k, &root.join("main/A.java")).await;
    assert_eq!(now[0], ("moved".to_owned(), "two\n".to_owned()));
    call(&k, "file.delete", at("main")).await;
    let gone = call(&k, "localhistory.deleted", json!({ "path": root })).await;
    let gone = gone["versions"].as_array().unwrap();
    assert_eq!(gone.len(), 1, "{gone:?}");
    let text = call(&k, "localhistory.version", json!({ "id": gone[0]["id"] })).await;
    assert_eq!(text["text"], "two\n");

    // Several changes of one action go back together.
    for (path, text) in [("a.txt", "a"), ("old.properties", "x")] {
        let w = json!({ "root": root, "path": path, "text": text, "action": "r1", "what": "Try" });
        call(&k, "file.write", w).await;
    }
    let back = call(&k, "localhistory.action", json!({ "action": "r1" })).await;
    let back = back["files"].as_array().unwrap();
    assert_eq!(back.len(), 2);
    assert!(back[0]["id"].is_null() && back[1]["id"].is_i64());

    let n = call(&k, "localhistory.forget", json!({ "path": root })).await;
    assert!(n["versions"].as_i64().unwrap() > 5);
    assert_eq!(call(&k, "localhistory.stats", json!({})).await["bytes"], 0);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_from_outside_are_kept_and_it_can_be_switched_off() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop");
    std::fs::create_dir_all(root.join("target")).unwrap();
    std::fs::write(root.join("a.txt"), "one").unwrap();
    let k = start(tmp.path()).await;
    call(&k, "index.add", json!({ "path": root })).await;
    call(&k, "doc.open", json!({ "root": root, "path": "a.txt" })).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    std::fs::write(root.join("a.txt"), "two").unwrap();
    std::fs::write(root.join("target/b.txt"), "made").unwrap();
    let mut seen = Vec::new();
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        seen = story(&k, &root.join("a.txt")).await;
        if seen.len() > 1 {
            break;
        }
    }
    is(&seen, &[("outside", "two"), ("opened", "one")]);
    assert!(story(&k, &root.join("target/b.txt")).await.is_empty());
    k.shutdown().await.unwrap();
}
