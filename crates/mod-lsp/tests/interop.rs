#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Java and Kotlin in one Maven build with both real servers: Java sees the
//! Kotlin classes without a build, places lead to the Kotlin source, usages
//! and rename cover both. Skipped unless `JDTLS_HOME` and `KOTLIN_LSP_HOME`
//! (an unpacked Kotlin server of the pinned version) are set; needs Maven and
//! the Kotlin 2.2.20 compiler in the local Maven repository.
#![cfg(unix)]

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
        if t0.elapsed() > Duration::from_secs(30) {
            let s = call(k, "lsp.status", json!({})).await;
            panic!("{what}: {list:?}\n{s:#}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// `File.kt:line` of each place, sorted, 1-based.
fn places(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = v["locations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let file = l["path"].as_str().or(l["uri"].as_str()).unwrap();
            let line = l["range"]["start"]["line"].as_u64().unwrap() + 1;
            format!("{}:{line}", file.rsplit('/').next().unwrap())
        })
        .collect();
    out.sort();
    out
}

/// Where `word` is in the file, the `n`th time.
fn at(file: &Path, word: &str, n: usize) -> Value {
    let text = std::fs::read_to_string(file).unwrap();
    let (i, _) = text.match_indices(word).nth(n).unwrap();
    let line = text[..i].matches('\n').count();
    let col = i - text[..i].rfind('\n').map_or(0, |x| x + 1);
    json!({ "path": file, "line": line, "character": col + 1 })
}

/// The new texts of a rename, `File:line text`, sorted.
fn edits(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for c in v["edit"]["changes"].as_array().unwrap() {
        if c["kind"] == "rename" {
            out.push(format!(
                "-> {}",
                c["to"].as_str().unwrap().rsplit('/').next().unwrap()
            ));
            continue;
        }
        let file = c["path"].as_str().unwrap().rsplit('/').next().unwrap();
        for e in c["edits"].as_array().unwrap() {
            let line = e["range"]["start"]["line"].as_u64().unwrap() + 1;
            out.push(format!("{file}:{line} {}", e["text"].as_str().unwrap()));
        }
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn java_and_kotlin_know_each_other() {
    let (Some(_), Some(kotlin)) = (
        std::env::var_os("JDTLS_HOME"),
        std::env::var_os("KOTLIN_LSP_HOME"),
    ) else {
        eprintln!("skipped: JDTLS_HOME and KOTLIN_LSP_HOME are not set");
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let root = base.join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let head =
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>"#;
    let parent = "<parent><groupId>com.acme</groupId><artifactId>parent</artifactId><version>1.0</version></parent>";
    write(
        &root,
        "pom.xml",
        &format!(
            "{head}<groupId>com.acme</groupId><artifactId>parent</artifactId><version>1.0</version><packaging>pom</packaging><properties><maven.compiler.release>17</maven.compiler.release></properties><modules><module>core</module><module>app</module></modules><dependencies><dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.2.20</version></dependency></dependencies></project>"
        ),
    );
    write(
        &root,
        "core/pom.xml",
        &format!("{head}{parent}<artifactId>core</artifactId></project>"),
    );
    write(
        &root,
        "app/pom.xml",
        &format!(
            "{head}{parent}<artifactId>app</artifactId><dependencies><dependency><groupId>com.acme</groupId><artifactId>core</artifactId><version>1.0</version></dependency></dependencies></project>"
        ),
    );
    let person = write(
        &root,
        "core/src/main/java/a/Person.java",
        "package a;\n\npublic class Person {\n    private final String name;\n    public Person(String name) { this.name = name; }\n    public String getName() { return name; }\n}\n",
    );
    let orders = write(
        &root,
        "core/src/main/kotlin/a/Orders.kt",
        "package a\n\ndata class Order(val id: String, var cents: Long = 5) {\n    companion object {\n        const val MAX = 3\n    }\n}\n\nopen class Clock {\n    open fun now(): Long = 1\n}\n\nfun Order.owner(p: Person): String = p.name + id\n\nclass Tag : Named {\n    override fun label() = \"t\"\n}\n",
    );
    let named = write(
        &root,
        "core/src/main/java/a/Named.java",
        "package a;\n\npublic interface Named {\n    String label();\n}\n",
    );
    let user = write(
        &root,
        "app/src/main/java/b/Use.java",
        "package b;\n\nimport a.Clock;\nimport a.Order;\nimport a.OrdersKt;\nimport a.Person;\n\npublic class Use extends Clock {\n    long total(Order order) {\n        order.setCents(order.getCents() + Order.MAX);\n        return order.getCents();\n    }\n    @Override public long now() { return 2; }\n    String owner(Order o) { return OrdersKt.owner(o, new Person(\"x\")); }\n}\n",
    );
    let calls = write(
        &root,
        "app/src/main/kotlin/b/Calls.kt",
        "package b\n\nimport a.Order\nimport a.Person\n\nfun price(o: Order, p: Person) = o.cents.toString() + p.name + Use().now()\n",
    );
    let home = base.join("home");
    std::fs::create_dir_all(home.join("toolchains/lsp")).unwrap();
    std::os::unix::fs::symlink(&kotlin, home.join("toolchains/lsp/kotlin-271.4960.0")).unwrap();
    write(
        &home,
        "settings/user.toml",
        &format!("[trust]\nfolders = [\"{}\"]\n", root.display()),
    );

    let mut c = KernelConfig::new(core_settings::Paths::under(home.clone()));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_build::BuildSystemModule::bundle(),
        mod_index::IndexModule::bundle(),
        mod_lsp::LspModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    let rename = async |mut q: Value, to: &str| {
        q["new_name"] = json!(to);
        edits(&call(&k, "lsp.rename", q).await)
    };

    // Never built, yet Java knows the Kotlin.
    call(&k, "lsp.open", json!({ "path": user })).await;
    until(&k, &user, "Java sees Kotlin", <[String]>::is_empty).await;

    // Places.
    for (word, n, want) in [
        ("Order", 0, "Orders.kt:3"),
        ("getCents", 0, "Orders.kt:3"),
        ("MAX", 0, "Orders.kt:5"),
        ("owner(o", 0, "Orders.kt:13"),
        ("Clock", 0, "Orders.kt:9"),
    ] {
        let d = call(&k, "lsp.definition", at(&user, word, n)).await;
        assert_eq!(places(&d), [want], "{word}");
    }

    // Usages: what Kotlin declares, asked in Java and in Kotlin; what Java
    // declares, asked in Java.
    let mut q = at(&user, "getCents", 0);
    q["declaration"] = json!(false);
    let from_java = places(&call(&k, "lsp.references", q).await);
    eprintln!("cents from Java: {from_java:?}");
    assert_eq!(
        from_java,
        ["Calls.kt:6", "Use.java:10", "Use.java:10", "Use.java:11"]
    );
    let mut q = at(&person, "Person", 0);
    q["declaration"] = json!(false);
    let person_uses = places(&call(&k, "lsp.references", q).await);
    eprintln!("Person: {person_uses:?}");
    assert_eq!(
        person_uses,
        [
            "Calls.kt:4",
            "Calls.kt:6",
            "Orders.kt:13",
            "Use.java:14",
            "Use.java:6"
        ]
    );
    let mut q = at(&person, "getName", 0);
    q["declaration"] = json!(false);
    let name_uses = places(&call(&k, "lsp.references", q.clone()).await);
    eprintln!("getName: {name_uses:?}");
    assert_eq!(name_uses, ["Calls.kt:6", "Orders.kt:13"]);
    let n = call(
        &k,
        "lsp.usages",
        json!({ "path": person, "at": [{ "line": q["line"], "character": q["character"] }] }),
    )
    .await;
    assert_eq!(n["counts"], json!([2]));

    // Rename, from each side.
    let r = rename(at(&user, "getCents", 0), "getTotal").await;
    eprintln!("{r:?}");
    assert_eq!(
        r,
        [
            "Calls.kt:6 total",
            "Orders.kt:3 total",
            "Use.java:10 getTotal",
            "Use.java:10 setTotal",
            "Use.java:11 getTotal"
        ]
    );
    assert_eq!(rename(at(&orders, "cents", 0), "total").await, r);
    let r = rename(at(&person, "getName", 0), "getTitle").await;
    eprintln!("{r:?}");
    assert_eq!(
        r,
        [
            "Calls.kt:6 title",
            "Orders.kt:13 title",
            "Person.java:6 getTitle"
        ]
    );
    assert_eq!(
        rename(at(&calls, "name", 0), "title").await,
        r,
        "from Kotlin"
    );
    let r = rename(at(&named, "label", 0), "text").await;
    assert_eq!(
        r,
        ["Named.java:4 text", "Orders.kt:16 text"],
        "overridden in Kotlin"
    );
    let r = rename(at(&orders, "now", 0), "time").await;
    eprintln!("{r:?}");
    assert_eq!(
        r,
        ["Calls.kt:6 time", "Orders.kt:10 time", "Use.java:13 time"]
    );
    let r = rename(at(&person, "Person", 0), "Human").await;
    eprintln!("{r:?}");
    assert!(r.contains(&"-> Human.java".to_owned()), "{r:?}");
    assert!(r.contains(&"Calls.kt:4 Human".to_owned()), "{r:?}");
    assert!(r.contains(&"Orders.kt:13 Human".to_owned()), "{r:?}");
    let r = rename(at(&orders, "owner", 0), "holder").await;
    eprintln!("{r:?}");
    assert_eq!(r, ["Orders.kt:13 holder", "Use.java:14 holder"]);

    // Java text that is not saved is known in Kotlin.
    let saved = std::fs::read_to_string(&person).unwrap();
    let typed = saved.replace("getName", "getNick");
    assert_ne!(saved, typed);
    call(&k, "lsp.change", json!({ "path": person, "text": typed })).await;
    until(&k, &calls, "unsaved Java is seen", |m| {
        m.iter().any(|m| m.contains("private"))
    })
    .await;
    call(&k, "lsp.change", json!({ "path": person, "text": saved })).await;
    until(&k, &calls, "and taken back", |m| {
        !m.iter().any(|m| m.contains("private"))
    })
    .await;

    // A saved change of the Kotlin reaches the open Java at once.
    let text = std::fs::read_to_string(&orders).unwrap();
    std::fs::write(&orders, text.replace("cents", "amount")).unwrap();
    until(&k, &user, "a renamed property is missed", |m| {
        m.iter().any(|x| x.contains("getCents"))
    })
    .await;
    // What does not compile keeps the last classes.
    std::fs::write(&orders, "package a\nclass Order(").unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let s = call(&k, "lsp.status", json!({})).await;
    assert!(s.to_string().contains("does not compile"), "{s}");
    std::fs::write(&orders, &text).unwrap();
    until(&k, &user, "it is back", <[String]>::is_empty).await;
    assert!(
        !root.join("core/target/classes").exists(),
        "nothing was built"
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn kotlin_has_the_compiler_plugins_of_the_build() {
    let Some(kotlin) = std::env::var_os("KOTLIN_LSP_HOME") else {
        eprintln!("skipped: KOTLIN_LSP_HOME is not set");
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let root = base.join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    // Named in `pluginManagement`: read by us, not run by Maven here.
    write(
        &root,
        "pom.xml",
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>com.acme</groupId><artifactId>one</artifactId><version>1.0</version>
<properties><maven.compiler.release>17</maven.compiler.release></properties>
<dependencies><dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.2.20</version></dependency>
<dependency><groupId>org.projectlombok</groupId><artifactId>lombok</artifactId><version>1.18.38</version><scope>provided</scope></dependency></dependencies>
<build><pluginManagement><plugins><plugin><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-maven-plugin</artifactId><version>2.2.20</version>
<configuration><compilerPlugins><plugin>lombok</plugin><plugin>all-open</plugin></compilerPlugins><pluginOptions><option>all-open:annotation=a.Opens</option></pluginOptions></configuration></plugin></plugins></pluginManagement></build></project>"#,
    );
    write(
        &root,
        "src/main/java/a/Person.java",
        "package a;\n\n@lombok.Data\npublic class Person {\n    private String name;\n    private boolean active;\n}\n",
    );
    let file = write(
        &root,
        "src/main/kotlin/a/Use.kt",
        "package a\n\nannotation class Opens\n\n@Opens\nclass Base\n\nclass Below : Base()\n\nfun of(p: Person): String = if (p.isActive) p.name else \"\"\n\nval wrong: Int = \"x\"\n",
    );
    let home = base.join("home");
    std::fs::create_dir_all(home.join("toolchains/lsp")).unwrap();
    std::os::unix::fs::symlink(&kotlin, home.join("toolchains/lsp/kotlin-271.4960.0")).unwrap();
    write(
        &home,
        "settings/user.toml",
        &format!("[trust]\nfolders = [\"{}\"]\n", root.display()),
    );
    let mut c = KernelConfig::new(core_settings::Paths::under(home));
    c.secrets = Arc::new(core_secrets::MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![
        mod_build::BuildSystemModule::bundle(),
        mod_lsp::LspModule::bundle(),
    ];
    let k = Kernel::start(c).await.unwrap();
    call(&k, "lsp.open", json!({ "path": file })).await;
    // Only the mistake made on purpose; not the private field, not the final class.
    until(&k, &file, "Kotlin with plugins", |m| {
        m.iter().any(|x| x.contains("Int"))
            && !m
                .iter()
                .any(|x| x.contains("private") || x.contains("final") || x.contains("isActive"))
    })
    .await;
    k.shutdown().await.unwrap();
}
