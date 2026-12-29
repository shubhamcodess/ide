#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Coverage of a started application, through the kernel. Runs only with `JACOCO_HOME`
//! (see `crates/mod-tests/tests/coverage.rs`), because it needs Maven, too.

use std::path::PathBuf;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use mod_toolchains::Probe;
use serde_json::{Value, json};

async fn ask(k: &Kernel, cmd: &str, p: Value) -> Result<Value, String> {
    let h = k.handle();
    h.plugins().invoke(cmd, p).await.map_err(|e| e.to_string())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lines_an_application_runs_are_known_once_it_ends() {
    let Some(jars) = std::env::var_os("JACOCO_HOME").map(PathBuf::from) else {
        eprintln!("skipped: JACOCO_HOME is not set");
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let (root, home) = (t.path().join("repo"), t.path().join("home"));
    std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>demo</groupId><artifactId>app</artifactId><version>1</version><properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties></project>",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main/java/demo/App.java"),
        "package demo;\npublic class App {\n  public static void main(String[] a) {\n    if (a.length > 3)\n      System.out.println(\"many\");\n    else\n      System.out.println(\"few\");\n  }\n}\n",
    )
    .unwrap();
    let kit = home.join("toolchains/coverage/jacoco-0.8.16");
    std::fs::create_dir_all(&kit).unwrap();
    for j in ["agent.jar", "cli.jar"] {
        std::fs::copy(jars.join(j), kit.join(j)).unwrap();
    }
    let mut c = KernelConfig::new(core_settings::Paths::under(&home));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (run, projectors) = mod_run::RunModule::bundle();
    c.projectors = projectors;
    c.modules = vec![
        run,
        Arc::new(mod_tests::TestsModule::with_probe(Probe::from_env())),
        Arc::new(mod_build::BuildSystemModule::with_probe(Probe::from_env())),
    ];
    let k = Kernel::start(c).await.unwrap();
    ask(
        &k,
        "build.classpath",
        json!({ "path": root, "resolve": true }),
    )
    .await
    .unwrap();
    let p = json!({ "name": "The app", "root": root, "main": "demo.App" });
    ask(&k, "run.profile.save", json!({ "profile": p }))
        .await
        .unwrap();
    ask(
        &k,
        "run.start",
        json!({ "run": "The app", "coverage": true }),
    )
    .await
    .unwrap();
    let mut all = Value::Null;
    for _ in 0..200 {
        all = ask(&k, "test.coverage", json!({ "path": root }))
            .await
            .unwrap();
        if !all.is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(all["app"], "The app", "{all:#}");
    let f = ask(
        &k,
        "test.coverage.file",
        json!({ "path": root, "file": "src/main/java/demo/App.java" }),
    )
    .await
    .unwrap();
    let ran = |n: u64| {
        let l = f["lines"].as_array().unwrap();
        l.iter().find(|x| x["line"] == n).unwrap()["ran"] != 0
    };
    assert!(!ran(5) && ran(7), "{f:#}");
    // Started again it is an ordinary run.
    ask(&k, "run.start", json!({ "run": "The app" }))
        .await
        .unwrap();
    let l = ask(&k, "run.list", json!({})).await.unwrap();
    assert_eq!(l["runs"][0]["covers"], false, "{l:#}");
    k.shutdown().await.unwrap();
}
