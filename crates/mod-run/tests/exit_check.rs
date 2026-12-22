#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Phase 5 exit check (northstar §19): a 6-service group runs inside the
//! memory budget, each service stays at or under 200 MB under the dev
//! profile, and the governor proposes a freeze instead of overcommitting.

mod common;

use common::{call, profile, set, start};
use core_kernel::Kernel;
use serde_json::json;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn six_services_fit_and_the_governor_proposes_a_freeze() {
    let tmp = tempfile::tempdir().unwrap();
    let k = Arc::new(start(tmp.path()).await);
    // A failed check must not leave its services running on the machine.
    let checked = tokio::spawn({
        let k = k.clone();
        async move { check(k).await }
    })
    .await;
    let list = call(&k, "run.list", json!({})).await;
    for r in list["runs"].as_array().unwrap() {
        if r["status"] == "running" {
            call(&k, "run.stop", json!({ "run": r["run"] })).await;
        }
    }
    Arc::into_inner(k).unwrap().shutdown().await.unwrap();
    if let Err(e) = checked {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn check(k: Arc<Kernel>) {
    let deps = [
        ("a", vec![]),
        ("b", vec!["a"]),
        ("c", vec!["a"]),
        ("d", vec!["b"]),
        ("e", vec![]),
        ("f", vec![]),
    ];
    for (name, d) in &deps {
        let mut p = profile(&format!("svc-{name}"));
        p["group"] = json!("shop");
        p["depends_on"] = json!(d.iter().map(|x| format!("svc-{x}")).collect::<Vec<_>>());
        call(&k, "run.profile.save", json!({ "profile": p, "ws": "w" })).await;
    }
    let g = call(&k, "run.group.start", json!({ "group": "shop", "ws": "w" })).await;
    let started = g["started"].as_array().unwrap();
    assert_eq!(started.len(), 6, "{g}");
    let order: Vec<&str> = started.iter().map(|s| s["run"].as_str().unwrap()).collect();
    let pos = |n: &str| {
        order
            .iter()
            .position(|r| *r == format!("w/svc-{n}"))
            .unwrap()
    };
    assert!(
        pos("a") < pos("b") && pos("b") < pos("d") && pos("a") < pos("c"),
        "{order:?}"
    );
    eprintln!("group of 6 started in {} ms", g["elapsed_ms"]);

    // Let the JVMs settle, then measure.
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let list = call(&k, "run.list", json!({})).await;
    let gov = &list["governor"];
    let mut total = 0;
    for r in list["runs"].as_array().unwrap() {
        let rss = r["rss_mb"].as_u64().unwrap();
        eprintln!(
            "{}: rss {rss} MB, projected {} MB, java {}",
            r["run"], r["projected_mb"], r["java"]
        );
        assert!(rss <= 200, "{} uses {rss} MB", r["run"]);
        assert_eq!(r["status"], "running");
        total += rss;
    }
    eprintln!("total rss {total} MB; governor {gov}");
    assert!(gov["used_mb"].as_u64().unwrap() <= gov["budget_mb"].as_u64().unwrap());
    assert!(
        gov["others_mb"].as_u64().unwrap() > 0,
        "the IDE's own processes count too"
    );

    // A budget that leaves no room for one more service.
    let used = gov["used_mb"].as_u64().unwrap();
    set(&k, "resources.memory_budget_mb", json!(used + 200));
    let mut extra = profile("svc-g");
    extra["group"] = json!("late");
    call(
        &k,
        "run.profile.save",
        json!({ "profile": extra, "ws": "w" }),
    )
    .await;
    let over = call(&k, "run.start", json!({ "run": "w/svc-g" })).await;
    assert_eq!(over["admission"], "over_budget", "{over}");
    assert_eq!(over["enough"], true);
    let proposal = over["proposals"][0].clone();
    assert_eq!(proposal["command"], "run.freeze");
    eprintln!("governor says: {}", proposal["message"]);
    let list = call(&k, "run.list", json!({})).await;
    assert!(
        list["runs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["run"] != "w/svc-g" || r["status"] != "running")
    );

    // Taking the proposal makes room.
    let frozen = call(&k, "run.freeze", proposal["params"].clone()).await;
    assert_eq!(frozen["status"], "frozen", "{frozen}");
    let victim = proposal["params"]["run"].as_str().unwrap().to_owned();
    let port_before = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["run"] == victim.as_str())
        .unwrap()["ports"]["http"]
        .clone();
    let g7 = call(&k, "run.start", json!({ "run": "w/svc-g" })).await;
    assert_eq!(g7["status"], "running", "{g7}");

    // Thawing goes over budget again: the governor asks first.
    let thaw = call(&k, "run.thaw", json!({ "run": victim })).await;
    assert_eq!(thaw["admission"], "over_budget", "{thaw}");
    set(&k, "resources.memory_budget_mb", json!(64_000));
    let thaw = call(&k, "run.thaw", json!({ "run": victim })).await;
    assert_eq!(thaw["status"], "running", "{thaw}");
    assert_eq!(
        thaw["ports"]["http"], port_before,
        "a thawed run keeps its port"
    );
    eprintln!("thaw (stop + fast restart) took {} ms", thaw["thaw_ms"]);

    let hints = call(&k, "run.hints", json!({ "run": "w/svc-a" })).await;
    eprintln!("hints: {hints}");
    assert!(hints["heap_used_mb"].as_u64().is_some());
    assert!(
        hints["hints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["kind"] == "heap_too_big")
    );

    let stopped = call(&k, "run.group.stop", json!({ "group": "shop", "ws": "w" })).await;
    let names: Vec<&str> = stopped["stopped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["run"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 6);
    assert!(
        names.iter().position(|n| *n == "w/svc-d") < names.iter().position(|n| *n == "w/svc-a"),
        "dependants stop first"
    );
    call(&k, "run.stop", json!({ "run": "w/svc-g" })).await;
    let list = call(&k, "run.list", json!({})).await;
    assert!(
        list["runs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] != "running")
    );
}
