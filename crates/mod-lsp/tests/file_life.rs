#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Files that are made, renamed, moved and deleted while the real Eclipse
//! JDT LS runs: it must know each at once, without a restart. Skipped unless
//! `JDTLS_HOME` points at an install.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
    p
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    match k.handle().plugins().invoke(cmd, p).await {
        Ok(v) => v,
        Err(e) => panic!("{cmd}: {e}"),
    }
}

/// Asks until the messages of a file fit, as the editor does; the last answer.
async fn until(k: &Kernel, file: &Path, what: &str, fits: impl Fn(&[String]) -> bool) {
    let t0 = Instant::now();
    loop {
        let d = call(
            k,
            "lsp.diagnostics",
            json!({ "path": file, "wait_ms": 2000 }),
        )
        .await;
        let list: Vec<String> = d["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["message"].as_str().unwrap().to_owned())
            .collect();
        if d["current"] == true && fits(&list) {
            eprintln!("{what}: {:?}", t0.elapsed());
            return;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(25),
            "{what}: {list:?} (current {})",
            d["current"]
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn has(part: &str) -> impl Fn(&[String]) -> bool + '_ {
    move |l| l.iter().any(|m| m.contains(part))
}

#[tokio::test(flavor = "multi_thread")]
async fn files_come_and_go_without_a_restart() {
    if std::env::var_os("JDTLS_HOME").is_none() {
        eprintln!("skipped: JDTLS_HOME is not set");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(
        &root,
        "pom.xml",
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>com.acme</groupId><artifactId>orders</artifactId><version>1.0</version>
<properties><maven.compiler.release>17</maven.compiler.release></properties></project>"#,
    );
    let src = "src/main/java/com/acme";
    let app = write(
        &root,
        &format!("{src}/App.java"),
        "package com.acme;\npublic class App {\n}\n",
    );
    let mut c = KernelConfig::new(core_settings::Paths::under(t.path().join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_build::BuildSystemModule::bundle(),
        mod_lsp::LspModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    call(&k, "lsp.open", json!({ "path": app })).await;
    until(&k, &app, "start", <[String]>::is_empty).await;

    // A class made in a known package, opened at once, then renamed inside.
    let text = "package com.acme;\n\npublic class Test {\n}\n";
    let file = write(&root, &format!("{src}/Test.java"), text);
    call(&k, "lsp.open", json!({ "path": file, "text": text })).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let testy = text.replace("Test", "Testy");
    call(&k, "lsp.change", json!({ "path": file, "text": testy })).await;
    until(
        &k,
        &file,
        "wrong file name",
        has("must be defined in its own file"),
    )
    .await;

    // The same in a package that did not exist.
    let text = "package com.acme.fresh;\n\npublic class One {\n}\n";
    let one = write(&root, &format!("{src}/fresh/One.java"), text);
    call(&k, "lsp.open", json!({ "path": one, "text": text })).await;
    until(&k, &one, "new package", <[String]>::is_empty).await;
    let wrong = text.replace("One", "Won");
    call(&k, "lsp.change", json!({ "path": one, "text": wrong })).await;
    until(
        &k,
        &one,
        "wrong name, new package",
        has("must be defined in its own file"),
    )
    .await;
    call(&k, "lsp.change", json!({ "path": one, "text": text })).await;
    until(&k, &one, "right again", <[String]>::is_empty).await;

    // Used from another open file: found, renamed on disk, then deleted.
    let uses = "package com.acme;\npublic class App {\n  com.acme.fresh.One one;\n}\n";
    call(&k, "lsp.change", json!({ "path": app, "text": uses })).await;
    until(&k, &app, "uses the new class", <[String]>::is_empty).await;
    let two = root.join(src).join("fresh/Two.java");
    std::fs::rename(&one, &two).unwrap();
    std::fs::write(&two, text.replace("One", "Two")).unwrap();
    until(
        &k,
        &app,
        "open user of a renamed class",
        has("cannot be resolved"),
    )
    .await;
    std::fs::rename(&two, &one).unwrap();
    std::fs::write(&one, text).unwrap();
    until(&k, &app, "and back", <[String]>::is_empty).await;
    std::fs::remove_dir_all(one.parent().unwrap()).unwrap();
    until(&k, &app, "its folder deleted", has("cannot be resolved")).await;

    // A whole package moved in from outside, never opened.
    let away = write(
        t.path(),
        "moved/Three.java",
        "package com.acme.moved;\n\npublic class Three {\n}\n",
    );
    let uses = "package com.acme;\npublic class App {\n  com.acme.moved.Three one;\n}\n";
    call(&k, "lsp.change", json!({ "path": app, "text": uses })).await;
    until(&k, &app, "not there yet", has("cannot be resolved")).await;
    std::fs::rename(away.parent().unwrap(), root.join(src).join("moved")).unwrap();
    until(&k, &app, "package moved in", <[String]>::is_empty).await;

    // Renaming the file brings the class and its users along.
    let three = root.join(src).join("moved/Three.java");
    let set = call(
        &k,
        "lsp.will_rename",
        json!({ "from": three, "to": three.with_file_name("Four.java") }),
    )
    .await;
    assert_eq!(
        (&set["edits"], &set["files"]),
        (&json!(2), &json!(2)),
        "{set}"
    );

    // An open file that goes away and comes back (a checkout) must be opened
    // again; the watch says so, and hands over news without being polled.
    let kept = std::fs::read_to_string(&app).unwrap();
    std::fs::remove_file(&app).unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    std::fs::write(&app, &kept).unwrap();
    let w = call(
        &k,
        "lsp.watch",
        json!({ "paths": [app], "since": 0, "wait_ms": 9000 }),
    )
    .await;
    assert_eq!(w["reopen"], json!([app]), "{w}");
    call(&k, "lsp.open", json!({ "path": app, "text": kept })).await;
    until(&k, &app, "back after a checkout", <[String]>::is_empty).await;
    let w = call(&k, "lsp.watch", json!({ "paths": [app], "since": 0 })).await;
    let since = w["seq"].as_u64().unwrap();
    let t0 = Instant::now();
    let (w, _) = tokio::join!(
        call(
            &k,
            "lsp.watch",
            json!({ "paths": [app], "since": since, "wait_ms": 20_000 })
        ),
        async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            call(
                &k,
                "lsp.change",
                json!({ "path": app, "text": kept.replace("App", "Apq") }),
            )
            .await
        }
    );
    eprintln!("watch: {:?} {w}", t0.elapsed());
    assert_eq!(w["files"][0]["path"], json!(app));

    call(&k, "lsp.change", json!({ "path": app, "text": kept })).await;

    // The first test of a module: a source folder that did not exist.
    let text = "package com.acme;\n\nclass AppTest {\n    App app;\n    Missing m;\n}\n";
    let test = write(&root, "src/test/java/com/acme/AppTest.java", text);
    call(&k, "lsp.open", json!({ "path": test, "text": text })).await;
    until(&k, &test, "first test", |l| {
        l.len() == 1 && l[0].contains("Missing cannot be resolved")
    })
    .await;
    k.shutdown().await.unwrap();
}
