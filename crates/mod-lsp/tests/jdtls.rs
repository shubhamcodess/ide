#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The real Eclipse JDT LS on a Maven reactor, with the classpath from
//! `build.classpath`. Skipped unless `JDTLS_HOME` points at an install and
//! Maven and Java 21+ are present (CI installs them on Linux).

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
    let edit_text = "package a;\nimport java.util.List;\nimport java.util.ArrayList;\npublic class Edit {\n    int total(int a, int b) {\n        int sum = a + b * 2;\n        return sum + a + b * 2;\n    }\n    void broken() {\n        Strin s = \"x\";\n    }\n}\n";
    let edit_file = write(&root, "app/src/main/java/a/Edit.java", edit_text);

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
    // The heap follows the machine class (768 MB to 3 GB).
    let heap = mod_lsp::default_heap_mb(mod_toolchains::machine::physical_mb());
    assert_eq!(opened["server"]["detail"]["heap_mb"], heap);
    // Cold start to the first semantic completion: members of `Lib`.
    let first = completion_with(&k, &app, 4, 14, "answer").await;
    eprintln!("cold start to first completion {first:?}");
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
    code_changes(&k, &root, &edit_file, edit_text, &greeter).await;

    // The repository's Eclipse formatter profile is read at (re)start.
    write(
        &root,
        "style.xml",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<profiles version=\"21\">\n<profile kind=\"CodeFormatterProfile\" name=\"Team\" version=\"21\">\n<setting id=\"org.eclipse.jdt.core.formatter.brace_position_for_method_declaration\" value=\"next_line\"/>\n</profile>\n</profiles>\n",
    );
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("lsp.java.format_profile", json!("style.xml"))
        .unwrap();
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
    let fmt = call(&k, "lsp.format", json!({ "path": edit_file })).await;
    assert_eq!(fmt["formatter"], "setting lsp.java.format_profile");
    let after = preview(&k, &fmt["edit"], &edit_file).await;
    assert!(after.contains("int total(int a, int b)\n\t{"), "{after}");

    // Idle stop, then a warm start straight to a completion.
    call(&k, "lsp.configure", json!({ "idle_ms": 300 })).await;
    let t2 = Instant::now();
    while !servers_of(&call(&k, "lsp.status", json!({})).await).is_empty() {
        assert!(t2.elapsed() < Duration::from_secs(30), "no idle stop");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    eprintln!("idle stop after {:?}", t2.elapsed());
    call(&k, "lsp.configure", json!({ "idle_ms": 600_000 })).await;
    let t3 = Instant::now();
    call(&k, "lsp.open", json!({ "path": app })).await;
    let warm = completion_with(&k, &app, 4, 14, "answer").await;
    eprintln!(
        "warm start to first completion {warm:?} (open {:?})",
        t3.elapsed()
    );

    // Economy mode: a second worktree takes the one server over, with the
    // smaller heap.
    let root2 = t.path().join("repo2");
    copy_tree(&root, &root2);
    let cp2 = call(
        &k,
        "build.classpath",
        json!({ "path": root2, "resolve": true, "timeout_ms": 600_000 }),
    )
    .await;
    assert_eq!(cp2["status"], "resolved", "{cp2}");
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("resources.economy", json!(true))
        .unwrap();
    let app2 = root2.join("app/src/main/java/a/App.java");
    let t4 = Instant::now();
    let opened2 = call(&k, "lsp.open", json!({ "path": app2 })).await;
    assert_eq!(opened2["server"]["detail"]["heap_mb"], 768);
    let econ = completion_with(&k, &app2, 4, 14, "answer").await;
    let st = call(&k, "lsp.status", json!({})).await;
    let live = servers_of(&st);
    assert_eq!(st["economy"], true);
    assert_eq!(live.len(), 1, "{st}");
    assert!(live[0]["root"].as_str().unwrap().ends_with("repo2"), "{st}");
    let java_procs = live.iter().filter(|s| s["pid"].is_u64()).count();
    assert_eq!(java_procs, 1);
    eprintln!(
        "economy: second worktree completion {econ:?} (open {:?}), one server",
        t4.elapsed()
    );
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("resources.economy", json!(false))
        .unwrap();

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
    // The method an override overrides, and a library class as a read-only file.
    let sup = call(
        &k,
        "lsp.super",
        json!({ "path": hello, "line": 2, "character": 18 }),
    )
    .await;
    assert!(
        sup["locations"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("Greeter.java"),
        "{sup}"
    );
    let def = call(
        &k,
        "lsp.definition",
        json!({ "path": hello, "line": 2, "character": 12 }),
    )
    .await;
    let uri = def["locations"][0]["uri"].as_str().unwrap();
    let lib = call(&k, "lsp.library", json!({ "path": hello, "uri": uri })).await;
    let file = Path::new(lib["root"].as_str().unwrap()).join(lib["path"].as_str().unwrap());
    assert!(
        lib["path"]
            .as_str()
            .unwrap()
            .ends_with("java/lang/String.java"),
        "{lib}"
    );
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("class String")
    );
    assert!(std::fs::metadata(&file).unwrap().permissions().readonly());
    k.shutdown().await.unwrap();
}

