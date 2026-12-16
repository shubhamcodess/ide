#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Read-only checks against a real engine, when `CONTAINERS_TEST_HOST`
//! names one (for example `unix:///var/run/docker.sock`). Nothing is
//! pulled, created or started: only finding the engine, agreeing on an API
//! version and reading its state. Skipped otherwise.

mod common;

use common::{call, set, start};
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reads_a_real_engine() {
    let Ok(host) = std::env::var("CONTAINERS_TEST_HOST") else {
        eprintln!("CONTAINERS_TEST_HOST not set; skipped");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    set(&k, "containers.engine", json!(host));
    // Never start anything here.
    set(&k, "containers.auto_start_engine", json!(false));
    set(&k, "containers.vm", json!("none"));

    let e = call(&k, "containers.engines", json!({})).await;
    let c = &e["candidates"][0];
    assert_eq!(c["status"]["answers"], true, "{e}");
    eprintln!("engine: {}", c["status"]["engine"]);
    let info = call(&k, "containers.engine.info", json!({})).await;
    assert!(info["cpus"].as_u64().unwrap() > 0, "{info}");
    assert!(info["memory_bytes"].as_u64().unwrap() > 0);
    eprintln!(
        "info: {} containers, {} images, cgroup {}, storage {}",
        info["containers"]["total"], info["images"], info["cgroup"], info["storage_driver"]
    );
    let l = call(&k, "containers.list", json!({"everything": true})).await;
    assert!(l["containers"].is_array(), "{l}");
    let i = call(&k, "containers.images", json!({})).await;
    assert!(i["images"].is_array(), "{i}");
}
