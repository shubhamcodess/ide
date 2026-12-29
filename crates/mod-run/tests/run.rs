#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Profiles, layers, launches, logs, freeze and the governor against a real
//! JVM (a tiny service compiled with `javac`).

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;

use common::{call, err, profile, project, start, wait_log};
use serde_json::json;

fn http_ok(port: u64) -> bool {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", u16::try_from(port).unwrap())) else {
        return false;
    };
    s.write_all(b"GET / HTTP/1.0\r\nHost: x\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out.contains("200") && out.ends_with("ok")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn profiles_layers_and_the_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mut p = profile("orders");
    p["group"] = json!("shop");
    p["env"] = json!({ "GREETING": "from-profile", "ONLY_PROFILE": "1" });
    p["props"] = json!({ "db.url": "jdbc:profile" });
    p["secret_env"] = json!({ "DB_PASSWORD": "run/orders/db" });
    call(
        &k,
        "run.profile.save",
        json!({ "profile": p, "ws": "payments" }),
    )
    .await;
    call(
        &k,
        "run.layer.save",
        json!({ "scope": "workspace", "name": "payments", "env": { "GREETING": "from-ws" } }),
    )
    .await;
    call(
        &k,
        "run.layer.save",
        json!({ "scope": "group", "name": "shop", "props": { "db.url": "jdbc:group" } }),
    )
    .await;

    let e = call(
        &k,
        "run.env",
        json!({ "run": "payments/orders", "props": { "db.url": "jdbc:instance" } }),
    )
    .await;
    assert_eq!(e["env"]["GREETING"]["value"], "from-ws");
    assert_eq!(
        e["env"]["GREETING"]["overrides"],
        json!([{ "layer": "profile", "value": "from-profile" }])
    );
    assert_eq!(e["env"]["GREETING"]["from"], "payments");
    assert_eq!(e["props"]["db.url"]["value"], "jdbc:instance");
    assert_eq!(
        e["props"]["db.url"]["overrides"],
        json!([
            { "layer": "profile", "value": "jdbc:profile" },
            { "layer": "group", "from": "shop", "value": "jdbc:group" },
        ])
    );
    assert_eq!(e["props"]["server.port"]["layer"], "managed");
    assert_eq!(
        e["env"]["DB_PASSWORD"],
        json!({ "layer": "profile", "secret": true, "missing": true })
    );
    assert_eq!(e["missing_secrets"], json!(["run/orders/db"]));

    // A start without the secret says which one is missing.
    let msg = err(&k, "run.start", json!({ "run": "payments/orders" })).await;
    assert!(msg.contains("run/orders/db"), "{msg}");
    assert!(
        err(
            &k,
            "run.secret.set",
            json!({ "key": "other/x", "value": "v" })
        )
        .await
        .contains("run/")
    );
    call(
        &k,
        "run.secret.set",
        json!({ "key": "run/orders/db", "value": "s3cret-pw" }),
    )
    .await;
    assert_eq!(
        call(&k, "run.env", json!({ "run": "payments/orders" })).await["missing_secrets"],
        json!([])
    );

    // The plan shows the command with the secret nowhere in it.
    let plan = call(&k, "run.plan", json!({ "run": "payments/orders" })).await;
    let cmd = plan["command"].to_string();
    assert!(
        cmd.contains("-XX:+UseSerialGC")
            && cmd.contains("-Ddb.url=jdbc:group")
            && cmd.contains("demo.Svc"),
        "{cmd}"
    );
    assert!(!plan.to_string().contains("s3cret-pw"));
    assert_eq!(plan["admission"], "fits");

    // Started for real: the service sees every layer and the secret.
    let s = call(&k, "run.start", json!({ "run": "payments/orders" })).await;
    assert_eq!(s["status"], "running", "{s}");
    let port = s["ports"]["http"].as_u64().unwrap();
    assert!(http_ok(port));
    wait_log(&k, "payments/orders", "GREETING=from-ws").await;
    wait_log(&k, "payments/orders", "db.url=jdbc:group").await;
    wait_log(&k, "payments/orders", "secret_len=9").await;
    assert!(!s.to_string().contains("s3cret-pw"));
    let logs = call(
        &k,
        "run.logs",
        json!({ "run": "payments/orders", "limit": 2000 }),
    )
    .await;
    assert!(!logs.to_string().contains("s3cret-pw"));

    // Export, then import into another workspace with another root.
    let t = call(
        &k,
        "run.profile.export",
        json!({ "run": "payments/orders" }),
    )
    .await;
    let text = t["toml"].as_str().unwrap();
    assert!(text.contains("demo.Svc") && !text.contains("payments") && !text.contains("s3cret"));
    let other = tempfile::tempdir().unwrap();
    call(
        &k,
        "run.profile.import",
        json!({ "toml": text, "ws": "staging", "root": other.path().to_string_lossy() }),
    )
    .await;
    assert!(
        err(
            &k,
            "run.profile.import",
            json!({ "toml": text, "ws": "staging" })
        )
        .await
        .contains("overwrite")
    );
    let list = call(&k, "run.profile.list", json!({})).await;
    let names: Vec<String> = list["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["run"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, vec!["payments/orders", "staging/orders"]);
    assert_eq!(list["profiles"][0]["status"], "running");
    assert!(
        err(&k, "run.start", json!({ "name": "orders" }))
            .await
            .contains("several workspaces")
    );

    call(&k, "run.stop", json!({ "run": "payments/orders" })).await;
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shared_values_of_a_folder_and_a_group() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mut p = profile("orders");
    let root = p["root"].as_str().unwrap().to_owned();
    p["env"] = json!({ "GREETING": "own" });
    p["vm_args"] = json!(["-Ddb.url=jdbc:option"]);
    call(&k, "run.profile.save", json!({ "profile": p })).await;
    call(
        &k,
        "run.group.save",
        json!({ "group": { "name": "shop", "runs": ["orders"] } }),
    )
    .await;
    // Of the folder above it, of one beside it, and of the group.
    let above = std::path::Path::new(&root).parent().unwrap();
    for (scope, name, rest) in [
        (
            "folder",
            above.to_string_lossy().into_owned(),
            json!({ "env": { "GREETING": "folder", "REGION": "eu" },
                    "secret_env": { "DB_PASSWORD": "run/shared/db" } }),
        ),
        (
            "folder",
            format!("{root}-other"),
            json!({ "env": { "STRANGER": "1" } }),
        ),
        (
            "group",
            "shop".to_owned(),
            json!({ "props": { "db.url": "jdbc:group" } }),
        ),
    ] {
        let mut l = rest;
        l["scope"] = json!(scope);
        l["name"] = json!(name);
        call(&k, "run.layer.save", l).await;
    }
    for bad in [
        json!({ "scope": "folder", "name": "not/whole" }),
        json!({ "scope": "group", "name": "g", "secret_env": { "A": "other/key" } }),
        json!({ "scope": "planet", "name": "g" }),
    ] {
        err(&k, "run.layer.save", bad).await;
    }

    let alone = call(&k, "run.env", json!({ "run": "/orders", "group": "" })).await;
    assert_eq!(alone["env"]["GREETING"]["value"], "own");
    assert_eq!(alone["env"]["GREETING"]["overrides"][0]["layer"], "folder");
    assert_eq!(alone["env"]["REGION"]["from"], json!(above));
    assert!(alone["env"].get("STRANGER").is_none());
    assert_eq!(alone["props"]["db.url"]["value"], "jdbc:option");
    assert_eq!(alone["missing_secrets"], json!(["run/shared/db"]));
    assert!(alone.get("running").is_none());
    call(
        &k,
        "run.secret.set",
        json!({ "key": "run/shared/db", "value": "s3cret-pw" }),
    )
    .await;

    // Started for the group, and started again, it has the group's value.
    let s = call(
        &k,
        "run.start",
        json!({ "run": "/orders", "group": "shop" }),
    )
    .await;
    assert_eq!(s["status"], "running", "{s}");
    wait_log(&k, "/orders", "db.url=jdbc:group").await;
    wait_log(&k, "/orders", "secret_len=9").await;
    let e = call(&k, "run.env", json!({ "run": "/orders" })).await;
    assert_eq!(e["group"], "shop");
    assert_eq!(e["running"], json!({ "changed": [] }));
    assert_eq!(
        e["props"]["server.port"]["value"],
        s["ports"]["http"].to_string()
    );
    call(
        &k,
        "run.layer.save",
        json!({ "scope": "group", "name": "shop", "props": { "db.url": "jdbc:new" } }),
    )
    .await;
    let e = call(&k, "run.env", json!({ "run": "/orders" })).await;
    assert_eq!(e["running"], json!({ "changed": ["db.url"] }));
    call(&k, "run.restart", json!({ "run": "/orders" })).await;
    wait_log(&k, "/orders", "db.url=jdbc:new").await;
    let e = call(&k, "run.env", json!({ "run": "/orders" })).await;
    assert_eq!(e["running"], json!({ "changed": [] }));
    call(&k, "run.stop", json!({ "run": "/orders" })).await;

    // Its values go with the group.
    call(&k, "run.group.remove", json!({ "group": "shop" })).await;
    let l = call(&k, "run.layer.list", json!({})).await;
    assert_eq!(l["layers"].as_array().unwrap().len(), 2);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn logs_restart_and_a_failed_start() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    call(&k, "run.profile.save", json!({ "profile": profile("api") })).await;
    let mut bad = profile("broken");
    bad["props"] = json!({ "mode": "fail" });
    call(&k, "run.profile.save", json!({ "profile": bad })).await;

    // detect finds the main from source.
    let d = call(
        &k,
        "run.detect",
        json!({ "root": project().to_string_lossy() }),
    )
    .await;
    assert_eq!(d["candidates"][0]["main"], "demo.Svc");
    assert_eq!(d["candidates"][0]["suggested_name"], "svc");
    assert!(d["profiles"].is_array() && d["env_files"].is_array());

    // What a setting can choose from, and where a class of a trace is.
    let j = call(&k, "run.jdks", json!({})).await;
    assert!(j["jdks"][0]["major"].as_u64().unwrap() >= 8, "{j}");
    let root = project().to_string_lossy().into_owned();
    let s = call(
        &k,
        "run.source",
        json!({ "root": root, "class": "demo.Svc$Inner" }),
    )
    .await;
    assert!(s["source"].as_str().unwrap().ends_with("Svc.java"), "{s}");
    let none = call(
        &k,
        "run.source",
        json!({ "root": root, "class": "demo.Nobody" }),
    )
    .await;
    assert!(none["source"].is_null());

    let s = call(&k, "run.start", json!({ "run": "api" })).await;
    let port = s["ports"]["http"].as_u64().unwrap();
    let again = call(&k, "run.start", json!({ "run": "api" })).await;
    assert_eq!(again["already_running"], true);
    let line = wait_log(&k, "api", "Started svc").await;
    assert_eq!(line["level"], "INFO");

    // It is asked like a client would, and looked into while it runs.
    let a = call(&k, "run.request", json!({ "run": "api", "path": "/x?a=1" })).await;
    assert_eq!(
        (a["status"].as_u64(), a["body"].as_str()),
        (Some(200), Some("ok")),
        "{a}"
    );
    // Its actuator is asked where it said that it is.
    let a = call(&k, "run.actuator", json!({ "run": "api", "part": "beans" })).await;
    assert_eq!(
        (
            a["status"].as_u64(),
            a["body"].as_str(),
            a["context"].as_str()
        ),
        (Some(200), Some("{\"contexts\":{}}"), Some("/shop")),
        "{a}"
    );
    let a = call(&k, "run.actuator", json!({ "run": "api", "part": "env" })).await;
    assert_eq!(a["status"], 404, "{a}");
    assert_eq!(
        (&a["has"], &a["shows"]),
        (&json!(true), &json!(["beans", "health"]))
    );
    assert!(
        err(&k, "run.actuator", json!({ "run": "api", "part": "../x" }))
            .await
            .contains("one word")
    );
    assert!(
        err(
            &k,
            "run.request",
            json!({ "run": "api", "path": "http://x" })
        )
        .await
        .contains("begins with")
    );
    let t = call(&k, "run.threads", json!({ "run": "api" })).await;
    let main = t["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "main")
        .unwrap();
    let own = main["frames"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["class"] == "demo.Svc")
        .unwrap();
    assert!(
        own["source"].as_str().unwrap().ends_with("Svc.java"),
        "{own}"
    );
    let h = call(&k, "run.heap", json!({ "run": "api" })).await;
    assert!(h["bytes"].as_u64().unwrap() > 10_000, "{h}");
    let d = call(&k, "run.heap.dump", json!({ "run": "api" })).await;
    assert!(d["bytes"].as_u64().unwrap() > 10_000, "{d}");
    call(&k, "run.record.start", json!({ "run": "api" })).await;
    let r = call(&k, "run.record.stop", json!({ "run": "api" })).await;
    assert!(r["profile"]["samples"].is_u64(), "{r}");
    assert!(
        r["profile"]["facts"]["seconds"].as_f64().unwrap() >= 0.0,
        "{r}"
    );
    let msg = err(&k, "run.record.stop", json!({ "run": "api" })).await;
    assert!(msg.contains("not recorded"), "{msg}");
    // What was kept is listed, opened again and removed; nothing else is.
    let kept = call(&k, "run.recordings", json!({})).await;
    let all = kept["kept"].as_array().unwrap();
    assert_eq!(all.len(), 2, "a heap and a recording: {kept}");
    let jfr = all.iter().find(|x| x["heap"] == false).unwrap();
    assert_eq!(jfr["name"], "api");
    let again = call(
        &k,
        "run.record.open",
        json!({ "file": jfr["file"], "root": r["root"] }),
    )
    .await;
    assert_eq!(again["profile"]["samples"], r["profile"]["samples"]);
    let outside = tempfile::tempdir().unwrap();
    let other = outside.path().join("x-1.jfr");
    std::fs::write(&other, "mine").unwrap();
    err(&k, "run.recordings.remove", json!({ "file": other })).await;
    assert!(other.is_file());
    call(&k, "run.recordings.remove", json!({ "file": jfr["file"] })).await;
    // One that ends while it is recorded has written it down.
    call(&k, "run.record.start", json!({ "run": "api" })).await;
    let l = call(&k, "run.list", json!({})).await;
    let api = l["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "api")
        .unwrap();
    assert!(api["recording_ms"].is_u64(), "{api}");
    let use_ = call(&k, "run.usage", json!({ "run": "api" })).await;
    assert!(
        cfg!(windows) || use_["cpu_ms"].as_u64().unwrap() > 0,
        "{use_}"
    );
    if cfg!(unix) {
        call(&k, "run.stop", json!({ "run": "api" })).await;
        let r = call(&k, "run.record.stop", json!({ "run": "api" })).await;
        assert!(r["profile"]["samples"].is_u64(), "{r}");
        // And from the very start.
        call(&k, "run.start", json!({ "run": "api", "record": true })).await;
        let r = call(&k, "run.record.stop", json!({ "run": "api" })).await;
        assert!(r["file"].as_str().unwrap().ends_with(".jfr"), "{r}");
    } else {
        call(&k, "run.record.discard", json!({ "run": "api" })).await;
    }

    // Restart keeps the port and the log.
    let r = call(&k, "run.restart", json!({ "run": "api" })).await;
    assert_eq!(r["restarted"], true);
    assert_eq!(
        r["ports"]["http"].as_u64().unwrap(),
        port,
        "a restart keeps its port"
    );
    assert!(http_ok(port));
    let all = call(
        &k,
        "run.logs",
        json!({ "run": "api", "query": "Started svc" }),
    )
    .await;
    assert_eq!(
        all["lines"].as_array().unwrap().len(),
        if cfg!(unix) { 3 } else { 2 }
    );

    // A failing start: the error carries the output; the frame links to source.
    let msg = err(&k, "run.start", json!({ "run": "broken" })).await;
    assert!(
        msg.contains("exited while starting") && msg.contains("no config"),
        "{msg}"
    );
    let errors = call(&k, "run.logs", json!({ "run": "broken", "level": "ERROR" })).await;
    let lines = errors["lines"].as_array().unwrap();
    let frame = lines
        .iter()
        .find_map(|l| l["frame"].as_object().filter(|f| f["method"] == "explode"))
        .unwrap_or_else(|| panic!("no frame in {errors}"));
    assert!(
        frame["source"]
            .as_str()
            .unwrap()
            .ends_with("src/main/java/demo/Svc.java")
    );
    let throw_line = common::SVC
        .lines()
        .position(|l| l.contains("throw new IllegalStateException"))
        .unwrap()
        + 1;
    assert_eq!(frame["line"], throw_line);
    assert_eq!(errors["status"], "exited");

    let list = call(&k, "run.list", json!({})).await;
    let api = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["run"] == "api")
        .unwrap()
        .clone();
    assert_eq!(api["status"], "running");
    assert!(api["rss_mb"].as_u64().unwrap() > 0);
    assert!(list["governor"]["budget_mb"].as_u64().unwrap() > 0);

    call(&k, "run.stop", json!({ "run": "api" })).await;
    assert!(!http_ok(port));
    let notes = call(&k, "run.plan", json!({ "run": "api" })).await["notes"].to_string();
    assert!(notes.contains("class directories"), "{notes}");

    // From a jar the run gets its own class-data archive, made on the first
    // run and used by the next.
    let mut jarred = profile("jarred");
    jarred["classpath"] = json!(["svc.jar"]);
    call(&k, "run.profile.save", json!({ "profile": jarred })).await;
    let first = call(&k, "run.start", json!({ "run": "jarred" })).await;
    let arg = first["command"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|a| {
            a.as_str()
                .and_then(|a| a.strip_prefix("-XX:SharedArchiveFile="))
        })
        .unwrap()
        .to_owned();
    call(&k, "run.stop", json!({ "run": "jarred" })).await;
    assert!(std::path::Path::new(&arg).is_file(), "no archive at {arg}");
    let second = call(&k, "run.start", json!({ "run": "jarred" })).await;
    eprintln!(
        "ready without the archive {} ms, with it {} ms",
        first["ready_ms"], second["ready_ms"]
    );
    call(&k, "run.stop", json!({ "run": "jarred" })).await;
    // The ledger has the story.
    let events: Vec<String> = k
        .handle()
        .query(|st| {
            let mut q = st
                .conn()
                .prepare("SELECT type FROM core_events WHERE type LIKE 'run.%' ORDER BY seq")?;
            let rows = q
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await
        .unwrap();
    for t in ["run.profile.saved", "run.started", "run.stopped"] {
        assert!(events.iter().any(|e| e == t), "{t} missing from {events:?}");
    }
    k.shutdown().await.unwrap();
}

/// A program that asks gets its answer, and one sees how it ended and what
/// this start wrote apart from the one before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_exit_code_and_where_a_start_begins() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mut p = profile("ask");
    p["props"] = json!({ "mode": "ask" });
    p["ports"] = json!([]);
    p["ready"] = json!({ "log": "name?" });
    call(&k, "run.profile.save", json!({ "profile": p })).await;
    for round in 0..2u64 {
        call(&k, "run.start", json!({ "run": "ask" })).await;
        call(&k, "run.input", json!({ "run": "ask", "text": "Zoë" })).await;
        wait_log(&k, "ask", "hello Zoë").await;
        call(&k, "run.input", json!({ "run": "ask", "end": true })).await;
        let mut me = json!(null);
        for _ in 0..100 {
            me = call(&k, "run.list", json!({})).await["runs"][0].clone();
            if me["status"] == "exited" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(me["exit"]["code"], 3, "{me}");
        assert!(me["ended_ms"].as_u64() >= me["started_ms"].as_u64(), "{me}");
        let l = call(
            &k,
            "run.logs",
            json!({ "run": "ask", "next": true, "limit": 2 }),
        )
        .await;
        assert_eq!(l["lines"][0]["text"], "name?");
        assert_eq!(l["began"], round * 3, "{l}");
    }
    let l = call(&k, "run.logs", json!({ "run": "ask", "query": "more=" })).await;
    assert_eq!(l["lines"][0]["text"], "more=false");
    assert!(
        err(&k, "run.input", json!({ "run": "ask", "text": "x" }))
            .await
            .contains("reads no input now")
    );
    k.shutdown().await.unwrap();
}

/// Stop while the code is still compiled for the start: the build ends, and
/// nothing is started after it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_ends_the_build_before_a_start() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("slow");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        repo.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>a</groupId>\
         <artifactId>slow</artifactId><version>1</version></project>",
    )
    .unwrap();
    let mvnw = repo.join("mvnw");
    std::fs::write(&mvnw, "#!/bin/sh\necho begun > begun\nsleep 60\n").unwrap();
    std::fs::set_permissions(&mvnw, std::fs::Permissions::from_mode(0o755)).unwrap();
    let k = start(tmp.path()).await;
    let p = json!({ "name": "slow", "root": repo.to_string_lossy(), "main": "demo.Svc" });
    call(&k, "run.profile.save", json!({ "profile": p, "ws": "w" })).await;

    let began = std::time::Instant::now();
    let stop = async {
        while !repo.join("begun").exists() {
            assert!(began.elapsed().as_secs() < 20, "the build never began");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        call(&k, "run.stop", json!({ "run": "w/slow" })).await
    };
    let (failed, stopped) = tokio::join!(err(&k, "run.start", json!({ "run": "w/slow" })), stop);
    assert!(failed.contains("compile failed"), "{failed}");
    assert_eq!(stopped["build_stopped"], true);
    assert!(began.elapsed().as_secs() < 30);
    let again = call(&k, "run.stop", json!({ "run": "w/slow" })).await;
    assert_eq!(again["build_stopped"], false);
}

/// A saved group: a service in two of them, one that fails takes down only
/// what needs it, and too little memory is said before anything starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saved_groups() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let made = [
        ("a", None),
        ("b", Some("bad")),
        ("bad", None),
        ("c", Some("a")),
    ];
    for (name, dep) in made {
        let mut p = profile(name);
        p["depends_on"] = json!(dep.into_iter().collect::<Vec<_>>());
        if name == "bad" {
            p["props"] = json!({ "mode": "fail" });
        }
        call(&k, "run.profile.save", json!({ "profile": p })).await;
    }
    let save = |g: serde_json::Value| call(&k, "run.group.save", g);
    save(json!({ "group": { "name": "All of it", "runs": ["b", "c", "gone"] } })).await;
    save(json!({ "group": { "name": "Small", "runs": ["a"] } })).await;
    let e = err(&k, "run.group.save", json!({ "group": { "name": " x" } })).await;
    assert!(e.contains("needs a name"), "{e}");

    let l = call(&k, "run.group.list", json!({})).await;
    let all = &l["groups"][0];
    assert_eq!(all["name"], "All of it");
    let runs = all["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 5, "{l}");
    assert!(runs.iter().any(|r| r["name"] == "a" && r["needed"] == true));
    assert!(
        runs.iter()
            .any(|r| r["name"] == "gone" && r["missing"] == true)
    );
    let need = all["need_mb"].as_u64().unwrap();

    // Not enough memory: nothing was started.
    let gov = call(&k, "run.governor", json!({})).await;
    let used = gov["governor"]["used_mb"].as_u64().unwrap();
    common::set(&k, "resources.memory_budget_mb", json!(used + need / 2));
    let over = call(&k, "run.group.start", json!({ "group": "All of it" })).await;
    assert_eq!(over["admission"]["admission"], "over_budget", "{over}");
    let now = call(&k, "run.list", json!({})).await;
    assert!(
        now["runs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] != "running")
    );
    common::set(&k, "resources.memory_budget_mb", json!(64_000));

    call(&k, "run.group.start", json!({ "group": "Small" })).await;
    let g = call(
        &k,
        "run.group.start",
        json!({ "group": "All of it", "debug": true }),
    )
    .await;
    let named = |list: &str| -> Vec<&str> {
        g[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["run"].as_str().unwrap())
            .collect()
    };
    assert_eq!(named("started"), ["a", "c"], "{g}");
    assert_eq!(g["started"][0]["already_running"], true);
    assert!(g["started"][1]["debug_port"].as_u64().is_some(), "{g}");
    assert!(g["started"][1]["ready_ms"].as_u64().is_some(), "{g}");
    assert_eq!(named("failed"), ["gone", "bad"], "{g}");
    assert_eq!(g["skipped"], json!([{ "run": "b", "because": "bad" }]));

    // `c` runs only here; the other group's `a` is not in this one.
    save(json!({ "group": { "name": "All of it", "runs": ["a", "c"] } })).await;
    save(json!({ "group": { "name": "Little", "runs": ["a"] }, "was": "Small" })).await;
    let s = call(&k, "run.group.stop", json!({ "group": "Little" })).await;
    assert_eq!(
        s["kept"],
        json!([{ "run": "a", "for": "All of it" }]),
        "{s}"
    );
    let s = call(&k, "run.group.stop", json!({ "group": "All of it" })).await;
    assert_eq!(s["stopped"].as_array().unwrap().len(), 2, "{s}");
    let l = call(&k, "run.group.list", json!({})).await;
    let names: Vec<&str> = l["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["All of it", "Little"]);
    call(&k, "run.group.remove", json!({ "group": "Little" })).await;
    let e = err(&k, "run.group.start", json!({ "group": "Little" })).await;
    assert!(e.contains("no profiles"), "{e}");
}

/// Stop while the group still starts: what runs ends and nothing follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_group_is_stopped_while_it_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let k = std::sync::Arc::new(start(tmp.path()).await);
    let mut slow = profile("slow");
    slow["ready"] = json!({ "log": "never said", "timeout_ms": 60_000 });
    let mut after = profile("after");
    after["depends_on"] = json!(["slow"]);
    for p in [slow, after] {
        call(&k, "run.profile.save", json!({ "profile": p })).await;
    }
    call(
        &k,
        "run.group.save",
        json!({ "group": { "name": "g", "runs": ["after"] } }),
    )
    .await;
    call(
        &k,
        "run.group.save",
        json!({ "group": { "name": "g", "runs": ["slow", "after"] } }),
    )
    .await;
    let other = std::sync::Arc::clone(&k);
    let starting =
        tokio::spawn(async move { call(&other, "run.group.start", json!({ "group": "g" })).await });
    let step = async || call(&k, "run.group.list", json!({})).await["groups"][0]["step"].clone();
    for _ in 0..200 {
        if step().await["doing"] == "waiting" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(step().await, json!({ "doing": "waiting", "run": "slow" }));
    let e = err(&k, "run.group.start", json!({ "group": "g" })).await;
    assert!(e.contains("starting already"), "{e}");
    call(&k, "run.group.stop", json!({ "group": "g" })).await;
    let g = starting.await.unwrap();
    assert_eq!(g["cancelled"], true, "{g}");
    assert_eq!(step().await, json!(null));
    let now = call(&k, "run.list", json!({})).await;
    assert!(
        now["runs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] != "running"),
        "{now}"
    );
}

/// One that does its work and ends did start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_in_a_group_may_end() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mut job = profile("job");
    job["props"] = json!({ "mode": "job" });
    job["kind"] = json!("main");
    for key in ["ready", "ports"] {
        job.as_object_mut().unwrap().remove(key);
    }
    call(&k, "run.profile.save", json!({ "profile": job })).await;
    let group = json!({ "group": { "name": "g", "runs": ["job"] } });
    call(&k, "run.group.save", group).await;
    for _ in 0..3 {
        let g = call(&k, "run.group.start", json!({ "group": "g" })).await;
        assert_eq!(g["failed"], json!([]), "{g}");
        assert_eq!(g["started"][0]["run"], "job", "{g}");
    }
}

/// A JVM that nobody here started.
struct Stranger(std::process::Child);
impl Drop for Stranger {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn jvms_of_this_computer_and_who_can_join_them() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let root = profile("x")["root"].as_str().unwrap().to_owned();
    let java = |options: &[&str], variable: Option<&str>| {
        let mut c = std::process::Command::new("java");
        c.args(options)
            .args(["-Dserver.port=0", "-cp", "out", "demo.Svc"])
            .current_dir(&root)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if let Some(v) = variable {
            c.env("JAVA_TOOL_OPTIONS", v);
        }
        Stranger(c.spawn().unwrap())
    };
    let free = || {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.local_addr().unwrap().port()
    };
    let (a, b) = (free(), free());
    let waits = java(
        &[&format!(
            "-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:{a}"
        )],
        None,
    );
    let asleep = java(
        &[&format!(
            "-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,onjcmd=y,address=127.0.0.1:{b}"
        )],
        None,
    );
    let without = java(&[], None);
    let by_variable = java(
        &[],
        Some("-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:0"),
    );
    call(
        &k,
        "run.profile.save",
        json!({ "profile": profile("mine") }),
    )
    .await;
    call(&k, "run.start", json!({ "run": "/mine" })).await;

    let look = async || {
        let v = call(&k, "run.processes", json!({ "roots": [root] })).await;
        let all = v["processes"].as_array().unwrap().clone();
        move |s: &Stranger| {
            all.iter()
                .find(|j| j["pid"] == s.0.id())
                .cloned()
                .unwrap_or_default()
        }
    };
    let mut found = look().await;
    for _ in 0..100 {
        let ports = found(&by_variable)["ports"].as_array().map_or(0, Vec::len);
        if found(&waits)["debug"] == "ready" && ports >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        found = look().await;
    }
    let w = found(&waits);
    assert_eq!(w["debug"], "ready", "{w}");
    assert_eq!(w["port"], a);
    assert_eq!(w["name"], "demo.Svc");
    assert_eq!(w["root"], root);
    assert_eq!(w["tool"], false);
    assert_eq!(found(&without)["debug"], "off");
    // Which of its two ports is the debugger's it said only in its output.
    assert_eq!(found(&by_variable)["debug"], "which");
    assert_eq!(found(&asleep)["debug"], "asleep");
    let woken = call(&k, "run.process.debug", json!({ "pid": asleep.0.id() })).await;
    assert_eq!(woken["port"], b);
    assert_eq!(look().await(&asleep)["debug"], "ready");
    let msg = err(&k, "run.process.debug", json!({ "pid": without.0.id() })).await;
    assert!(msg.contains("no debug port"), "{msg}");

    let v = call(&k, "run.processes", json!({})).await;
    let mine: Vec<&serde_json::Value> = v["processes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|j| j["run"] == "mine")
        .collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["root"], root);
    call(&k, "run.stop", json!({ "run": "/mine" })).await;
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_application_from_a_terminal_is_known_with_its_setting_and_stopped() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mut mine = profile("mine");
    // A project of its own, so that other tests' programs are not found.
    let root = tmp.path().join("shop");
    std::fs::create_dir(&root).unwrap();
    let out = std::path::Path::new(mine["root"].as_str().unwrap()).join("out");
    mine["root"] = json!(root);
    call(&k, "run.profile.save", json!({ "profile": mine })).await;
    let mut c = std::process::Command::new("java");
    c.arg("-Dserver.port=0")
        .arg("-cp")
        .arg(&out)
        .arg("demo.Svc")
        .current_dir(&root)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut svc = Stranger(c.spawn().unwrap());
    let mut found = json!(null);
    for _ in 0..100 {
        let v = call(&k, "run.outside", json!({})).await;
        found = v["outside"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["pid"] == svc.0.id())
            .cloned()
            .unwrap_or_default();
        if found["ports"].as_array().is_some_and(|p| !p.is_empty()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(!found["ports"].as_array().unwrap().is_empty(), "{found}");
    assert_eq!(found["name"], "demo.Svc");
    assert!(found["run"].as_str().unwrap().ends_with("mine"), "{found}");
    // The process that started it is told, for the terminal to be found.
    let above = found["above"].as_array().unwrap();
    assert!(above.contains(&json!(std::process::id())), "{found}");

    // Only such a one is ended: this test is none.
    let me = json!({ "pid": std::process::id() });
    assert_eq!(call(&k, "run.outside.stop", me).await["gone"], true);
    let it = json!({ "pid": svc.0.id() });
    assert_eq!(call(&k, "run.outside.stop", it).await["stopped"], true);
    assert!(svc.0.try_wait().unwrap().is_some());
    k.shutdown().await.unwrap();
}

/// A folder with sources alone: compiled by the JDK, after a step of another program,
/// for a setting whose name has blanks.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_without_a_build_runs() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("my notes");
    let write = |rel: &str, text: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "src/shop/Main.java",
        "package shop;\npublic class Main {\n  public static void main(String[] a) throws Exception {\n    System.out.println(new String(Main.class.getResourceAsStream(\"/words.txt\").readAllBytes()) + Price.of(2));\n  }\n}\n",
    );
    write(
        "src/shop/Price.java",
        "package shop;\nclass Price { static int of(int n) { return n * 21; } }\n",
    );
    write("seed.sh", "#!/bin/sh\nprintf \"$1 \" > src/words.txt\n");
    std::fs::set_permissions(root.join("seed.sh"), PermissionsExt::from_mode(0o755)).unwrap();
    let k = start(&tmp.path().join("home")).await;
    let found = call(&k, "run.detect", json!({ "root": root })).await;
    assert_eq!(found["candidates"][0]["main"], "shop.Main", "{found}");
    let mut p = json!({
        "name": "My shop (local)", "root": root, "main": "shop.Main",
        "before": [["$", "./seed.sh", "answer"]],
    });
    call(&k, "run.profile.save", json!({ "profile": p })).await;
    call(&k, "run.start", json!({ "run": "My shop (local)" })).await;
    wait_log(&k, "My shop (local)", "answer 42").await;
    // It has said its word a moment before it is gone.
    for _ in 0..200 {
        let l = call(&k, "run.list", json!({})).await;
        let of = |r: &&serde_json::Value| r["run"] == "My shop (local)" && r["status"] == "running";
        if !l["runs"].as_array().unwrap().iter().any(|r| of(&r)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // Nothing of ours is left in the project.
    assert!(!root.join("out").exists() && !root.join("src/shop/Main.class").exists());

    write(
        "src/shop/Price.java",
        "package shop;\nclass Price { static int of(int n) { return m; } }\n",
    );
    let e = err(&k, "run.start", json!({ "run": "My shop (local)" })).await;
    assert!(
        e.contains("Price.java:2") && e.contains("compile failed"),
        "{e}"
    );
    p["before"] = json!([["clean"]]);
    call(&k, "run.profile.save", json!({ "profile": p })).await;
    let e = err(&k, "run.start", json!({ "run": "My shop (local)" })).await;
    assert!(e.contains("$ program"), "{e}");
    p["name"] = json!("a/b");
    let e = err(&k, "run.profile.save", json!({ "profile": p })).await;
    assert!(e.contains("profile name"), "{e}");
    k.shutdown().await.unwrap();
}
