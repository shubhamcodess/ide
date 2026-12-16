#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Exit criterion: completions must not slow typing down. Each keystroke is
//! a `doc.edit`; with completions on, the editor also fires `ai.complete`
//! for the new text without waiting for it, as the UI will. The server
//! answers slowly, so requests overlap and supersede each other. Typing
//! latency is compared with and without that traffic.

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

const KEYS: usize = 200;

fn p95(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[(v.len() * 95 / 100).min(v.len() - 1)]
}

/// Types `KEYS` characters at the end of line 1; returns each edit's time.
async fn type_keys(
    k: &core_kernel::Kernel,
    id: u64,
    version: &mut u64,
    text: &mut String,
    file: &std::path::Path,
    complete: bool,
) -> Vec<Duration> {
    let mut times = Vec::with_capacity(KEYS);
    for _ in 0..KEYS {
        let col = text.lines().nth(1).unwrap().len();
        let edit = json!({ "id": id, "version": *version, "edits": [{ "range": { "start": { "line": 1, "col": col }, "end": { "line": 1, "col": col } }, "text": "x" }] });
        let t = Instant::now();
        let e = call(k, "doc.edit", edit).await;
        times.push(t.elapsed());
        *version = e["version"].as_u64().unwrap();
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        lines[1].push('x');
        *text = lines.join("\n") + "\n";
        if complete {
            let h = k.handle();
            let params =
                json!({ "path": file, "text": text.clone(), "line": 1, "character": col + 1 });
            tokio::spawn(async move {
                let _ = h.plugins().invoke("ai.complete", params).await;
            });
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    times
}

#[tokio::test(flavor = "multi_thread")]
async fn completions_do_not_slow_typing() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 150, "");
    let mut text = String::from("class Big {\n  int a;\n");
    for i in 0..3000 {
        text.push_str(&format!("  int f{i}(int v) {{ return v * {i}; }}\n"));
    }
    text.push_str("}\n");
    write(&base, "Big.java", &text);
    let file = base.join("Big.java");
    let k = start(&base).await;

    let d = call(&k, "doc.open", json!({ "root": base, "path": "Big.java" })).await;
    let id = d["id"].as_u64().unwrap();
    let mut version = d["version"].as_u64().unwrap_or(1);
    // Warm up both paths: the server starts and has the document.
    call(
        &k,
        "ai.complete",
        json!({ "path": file, "text": text.clone(), "line": 1, "character": 8 }),
    )
    .await;
    type_keys(&k, id, &mut version, &mut text, &file, false).await;

    let quiet = p95(type_keys(&k, id, &mut version, &mut text, &file, false).await);
    let busy = p95(type_keys(&k, id, &mut version, &mut text, &file, true).await);
    let quiet2 = p95(type_keys(&k, id, &mut version, &mut text, &file, false).await);
    let base_p95 = quiet.max(quiet2);
    println!(
        "doc.edit p95: without completions {quiet:?} / {quiet2:?}, with completions in flight {busy:?}"
    );

    // Within noise: no more than half again plus 2 ms over the slower quiet run.
    let limit = base_p95 + base_p95 / 2 + Duration::from_millis(2);
    assert!(
        busy <= limit,
        "typing got slower with completions: {busy:?} > {limit:?}"
    );

    // The traffic really overlapped: stale requests were superseded.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let m = methods(&log);
    let asked = m
        .iter()
        .filter(|m| *m == "textDocument/inlineCompletion")
        .count();
    let cancelled = m.iter().filter(|m| *m == "$/cancelRequest").count();
    println!("completion requests {asked}, cancelled {cancelled}");
    assert!(
        cancelled > 0 && asked > cancelled,
        "asked {asked}, cancelled {cancelled}"
    );
}
