#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Debugging a service the run manager started (ADR-0025): `run.start` with
//! `debug: true`, then `debug.attach` through the Java debugger inside the
//! real Eclipse JDT LS. Skipped unless `JDTLS_HOME` points at an install
//! and `JAVA_DEBUG_JAR` at the java-debug plugin jar.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

/// A consumer-like loop: `handle` runs for each "record".
const LOOP: &str = r#"package demo;

public class Loop {
    static int total;

    static int handle(int count) {
        int doubled = count * 2;
        total += doubled;
        return doubled;
    }

    public static void main(String[] args) throws Exception {
        java.net.ServerSocket ready = new java.net.ServerSocket(Integer.getInteger("server.port", 0));
        System.out.println("Started loop on port " + ready.getLocalPort());
        for (int i = 1; ; i++) {
            handle(i);
            Thread.sleep(20);
        }
    }
}
"#;

fn line_of(text: &str) -> u64 {
    LOOP.lines().position(|l| l.contains(text)).unwrap() as u64 + 1
}

fn project(dir: &Path) -> PathBuf {
    let root = dir.join("loop");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("demo")).unwrap();
    let src = root.join("demo/Loop.java");
    std::fs::write(&src, LOOP).unwrap();
    let out = Command::new("javac")
        .args(["-g", "-d", "out", "demo/Loop.java"])
        .current_dir(&root)
        .output()
        .expect("javac must be installed for these tests");
    assert!(
        out.status.success(),
        "javac: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    root
}

async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

async fn stopped(k: &Kernel, session: &str, after: u64) -> Value {
    let v = call(
        k,
        "debug.events",
        json!({ "session": session, "after": after, "wait_ms": 60_000, "types": ["stopped"] }),
    )
    .await;
    v["events"][0].clone()
}

