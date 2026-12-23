#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]
//! Reads real projects when `SPRING_TEST_ROOTS` names some (`:` between them),
//! and prints what it says of them and how long it took. `SPRING_TEST_JARS`
//! names library jars for all of them. Writes nothing there.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use core_kernel::{Kernel, KernelConfig};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn real_projects() {
    let Ok(roots) = std::env::var("SPRING_TEST_ROOTS") else {
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let paths = core_settings::Paths::under(t.path().join("home"));
    let jars: Vec<PathBuf> = std::env::var("SPRING_TEST_JARS")
        .map(|j| j.split(':').map(PathBuf::from).collect())
        .unwrap_or_default();
    for root in roots.split(':') {
        let p = mod_build::read(Path::new(root)).unwrap().unwrap();
        let set = mod_build::SetClasspath {
            compile: jars.clone(),
            runtime: vec![],
        };
        let one = std::collections::BTreeMap::from([("main".to_owned(), set)]);
        let cp = mod_build::Classpath {
            tool: p.tool,
            fingerprint: p.fingerprint,
            java_home: None,
            resolved_at_ms: 0,
            elapsed_ms: 0,
            modules: p
                .modules
                .iter()
                .map(|m| (m.name.clone(), one.clone()))
                .collect(),
        };
        let file = mod_build::classpath_file(&paths.cache, Path::new(root));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        mod_build::classpath::save(&file, &cp).unwrap();
    }
    let mut c = KernelConfig::new(paths);
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.modules = vec![mod_spring::SpringModule::bundle()];
    let k = Kernel::start(c).await.unwrap();
    let call = async |cmd: &str, p| k.handle().plugins().invoke(cmd, p).await.unwrap();
    let say = std::env::var("SPRING_TEST_SAY").is_ok();
    for root in roots.split(':') {
        let at = Instant::now();
        let m = call("spring.model", json!({ "root": root })).await;
        let first = at.elapsed();
        let Some(p) = m["projects"].get(0) else {
            println!("no spring: {root}");
            continue;
        };
        let count = |k: &str| p[k].as_array().unwrap().len();
        let at = Instant::now();
        let found = call("spring.problems", json!({ "root": root })).await;
        let all = at.elapsed();
        // As one keystroke costs: the check of a file with a new text.
        let mut typed = std::time::Duration::ZERO;
        if let Some(b) = p["beans"].get(0) {
            let path = b["place"]["path"].as_str().unwrap();
            let text = std::fs::read_to_string(Path::new(root).join(path)).unwrap() + "\n";
            let at = Instant::now();
            call(
                "spring.check",
                json!({ "root": root, "path": path, "text": text }),
            )
            .await;
            typed = at.elapsed();
        }
        let files = found["files"].as_array().unwrap();
        let n: usize = files
            .iter()
            .map(|f| f["problems"].as_array().unwrap().len())
            .sum();
        println!(
            "== boot {} modules {} beans {} endpoints {} configs {} libraries {} | read {first:?} check all {all:?} one {typed:?} | problems {n}",
            p["boot"],
            count("modules"),
            count("beans"),
            count("endpoints"),
            count("configs"),
            p["libraries"]
        );
        if say {
            for f in files {
                for x in f["problems"].as_array().unwrap() {
                    println!(
                        "{}:{} {}",
                        f["path"].as_str().unwrap(),
                        x["line"].as_u64().unwrap() + 1,
                        x["message"].as_str().unwrap()
                    );
                }
            }
        }
    }
}
