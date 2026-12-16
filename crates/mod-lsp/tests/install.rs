#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `lsp.install` against a local download server, and once against the
//! real Eclipse download when `NET_TESTS=1`.

use std::path::Path;
use std::sync::Arc;

use core_fetch::test_server::{Route, TestServer};
use core_kernel::{Kernel, KernelConfig};
use mod_lsp::servers::config_dir_name;
use mod_lsp::{LspModule, Probe};
use serde_json::{Value, json};

fn tar_gz(files: &[(String, &[u8], u32)]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut b = tar::Builder::new(gz);
    for (n, d, mode) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(d.len() as u64);
        h.set_mode(*mode);
        b.append_data(&mut h, n, *d).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap()
}

/// JDT LS archives have no top directory.
fn fake_jdtls() -> Vec<u8> {
    let cfg = config_dir_name(std::env::consts::OS, std::env::consts::ARCH);
    tar_gz(&[
        (
            "plugins/org.eclipse.equinox.launcher_1.6.900.jar".into(),
            b"jar",
            0o644,
        ),
        (format!("{cfg}/config.ini"), b"x=1\n", 0o644),
        ("bin/jdtls".into(), b"#!/bin/sh\n", 0o755),
    ])
}

/// kotlin-lsp releases unpack to a directory with the launchers.
fn fake_kotlin() -> Vec<u8> {
    tar_gz(&[
        ("kotlin-lsp/kotlin-lsp.sh".into(), b"#!/bin/sh\n", 0o755),
        ("kotlin-lsp/kotlin-lsp.cmd".into(), b"@echo off\r\n", 0o644),
        ("kotlin-lsp/lib/a.jar".into(), b"jar", 0o644),
    ])
}

async fn kernel(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(LspModule::with_probes(
        Probe::default(),
        mod_toolchains::Probe::default(),
    ))];
    Kernel::start(c).await.unwrap()
}

fn set(k: &Kernel, key: &str, v: Value) {
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user(key, v)
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn installs_servers_where_the_module_finds_them() {
    let srv = TestServer::start().unwrap();
    let (jdtls, kotlin) = (fake_jdtls(), fake_kotlin());
    srv.route("/m/jdtls-9.9.9.tar.gz", Route::ok(jdtls.clone()));
    srv.route("/m/kotlin-1.2.tar.gz", Route::ok(kotlin.clone()));
    let t = tempfile::tempdir().unwrap();
    let k = kernel(&t.path().join("home")).await;
    let h = k.handle();
    let p = h.plugins();

    // Nothing installed yet.
    let s = p.invoke("lsp.servers", Value::Null).await.unwrap();
    assert!(s["java"]["jdtls"].is_null(), "{s}");

    // kotlin-lsp has no pinned release: it needs a configured download.
    let err = p
        .invoke("lsp.install", json!({ "language": "kotlin" }))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("lsp.kotlin.download"), "{err}");

    // A wrong checksum installs nothing.
    set(
        &k,
        "lsp.java.download",
        json!({ "version": "9.9.9", "url": format!("{}/m/jdtls-9.9.9.tar.gz", srv.base()), "sha256": "1".repeat(64) }),
    );
    let err = p
        .invoke("lsp.install", json!({ "language": "java" }))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("checksum"), "{err}");
    let lsp = t.path().join("home/toolchains/lsp");
    assert!(!lsp.join("jdtls-9.9.9").exists());

    // The Java debugger installs with JDT LS, from its own download.
    let debugger = b"PK\x03\x04 a jar".to_vec();
    srv.route("/m/java-debug-0.1.jar", Route::ok(debugger.clone()));
    set(
        &k,
        "lsp.java.debug_download",
        json!({ "version": "0.1", "url": format!("{}/m/java-debug-0.1.jar", srv.base()), "sha256": core_fetch::sha256_bytes(&debugger) }),
    );

    // The right one installs, and the module finds it.
    set(
        &k,
        "lsp.java.download",
        json!({ "version": "9.9.9", "url": format!("{}/m/jdtls-9.9.9.tar.gz", srv.base()), "sha256": core_fetch::sha256_bytes(&jdtls) }),
    );
    let r = p
        .invoke("lsp.install", json!({ "language": "java" }))
        .await
        .unwrap();
    assert_eq!(r["installed"], true, "{r}");
    assert_eq!(r["debugger"]["installed"], true, "{r}");
    assert_eq!(
        std::fs::read(lsp.join("java-debug-0.1/java-debug.jar")).unwrap(),
        debugger
    );
    let s = p.invoke("lsp.servers", Value::Null).await.unwrap();
    assert_eq!(
        Path::new(s["java"]["jdtls"].as_str().unwrap()),
        lsp.join("jdtls-9.9.9")
    );
    let again = p
        .invoke("lsp.install", json!({ "language": "jdtls" }))
        .await
        .unwrap();
    assert_eq!(again["installed"], false);
    assert_eq!(srv.hits("/m/jdtls-9.9.9.tar.gz"), 2);

    set(
        &k,
        "lsp.kotlin.download",
        json!({ "version": "1.2", "url": format!("{}/m/kotlin-1.2.tar.gz", srv.base()), "sha256": core_fetch::sha256_bytes(&kotlin) }),
    );
    p.invoke("lsp.install", json!({ "language": "kotlin" }))
        .await
        .unwrap();
    let s = p.invoke("lsp.servers", Value::Null).await.unwrap();
    assert_eq!(s["kotlin"]["found"], true, "{s}");

    // Downloads can be turned off.
    set(&k, "toolchains.downloads", json!(false));
    let err = p
        .invoke("lsp.install", json!({ "language": "java" }))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("turned off"), "{err}");
    assert!(
        p.invoke("lsp.install", json!({ "language": "rust" }))
            .await
            .is_err()
    );
}

/// The pinned JDT LS from download.eclipse.org: checks the compiled-in
/// SHA-256 against the real file. Needs network: `NET_TESTS=1`.
#[tokio::test(flavor = "multi_thread")]
async fn pinned_jdtls_downloads_and_verifies() {
    if std::env::var_os("NET_TESTS").is_none() {
        eprintln!("skipped: set NET_TESTS=1 to download JDT LS");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let k = kernel(&t.path().join("home")).await;
    let h = k.handle();
    let p = h.plugins();
    let started = std::time::Instant::now();
    let r = p
        .invoke("lsp.install", json!({ "language": "java" }))
        .await
        .unwrap();
    eprintln!("JDT LS installed in {:?}: {r}", started.elapsed());
    assert_eq!(r["installed"], true);
    assert_eq!(r["debugger"]["installed"], true, "{r}");
    let s = p.invoke("lsp.servers", Value::Null).await.unwrap();
    assert!(
        s["java"]["jdtls"]
            .as_str()
            .unwrap()
            .ends_with("jdtls-1.40.0")
    );
}
