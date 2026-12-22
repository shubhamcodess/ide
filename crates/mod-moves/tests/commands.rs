#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The commands through the kernel, with files on disk and the real index.

use std::path::Path;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

async fn kernel(dir: &Path) -> Kernel {
    let mut c = KernelConfig::new(core_settings::Paths::under(dir.join("home")));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_index::IndexModule::bundle(),
        mod_moves::MovesModule::bundle(),
    ];
    Kernel::start(c).await.unwrap()
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn call(k: &Kernel, cmd: &str, p: Value) -> Result<Value, String> {
    k.handle()
        .plugins()
        .invoke(cmd, p)
        .await
        .map_err(|e| e.to_string())
}

fn paths(v: &Value, root: &Path) -> Vec<String> {
    v["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            Path::new(c["path"].as_str().unwrap())
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

const M: &str = "shop/src/main/java/com/shop";
const T: &str = "shop/src/test/java/com/shop";

fn project(root: &Path) {
    for repo in ["shop", "other"] {
        std::fs::create_dir_all(root.join(repo).join(".git")).unwrap();
    }
    write(
        root,
        &format!("{M}/dto/Order.java"),
        "package com.shop.dto;\r\n\r\npublic class Order {\r\n}\r\n",
    );
    write(
        root,
        &format!("{T}/dto/OrderTest.java"),
        "package com.shop.dto;\n\nclass OrderTest {\n    Order order;\n}\n",
    );
    write(
        root,
        &format!("{M}/App.java"),
        "package com.shop;\n\nimport com.shop.dto.Order;\n\nclass App {\n    Order é = null; Order order;\n}\n",
    );
    write(
        root,
        "other/src/main/java/com/other/Client.java",
        "package com.other;\n\nimport com.shop.dto.Order;\n\nclass Client {\n    Order order;\n}\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_is_renamed_with_its_tests_in_its_repository_only() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("w");
    project(&root);
    let k = kernel(t.path()).await;
    let v = call(
        &k,
        "move.plan",
        json!({
            "root": root, "twins": true,
            "moves": [{ "from": format!("{M}/dto"), "to": format!("{M}/api") }],
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        paths(&v, &root),
        [
            format!("{M}/App.java"),
            format!("{M}/dto/Order.java"),
            format!("{T}/dto/OrderTest.java")
        ]
    );
    assert_eq!(v["moves"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["others"], 1);
    assert_eq!(v["notes"], json!([]));

    // Unsaved text counts, in UTF-16 columns.
    let app = format!("{M}/App.java");
    let v = call(
        &k,
        "move.plan",
        json!({
            "root": root,
            "moves": [{ "from": format!("{M}/dto/Order.java"), "to": format!("{M}/dto/Purchase.java") }],
            "texts": { &app: "package com.shop;\n\nimport com.shop.dto.Order;\n\nclass App {\n    /* é😀 */ Order late;\n}\n" },
        }),
    )
    .await
    .unwrap();
    let c = v["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["path"].as_str().unwrap().ends_with("App.java"))
        .unwrap();
    assert_eq!(
        c["edits"][0],
        json!({ "range": { "start": { "line": 5, "col": 14 }, "end": { "line": 5, "col": 19 } }, "text": "Purchase" })
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn another_repository_is_said_and_wrong_moves_are_refused() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("w");
    project(&root);
    let k = kernel(t.path()).await;
    let one = |a: &str, b: &str| json!({ "root": root, "moves": [{ "from": a, "to": b }] });
    let v = call(
        &k,
        "move.plan",
        one(
            &format!("{M}/dto/Order.java"),
            "other/src/main/java/com/other/Order.java",
        ),
    )
    .await
    .unwrap();
    assert_eq!(paths(&v, &root), [format!("{M}/dto/Order.java")]);
    assert_eq!(
        v["notes"],
        json!(["2 files in the old repository still use what goes to another one."])
    );
    for (a, b, why) in [
        (M, &format!("{M}/dto/in") as &str, "cannot go into itself"),
        ("../x", "y", "not a path"),
        ("", "y", "stays where it is"),
        ("shop/none.java", "y.java", "does not exist"),
    ] {
        let e = call(&k, "move.plan", one(a, b)).await.unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn uses_are_found_before_a_delete() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("w");
    project(&root);
    let k = kernel(t.path()).await;
    let v = call(
        &k,
        "move.uses",
        json!({ "root": root, "paths": [format!("{M}/dto")] }),
    )
    .await
    .unwrap();
    assert_eq!(v["files"], 2, "{v}");
    let first = &v["uses"][0];
    assert_eq!(first["name"], "com.shop.dto.Order");
    assert_eq!(first["line"], 5);
    assert_eq!(first["text"], "Order é = null; Order order;");
    let v = call(
        &k,
        "move.uses",
        json!({ "root": root, "paths": [format!("{M}/App.java"), "other"] }),
    )
    .await
    .unwrap();
    assert_eq!(v["files"], 0);
    k.shutdown().await.unwrap();
}
