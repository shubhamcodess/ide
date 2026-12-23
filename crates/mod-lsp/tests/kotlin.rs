#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The Kotlin server through the kernel, with a small test server that is
//! asked for diagnostics and writes completions itself, as the real one does.

use std::path::Path;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use mod_lsp::LspModule;
use serde_json::{Value, json};

async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, p)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

async fn kernel(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let probe = mod_lsp::Probe {
        kotlin_lsp: Some(env!("CARGO_BIN_EXE_lsp-test-server").into()),
        ..Default::default()
    };
    c.modules = vec![Arc::new(LspModule::with_probes(
        probe,
        mod_toolchains::Probe::default(),
    ))];
    Kernel::start(c).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn kotlin_gets_our_project_is_asked_for_problems_and_writes_completions() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path()).await;
    let root = t.path().join("svc");
    let dir = root.join("src/main/kotlin/a");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>svc</artifactId><version>1</version></project>",
    )
    .unwrap();
    let file = dir.join("A.kt");
    std::fs::write(&file, "package a // ERROR\nlistO\n").unwrap();

    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("lsp.kotlin.heap_mb", json!(900))
        .unwrap();
    let opened = call(&k, "lsp.open", json!({ "path": file })).await;
    let detail = &opened["server"]["detail"];
    let project = Path::new(detail["project"].as_str().unwrap());
    assert!(!project.starts_with(&root), "nothing in the repository");
    let model: Value =
        serde_json::from_str(&std::fs::read_to_string(project.join("workspace.json")).unwrap())
            .unwrap();
    assert_eq!(model["modules"][0]["name"], "svc", "{model}");
    assert_eq!(detail["heap_mb"], 900);
    assert!(
        detail["server"].as_str().unwrap().contains("-Xmx900m"),
        "{detail}"
    );

    // It answers "nothing" until it is ready: that is not taken for clean.
    let ask = json!({ "path": file, "wait_ms": 8000 });
    let d = call(&k, "lsp.diagnostics", ask.clone()).await;
    assert_eq!(d["current"], true, "{d}");
    assert_eq!(d["diagnostics"][0]["message"], "found ERROR");
    call(
        &k,
        "lsp.change",
        json!({ "path": file, "text": "package a\nlistO\n" }),
    )
    .await;
    let d = call(&k, "lsp.diagnostics", ask).await;
    assert_eq!(
        (&d["current"], &d["diagnostics"]),
        (&json!(true), &json!([]))
    );

    let c = call(
        &k,
        "lsp.completion",
        json!({ "path": file, "line": 1, "character": 5 }),
    )
    .await;
    assert_eq!(c["items"][0]["by_server"], true, "{c}");
    assert_eq!(c["items"][0]["signature"], "() (kotlin.collections)");
    let r = call(
        &k,
        "lsp.completion_resolve",
        json!({ "path": file, "index": 0 }),
    )
    .await;
    assert_eq!(r["edits"][0]["text"], "f()", "{r}");
    assert_eq!(r["cursor"], json!({ "line": 1, "col": 7 }));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "package a // ERROR\nlistO\n",
        "no file is written"
    );

    let lib = call(
        &k,
        "lsp.library",
        json!({ "path": file, "uri": "jar:///m2/std.jar!/kotlin/io/ConsoleKt.class" }),
    )
    .await;
    assert_eq!(lib["path"], "std.jar/kotlin/io/ConsoleKt.kt");

    // A new source folder reaches the server's project while it runs.
    let extra = root.join("src/test/kotlin/a");
    std::fs::create_dir_all(&extra).unwrap();
    let test = extra.join("ATest.kt");
    std::fs::write(&test, "package a\n").unwrap();
    call(&k, "lsp.open", json!({ "path": test })).await;
    let model = std::fs::read_to_string(project.join("workspace.json")).unwrap();
    assert!(model.contains("src/test/kotlin"), "{model}");
    k.shutdown().await.unwrap();
}
