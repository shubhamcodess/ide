#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Read-only checks against a real engine, when `CONTAINERS_TEST_HOST`
//! names one (for example `unix:///var/run/docker.sock`). Nothing is
//! pulled, created or started: only finding the engine, agreeing on an API
//! version and reading its state. Skipped otherwise.

mod common;

use common::{call, set, start};
use serde_json::{Value, json};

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
    // One that runs is looked at from every side, and only looked at.
    let one = l["containers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["state"] == "running");
    if let Some(c) = one {
        let of = json!({"container": c["container"]});
        assert!(
            call(&k, "containers.inspect", of.clone()).await["env"].is_array(),
            "it has an environment"
        );
        let st = call(
            &k,
            "containers.stats",
            json!({"containers": [c["container"]]}),
        )
        .await;
        assert!(st["stats"][0]["memory_bytes"].as_u64().unwrap() > 0);
        let read = |after: Value| {
            let mut p = of.clone();
            p["stamps"] = json!(true);
            p["tail"] = json!(50);
            if !after.is_null() {
                p["after"] = after;
            }
            p
        };
        let log = call(&k, "containers.logs", read(Value::Null)).await;
        let lines = log["lines"].as_array().unwrap();
        for x in lines {
            assert!(x["stamp"].as_str().unwrap().starts_with("20"), "a time");
        }
        if let Some(last) = lines.last() {
            let next = call(&k, "containers.logs", read(last["stamp"].clone())).await;
            for x in next["lines"].as_array().unwrap() {
                assert!(
                    x["stamp"].as_str() > last["stamp"].as_str(),
                    "nothing twice"
                );
            }
        }
        let about = call(&k, "containers.image.inspect", json!({"image": c["image"]})).await;
        assert!(about["steps"].is_array());
    }
    let i = call(&k, "containers.images", json!({})).await;
    assert!(i["images"].is_array(), "{i}");
}
