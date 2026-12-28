//! How an agent finds its way without reading everything (ADR-0134): names
//! are enough, who calls and what is above comes from the server, how a class
//! is wired from Spring; in Java and in Kotlin.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};

use common::*;
use core_kernel::Kernel;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde_json::{Value, json};

/// A language server that tells what it is asked, and knows little.
#[derive(Default)]
struct Server(Mutex<Vec<(String, Value)>>);

#[async_trait]
impl Module for Server {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(
            r#"
            [plugin]
            id = "test.server"
            version = "0.1.0"
            api = "^1.5"
            kind = "builtin"
            [contributes]
            commands = ["lsp.call_hierarchy", "lsp.relatives", "lsp.references", "lsp.implementation"]
            "#,
        )
        .unwrap()
    }

    async fn invoke(&self, _: &ModuleContext, c: &str, p: Value) -> Result<Value, PluginError> {
        self.0.lock().unwrap().push((c.to_owned(), p.clone()));
        let path = p["path"].clone();
        let at = |line: u64| json!({ "start": { "line": line, "character": 0 } });
        Ok(match c {
            "lsp.call_hierarchy" if p["direction"] == "incoming" => json!({ "results": [
                { "item": { "name": "pay()", "detail": "shop.Till", "path": path, "selection": at(1) }, "ranges": [at(6)] },
            ] }),
            "lsp.call_hierarchy" => json!({ "results": [
                { "item": { "name": "find()", "detail": "shop.Prices", "path": path, "selection": at(3) }, "ranges": [at(6)] },
                { "item": { "name": "println", "detail": "java.io", "path": "/lib/a.class", "selection": at(3) }, "ranges": [] },
            ] }),
            "lsp.relatives" => {
                assert_eq!(p["direction"], "up");
                json!({ "items": [{ "name": "Runnable", "package": "java.lang", "path": null }] })
            }
            "lsp.references" => json!({ "locations": [
                { "path": path, "range": at(1) }, { "path": path, "range": at(4) }, { "path": path, "range": at(5) },
            ] }),
            _ => json!({ "locations": [] }),
        })
    }
}

const JAVA: [(&str, &str); 3] = [
    (
        "Prices.java",
        "package shop;\nimport org.springframework.stereotype.*;\n@Repository\npublic class Prices extends Book<Price> {\n  public Price find() { return null; }\n}\n",
    ),
    (
        "Till.java",
        "package shop;\nimport shop.Prices;\n@org.springframework.stereotype.Service\npublic class Till {\n  private final Prices prices;\n  Till(Prices prices) { this.prices = prices; }\n  int pay() { prices.find(); return 1; }\n}\n",
    ),
    (
        "Other.java",
        "package shop;\nclass Other {\n  int pay() { return 2; }\n}\nclass Odd { Book<Prices> book; }\n",
    ),
];
const KOTLIN: [(&str, &str); 3] = [
    (
        "Prices.kt",
        "package shop\nimport org.springframework.stereotype.*\n@Repository\nclass Prices(val a: Int = 1) : Book<Price>() {\n  fun find(): Price? = null\n}\n",
    ),
    (
        "Till.kt",
        "package shop\nimport shop.Prices\n@Service\nclass Till(private val prices: Prices) {\n  // sells\n  val held: Prices = prices\n  fun pay(): Int { prices.find(); return 1 }\n}\n",
    ),
    (
        "Other.kt",
        "package shop\nclass Other {\n  fun pay() = 2\n}\nclass Odd(val book: Book<Prices>)\n",
    ),
];

async fn shop(base: &Path, files: &[(&str, &str)]) -> (Kernel, String, Arc<Server>) {
    policy(base, 0, "");
    let kotlin = files[0].0.ends_with(".kt");
    let repo = repo(base, "shop");
    write(
        &repo,
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>shop</artifactId><version>1</version><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter</artifactId><version>3.4.0</version></dependency></dependencies></project>",
    );
    let lang = if kotlin { "kotlin" } else { "java" };
    for (name, text) in files {
        let at = format!("src/main/{lang}/shop/{name}");
        std::fs::create_dir_all(repo.join(&at).parent().unwrap()).unwrap();
        write(&repo, &at, text);
    }
    let server = Arc::new(Server::default());
    let more = vec![
        Arc::clone(&server) as Arc<dyn Module>,
        mod_index::IndexModule::bundle(),
        mod_spring::SpringModule::bundle(),
    ];
    let k = start_with(base, more).await;
    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": repo }),
    )
    .await;
    (k, c["chat"].as_str().unwrap().to_owned(), server)
}

