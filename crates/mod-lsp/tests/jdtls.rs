#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The real Eclipse JDT LS on a Maven reactor, with the classpath from
//! `build.classpath`. Skipped unless `JDTLS_HOME` points at an install and
//! Maven and Java 21+ are present (CI installs them on Linux).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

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

#[tokio::test(flavor = "multi_thread")]
async fn jdtls_on_a_maven_reactor() {
    let Some(home) = std::env::var_os("JDTLS_HOME") else {
        eprintln!("skipped: JDTLS_HOME is not set");
        return;
    };
    if mod_lsp::servers::read_jdtls(Path::new(&home)).is_none() {
        eprintln!("skipped: JDTLS_HOME is not a JDT LS install");
        return;
    }
    let mvn = if cfg!(windows) {
        &["mvn.cmd", "mvn.bat"][..]
    } else {
        &["mvn"][..]
    };
    if mod_build::classpath::on_path(mvn).is_none() {
        eprintln!("skipped: Maven is not installed");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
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
<dependencies>
<dependency><groupId>com.acme</groupId><artifactId>lib</artifactId><version>1.0</version></dependency>
<dependency><groupId>org.slf4j</groupId><artifactId>slf4j-api</artifactId><version>2.0.9</version></dependency>
</dependencies></project>"#,
    );
    write(
        &root,
        "lib/src/main/java/a/Lib.java",
        "package a;\npublic class Lib {\n  public static int answer() { return 42; }\n}\n",
    );
    let app = write(
        &root,
        "app/src/main/java/a/App.java",
        "package a;\nimport org.slf4j.Logger;\npublic class App {\n  Logger log;\n  int x = Lib.answer();\n  Missing m;\n}\n",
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

    let cp = call(
        &k,
        "build.classpath",
        json!({ "path": root, "resolve": true, "timeout_ms": 600_000 }),
    )
    .await;
    assert_eq!(cp["status"], "resolved", "{cp}");

    eprintln!("servers: {}", call(&k, "lsp.servers", json!({})).await);
    let t0 = Instant::now();
    let opened = call(&k, "lsp.open", json!({ "path": app })).await;
    let cold = t0.elapsed();
    assert_eq!(opened["server"]["detail"]["classpath"], "fresh");
    let d = call(
        &k,
        "lsp.diagnostics",
        json!({ "path": app, "wait_ms": 120_000 }),
    )
    .await;
    let msgs: Vec<String> = d["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["message"].as_str().unwrap_or_default().to_owned())
        .collect();
    let first_diag = t0.elapsed();
    eprintln!("cold start {cold:?}, first diagnostics {first_diag:?}: {msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("Missing")), "{msgs:?}");
    assert!(
        !msgs
            .iter()
            .any(|m| m.contains("Logger") || m.contains("Lib")),
        "{msgs:?}"
    );

    let def = call(
        &k,
        "lsp.definition",
        json!({ "path": app, "line": 4, "character": 11 }),
    )
    .await;
    let target = def["locations"][0]["path"].as_str().unwrap().to_owned();
    assert!(
        target
            .replace('\\', "/")
            .ends_with("lib/src/main/java/a/Lib.java"),
        "{def}"
    );
    let hover = call(
        &k,
        "lsp.hover",
        json!({ "path": app, "line": 4, "character": 16 }),
    )
    .await;
    assert!(
        hover["text"]
            .as_str()
            .unwrap_or_default()
            .contains("answer"),
        "{hover}"
    );
    let comp = call(
        &k,
        "lsp.completion",
        json!({ "path": app, "line": 4, "character": 14 }),
    )
    .await;
    assert!(comp["total"].as_u64().unwrap() > 0, "{comp}");

    call(&k, "lsp.stop", json!({})).await;
    let t1 = Instant::now();
    call(&k, "lsp.open", json!({ "path": app })).await;
    let d = call(
        &k,
        "lsp.diagnostics",
        json!({ "path": app, "wait_ms": 120_000 }),
    )
    .await;
    eprintln!("warm restart to diagnostics {:?}", t1.elapsed());
    assert!(d["diagnostics"].to_string().contains("Missing"));

    for f in [
        ".project",
        ".classpath",
        ".settings",
        "app/.project",
        "lib/.classpath",
        "bin",
    ] {
        assert!(!root.join(f).exists(), "{f} written into the repository");
    }
    k.shutdown().await.unwrap();
}
