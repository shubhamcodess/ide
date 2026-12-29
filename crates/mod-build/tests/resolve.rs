#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Classpaths from the real build tools, run as supervised jobs through the
//! kernel. Each test is skipped (with a note) when its tool is not
//! installed; CI runners have both.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use mod_build::BuildSystemModule;
use mod_build::classpath::on_path;
use serde_json::{Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn kernel(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(BuildSystemModule::with_probe(
        mod_toolchains::Probe::from_env(),
    ))];
    Kernel::start(c).await.unwrap()
}

async fn classpath(k: &Kernel, root: &Path, resolve: bool) -> Value {
    k.handle()
        .plugins()
        .invoke(
            "build.classpath",
            json!({ "path": root, "resolve": resolve, "timeout_ms": 600_000 }),
        )
        .await
        .unwrap()
}

fn paths(v: &Value) -> Vec<PathBuf> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| PathBuf::from(p.as_str().unwrap()))
        .collect()
}

fn tool(names: &[&str]) -> bool {
    let found = on_path(names).is_some();
    if !found {
        eprintln!(
            "skipped: {} is not installed",
            names.first().copied().unwrap_or_default()
        );
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn maven_reactor_classpath() {
    if !tool(if cfg!(windows) {
        &["mvn.cmd", "mvn.bat"]
    } else {
        &["mvn"]
    }) {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    write(
        &root,
        "pom.xml",
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>com.acme</groupId><artifactId>parent</artifactId><version>1.0</version><packaging>pom</packaging>
<properties><maven.compiler.release>17</maven.compiler.release></properties>
<modules><module>lib</module><module>app</module></modules></project>"#,
    );
    write(
        &root,
        "lib/pom.xml",
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<parent><groupId>com.acme</groupId><artifactId>parent</artifactId><version>1.0</version></parent><artifactId>lib</artifactId></project>"#,
    );
    write(
        &root,
        "app/pom.xml",
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<parent><groupId>com.acme</groupId><artifactId>parent</artifactId><version>1.0</version></parent><artifactId>app</artifactId>
<dependencies><dependency><groupId>com.acme</groupId><artifactId>lib</artifactId><version>1.0</version></dependency></dependencies></project>"#,
    );
    write(
        &root,
        "lib/src/main/java/a/Lib.java",
        "package a; public class Lib {}\n",
    );
    write(
        &root,
        "app/src/main/java/a/App.java",
        "package a; public class App { Lib l; }\n",
    );
    let k = kernel(t.path()).await;

    assert_eq!(classpath(&k, &root, false).await["status"], "none");
    let r = classpath(&k, &root, true).await;
    assert_eq!(r["status"], "resolved", "{r:#}");
    let app = &r["classpath"]["modules"]["app"];
    let compile = paths(&app["main"]["compile"]);
    assert!(
        compile.iter().any(|p| p.ends_with("lib/target/classes")),
        "{compile:?}"
    );
    assert!(paths(&app["main"]["runtime"])[0].ends_with("app/target/classes"));
    // The deps file Maven wrote is removed after reading.
    assert!(!root.join("app/target/classpath-deps.txt").exists());

    assert_eq!(classpath(&k, &root, true).await["status"], "fresh");
    let pom = std::fs::read_to_string(root.join("app/pom.xml")).unwrap();
    std::fs::write(root.join("app/pom.xml"), pom.replace("</dependencies>", "<dependency><groupId>com.acme</groupId><artifactId>nope</artifactId><version>9</version></dependency></dependencies>")).unwrap();
    assert_eq!(classpath(&k, &root, false).await["status"], "stale");
    // A dependency that does not exist: the job fails, the output says why,
    // and the last good classpath is still returned.
    let f = classpath(&k, &root, true).await;
    assert_eq!(f["status"], "failed", "{f:#}");
    assert!(
        f["output"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_str().unwrap().contains("nope")),
        "{f:#}"
    );
    assert!(f["classpath"]["modules"]["app"].is_object());
}

#[tokio::test(flavor = "multi_thread")]
async fn gradle_classpath() {
    if !tool(if cfg!(windows) {
        &["gradle.bat", "gradle.cmd"]
    } else {
        &["gradle"]
    }) {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    write(
        &root,
        "settings.gradle.kts",
        "rootProject.name = \"demo\"\ninclude(\"app\", \"lib\")\n",
    );
    write(
        &root,
        "lib/build.gradle.kts",
        "plugins { `java-library` }\n",
    );
    write(
        &root,
        "app/build.gradle.kts",
        "plugins { java }\ndependencies { implementation(project(\":lib\")) }\n",
    );
    let k = kernel(t.path()).await;
    let r = classpath(&k, &root, true).await;
    assert_eq!(r["status"], "resolved", "{r:#}");
    let app = &r["classpath"]["modules"][":app"];
    let compile = paths(&app["main"]["compile"]);
    assert!(
        compile
            .iter()
            .any(|p| p.starts_with(root.join("lib")) || p.to_string_lossy().contains("lib")),
        "{compile:?}"
    );
    assert!(app["test"]["runtime"].is_array());
    assert!(r["classpath"]["modules"][":lib"].is_object());
    assert_eq!(classpath(&k, &root, true).await["status"], "fresh");
}

/// The editor reads the libraries of a project while its application is
/// started: one Maven runs, both get its answer.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn two_who_ask_at_once_share_one_resolution() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    write(
        &root,
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>a</groupId><artifactId>b</artifactId><version>1</version></project>",
    );
    // A build tool that takes its time and then fails, counting its starts.
    write(
        &root,
        "mvnw",
        "#!/bin/sh\necho x >> starts\nsleep 1\necho '[ERROR] no network today'\nexit 1\n",
    );
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let k = kernel(t.path()).await;
    let (a, b) = tokio::join!(classpath(&k, &root, true), classpath(&k, &root, true));
    assert_eq!(a["status"], "failed", "{a:#}");
    assert_eq!(a["reason"], b["reason"]);
    assert_eq!(a["reason"], "no network today");
    let starts = || {
        std::fs::read_to_string(root.join("starts"))
            .unwrap()
            .lines()
            .count()
    };
    assert_eq!(starts(), 1);
    // Who asks later gets a new try.
    classpath(&k, &root, true).await;
    assert_eq!(starts(), 2);
}

/// The very first load fails: its cause is known and stays with the project
/// until the build files change.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_first_load_is_kept_with_what_helps() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    let pom = "<project><modelVersion>4.0.0</modelVersion><groupId>a</groupId><artifactId>b</artifactId><version>1</version></project>";
    write(&root, "pom.xml", pom);
    write(
        &root,
        "mvnw",
        "#!/bin/sh\necho '[ERROR] Could not transfer artifact x:y:pom:1 from/to company (https://repo.example.com/m): status code: 401'\nexit 1\n",
    );
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let k = kernel(t.path()).await;
    let f = classpath(&k, &root, true).await;
    assert_eq!(
        (&f["status"], &f["act"]),
        (&json!("failed"), &json!("sign_in")),
        "{f:#}"
    );
    let h = k.handle();
    let look = || {
        h.plugins()
            .invoke("build.structure", json!({ "path": root }))
    };
    let s = look().await.unwrap();
    assert_eq!(s["trouble"]["act"], "sign_in", "{s:#}");
    write(&root, "pom.xml", &pom.replace("<version>1<", "<version>2<"));
    assert!(look().await.unwrap()["trouble"].is_null());
}
