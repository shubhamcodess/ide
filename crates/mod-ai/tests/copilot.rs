#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Copilot through its language server (a stand-in that follows the
//! documented protocol): sign-in, completions with latest-wins
//! cancellation, show/accept reports, the org allow-list and the idle stop.

mod common;

use std::time::Duration;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn sign_in_complete_and_report() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    let file = base.join("App.java");
    write(&base, "App.java", "class App {\n  \n}\n");
    let k = start(&base).await;

    // Device flow: a code first, then the finish command; the address the
    // server asks to open is kept for the UI.
    let s = call(&k, "ai.copilot.sign_in", json!({})).await;
    assert_eq!(s["user_code"], "ABCD-1234");
    assert_eq!(s["pending"], true);
    let done = call(&k, "ai.copilot.sign_in_finish", json!({})).await;
    assert_eq!(done["user"], "octocat");
    let st = call(&k, "ai.copilot.status", json!({})).await;
    assert_eq!(st["running"], true);
    assert_eq!(st["status"]["kind"], "Normal");
    assert!(
        err(&k, "ai.copilot.sign_in_finish", json!({}))
            .await
            .contains("no Copilot sign-in")
    );

    // A completion: the document is opened once, then changed in place.
    let c = call(
        &k,
        "ai.complete",
        json!({ "path": file, "line": 1, "character": 2 }),
    )
    .await;
    assert_eq!(c["items"][0]["text"], "1:2");
    let id = c["items"][0]["id"].as_str().unwrap().to_owned();
    let c2 = call(
        &k,
        "ai.complete",
        json!({ "path": file, "text": "class App {\n  int x;\n}\n", "line": 1, "character": 8, "invoked": true }),
    )
    .await;
    assert_eq!(c2["version"], 2);
    call(&k, "ai.complete.shown", json!({ "id": id })).await;
    call(&k, "ai.complete.accepted", json!({ "id": id, "length": 1 })).await;
    let id2 = c2["items"][0]["id"].as_str().unwrap();
    call(&k, "ai.complete.accepted", json!({ "id": id2 })).await;
    assert!(
        err(&k, "ai.complete.shown", json!({ "id": "c999" }))
            .await
            .contains("unknown completion")
    );
    assert_eq!(
        call(&k, "ai.complete.close", json!({ "path": file })).await["closed"],
        true
    );
    call(&k, "ai.copilot.sign_out", json!({})).await;

    let got = received(&log);
    let m: Vec<&str> = got.iter().filter_map(|v| v["method"].as_str()).collect();
    for want in [
        "initialize",
        "initialized",
        "signIn",
        "workspace/executeCommand",
        "textDocument/didOpen",
        "textDocument/inlineCompletion",
        "textDocument/didChange",
        "textDocument/didShowCompletion",
        "textDocument/didPartiallyAcceptCompletion",
        "textDocument/didClose",
        "signOut",
    ] {
        assert!(m.contains(&want), "{want} missing from {m:?}");
    }
    let init = got.iter().find(|v| v["method"] == "initialize").unwrap();
    assert!(init["params"]["initializationOptions"]["editorInfo"]["name"].is_string());
    let inline: Vec<_> = got
        .iter()
        .filter(|v| v["method"] == "textDocument/inlineCompletion")
        .collect();
    assert_eq!(inline[0]["params"]["context"]["triggerKind"], 2);
    assert_eq!(inline[1]["params"]["context"]["triggerKind"], 1);
    assert_eq!(inline[1]["params"]["textDocument"]["version"], 2);
    let accepted = got
        .iter()
        .filter(|v| v["method"] == "workspace/executeCommand")
        .any(|v| v["params"]["command"] == "github.copilot.didAcceptCompletionItem");
    assert!(accepted, "a full accept runs the item's command");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_latest_completion_wins() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    write(&base, "Slow.java", "SLOW\n");
    let file = base.join("Slow.java");
    let k = start(&base).await;
    call(&k, "ai.copilot.status", json!({})).await;

    let handle = k.handle();
    let f = file.clone();
    let first = tokio::spawn(async move {
        handle
            .plugins()
            .invoke(
                "ai.complete",
                json!({ "path": f, "line": 0, "character": 4 }),
            )
            .await
            .unwrap()
    });
    // Wait until the slow request reached the server, then type on: the
    // new text is fast, and the slow answer is no longer wanted.
    for _ in 0..500 {
        if methods(&log)
            .iter()
            .any(|m| m == "textDocument/inlineCompletion")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let started = std::time::Instant::now();
    let second = call(
        &k,
        "ai.complete",
        json!({ "path": file, "text": "fast\n", "line": 0, "character": 4 }),
    )
    .await;
    assert_eq!(second["items"][0]["text"], "0:4");
    let first = first.await.unwrap();
    assert_eq!(first["superseded"], true);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "the slow answer was not waited for"
    );
    let m = methods(&log);
    assert!(m.iter().any(|x| x == "$/cancelRequest"), "{m:?}");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn policy_and_idle_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        "locked = [\"ai.providers\"]\n[settings.ai.providers]\nallowed = [\"test\"]\n",
    );
    write(&base, "a.rs", "fn main() {}\n");
    let k = start(&base).await;
    let e = err(
        &k,
        "ai.complete",
        json!({ "path": base.join("a.rs"), "line": 0, "character": 0 }),
    )
    .await;
    assert!(e.contains("ai.providers.allowed"), "{e}");
    let p = call(&k, "ai.providers", json!({})).await;
    assert_eq!(p["policy_locked"], true);
    let list = p["providers"].as_array().unwrap();
    assert!(
        list.iter()
            .any(|x| x["id"] == "test" && x["allowed"] == true)
    );
    assert!(
        list.iter()
            .any(|x| x["id"] == "copilot" && x["allowed"] == false)
    );
    k.shutdown().await.unwrap();

    // Allowed again (new policy), the server stops once idle.
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    write(&base, "a.rs", "fn main() {}\n");
    let k = start(&base).await;
    call(
        &k,
        "ai.complete",
        json!({ "path": base.join("a.rs"), "line": 0, "character": 0 }),
    )
    .await;
    assert_eq!(
        call(&k, "ai.copilot.status", json!({})).await["running"],
        true
    );
    call(&k, "ai.configure", json!({ "idle_ms": 100 })).await;
    let mut stopped = false;
    for _ in 0..300 {
        if call(&k, "ai.copilot.status", json!({})).await["running"] == false {
            stopped = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(stopped, "the idle server was stopped");
    // And starts again on the next request.
    let c = call(
        &k,
        "ai.complete",
        json!({ "path": base.join("a.rs"), "line": 0, "character": 1 }),
    )
    .await;
    assert_eq!(c["items"][0]["text"], "0:1");
    k.shutdown().await.unwrap();
}