async fn finds(files: &[(&str, &str)]) {
    let tmp = tempfile::tempdir().unwrap();
    let (k, chat, server) = shop(&canonical(tmp.path()), files).await;
    let ask = async |tool: &str, args: Value| {
        let q = json!({ "session": chat, "name": tool, "arguments": args });
        let v = call(&k, "ai.tools.call", q).await;
        (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
    };
    let symbol =
        async |name: &str, what: &str| ask("symbol", json!({ "name": name, "what": what })).await;
    let till = files[1].0;

    // Two have the name: they are told, nothing is guessed and no server asked.
    let (t, failed) = symbol("pay", "callers").await;
    assert!(
        failed && t.contains("Till.pay") && t.contains("Other.pay"),
        "{t}"
    );
    assert!(server.0.lock().unwrap().is_empty());
    // With its class it is one.
    let (t, failed) = symbol("Till.pay()", "callers").await;
    assert!(
        !failed && t.contains(&format!("{till}:7: Till.pay()")),
        "{t}"
    );
    let (_, p) = server.0.lock().unwrap().last().unwrap().clone();
    assert!(p["path"].as_str().unwrap().ends_with(till));
    assert_eq!(p["line"], 6);
    // What it calls: ours with a place, those of libraries by name.
    let (t, _) = symbol("Till.pay", "calls").await;
    assert!(t.contains(&format!("{till}:4: Prices.find()")), "{t}");
    assert!(
        t.contains("in libraries: println") && !t.contains("/lib/"),
        "{t}"
    );
    // A class and its constructor share a name: the class is meant.
    let (t, failed) = symbol("Till", "parents").await;
    assert!(
        !failed && t.contains("in a library: java.lang.Runnable"),
        "{t}"
    );
    // An import is no use, and a file is said once.
    let (t, _) = symbol("Prices", "uses").await;
    assert!(!t.contains("import "), "{t}");
    // None known to the server: by their text, a library's type as well.
    let (t, failed) = symbol("Book", "implementations").await;
    assert!(!failed && t.contains("By their text"), "{t}");
    assert!(t.contains(files[0].0) && !t.contains(files[2].0), "{t}");
    let (t, failed) = symbol("Nowhere", "implementations").await;
    assert!(failed && t.contains("is declared here"), "{t}");

    // Where a bean goes, and what comes into a class; no server is asked.
    let before = server.0.lock().unwrap().len();
    let (t, failed) = ask("spring_links", json!({ "name": "Prices" })).await;
    assert!(
        !failed && t.contains("goes to 1 place") && t.contains(till),
        "{t}"
    );
    let (t, _) = ask("spring_links", json!({ "name": "Till" })).await;
    assert!(t.contains("`prices` comes from Prices"), "{t}");
    assert_eq!(server.0.lock().unwrap().len(), before);

    // A search for a name is held once, where it is chosen.
    let grep = async |command: Option<&str>, pattern: Option<&str>| {
        let q = json!({ "session": chat, "command": command, "pattern": pattern, "tool": "x" });
        let v = call(&k, "ai.hook", q).await;
        let refused = v["says"] == "refuse";
        let why = v["why"].as_str().filter(|_| refused);
        why.unwrap_or_default().to_owned()
    };
    assert_eq!(grep(Some("grep -rn Prices ."), None).await, "");
    set(&k, "ai.ready.hooks", json!({ "search": true }));
    let why = grep(Some("grep -rn Prices src"), None).await;
    assert!(
        why.contains(files[0].0) && why.contains("`symbol`"),
        "{why}"
    );
    assert_eq!(grep(Some("grep -rn Prices src"), None).await, "");
    // One of several names is enough to be held, and once as well.
    let both = Some("grep -rnE '/x|Nowhere|OtherOne|Other' --include='*.java' --include='*.kt' .");
    assert!(grep(both, None).await.contains(files[2].0));
    assert_eq!(grep(both, None).await, "");
    assert!(grep(None, Some("class Till")).await.contains(till));
    for other in ["grep -rn OrderBook .", "grep -rn price .", "ls"] {
        assert_eq!(grep(Some(other), None).await, "", "{other}");
    }
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_is_enough_in_java() {
    finds(&JAVA).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_is_enough_in_kotlin() {
    finds(&KOTLIN).await;
}
