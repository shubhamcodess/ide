#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Read-only checks against real services on disk: the project model, test
//! discovery, run lenses and search, through the daemon's own modules.
//!
//! Skipped unless `REAL_SERVICES_DIR` names a folder of checked-out
//! repositories. Nothing here builds or runs the services' code.
//! Run with `--nocapture` to see the timings.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

async fn kernel(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_index::IndexModule::bundle(),
        mod_build::BuildSystemModule::bundle(),
        mod_tests::TestsModule::bundle(),
    ];
    Kernel::start(c).await.unwrap()
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> (Value, u128) {
    let t = Instant::now();
    let v = k
        .handle()
        .plugins()
        .invoke(cmd, p)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"));
    (v, t.elapsed().as_millis())
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "target" || name == "build" || name == "node_modules" {
            continue;
        }
        if p.is_dir() {
            sources(&p, out);
        } else if name.ends_with(".java") || name.ends_with(".kt") {
            out.push(p);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn real_services_read_only() {
    let Some(base) = std::env::var_os("REAL_SERVICES_DIR") else {
        eprintln!("skipped: set REAL_SERVICES_DIR to a folder of repositories");
        return;
    };
    let base = PathBuf::from(base);
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    let mut repos: Vec<PathBuf> = std::fs::read_dir(&base)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    repos.sort();
    for root in repos {
        let name = root.file_name().unwrap().to_string_lossy().into_owned();
        let mut files = Vec::new();
        sources(&root, &mut files);
        let kt = files
            .iter()
            .filter(|f| f.extension().is_some_and(|e| e == "kt"))
            .count();
        let r = root.to_string_lossy().into_owned();

        let (model, model_ms) = call(&k, "build.model", json!({ "path": r })).await;
        let modules = model["modules"].as_array().map_or(0, Vec::len);
        let (found, discover_ms) = call(&k, "test.discover", json!({ "path": r })).await;
        let (_, warm_ms) = call(&k, "test.discover", json!({ "path": r })).await;

        let t0 = Instant::now();
        let (mut mains, mut classes, mut methods) = (0, 0, 0);
        for f in &files {
            let (l, _) = call(&k, "test.lenses", json!({ "path": r, "file": f })).await;
            for lens in l["lenses"].as_array().unwrap() {
                match lens["kind"].as_str() {
                    Some("main") => mains += 1,
                    Some("test_class") => classes += 1,
                    Some("test_method") => methods += 1,
                    _ => {}
                }
            }
        }
        let lens_ms = t0.elapsed().as_millis();

        let (_, index_ms) = call(
            &k,
            "search.symbols",
            json!({ "query": "Application", "roots": [r] }),
        )
        .await;
        let (sym, symbols_ms) = call(
            &k,
            "search.symbols",
            json!({ "query": "Stream", "roots": [r] }),
        )
        .await;
        let (txt, text_ms) = call(
            &k,
            "search.text",
            json!({ "pattern": "KafkaStreams|StreamsBuilder|KStream", "roots": [r] }),
        )
        .await;
        // Every test class discovery found is also found by symbol search.
        let mut missed = Vec::new();
        for m in found["modules"].as_array().into_iter().flatten() {
            for c in m["classes"].as_array().into_iter().flatten() {
                let simple = c["name"].as_str().unwrap();
                let (r2, _) = call(
                    &k,
                    "search.symbols",
                    json!({ "query": simple, "roots": [r], "limit": 200 }),
                )
                .await;
                let hit = r2["symbols"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|s| s["name"].as_str() == Some(simple));
                if !hit {
                    missed.push(simple.to_owned());
                }
            }
        }
        if !missed.is_empty() {
            println!("{name}: symbol search misses {missed:?}");
        }
        println!(
            "{name}: tool={} modules={modules} files={} (kotlin {kt}) | model {model_ms} ms | \
             tests={} discover {discover_ms} ms (again {warm_ms} ms) | lenses: {mains} main, \
             {classes} test classes, {methods} test methods over all files in {lens_ms} ms | \
             first search (indexes) {index_ms} ms, symbols {symbols_ms} ms ({} hits), \
             text {text_ms} ms ({} Kafka Streams matches)",
            model["tool"],
            files.len(),
            found["tests"],
            sym["symbols"].as_array().map_or(0, Vec::len),
            txt["total"],
        );
        if std::env::var_os("REAL_SERVICES_DUMP").is_some() {
            println!("{name} model: {model:#}");
            println!("{name} discover: {found:#}");
        }
    }
    k.shutdown().await.unwrap();
}
