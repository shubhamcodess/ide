#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What the Maven and Gradle window shows before any build tool runs.

use std::path::Path;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use mod_build::BuildSystemModule;
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle().plugins().invoke(cmd, params).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn modules_profiles_and_files_are_known_without_the_tool() {
    let t = tempfile::tempdir().unwrap();
    let (mvn, gr) = (t.path().join("shop"), t.path().join("desk"));
    write(
        &mvn,
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>a.b</groupId>\
         <artifactId>shop</artifactId><version>1</version><packaging>pom</packaging>\
         <modules><module>core</module></modules>\
         <profiles><profile><id>dev</id></profile></profiles></project>",
    );
    write(
        &mvn,
        "core/pom.xml",
        "<project><parent><groupId>a.b</groupId><artifactId>shop</artifactId>\
         <version>1</version></parent><artifactId>core</artifactId></project>",
    );
    write(&gr, "settings.gradle.kts", "include(\":app\")\n");
    write(&gr, "app/build.gradle.kts", "plugins { java }\n");
    let mut c = KernelConfig::new(core_settings::Paths::under(t.path().join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.modules = vec![Arc::new(BuildSystemModule::with_probe(
        mod_toolchains::Probe::from_env(),
    ))];
    let k = Kernel::start(c).await.unwrap();

    let maven = call(&k, "build.panel", json!({ "path": mvn })).await;
    let text = maven.to_string();
    assert!(text.contains("\"dev\""), "{text}");
    assert!(text.contains("\"core/pom.xml\""), "{text}");
    let gradle = call(&k, "build.panel", json!({ "path": gr })).await;
    let text = gradle.to_string();
    assert!(text.contains("\"app/build.gradle.kts\""), "{text}");

    let s = call(&k, "build.structure", json!({ "path": mvn })).await;
    let core = s["modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["dir"] == "core")
        .unwrap();
    assert_eq!(core["output"], "core/target/classes");
    assert_eq!(core["missing"][0]["path"], "core/src/main/java");
    assert!(core["level"].is_null() && s["libraries"].is_null(), "{s}");
    let v = call(
        &k,
        "build.level",
        json!({ "path": gr, "dir": "app", "release": 21 }),
    )
    .await;
    assert_eq!(v["file"], "app/build.gradle.kts");
    assert!(
        v["after"]
            .as_str()
            .unwrap()
            .contains("JavaLanguageVersion.of(21)"),
        "{v}"
    );
    k.shutdown().await.unwrap();
}