async fn local(k: &Kernel, session: &str, name: &str) -> String {
    let stack = call(k, "debug.stack", json!({ "session": session })).await;
    let frame = stack["frames"][0]["id"].as_i64().unwrap();
    let scopes = call(
        k,
        "debug.scopes",
        json!({ "session": session, "frame": frame }),
    )
    .await;
    let r = scopes["scopes"][0]["reference"].as_i64().unwrap();
    let vars = call(
        k,
        "debug.variables",
        json!({ "session": session, "reference": r }),
    )
    .await;
    vars["variables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name)
        .unwrap_or_else(|| panic!("no `{name}` in {vars}"))["value"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn breakpoints_stepping_and_logpoints_on_a_running_service() {
    let (Some(home), Some(jar)) = (
        std::env::var_os("JDTLS_HOME"),
        std::env::var_os("JAVA_DEBUG_JAR"),
    ) else {
        eprintln!("skipped: JDTLS_HOME and JAVA_DEBUG_JAR are not both set");
        return;
    };
    if mod_lsp::servers::read_jdtls(Path::new(&home)).is_none() || !Path::new(&jar).is_file() {
        eprintln!("skipped: JDTLS_HOME or JAVA_DEBUG_JAR is not usable");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let root = project(t.path());
    let src = root.join("demo/Loop.java");
    let mut c = KernelConfig::new(Paths::under(t.path().join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (run, projectors) = mod_run::RunModule::bundle();
    c.modules = vec![run, mod_lsp::LspModule::bundle()];
    c.projectors = projectors;
    let k = Kernel::start(c).await.unwrap();
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("lsp.java.debug_bundle", json!(Path::new(&jar)))
        .unwrap();

    // Only this machine's JVMs are attached to.
    let e = k
        .handle()
        .plugins()
        .invoke(
            "debug.attach",
            json!({ "root": root, "port": 5005, "host": "10.1.2.3" }),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("localhost"), "{e}");

    call(
        &k,
        "run.profile.save",
        json!({ "profile": {
            "name": "loop",
            "root": root.to_string_lossy(),
            "main": "demo.Loop",
            "classpath": ["out"],
            "compile": false,
            "ports": [{ "name": "http", "property": "server.port" }],
            "ready": { "port": "http", "timeout_ms": 30000 },
        } }),
    )
    .await;
    let started = call(&k, "run.start", json!({ "name": "loop", "debug": true })).await;
    let attach = started["attach"].clone();
    assert_eq!(attach["command"], "debug.attach", "{started}");
    let port = attach["params"]["port"].as_u64().unwrap();
    assert_eq!(Some(port), started["debug_port"].as_u64());

    // Attach with a breakpoint in `handle`.
    let body = line_of("int doubled = count * 2;");
    let t0 = Instant::now();
    let a = call(
        &k,
        "debug.attach",
        json!({
            "root": attach["params"]["root"],
            "port": port,
            "breakpoints": [{ "path": src, "breakpoints": [{ "line": body }] }],
        }),
    )
    .await;
    let session = a["session"].as_str().unwrap().to_owned();
    assert_eq!(
        a["breakpoints"][0]["breakpoints"][0]["verified"], true,
        "{a}"
    );
    let hit = stopped(&k, &session, 0).await;
    let first_stop = t0.elapsed();
    assert_eq!(hit["body"]["reason"], "breakpoint", "{hit}");
    eprintln!(
        "attach {} ms (JDT LS cold start included), first stop {first_stop:?}",
        a["attach_ms"]
    );

    let stack = call(&k, "debug.stack", json!({ "session": session })).await;
    let top = &stack["frames"][0];
    assert!(top["name"].as_str().unwrap().contains("handle"), "{stack}");
    assert_eq!(top["line"], body);
    assert!(
        top["path"].as_str().unwrap().ends_with("Loop.java"),
        "{top}"
    );
    let count: i64 = local(&k, &session, "count").await.parse().unwrap();
    let ev = call(
        &k,
        "debug.evaluate",
        json!({ "session": session, "expression": "count * 10" }),
    )
    .await;
    assert_eq!(ev["result"], (count * 10).to_string(), "{ev}");

    // Step over: the next line, with `doubled` set.
    let after = call(&k, "debug.events", json!({ "session": session })).await["last"]
        .as_u64()
        .unwrap();
    call(&k, "debug.next", json!({ "session": session })).await;
    let step = stopped(&k, &session, after).await;
    assert_eq!(step["body"]["reason"], "step", "{step}");
    let stack = call(&k, "debug.stack", json!({ "session": session })).await;
    assert_eq!(stack["frames"][0]["line"], body + 1);
    assert_eq!(
        local(&k, &session, "doubled").await,
        (count * 2).to_string()
    );

    // A conditional breakpoint.
    call(
        &k,
        "debug.breakpoints",
        json!({ "session": session, "path": src, "breakpoints": [{ "line": body, "condition": "count % 7 == 0" }] }),
    )
    .await;
    let after = call(&k, "debug.events", json!({ "session": session })).await["last"]
        .as_u64()
        .unwrap();
    call(&k, "debug.continue", json!({ "session": session })).await;
    stopped(&k, &session, after).await;
    let n: i64 = local(&k, &session, "count").await.parse().unwrap();
    assert!(n > count && n % 7 == 0, "stopped at count {n}");

    // A logpoint: output, no stop.
    call(
        &k,
        "debug.breakpoints",
        json!({ "session": session, "path": src, "breakpoints": [{ "line": body + 1, "log_message": "seen {count}" }] }),
    )
    .await;
    let after = call(&k, "debug.events", json!({ "session": session })).await["last"]
        .as_u64()
        .unwrap();
    call(&k, "debug.continue", json!({ "session": session })).await;
    let mut logged = false;
    let mut from = after;
    for _ in 0..50 {
        let v = call(
            &k,
            "debug.events",
            json!({ "session": session, "after": from, "wait_ms": 2_000, "types": ["output", "stopped"] }),
        )
        .await;
        for e in v["events"].as_array().unwrap() {
            assert_ne!(e["event"], "stopped", "a logpoint must not stop: {e}");
            logged |= e["body"]["output"]
                .as_str()
                .is_some_and(|o| o.contains("seen "));
        }
        from = v["last"].as_u64().unwrap();
        if logged {
            break;
        }
    }
    assert!(logged, "no logpoint output");

    let threads = call(&k, "debug.threads", json!({ "session": session })).await;
    assert!(
        threads["threads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"].as_str().is_some_and(|n| n.contains("main"))),
        "{threads}"
    );
    assert!(
        threads["stopped"].is_null(),
        "nothing is stopped: {threads}"
    );
    let sessions = call(&k, "debug.sessions", json!({})).await;
    assert_eq!(sessions["sessions"][0]["state"], "attached");

    // Detaching leaves the service running.
    call(&k, "debug.disconnect", json!({ "session": session })).await;
    assert_eq!(
        call(&k, "debug.sessions", json!({})).await["sessions"],
        json!([])
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let list = call(&k, "run.list", json!({})).await;
    assert_eq!(list["runs"][0]["status"], "running", "{list}");
    call(&k, "run.stop", json!({ "name": "loop" })).await;
    k.shutdown().await.unwrap();
}
