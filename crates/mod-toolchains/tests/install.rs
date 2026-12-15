#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `jdk.install` against a local stand-in for the Adoptium API.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use core_fetch::test_server::{Route, TestServer};
use core_kernel::{Kernel, KernelConfig};
use mod_toolchains::{Platform, Probe, ToolchainsModule};
use serde_json::{Value, json};

const RELEASE: &str = "jdk-21.0.5+11";

/// A Temurin-shaped archive for this OS: one top directory, and on macOS
/// the `Contents/Home` bundle layout.
fn fake_jdk(platform: Platform) -> (String, Vec<u8>) {
    let inner = if platform.os == "mac" {
        format!("{RELEASE}/Contents/Home")
    } else {
        RELEASE.to_owned()
    };
    let java = if platform.os == "windows" {
        "bin/java.exe"
    } else {
        "bin/java"
    };
    let files: Vec<(String, Vec<u8>)> = vec![
        (format!("{inner}/{java}"), b"#!/bin/sh\n".to_vec()),
        (
            format!("{inner}/release"),
            b"IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"21.0.5\"\nIMAGE_TYPE=\"JDK\"\n"
                .to_vec(),
        ),
    ];
    if platform.os == "windows" {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        for (n, d) in &files {
            w.start_file(n.as_str(), o).unwrap();
            w.write_all(d).unwrap();
        }
        (
            "OpenJDK21U-jdk.zip".into(),
            w.finish().unwrap().into_inner(),
        )
    } else {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (n, d) in &files {
            let mut h = tar::Header::new_gnu();
            h.set_size(d.len() as u64);
            h.set_mode(0o755);
            b.append_data(&mut h, n, d.as_slice()).unwrap();
        }
        (
            "OpenJDK21U-jdk.tar.gz".into(),
            b.into_inner().unwrap().finish().unwrap(),
        )
    }
}

fn asset_route(srv: &TestServer, platform: Platform, name: &str, sha: &str) -> String {
    let path = format!(
        "/v3/assets/latest/21/hotspot?architecture={}&image_type=jdk&os={}&vendor=eclipse",
        platform.arch, platform.os
    );
    srv.route(
        &path,
        Route::ok(
            json!([{
                "binary": { "os": platform.os, "architecture": platform.arch, "image_type": "jdk",
                    "package": { "name": name, "link": format!("{}/dl/{name}", srv.base()),
                                 "checksum": sha, "size": 10 } },
                "release_name": RELEASE,
                "version": { "major": 21, "openjdk_version": "21.0.5+11-LTS" }
            }])
            .to_string(),
        ),
    );
    path
}

async fn kernel(home: &Path, api: &str) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(home));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(ToolchainsModule::with_probe(Probe::default()))];
    let k = Kernel::start(c).await.unwrap();
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("toolchains.jdk.api_url", json!(api))
        .unwrap();
    k
}

