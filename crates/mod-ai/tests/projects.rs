#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Projects for agents (ADR-0143), through the kernel: a build run, the setup
//! of a project read and changed, and run settings made and changed.

mod common;

use std::os::unix::fs::PermissionsExt;

use common::*;
use core_kernel::Kernel;
use serde_json::{Value, json};

async fn uses(k: &Kernel, chat: &str, name: &str, args: Value) -> (String, bool) {
    let q = json!({ "session": chat, "name": name, "arguments": args });
    let v = call(k, "ai.tools.call", q).await;
    (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_builds_sets_up_and_makes_run_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    write(
        &repo,
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>a</groupId><artifactId>svc</artifactId><version>1</version>\n<properties><maven.compiler.release>17</maven.compiler.release></properties></project>",
    );
    // A Maven that says what it was told, and fails for `verify`.
    write(
        &repo,
        "mvnw",
        "#!/bin/sh\necho \"told: $@\"\ncase \"$*\" in *verify*) echo '[ERROR] A.java:[3,5] cannot find symbol'; exit 1;; esac\necho 'BUILD SUCCESS'\n",
    );
    let exe = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(repo.join("mvnw"), exe.clone()).unwrap();
    let jdk = base.join("jdk-21");
    write(
        &jdk,
        "release",
        "JAVA_VERSION=\"21.0.1\"\nIMAGE_TYPE=\"JDK\"\n",
    );
    for b in ["bin/java", "bin/javac"] {
        write(&jdk, b, "#!/bin/sh\n");
        std::fs::set_permissions(jdk.join(b), exe.clone()).unwrap();
    }
    let (run, tables) = mod_run::RunModule::bundle();
    let more = vec![
        run,
        mod_build::BuildSystemModule::bundle(),
        mod_toolchains::ToolchainsModule::bundle(),
    ];
    let k = start_more(&base, more, tables).await;
    me(&k, &repo).await;
    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": repo }),
    )
    .await;
    let chat = c["chat"].as_str().unwrap().to_owned();
    let go = |name: &'static str, args: Value| uses(&k, &chat, name, args);

    // Unasked nothing is run or changed.
    let (t, failed) = go("build_run", json!({ "goals": ["compile"] })).await;
    assert!(failed && t.contains("nobody to ask"), "{t}");
    set(&k, "ai.tools.project", json!("allow"));
    // What goes to others is asked about all the same.
    let (t, failed) = go("build_run", json!({ "goals": ["clean", "deploy"] })).await;
    assert!(failed && t.contains("nobody to ask"), "{t}");

    let (t, failed) = go("project_change", json!({ "jdk": jdk })).await;
    assert!(!failed && t.contains("JDK 21.0.1"), "{t}");
    let (t, failed) = go(
        "build_run",
        json!({ "goals": ["mvn clean install"], "output": true }),
    )
    .await;
    assert!(
        !failed && t.contains("succeeded") && t.contains("JDK 21.0.1"),
        "{t}"
    );
    assert!(
        t.contains("clean install") && !t.contains("mvn clean"),
        "{t}"
    );
    let (t, failed) = go("build_run", json!({ "goals": ["verify"] })).await;
    assert!(failed && t.contains("cannot find symbol"), "{t}");

    let (t, failed) = go("project_change", json!({ "level": 21 })).await;
    assert!(!failed, "{t}");
    assert!(
        std::fs::read_to_string(repo.join("pom.xml"))
            .unwrap()
            .contains("release>21<")
    );
    let (t, failed) = go("project_change", json!({ "profiles": ["dev"] })).await;
    assert!(!failed, "{t}");
    let (t, failed) = go("project_setup", json!({})).await;
    let v: Value = serde_json::from_str(&t).unwrap();
    assert!(!failed && v["jdk"]["version"] == "21.0.1", "{t}");
    assert_eq!(v["modules"][0]["level"]["java"], 21, "{t}");
    let (t, failed) = go("project_change", json!({ "jdk": "3" })).await;
    assert!(failed && t.contains("no JDK 3"), "{t}");
    let (t, failed) = go("project_change", json!({})).await;
    assert!(failed && t.contains("say what to change"), "{t}");

    // A run setting is made, changed in one thing, and holds no secrets.
    let (t, failed) = go(
        "run_setting_write",
        json!({ "name": "shop", "main": "a.Main", "env": { "MODE": "x", "B": "1" } }),
    )
    .await;
    assert!(!failed && t.contains("made"), "{t}");
    let change = json!({ "name": "shop", "env": { "B": "" }, "vm_args": ["-Xmx300m"] });
    let (t, failed) = go("run_setting_write", change).await;
    assert!(!failed && t.contains("changed"), "{t}");
    let (t, _) = go("run_setting", json!({ "name": "shop" })).await;
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(
        (&v["main"], &v["env"]),
        (&json!("a.Main"), &json!({ "MODE": "x" }))
    );
    let (t, failed) = go(
        "run_setting_write",
        json!({ "name": "shop", "env": { "DB_PASSWORD": "made-up" } }),
    )
    .await;
    assert!(failed && t.contains("keychain"), "{t}");
    let (t, failed) = go(
        "run_setting_write",
        json!({ "name": "shop", "remove": true }),
    )
    .await;
    assert!(!failed && t.contains("removed"), "{t}");
    k.shutdown().await.unwrap();
}
