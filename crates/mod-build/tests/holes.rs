//! Known holes through the kernel, with a database that is a small server here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use core_fetch::test_server::{Route, TestServer};
use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

const POM: &str = "<project><groupId>c</groupId><artifactId>app</artifactId><version>1</version><dependencies>\n<dependency><groupId>org.a</groupId><artifactId>core</artifactId><version>2.14.1</version></dependency>\n<dependency><groupId>org.b</groupId><artifactId>fine</artifactId><version>1</version></dependency>\n</dependencies></project>";

async fn call(k: &Kernel, command: &str, p: Value) -> Result<Value, String> {
    let r = k.handle().plugins().invoke(command, p).await;
    r.map_err(|e| e.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_only_when_allowed_and_marks_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("pom.xml"), POM).unwrap();
    let server = TestServer::start().unwrap();
    // Libraries are asked for in the order of their names.
    let said = json!({"results": [{"vulns": [{"id": "GHSA-1", "modified": "m"}, {"id": "../x", "modified": "m"}]}, {}]});
    server.route("/querybatch", Route::ok(said.to_string()));
    let hole = json!({"id": "GHSA-1", "aliases": ["CVE-1"], "summary": "Bad", "modified": "m",
        "database_specific": {"severity": "HIGH"}, "affected": [{"package": {"ecosystem": "Maven", "name": "org.a:core"},
        "ranges": [{"events": [{"introduced": "0"}, {"fixed": "2.17.1"}]}]}]});
    server.route("/vulns/GHSA-1", Route::ok(hole.to_string()));

    let mut c = KernelConfig::new(core_settings::Paths::under(dir.path().join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(mod_build::BuildSystemModule::with_probe(
        mod_toolchains::Probe::default(),
    ))];
    let k = Kernel::start(c).await.unwrap();

    let first = call(&k, "build.holes", json!({"path": root}))
        .await
        .unwrap();
    assert_eq!(
        (&first["on"], &first["libraries"]),
        (&json!(false), &json!(2))
    );
    assert!(first["at_ms"].is_null());
    let ask = json!({"path": root, "ask": true});
    assert!(call(&k, "build.holes", ask.clone()).await.is_err());
    assert_eq!(server.hits("/querybatch"), 0);

    {
        let handle = k.handle();
        let mut s = handle.settings().write().unwrap();
        s.set_user("build.library_holes", json!(true)).unwrap();
        s.set_user("build.library_holes_url", json!(server.base()))
            .unwrap();
    }
    let r = call(&k, "build.holes", ask.clone()).await.unwrap();
    assert_eq!(r["found"].as_array().unwrap().len(), 1);
    let one = &r["found"][0];
    assert_eq!(
        (&one["name"], &one["closes"]),
        (&json!("org.a:core"), &json!("2.17.1"))
    );
    assert_eq!(one["holes"][0]["cve"], "CVE-1");
    assert_eq!(
        (&one["at"][0]["path"], &one["at"][0]["line"]),
        (&json!("pom.xml"), &json!(1))
    );

    // What was said holds for a day.
    call(&k, "build.holes", ask).await.unwrap();
    assert_eq!(server.hits("/querybatch"), 1);
    let checked = json!({"root": root, "path": "pom.xml", "text": POM, "at": 0});
    let c = call(&k, "build.check", checked).await.unwrap();
    let p = c["problems"].as_array().unwrap();
    let p = p.iter().find(|p| p["security"] == true).unwrap();
    assert_eq!(p["change"]["insert"], "2.17.1");
    k.shutdown().await.unwrap();
}