/// Asks for completion until a label containing `want` comes back; the time
/// that took.
async fn completion_with(
    k: &Kernel,
    path: &Path,
    line: u32,
    character: u32,
    want: &str,
) -> Duration {
    let t = Instant::now();
    loop {
        let c = call(
            k,
            "lsp.completion",
            json!({ "path": path, "line": line, "character": character }),
        )
        .await;
        let hit = c["items"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|i| i["label"].as_str().is_some_and(|l| l.contains(want)));
        if hit {
            return t.elapsed();
        }
        assert!(t.elapsed() < Duration::from_secs(120), "no `{want}`: {c}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn servers_of(status: &Value) -> Vec<Value> {
    status["servers"].as_array().cloned().unwrap_or_default()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let dest = to.join(e.file_name());
        if p.is_dir() {
            copy_tree(&p, &dest);
        } else {
            std::fs::copy(&p, &dest).unwrap();
        }
    }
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

/// What an edit leaves in `path` (nothing is written).
async fn preview(k: &Kernel, edit: &Value, path: &Path) -> String {
    let out = call(k, "lsp.apply_edit", json!({ "edit": edit })).await;
    out["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| ends(&f["path"], &path.file_name().unwrap().to_string_lossy()))
        .and_then(|f| f["text"].as_str())
        .unwrap_or_else(|| panic!("{path:?} not in {out}"))
        .to_owned()
}

async fn code_changes(k: &Kernel, root: &Path, file: &Path, text: &str, greeter: &Path) {
    let t0 = Instant::now();
    let d = call(
        k,
        "lsp.diagnostics",
        json!({ "path": file, "wait_ms": 60_000 }),
    )
    .await;
    assert!(d["diagnostics"].to_string().contains("Strin"), "{d}");

    // Quick fix for the typo.
    let (l, c) = pos(text, "Strin", 0);
    let fixes = call(
        k,
        "lsp.code_actions",
        json!({ "path": file, "line": l, "character": c + 2, "only": ["quickfix"] }),
    )
    .await;
    let fix = fixes["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["title"].as_str().unwrap_or_default().contains("'String'"))
        .unwrap_or_else(|| panic!("no String fix in {fixes}"))
        .clone();
    let r = call(
        k,
        "lsp.resolve_action",
        json!({ "path": file, "action": fix["action"] }),
    )
    .await;
    assert!(
        preview(k, &r["edit"], file)
            .await
            .contains("String s = \"x\";"),
        "{r}"
    );

    // Rename a local: declaration and use.
    let (l, c) = pos(text, "sum", 0);
    let ren = call(
        k,
        "lsp.rename",
        json!({ "path": file, "line": l, "character": c + 1, "new_name": "doubled" }),
    )
    .await;
    let after = preview(k, &ren["edit"], file).await;
    assert!(
        after.contains("int doubled = ") && after.contains("return doubled +"),
        "{after}"
    );
    // Rename an interface: edits reach the other module too.
    let gtext = std::fs::read_to_string(greeter).unwrap();
    let (gl, gc) = pos(&gtext, "Greeter", 0);
    let ren = call(
        k,
        "lsp.rename",
        json!({ "path": greeter, "line": gl, "character": gc + 1, "new_name": "Welcomer" }),
    )
    .await;
    assert!(
        ren["edit"]["files"].as_u64().unwrap() >= 3,
        "{}",
        ren["edit"]
    );

    // Extract variable over every `b * 2`, and extract method.
    let (l, c) = pos(text, "b * 2", 0);
    let ex = call(
        k,
        "lsp.extract",
        json!({ "path": file, "line": l, "character": c, "end_character": c + 5, "what": "variable" }),
    )
    .await;
    let after = preview(k, &ex["edit"], file).await;
    assert_eq!(after.matches("b * 2").count(), 1, "{after}");
    let ex = call(
        k,
        "lsp.extract",
        json!({ "path": file, "line": l, "character": 8, "end_line": l + 1, "end_character": 31, "what": "method" }),
    )
    .await;
    let after = preview(k, &ex["edit"], file).await;
    assert!(after.matches("int a, int b").count() >= 2, "{after}");

    // Change signature across modules: read it, then reorder and add one.
    let hello = greeter.with_file_name("Hello.java");
    let htext = std::fs::read_to_string(&hello).unwrap();
    let (hl, hc) = pos(&htext, "greet", 1);
    let at = json!({ "path": hello, "line": hl, "character": hc + 1 });
    let cur = call(k, "lsp.change_signature", at.clone()).await;
    assert_eq!(cur["signature"]["name"], "greet", "{cur}");
    assert_eq!(cur["signature"]["parameters"][1]["name"], "times", "{cur}");
    let mut req = at;
    req["change"] = json!({
        "name": "greet", "modifier": "public", "return_type": "String",
        "parameters": [
            { "type": "int", "name": "times", "original_index": 1 },
            { "type": "String", "name": "name", "original_index": 0 },
            { "type": "boolean", "name": "loud", "default_value": "false" },
        ],
    });
    let cs = call(k, "lsp.change_signature", req).await;
    let after = preview(k, &cs["edit"], Path::new("Use.java")).await;
    assert!(after.contains("greet(2, \"y\", false)"), "{after}");
    let after = preview(k, &cs["edit"], &hello).await;
    assert!(
        after.contains("greet(int times, String name, boolean loud)"),
        "{after}"
    );
    // Written to disk by the editor, then announced: the server reads the new text.
    let out = call(k, "lsp.apply_edit", json!({ "edit": cs["edit"] })).await;
    let mut changed = Vec::new();
    for f in out["files"].as_array().unwrap() {
        let path = f["path"].as_str().unwrap();
        std::fs::write(path, f["text"].as_str().unwrap()).unwrap();
        changed.push(json!({ "path": path, "kind": "changed" }));
    }
    let told = call(k, "lsp.files_changed", json!({ "changes": changed })).await;
    assert!(told["servers"].as_u64().unwrap() >= 1, "{told}");
    let htext = std::fs::read_to_string(&hello).unwrap();
    let (hl, hc) = pos(&htext, "greet(int", 0);
    let cur = call(
        k,
        "lsp.change_signature",
        json!({ "path": hello, "line": hl, "character": hc + 1 }),
    )
    .await;
    assert_eq!(cur["signature"]["parameters"][2]["name"], "loud", "{cur}");

    // Organise imports drops the unused ones.
    let oi = call(k, "lsp.organize_imports", json!({ "path": file })).await;
    let after = preview(k, &oi["edit"], file).await;
    assert!(!after.contains("import java.util"), "{after}");

    // Formatting follows the repository's EditorConfig (tabs here).
    write(
        root,
        ".editorconfig",
        "root = true\n[*.java]\nindent_style = tab\nindent_size = 4\n",
    );
    let fmt = call(k, "lsp.format", json!({ "path": file })).await;
    assert_eq!(fmt["options"]["insertSpaces"], false);
    let after = preview(k, &fmt["edit"], file).await;
    assert!(after.contains("\n\tint total(int a, int b)"), "{after}");
    assert_eq!(
        std::fs::read_to_string(file).unwrap(),
        text,
        "nothing is written"
    );
    // Files changed outside the editor reach the server through its watch:
    // a new caller is renamed too, and a later outside edit is not "out of sync".
    let other = file.with_file_name("Other.java");
    std::fs::write(
        &other,
        "package a;\nclass Other {\n    int x() { return new Edit().total(1, 2); }\n}\n",
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2_500));
    let (l, c) = pos(text, "total", 0);
    let at = json!({ "path": file, "line": l, "character": c + 1, "new_name": "sumUp" });
    let ren = call(k, "lsp.rename", at.clone()).await;
    let after = preview(k, &ren["edit"], &other).await;
    assert!(after.contains("new Edit().sumUp(1, 2)"), "{after}");
    std::fs::write(
        &other,
        "package a;\nclass Other {\n    // edited outside\n    int x() { return new Edit().total(3, 4); }\n}\n",
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2_500));
    let ren = call(k, "lsp.rename", at).await;
    let after = preview(k, &ren["edit"], &other).await;
    assert!(
        after.contains("// edited outside") && after.contains("sumUp(3, 4)"),
        "{after}"
    );
    std::fs::remove_file(&other).unwrap();

    // Picking a type from completion brings its import.
    let imp = file.with_file_name("Imp.java");
    let imp_text = "package a;\nclass Imp {\n    void f() { ArrayLis }\n}\n";
    std::fs::write(&imp, imp_text).unwrap();
    call(k, "lsp.open", json!({ "path": imp, "text": imp_text })).await;
    let col = "    void f() { ArrayLis".len();
    let mut found = None;
    for _ in 0..100 {
        let c = call(
            k,
            "lsp.completion",
            json!({ "path": imp, "line": 2, "character": col }),
        )
        .await;
        found = c["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|i| {
                let l = i["label"].as_str().unwrap_or_default();
                l.starts_with("ArrayList") && l.contains("java.util")
            })
            .cloned();
        if found.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let item = found.expect("ArrayList offered");
    let r = call(
        k,
        "lsp.completion_resolve",
        json!({ "path": imp, "index": item["index"] }),
    )
    .await;
    let edits = r["edits"].to_string();
    assert!(edits.contains("import java.util.ArrayList;"), "{r}");
    std::fs::remove_file(&imp).unwrap();
    eprintln!("code changes answered in {:?}", t0.elapsed());
}

/// A repository that uses Lombok works from the first open: the libraries are
/// resolved by themselves and generated members complete without a build
/// (ADR-0040).
#[tokio::test(flavor = "multi_thread")]
async fn lombok_members_without_a_build() {
    let Ok(_home) = std::env::var("JDTLS_HOME") else {
        eprintln!("skipped: JDTLS_HOME is not set");
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(
        &root,
        "pom.xml",
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>com.acme</groupId><artifactId>orders</artifactId><version>1.0</version>
<properties><maven.compiler.release>17</maven.compiler.release></properties>
<dependencies><dependency><groupId>org.projectlombok</groupId><artifactId>lombok</artifactId><version>1.18.38</version><optional>true</optional></dependency></dependencies></project>"#,
    );
    write(
        &root,
        "src/main/java/a/Order.java",
        "package a;\nimport lombok.*;\n@Data\n@Builder\n@NoArgsConstructor\n@AllArgsConstructor\npublic class Order {\n  private Long id;\n  private String customerName;\n}\n",
    );
    let shop = write(
        &root,
        "src/main/java/a/Shop.java",
        "package a;\npublic class Shop {\n  String name(Order order) {\n    order.setId(1L);\n    Order o = Order.builder().id(order.getId()).build();\n    return o.getCustomerName();\n  }\n}\n",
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
    // Not before the person trusts the folder: Maven runs code from the build.
    let first = call(&k, "lsp.open", json!({ "path": shop })).await;
    assert_eq!(first["server"]["detail"]["untrusted"], true);
    assert_eq!(first["server"]["detail"]["libraries"], 0);
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("trust.folders", json!([root]))
        .unwrap();
    call(&k, "lsp.stop", json!({ "path": root })).await;
    let t0 = Instant::now();
    let opened = call(&k, "lsp.open", json!({ "path": shop })).await;
    eprintln!("open with Maven and Lombok {:?}", t0.elapsed());
    let detail = &opened["server"]["detail"];
    eprintln!("detail {detail}");
    assert_eq!(detail["classpath"], "fresh", "{detail}");
    assert!(
        detail["lombok"]
            .as_str()
            .unwrap()
            .ends_with("lombok-1.18.38.jar"),
        "{detail}"
    );
    let found = completion_with(&k, &shop, 5, 13, "getCustomerName").await;
    eprintln!("first Lombok completion {found:?}");
    let d = call(
        &k,
        "lsp.diagnostics",
        json!({ "path": shop, "wait_ms": 20_000 }),
    )
    .await;
    assert_eq!(d["diagnostics"], json!([]), "{d}");
    let def = call(
        &k,
        "lsp.definition",
        json!({ "path": shop, "line": 5, "character": 16 }),
    )
    .await;
    eprintln!("definition of getCustomerName: {def}");
    k.shutdown().await.unwrap();
}
