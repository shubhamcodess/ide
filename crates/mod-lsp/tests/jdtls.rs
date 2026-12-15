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

    let greeter = write(
        &root,
        "lib/src/main/java/a/Greeter.java",
        "package a;\npublic interface Greeter {\n  String greet(String name);\n}\n",
    );
    let hello = write(
        &root,
        "lib/src/main/java/a/Hello.java",
        "package a;\npublic class Hello implements Greeter {\n  public String greet(String name) { return \"hi \" + name; }\n  public String greet(String name, int times) { return greet(name).repeat(times); }\n}\n",
    );
    let use_text = "package a;\npublic class Use {\n  Greeter g = new Hello();\n  String run() { return g.greet(\"x\"); }\n  String twice() { return new Hello().greet(\"y\", 2); }\n}\n";
    let use_file = write(&root, "app/src/main/java/a/Use.java", use_text);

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

    navigation(&k, &use_file, use_text, &greeter, &hello).await;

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

/// 0-based (line, UTF-16 column) of the `nth` occurrence of `needle`.
fn pos(text: &str, needle: &str, nth: usize) -> (usize, usize) {
    let mut seen = 0;
    for (i, l) in text.lines().enumerate() {
        let mut from = 0;
        while let Some(c) = l[from..].find(needle) {
            if seen == nth {
                return (i, from + c);
            }
            seen += 1;
            from += c + needle.len();
        }
    }
    panic!("{needle} #{nth} not found");
}

fn ends(v: &Value, file: &str) -> bool {
    v.as_str()
        .is_some_and(|p| p.replace('\\', "/").ends_with(file))
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| {
            x.get("item")
                .and_then(|i| i.get("name"))
                .or_else(|| x.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

async fn navigation(k: &Kernel, file: &Path, text: &str, greeter: &Path, hello: &Path) {
    let t0 = Instant::now();
    let at = |line: usize, character: usize, extra: Value| {
        let mut v = json!({ "path": file, "line": line, "character": character });
        if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
            o.extend(e);
        }
        v
    };
    // `g.greet("x")`: the interface method; its implementation is in Hello.
    let (l, c) = pos(text, "greet", 0);
    let imp = call(k, "lsp.implementation", at(l, c + 1, json!({}))).await;
    assert!(
        ends(
            &imp["locations"][0]["path"],
            "lib/src/main/java/a/Hello.java"
        ),
        "{imp}"
    );
    // The type of `g` is Greeter.
    let (l, c) = pos(text, "g.greet", 0);
    let td = call(k, "lsp.type_definition", at(l, c, json!({}))).await;
    assert!(
        ends(
            &td["locations"][0]["path"],
            "lib/src/main/java/a/Greeter.java"
        ),
        "{td}"
    );

    // Who calls Greeter.greet: run() in another module.
    let gtext = std::fs::read_to_string(greeter).unwrap();
    let (gl, gc) = pos(&gtext, "greet", 0);
    let incoming = call(
        k,
        "lsp.call_hierarchy",
        json!({ "path": greeter, "line": gl, "character": gc + 1 }),
    )
    .await;
    let callers = names(&incoming["results"]);
    assert!(callers.iter().any(|n| n.starts_with("run")), "{incoming}");
    // What run() calls.
    let (l, c) = pos(text, "run", 0);
    let outgoing = call(
        k,
        "lsp.call_hierarchy",
        at(l, c + 1, json!({ "direction": "outgoing" })),
    )
    .await;
    assert!(
        names(&outgoing["results"])
            .iter()
            .any(|n| n.starts_with("greet")),
        "{outgoing}"
    );

    // Hello's supertypes include Greeter; Greeter's subtypes include Hello.
    let htext = std::fs::read_to_string(hello).unwrap();
    let (hl, hc) = pos(&htext, "Hello", 0);
    let sup = call(
        k,
        "lsp.type_hierarchy",
        json!({ "path": hello, "line": hl, "character": hc + 1 }),
    )
    .await;
    assert!(
        names(&sup["results"]).iter().any(|n| n == "Greeter"),
        "{sup}"
    );
    let (gl, gc) = pos(&gtext, "Greeter", 0);
    let sub = call(
        k,
        "lsp.type_hierarchy",
        json!({ "path": greeter, "line": gl, "character": gc + 1, "direction": "subtypes" }),
    )
    .await;
    assert!(names(&sub["results"]).iter().any(|n| n == "Hello"), "{sub}");

    // Inside `greet("y", 2)` after the comma: the two-argument overload,
    // second parameter.
    let (l, c) = pos(text, "2)", 0);
    let sig = call(k, "lsp.signature_help", at(l, c, json!({}))).await;
    let active = sig["active_signature"].as_u64().unwrap();
    let chosen = &sig["signatures"][usize::try_from(active).unwrap()];
    assert!(
        chosen["label"]
            .as_str()
            .unwrap_or_default()
            .contains("int times"),
        "{sig}"
    );
    let param = chosen["active_parameter"]
        .as_u64()
        .or_else(|| sig["active_parameter"].as_u64());
    assert_eq!(param, Some(1), "{sig}");
    eprintln!("navigation answers in {:?}", t0.elapsed());
}
