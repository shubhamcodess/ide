#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
//! Shared helpers: a kernel with the run module, and a tiny Java service
//! compiled with `javac` (no build tool, nothing downloaded).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

/// The service: an HTTP server on `server.port` that reports what it was
/// given, logs a heartbeat, and fails with a stack trace on request.
pub const SVC: &str = r#"package demo;

import com.sun.net.httpserver.HttpServer;
import java.net.InetSocketAddress;

public class Svc {
    public static void main(String[] args) throws Exception {
        String mode = System.getProperty("mode", "serve");
        if (mode.equals("fail")) {
            System.out.println("2026-12-16 10:00:00.000 ERROR 1 --- [main] demo.Svc : cannot start");
            new Svc().explode();
        }
        if (mode.equals("ask")) {
            java.util.Scanner in = new java.util.Scanner(System.in);
            System.out.println("name?");
            System.out.println("hello " + in.nextLine());
            System.out.println("more=" + in.hasNextLine());
            System.exit(3);
        }
        if (mode.equals("job")) {
            System.out.println("job done");
            return;
        }
        System.out.println("GREETING=" + System.getenv("GREETING"));
        System.out.println("db.url=" + System.getProperty("db.url"));
        System.out.println("group.id=" + System.getProperty("group.id"));
        String secret = System.getenv("DB_PASSWORD");
        System.out.println("secret_len=" + (secret == null ? -1 : secret.length()));
        int port = Integer.parseInt(System.getProperty("server.port", "0"));
        HttpServer s = HttpServer.create(new InetSocketAddress("127.0.0.1", port), 0);
        s.createContext("/", ex -> {
            byte[] b = "ok".getBytes();
            ex.sendResponseHeaders(200, b.length);
            ex.getResponseBody().write(b);
            ex.close();
        });
        // What Spring answers about itself, on a port of its own.
        HttpServer m = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        m.createContext("/", ex -> {
            String path = ex.getRequestURI().getPath();
            boolean index = path.equals("/manage"), beans = path.equals("/manage/beans");
            byte[] b = (index ? "{\"_links\":{\"self\":{},\"beans\":{},\"health\":{},\"health-path\":{}}}" : "{\"contexts\":{}}").getBytes();
            ex.sendResponseHeaders(index || beans ? 200 : 404, b.length);
            ex.getResponseBody().write(b);
            ex.close();
        });
        m.start();
        System.out.println("Tomcat started on port " + port + " (http) with context path '/shop'");
        System.out.println("Exposing 2 endpoints beneath base path '/manage'");
        System.out.println("Tomcat started on port " + m.getAddress().getPort() + " (http) with context path '/'");
        s.start();
        System.out.println("2026-12-16 10:00:01.000  INFO 1 --- [main] demo.Svc : Started svc on port " + s.getAddress().getPort());
        long n = 0;
        while (true) {
            Thread.sleep(500);
            n++;
            if (n % 20 == 0) {
                System.out.println("2026-12-16 10:00:02.000 DEBUG 1 --- [main] demo.Svc : tick " + n);
            }
        }
    }

    void explode() {
        throw new IllegalStateException("no config");
    }
}
"#;

/// A worktree holding the service's source and its compiled classes.
pub fn project() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::Builder::new()
            .prefix("run-svc-")
            .tempdir()
            .unwrap()
            .keep();
        let src = dir.join("src/main/java/demo");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Svc.java"), SVC).unwrap();
        let out = Command::new("javac")
            .args(["-d", "out", "src/main/java/demo/Svc.java"])
            .current_dir(&dir)
            .output()
            .expect("javac must be installed for these tests");
        assert!(
            out.status.success(),
            "javac: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // The same classes as a jar, for class-data sharing.
        let out = Command::new("jar")
            .args(["cf", "svc.jar", "-C", "out", "."])
            .current_dir(&dir)
            .output()
            .expect("jar must be installed for these tests");
        assert!(
            out.status.success(),
            "jar: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        dir
    })
    .clone()
}

pub async fn start(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(home.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (run, projectors) = mod_run::RunModule::bundle();
    c.modules = vec![run];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}

pub fn set(k: &Kernel, key: &str, v: Value) {
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user(key, v)
        .unwrap();
}

pub async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

pub async fn err(k: &Kernel, cmd: &str, params: Value) -> String {
    match k.handle().plugins().invoke(cmd, params).await {
        Ok(v) => panic!("{cmd} should fail, got {v}"),
        Err(e) => e.to_string(),
    }
}

/// A profile for the service, launched straight from its classes.
pub fn profile(name: &str) -> Value {
    json!({
        "name": name,
        "root": project().to_string_lossy(),
        "main": "demo.Svc",
        "classpath": ["out"],
        "compile": false,
        "ports": [{ "name": "http", "property": "server.port" }],
        "ready": { "port": "http", "timeout_ms": 30000 },
    })
}

/// Waits until a log line contains `text`.
pub async fn wait_log(k: &Kernel, run: &str, text: &str) -> Value {
    for _ in 0..100 {
        let v = call(k, "run.logs", json!({ "run": run, "query": text })).await;
        if let Some(l) = v["lines"].as_array().and_then(|a| a.first()) {
            return l.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("no log line with `{text}` in {run}");
}