fn entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|r| {
            r.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn installs_lists_picks_and_removes_a_jdk() {
    let Some(platform) = Platform::current() else {
        return;
    };
    let srv = TestServer::start().unwrap();
    let (name, bytes) = fake_jdk(platform);
    let sha = core_fetch::sha256_bytes(&bytes);
    // The download link redirects once, as GitHub release links do.
    srv.route(
        &format!("/dl/{name}"),
        Route::redirect(302, &format!("/blob/{name}")),
    );
    srv.route(&format!("/blob/{name}"), Route::ok(bytes));
    asset_route(&srv, platform, &name, &sha);
    srv.route(
        "/v3/info/available_releases",
        Route::ok(
            json!({"available_releases":[17,21,25],"available_lts_releases":[17,21,25],"most_recent_lts":25})
                .to_string(),
        ),
    );

    let t = tempfile::tempdir().unwrap();
    let k = kernel(&t.path().join("home"), &srv.base()).await;
    let h = k.handle();
    let p = h.plugins();

    let a = p.invoke("jdk.available", Value::Null).await.unwrap();
    assert_eq!(a["recommended"], 25);
    assert_eq!(a["downloads_allowed"], true);

    let r = p
        .invoke("jdk.install", json!({ "feature": 21 }))
        .await
        .unwrap();
    assert_eq!(r["installed"], true, "{r}");
    assert_eq!(r["jdk"]["version"], "21.0.5");
    let home = std::path::PathBuf::from(r["jdk"]["home"].as_str().unwrap());
    let tc = t.path().join("home/toolchains");
    assert!(
        home.starts_with(tc.join("jdk/temurin-21.0.5+11")),
        "{}",
        home.display()
    );
    assert!(
        entries(&tc.join(".downloads")).is_empty(),
        "archive left behind"
    );

    // Detection now sees it, and a repository asking for 21 gets it.
    let list = p
        .invoke("jdk.list", json!({ "refresh": true }))
        .await
        .unwrap();
    let jdks = list["jdks"].as_array().unwrap();
    assert_eq!(jdks.len(), 1);
    assert_eq!(jdks[0]["sources"], json!(["managed"]));
    let repo = t.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join(".java-version"), "21\n").unwrap();
    let c = p
        .invoke("jdk.for_repo", json!({ "path": repo }))
        .await
        .unwrap();
    assert_eq!(c["fit"], "matched");

    // Installing again finds it.
    let again = p
        .invoke("jdk.install", json!({ "feature": 21 }))
        .await
        .unwrap();
    assert_eq!(again["installed"], false);
    assert_eq!(srv.hits(&format!("/blob/{name}")), 1);

    // Only managed JDKs can be removed.
    assert!(
        p.invoke("jdk.remove", json!({ "home": repo }))
            .await
            .is_err()
    );
    p.invoke("jdk.remove", json!({ "home": home }))
        .await
        .unwrap();
    assert!(entries(&tc.join("jdk")).is_empty());
    let list = p.invoke("jdk.list", Value::Null).await.unwrap();
    assert!(list["jdks"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_bad_checksums_missing_builds_and_disabled_downloads() {
    let Some(platform) = Platform::current() else {
        return;
    };
    let srv = TestServer::start().unwrap();
    let (name, bytes) = fake_jdk(platform);
    srv.route(&format!("/dl/{name}"), Route::ok(bytes));
    asset_route(&srv, platform, &name, &"0".repeat(64));

    let t = tempfile::tempdir().unwrap();
    let k = kernel(&t.path().join("home"), &srv.base()).await;
    let h = k.handle();
    let p = h.plugins();
    let tc = t.path().join("home/toolchains");

    let err = p
        .invoke("jdk.install", json!({ "feature": 21 }))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("checksum"), "{err}");
    assert!(entries(&tc.join("jdk")).is_empty());
    assert!(entries(&tc.join(".downloads")).is_empty());

    let err = p
        .invoke("jdk.install", json!({ "feature": 17 }))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("404"), "{err}");
    assert!(
        p.invoke("jdk.install", json!({ "feature": 3 }))
            .await
            .is_err()
    );

    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("toolchains.downloads", json!(false))
        .unwrap();
    let hits = srv.hits(&format!("/dl/{name}"));
    let err = p
        .invoke("jdk.install", json!({ "feature": 21 }))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("turned off"), "{err}");
    assert_eq!(srv.hits(&format!("/dl/{name}")), hits);
}

/// A real Temurin JDK from the Adoptium API, then `java -version` from it.
/// Needs network: `NET_TESTS=1` (CI sets it).
#[tokio::test(flavor = "multi_thread")]
async fn real_temurin_installs_and_runs() {
    if std::env::var_os("NET_TESTS").is_none() || Platform::current().is_none() {
        eprintln!("skipped: set NET_TESTS=1 to download a JDK");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let k = kernel(&t.path().join("home"), mod_toolchains::install::DEFAULT_API).await;
    let h = k.handle();
    let p = h.plugins();
    let a = p.invoke("jdk.available", Value::Null).await.unwrap();
    assert!(
        a["releases"].as_array().unwrap().iter().any(|v| v == 21),
        "{a}"
    );
    let started = std::time::Instant::now();
    let r = p
        .invoke("jdk.install", json!({ "feature": 21 }))
        .await
        .unwrap();
    eprintln!("JDK installed in {:?}: {}", started.elapsed(), r["jdk"]);
    assert_eq!(r["jdk"]["major"], 21);
    assert_eq!(r["jdk"]["vendor"], "temurin");
    let home = std::path::PathBuf::from(r["jdk"]["home"].as_str().unwrap());
    let java = home
        .join("bin")
        .join(if cfg!(windows) { "java.exe" } else { "java" });
    let out = std::process::Command::new(&java)
        .arg("-version")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("21."), "{text}");
}
