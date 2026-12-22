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

/// A changed build file: its new library is there after `lsp.load_build`,
/// in the same server, and a build that fails says why and breaks nothing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_build_is_loaded_into_the_running_server() {
    if std::env::var_os("JDTLS_HOME").is_none() {
        eprintln!("skipped: JDTLS_HOME is not set");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    // A library of one class.
    let lib = write(
        &base,
        "lib/org/mail/Mail.java",
        "package org.mail;\npublic class Mail {}\n",
    );
    let dir = base.join("lib");
    let run = |cmd: &str, args: &[&str]| {
        let done = std::process::Command::new(cmd)
            .args(args)
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(done.success(), "{cmd}");
    };
    run("javac", &["--release", "17", lib.to_str().unwrap()]);
    run("jar", &["cf", "mail.jar", "org"]);
    // Stands in for Maven: it knows the library once the pom asks for it.
    let root = base.join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let pom = |more: &str| {
        format!(
            "<project><modelVersion>4.0.0</modelVersion><groupId>a</groupId><artifactId>shop</artifactId><version>1</version>{more}</project>"
        )
    };
    let mail = "<dependencies><dependency><groupId>org.mail</groupId><artifactId>mail</artifactId><version>1</version></dependency></dependencies>";
    write(&root, "pom.xml", &pom(""));
    write(
        &root,
        "mvnw",
        &format!(
            "mkdir -p target; : > target/classpath-deps.txt\ngrep -q broken pom.xml && echo '[ERROR] Could not find artifact x:broken:jar:1 -> [Help 1]' && exit 1\ngrep -q org.mail pom.xml && echo '   org.mail:mail:jar:1:compile:{}/mail.jar' >> target/classpath-deps.txt\nexit 0\n",
            dir.display()
        ),
    );
    let text = "package com.acme;\npublic class App {\n  org.mail.Mail mail;\n}\n";
    let app = write(&root, "src/main/java/com/acme/App.java", text);
    let mut c = KernelConfig::new(core_settings::Paths::under(base.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_build::BuildSystemModule::bundle(),
        mod_lsp::LspModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    let file = root.join("pom.xml");
    let of = json!({ "path": file });
    let state = call(&k, "lsp.build_state", of.clone()).await;
    assert_eq!(
        (&state["tool"], &state["status"]),
        (&json!("maven"), &json!("none")),
        "{state}"
    );
    let r = call(&k, "lsp.load_build", of.clone()).await;
    assert_eq!(r["status"], "untrusted", "{r}");
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("trust.folders", json!([root]))
        .unwrap();

    call(&k, "lsp.open", json!({ "path": app })).await;
    until(&k, &app, "library unknown", has("cannot be resolved")).await;
    assert_eq!(
        call(&k, "lsp.build_state", of.clone()).await["status"],
        "fresh"
    );
    let pid = call(&k, "lsp.status", Value::Null).await["servers"][0]["pid"].clone();

    write(&root, "pom.xml", &pom(mail));
    assert_eq!(
        call(&k, "lsp.build_state", of.clone()).await["status"],
        "stale"
    );
    let r = call(&k, "lsp.load_build", of.clone()).await;
    assert_eq!(
        (&r["status"], &r["libraries"], &r["restart"]),
        (&json!("loaded"), &json!(1), &json!(false)),
        "{r}"
    );
    until(&k, &app, "library loaded", <[String]>::is_empty).await;
    assert_eq!(
        call(&k, "lsp.build_state", of.clone()).await["status"],
        "fresh"
    );

    write(&root, "pom.xml", &pom("<name>broken</name>"));
    let r = call(&k, "lsp.load_build", of.clone()).await;
    assert_eq!(
        (&r["status"], &r["reason"]),
        (
            &json!("failed"),
            &json!("Could not find artifact x:broken:jar:1")
        ),
        "{r}"
    );
    until(&k, &app, "old libraries stay", <[String]>::is_empty).await;
    write(&root, "pom.xml", "<project><a></project>");
    let state = call(&k, "lsp.build_state", of).await;
    assert_eq!(state["status"], "unreadable", "{state}");
    assert_eq!(
        call(&k, "lsp.status", Value::Null).await["servers"][0]["pid"],
        pid
    );
    k.shutdown().await.unwrap();
}

/// Applies a planned move on disk, as the editor does.
async fn go(k: &Kernel, root: &Path, moves: Value) {
    let v = call(
        k,
        "move.plan",
        json!({ "root": root, "moves": moves, "twins": true }),
    )
    .await;
    assert_eq!(v["notes"], json!([]), "{v}");
    let after = call(
        k,
        "lsp.apply_edit",
        json!({ "edit": { "changes": v["changes"] } }),
    )
    .await;
    let mut told = Vec::new();
    for f in after["files"].as_array().unwrap() {
        std::fs::write(f["path"].as_str().unwrap(), f["text"].as_str().unwrap()).unwrap();
        told.push(json!({ "path": f["path"], "kind": "changed" }));
    }
    for m in v["moves"].as_array().unwrap() {
        let to = Path::new(m["to"].as_str().unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::rename(m["from"].as_str().unwrap(), to).unwrap();
        told.push(json!({ "path": m["from"], "kind": "deleted" }));
        told.push(json!({ "path": m["to"], "kind": "created" }));
    }
    call(k, "lsp.files_changed", json!({ "changes": told })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn moved_classes_and_renamed_packages_still_compile() {
    if std::env::var_os("JDTLS_HOME").is_none() {
        eprintln!("skipped: JDTLS_HOME is not set");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let main = "src/main/java/com/acme";
    let test = "src/test/java/com/acme";
    write(
        &root,
        &format!("{main}/dto/Order.java"),
        "package com.acme.dto;\n\nimport java.util.List;\n\npublic class Order {\n  public static Order of() { return new Order(); }\n  public List<Line> lines;\n  public static class Id {}\n}\n",
    );
    write(
        &root,
        &format!("{main}/dto/Line.java"),
        "package com.acme.dto;\n\npublic record Line(Order order, Order.Id id) {}\n",
    );
    write(
        &root,
        &format!("{main}/dto/v1/Old.java"),
        "package com.acme.dto.v1;\n\nimport com.acme.dto.*;\n\npublic class Old extends Order { Line line; }\n",
    );
    let app = write(
        &root,
        &format!("{main}/App.java"),
        "package com.acme;\n\nimport static com.acme.dto.Order.of;\n\nimport com.acme.dto.Order;\nimport com.acme.dto.v1.Old;\n\npublic class App {\n  Order order = of();\n  Order.Id id;\n  com.acme.dto.Line line;\n  Old old;\n}\n",
    );
    write(
        &root,
        &format!("{test}/dto/OrderTest.java"),
        "package com.acme.dto;\n\nclass OrderTest { Order order = Order.of(); Line line; }\n",
    );
    let mut c = KernelConfig::new(core_settings::Paths::under(t.path().join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_build::BuildSystemModule::bundle(),
        mod_index::IndexModule::bundle(),
        mod_moves::MovesModule::bundle(),
        mod_lsp::LspModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    call(&k, "lsp.open", json!({ "path": app })).await;
    until(&k, &app, "start", <[String]>::is_empty).await;

    let clean = async |step: &str, files: &[String]| {
        for f in files {
            let p = root.join(f);
            call(&k, "lsp.open", json!({ "path": p })).await;
            until(&k, &p, &format!("{step}: {f}"), <[String]>::is_empty).await;
            call(&k, "lsp.close", json!({ "path": p })).await;
        }
    };
    let app_rel = format!("{main}/App.java");
    call(&k, "lsp.close", json!({ "path": app })).await;

    go(&k, &root, json!([{ "from": format!("{main}/dto/Order.java"), "to": format!("{main}/model/Order.java") }])).await;
    clean(
        "class moved",
        &[
            app_rel.clone(),
            format!("{main}/model/Order.java"),
            format!("{main}/dto/Line.java"),
            format!("{main}/dto/v1/Old.java"),
            format!("{test}/dto/OrderTest.java"),
        ],
    )
    .await;
    go(
        &k,
        &root,
        json!([{ "from": format!("{main}/dto"), "to": format!("{main}/api") }]),
    )
    .await;
    clean(
        "package renamed",
        &[
            app_rel.clone(),
            format!("{main}/model/Order.java"),
            format!("{main}/api/Line.java"),
            format!("{main}/api/v1/Old.java"),
            format!("{test}/api/OrderTest.java"),
        ],
    )
    .await;
    go(&k, &root, json!([{ "from": format!("{main}/model/Order.java"), "to": format!("{main}/model/Purchase.java") }])).await;
    clean(
        "class renamed",
        &[
            app_rel,
            format!("{main}/model/Purchase.java"),
            format!("{main}/api/Line.java"),
            format!("{main}/api/v1/Old.java"),
            format!("{test}/api/OrderTest.java"),
        ],
    )
    .await;
    k.shutdown().await.unwrap();
}
