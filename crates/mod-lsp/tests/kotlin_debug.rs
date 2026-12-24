#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A running JVM with Kotlin and Java in it, debugged through the real Kotlin
//! server: breakpoints in both, stack, variables, evaluation, steps. Skipped
//! unless `KOTLIN_LSP_HOME` (an unpacked Kotlin server) and `KOTLIN_JARS`
//! (the jars of a Kotlin compiler, as a class path, its library second) are
//! set.
#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    match k.handle().plugins().invoke(cmd, p).await {
        Ok(v) => v,
        Err(e) => panic!("{cmd}: {e}"),
    }
}

/// Kills the debugged JVM when the test ends, however it ends.
struct Jvm(std::process::Child);
impl Drop for Jvm {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn stop_after(k: &Kernel, s: &str, after: u64) -> (u64, Value) {
    let v = call(
        k,
        "debug.events",
        json!({ "session": s, "after": after, "wait_ms": 20_000, "types": ["stopped"] }),
    )
    .await;
    let last = v["last"].as_u64().unwrap();
    (
        last,
        v["events"]
            .as_array()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn kotlin_and_java_stop_at_breakpoints() {
    let (Some(kotlin), Some(jars)) = (
        std::env::var_os("KOTLIN_LSP_HOME"),
        std::env::var("KOTLIN_JARS").ok(),
    ) else {
        eprintln!("skipped: KOTLIN_LSP_HOME and KOTLIN_JARS are not set");
        return;
    };
    let t = tempfile::tempdir().unwrap();
    let base = t.path().canonicalize().unwrap();
    let root = base.join("repo");
    let write = |p: &Path, text: &str| {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let kt = root.join("src/main/kotlin/a/Loop.kt");
    let java = root.join("src/main/java/a/Twice.java");
    write(
        &kt,
        "package a\n\nfun handle(count: Int): Int {\n    val more = count + 1\n    val twice = Twice.of(more)\n    return twice\n}\n\nfun main() {\n    var n = 0\n    while (true) {\n        n++\n        handle(n)\n        Thread.sleep(50)\n    }\n}\n",
    );
    write(
        &java,
        "package a;\n\npublic class Twice {\n    public static int of(int n) {\n        int r = n * 2;\n        return r;\n    }\n}\n",
    );
    // Expressions are compiled against the libraries of the build.
    write(
        &root.join("pom.xml"),
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>com.acme</groupId><artifactId>loop</artifactId><version>1.0</version>
<properties><maven.compiler.release>17</maven.compiler.release></properties>
<dependencies><dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.2.20</version></dependency></dependencies></project>"#,
    );
    let out = base.join("out");
    let run = |c: &mut Command| assert!(c.status().unwrap().success());
    run(Command::new("java")
        .args([
            "-cp",
            &jars,
            "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler",
            "-no-stdlib",
            "-no-reflect",
            "-jvm-target",
            "17",
            "-cp",
        ])
        .arg(jars.split(':').nth(1).unwrap())
        .arg("-d")
        .args([&out, &kt, &java]));
    run(Command::new("javac")
        .args(["-g", "--release", "17", "-d"])
        .args([&out, &java]));
    let mut jvm = Jvm(Command::new("java")
        .arg("-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:0")
        .arg("-cp")
        .arg(format!(
            "{}:{}",
            out.display(),
            jars.split(':').nth(1).unwrap()
        ))
        .arg("a.LoopKt")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap());
    let mut line = String::new();
    BufReader::new(jvm.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port: u16 = line.trim().rsplit(' ').next().unwrap().parse().unwrap();

    let home = base.join("home");
    std::fs::create_dir_all(home.join("toolchains/lsp")).unwrap();
    std::os::unix::fs::symlink(&kotlin, home.join("toolchains/lsp/kotlin-271.4960.0")).unwrap();
    write(
        &home.join("settings/user.toml"),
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

    // No language named: the repository has Kotlin, so its debugger is taken.
    let a = call(
        &k,
        "debug.attach",
        json!({
            "root": root, "port": port,
            "breakpoints": [{ "path": kt, "breakpoints": [{ "line": 5 }] }],
            "exceptions": ["uncaught"],
        }),
    )
    .await;
    eprintln!("{a}");
    assert_eq!(a["language"], "kotlin");
    let s = a["session"].as_str().unwrap().to_owned();
    let (last, hit) = stop_after(&k, &s, 0).await;
    assert_eq!(hit["body"]["reason"], "breakpoint", "{hit}");
    let stack = call(&k, "debug.stack", json!({ "session": s })).await;
    let top = &stack["frames"][0];
    assert_eq!(top["line"], 5, "{stack}");
    assert_eq!(top["path"], json!(kt), "a plain path, not an address");
    let scopes = call(
        &k,
        "debug.scopes",
        json!({ "session": s, "frame": top["id"] }),
    )
    .await;
    eprintln!("{scopes}");
    let vars = call(
        &k,
        "debug.variables",
        json!({ "session": s, "reference": scopes["scopes"][0]["reference"] }),
    )
    .await;
    assert!(vars.to_string().contains("more"), "{vars}");
    let ev = call(
        &k,
        "debug.evaluate",
        json!({ "session": s, "expression": "more - count", "frame": top["id"] }),
    )
    .await;
    assert_eq!(ev["result"], "1", "{ev}");
    // Step into Java.
    call(&k, "debug.step_in", json!({ "session": s })).await;
    let (last, _) = stop_after(&k, &s, last).await;
    let stack = call(&k, "debug.stack", json!({ "session": s })).await;
    assert!(
        stack["frames"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("Twice.java"),
        "{stack}"
    );
    // A breakpoint in Java, in the same session.
    call(
        &k,
        "debug.breakpoints",
        json!({ "session": s, "path": kt, "breakpoints": [] }),
    )
    .await;
    let b = call(
        &k,
        "debug.breakpoints",
        json!({ "session": s, "path": java, "breakpoints": [{ "line": 6, "condition": "n % 7 == 0" }] }),
    )
    .await;
    eprintln!("{b}");
    call(&k, "debug.continue", json!({ "session": s })).await;
    let (mut last, hit) = stop_after(&k, &s, last).await;
    assert_eq!(hit["body"]["reason"], "breakpoint", "{hit}");
    let ev = call(
        &k,
        "debug.evaluate",
        json!({ "session": s, "expression": "n % 7" }),
    )
    .await;
    assert_eq!(ev["result"], "0", "{ev}");
    // On the head of a method it stops at the first line of the body.
    for (file, other, head, first) in [(&java, &kt, 4, 5), (&kt, &java, 3, 4)] {
        for (path, list) in [(other, json!([])), (file, json!([{ "line": head }]))] {
            let b = call(
                &k,
                "debug.breakpoints",
                json!({ "session": s, "path": path, "breakpoints": list }),
            )
            .await;
            if path == file {
                assert_eq!(b["breakpoints"][0]["line"], head, "{b}");
            }
        }
        call(&k, "debug.continue", json!({ "session": s })).await;
        let (n, _) = stop_after(&k, &s, last).await;
        last = n;
        let stack = call(&k, "debug.stack", json!({ "session": s })).await;
        assert_eq!(stack["frames"][0]["line"], first, "{stack}");
        assert_eq!(stack["frames"][0]["path"], json!(file), "{stack}");
    }
    call(&k, "debug.disconnect", json!({ "session": s })).await;
    assert!(jvm.0.try_wait().unwrap().is_none(), "the program runs on");
    k.shutdown().await.unwrap();
}
