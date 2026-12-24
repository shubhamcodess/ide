#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Profiles, starting and reusing containers, readiness, logs, exec,
//! stats, pulls with registry logins, clear errors, compose and run
//! groups, against a fake engine that speaks the Docker Engine API.

mod common;

use std::time::Duration;

use common::{FakeEngine, call, err, events, set, start};
use serde_json::{Value, json};

fn pg() -> Value {
    json!({
        "name": "pg", "image": "postgres:16-alpine", "group": "shop",
        "env": {"POSTGRES_DB": "orders"},
        "secret_env": {"POSTGRES_PASSWORD": "pg/password"},
        "ports": [{"container": 5432}],
        "volumes": [{"source": "w-pgdata", "target": "/var/lib/postgresql/data"}],
        "health": {"test": ["CMD-SHELL", "pg_isready -U postgres"], "interval_ms": 1000},
        "memory_mb": 384,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn containers_from_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = FakeEngine::start(&tmp.path().join("engine.sock")).await;
    let k = start(tmp.path()).await;
    set(&k, "containers.engine", json!(engine.host()));

    // The configured engine is found and recognized.
    let e = call(&k, "containers.engines", json!({})).await;
    let first = &e["candidates"][0];
    assert_eq!(first["source"], "setting");
    assert_eq!(first["status"]["answers"], true, "{e}");
    assert_eq!(first["status"]["engine"]["kind"], "podman");
    let info = call(&k, "containers.engine.info", json!({})).await;
    assert_eq!(info["proxy"]["https"], "http://proxy.corp:3128", "{info}");
    assert_eq!(info["started_by_ide"], Value::Null);

    // A profile that needs a secret will not start without it.
    call(
        &k,
        "containers.profile.save",
        json!({"ws": "w", "profile": pg()}),
    )
    .await;
    let bad = err(
        &k,
        "containers.profile.save",
        json!({"ws": "w", "profile": {"name": "x y", "image": "a"}}),
    )
    .await;
    assert!(bad.contains("not a valid name"), "{bad}");
    let e = err(&k, "containers.start", json!({"ws": "w", "name": "pg"})).await;
    assert!(e.contains("containers/pg/password"), "{e}");
    let e = err(
        &k,
        "containers.secret.set",
        json!({"key": "registry/x", "value": "v"}),
    )
    .await;
    assert!(e.contains("registry.login"), "{e}");
    call(
        &k,
        "containers.secret.set",
        json!({"key": "pg/password", "value": "pw-123"}),
    )
    .await;

    // First start pulls the image, creates the volume, waits for health.
    let s = call(&k, "containers.start", json!({"ws": "w", "name": "pg"})).await;
    let one = &s["started"][0];
    assert_eq!(one["container"], "w-pg");
    assert_eq!(one["action"], "created");
    assert_eq!(one["ready"], "healthy", "{s}");
    assert_eq!(one["pulled"]["layers"], 2);
    let port = &one["ports"][0];
    assert_eq!(
        one["ports"].as_array().unwrap().len(),
        1,
        "the IPv6 twin is folded"
    );
    assert_eq!(port["container"], "5432/tcp");
    assert_eq!(port["connect"], "127.0.0.1");
    let hp = port["host_port"].as_u64().unwrap();
    tokio::net::TcpStream::connect(format!("127.0.0.1:{hp}"))
        .await
        .unwrap();
    {
        let st = engine.state.lock().unwrap();
        assert!(st.volumes.contains("w-pgdata"));
        let body = &st.containers["w-pg"].body;
        assert_eq!(body["HostConfig"]["Memory"], 384 * 1024 * 1024);
        assert_eq!(
            body["HostConfig"]["PortBindings"]["5432/tcp"][0]["HostIp"],
            "127.0.0.1"
        );
        assert!(
            body["Env"]
                .as_array()
                .unwrap()
                .contains(&json!("POSTGRES_PASSWORD=pw-123"))
        );
        assert_eq!(body["Labels"]["dev.core.containers.group"], "shop");
    }

    // Unchanged: reused. Changed: recreated.
    let s = call(&k, "containers.start", json!({"ws": "w", "name": "pg"})).await;
    assert_eq!(s["started"][0]["action"], "already running");
    let mut p2 = pg();
    p2["memory_mb"] = json!(256);
    call(
        &k,
        "containers.profile.save",
        json!({"ws": "w", "profile": p2}),
    )
    .await;
    let s = call(&k, "containers.start", json!({"ws": "w", "name": "pg"})).await;
    assert_eq!(s["started"][0]["action"], "recreated");
    assert_eq!(
        s["started"][0]["pulled"],
        Value::Null,
        "the image is not pulled again"
    );

    // Looking at it.
    let l = call(&k, "containers.list", json!({"ws": "w"})).await;
    let c = &l["containers"][0];
    assert_eq!(c["name"], "pg");
    assert_eq!(c["state"], "running");
    assert_eq!(c["managed"], true);
    let i = call(&k, "containers.inspect", json!({"ws": "w", "name": "pg"})).await;
    let pw = i["env"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "POSTGRES_PASSWORD")
        .unwrap();
    assert_eq!(pw["value"], "••••", "secrets are not shown");
    assert_eq!(i["health"], "healthy");
    assert_eq!(i["memory_bytes"], 256 * 1024 * 1024);
    let logs = call(&k, "containers.logs", json!({"ws": "w", "name": "pg"})).await;
    let lines = logs["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 3, "{logs}");
    assert_eq!(lines[1]["stream"], "stderr");
    let logs = call(
        &k,
        "containers.logs",
        json!({"ws": "w", "name": "pg", "grep": "accept"}),
    )
    .await;
    assert_eq!(logs["lines"].as_array().unwrap().len(), 1);
    let st = call(&k, "containers.stats", json!({"ws": "w", "name": "pg"})).await;
    assert_eq!(st["cpu_percent"], 40.0, "{st}");
    assert_eq!(st["memory_bytes"], 100_000_000);
    assert_eq!(st["pids"], 7);

    // exec: output, exit code, timeout.
    let x = call(
        &k,
        "containers.exec",
        json!({"ws": "w", "name": "pg", "cmd": ["psql", "-c", "select 1"]}),
    )
    .await;
    assert_eq!(x["stdout"], "psql -c select 1\n");
    assert_eq!(x["exit_code"], 0);
    let x = call(
        &k,
        "containers.exec",
        json!({"ws": "w", "name": "pg", "cmd": ["false"]}),
    )
    .await;
    assert_eq!(x["exit_code"], 1);
    assert_eq!(x["stderr"], "boom\n");
    let x = call(
        &k,
        "containers.exec",
        json!({"ws": "w", "name": "pg", "cmd": ["sleep", "100"], "timeout_ms": 300}),
    )
    .await;
    assert_eq!(x["timed_out"], true);

    // A ready-by-log one-off container that depends on nothing.
    let s = call(
        &k,
        "containers.start",
        json!({"ws": "w", "spec": {
            "name": "cache", "image": "redis:7-alpine", "ports": [{"container": 6379}],
            "ready": {"log": "ready to accept", "port": 6379},
        }}),
    )
    .await;
    assert_eq!(s["started"][0]["ready"], "port and log", "{s}");

    // Images, pulls, logins and clear errors.
    let imgs = call(&k, "containers.images", json!({})).await;
    assert!(imgs["images"].to_string().contains("postgres:16-alpine"));
    let e = err(
        &k,
        "containers.pull",
        json!({"image": "registry.corp.example/team/api:1.0"}),
    )
    .await;
    assert!(
        e.contains("unauthorized") && e.contains("containers.registry.login"),
        "{e}"
    );
    call(&k, "containers.registry.login", json!({"registry": "https://registry.corp.example/", "username": "dev", "password": "s3cret"})).await;
    let p = call(
        &k,
        "containers.pull",
        json!({"image": "registry.corp.example/team/api:1.0"}),
    )
    .await;
    assert_eq!(p["layers"], 2);
    {
        let st = engine.state.lock().unwrap();
        let a = st.pull_auth.last().unwrap();
        assert_eq!(a["username"], "dev");
        assert_eq!(a["serveraddress"], "registry.corp.example");
    }
    let e = err(
        &k,
        "containers.pull",
        json!({"image": "acme/unreachable:1"}),
    )
    .await;
    assert!(e.contains("proxy"), "{e}");

    // A container that exits while starting says why.
    engine.has_image("acme/crash:1");
    let e = err(
        &k,
        "containers.start",
        json!({"ws": "w", "spec": {"name": "bad", "image": "acme/crash:1"}}),
    )
    .await;
    assert!(
        e.contains("exited with code 1") && e.contains("FATAL"),
        "{e}"
    );
    // A host port in use says so.
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let bp = busy.local_addr().unwrap().port();
    let e = err(&k, "containers.start", json!({"ws": "w", "spec": {"name": "web", "image": "redis:7-alpine", "ports": [{"container": 80, "host": bp}]}})).await;
    assert!(e.contains("another process uses that host port"), "{e}");
    // A container of another profile is never replaced.
    let e = err(
        &k,
        "containers.start",
        json!({"spec": {"name": "w-pg", "image": "redis:7-alpine", "container_name": "w-pg"}}),
    )
    .await;
    assert!(e.contains("belongs to `pg` in workspace w"), "{e}");

    // Stop, remove; the engine was not started by the IDE so stays up.
    let s = call(&k, "containers.stop", json!({"ws": "w", "name": "pg"})).await;
    assert_eq!(s["was_running"], true);
    let l = call(&k, "containers.list", json!({"ws": "w", "all": false})).await;
    assert!(
        l["containers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "pg")
    );
    call(&k, "containers.remove", json!({"ws": "w", "name": "pg"})).await;
    let e = err(&k, "containers.engine.stop", json!({})).await;
    assert!(e.contains("not started by the IDE"), "{e}");
    call(
        &k,
        "containers.profile.remove",
        json!({"ws": "w", "name": "pg"}),
    )
    .await;
    let l = call(&k, "containers.profile.list", json!({"ws": "w"})).await;
    assert_eq!(l["profiles"].as_array().unwrap().len(), 0);

    let ev = events(&k, "containers.").await;
    assert!(
        ev.iter()
            .filter(|e| *e == "containers.container.started")
            .count()
            >= 3,
        "{ev:?}"
    );
    assert!(ev.contains(&"containers.container.stopped".to_owned()));
    assert!(ev.contains(&"containers.profile.removed".to_owned()));
    drop(busy);
}

const COMPOSE: &str = r#"
services:
  db:
    image: postgres:16-alpine
    environment: { POSTGRES_PASSWORD: "${PG_PW:-local}" }
    ports: ["5432"]
    volumes: [data:/var/lib/postgresql/data, ./init:/init:ro]
    healthcheck: { test: ["CMD", "pg_isready"], interval: 1s }
  cache:
    image: redis:7-alpine
    ports: ["6379"]
  api:
    image: acme/api:1
    depends_on: { db: { condition: service_healthy }, cache: { condition: service_started } }
    ports: ["8080"]
volumes:
  data:
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compose_projects() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = FakeEngine::start(&tmp.path().join("engine.sock")).await;
    engine.has_image("acme/api:1");
    let k = start(tmp.path()).await;
    set(&k, "containers.engine", json!(engine.host()));
    let dir = tmp.path().join("orders");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("compose.yaml"), COMPOSE).unwrap();

    // Only `api` and what it needs; started in order on one network.
    let up = call(
        &k,
        "containers.compose.up",
        json!({"file": dir, "services": ["api"]}),
    )
    .await;
    assert_eq!(up["project"], "orders");
    let names: Vec<&str> = up["started"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.last(), Some(&"api"), "{up}");
    assert!(names.contains(&"db") && names.contains(&"cache"));
    {
        let st = engine.state.lock().unwrap();
        assert!(st.networks.contains_key("orders_default"));
        assert!(st.volumes.contains("orders_data"));
        let db = &st.containers["orders-db"].body;
        assert_eq!(db["HostConfig"]["NetworkMode"], "orders_default");
        assert_eq!(
            db["NetworkingConfig"]["EndpointsConfig"]["orders_default"]["Aliases"],
            json!(["db"])
        );
        assert!(
            db["Env"]
                .as_array()
                .unwrap()
                .contains(&json!("POSTGRES_PASSWORD=local"))
        );
        let init = db["HostConfig"]["Binds"][1].as_str().unwrap();
        assert!(init.ends_with("orders/init:/init:ro"), "{init}");
    }
    let ps = call(&k, "containers.compose.ps", json!({"project": "orders"})).await;
    assert_eq!(ps["containers"].as_array().unwrap().len(), 3);
    let down = call(
        &k,
        "containers.compose.down",
        json!({"file": dir, "volumes": true}),
    )
    .await;
    assert_eq!(down["removed"].as_array().unwrap().len(), 3);
    assert_eq!(down["network_removed"], true);
    assert_eq!(down["volumes_removed"], json!(["orders_data"]));
    assert!(engine.state.lock().unwrap().containers.is_empty());

    // Imported as profiles in a group.
    let imp = call(
        &k,
        "containers.compose.import",
        json!({"file": dir.join("compose.yaml"), "ws": "w", "group": "orders-deps"}),
    )
    .await;
    assert_eq!(imp["saved"].as_array().unwrap().len(), 3);
    let l = call(
        &k,
        "containers.profile.list",
        json!({"ws": "w", "group": "orders-deps"}),
    )
    .await;
    assert_eq!(l["profiles"].as_array().unwrap().len(), 3);
    let g = call(
        &k,
        "containers.group.start",
        json!({"ws": "w", "group": "orders-deps"}),
    )
    .await;
    assert_eq!(g["count"], 3);
    assert!(engine.state.lock().unwrap().containers.contains_key("w-db"));
    let g = call(
        &k,
        "containers.group.stop",
        json!({"ws": "w", "group": "orders-deps"}),
    )
    .await;
    assert_eq!(g["count"], 3);

    // A build-only service is refused with a reason.
    std::fs::write(
        dir.join("compose.yaml"),
        "services:\n  app:\n    build: .\n",
    )
    .unwrap();
    let e = err(&k, "containers.compose.up", json!({"file": dir})).await;
    assert!(e.contains("build an image"), "{e}");
}

/// The exit check's shape: a database container started beside a JVM
/// service by one run group, ready before the service, and stopped after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_group_with_a_container_and_a_jvm_service() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = FakeEngine::start(&tmp.path().join("engine.sock")).await;
    let k = start(tmp.path()).await;
    set(&k, "containers.engine", json!(engine.host()));
    let proj = jvm_project(tmp.path());
    call(
        &k,
        "containers.secret.set",
        json!({"key": "pg/password", "value": "pw"}),
    )
    .await;
    call(
        &k,
        "containers.profile.save",
        json!({"ws": "w", "profile": pg()}),
    )
    .await;
    call(
        &k,
        "run.profile.save",
        json!({"ws": "w", "profile": {
            "name": "orders", "group": "shop", "root": proj.to_string_lossy(), "main": "demo.Svc",
            "classpath": ["out"], "compile": false,
            "ports": [{ "name": "http", "property": "server.port" }],
            "ready": { "port": "http", "timeout_ms": 30000 },
        }}),
    )
    .await;

    let g = call(&k, "run.group.start", json!({"ws": "w", "group": "shop"})).await;
    assert_eq!(g["containers"][0]["name"], "pg", "{g}");
    assert_eq!(g["containers"][0]["ready"], "healthy");
    assert_eq!(g["started"].as_array().unwrap().len(), 1, "{g}");
    assert!(engine.state.lock().unwrap().containers["w-pg"].running);

    let s = call(&k, "run.group.stop", json!({"ws": "w", "group": "shop"})).await;
    assert_eq!(s["stopped"].as_array().unwrap().len(), 1, "{s}");
    assert_eq!(s["containers"], json!(["w-pg"]));
    assert!(!engine.state.lock().unwrap().containers["w-pg"].running);

    // A group of containers only.
    let mut cache = json!({"name": "cache", "image": "redis:7-alpine", "group": "deps"});
    cache["ports"] = json!([{"container": 6379}]);
    call(
        &k,
        "containers.profile.save",
        json!({"ws": "w", "profile": cache}),
    )
    .await;
    let g = call(&k, "run.group.start", json!({"ws": "w", "group": "deps"})).await;
    assert_eq!(g["containers"][0]["name"], "cache", "{g}");
    let s = call(&k, "run.group.stop", json!({"ws": "w", "group": "deps"})).await;
    assert_eq!(s["containers"], json!(["w-cache"]));
    // Neither JVM profiles nor containers: still an error.
    let e = err(
        &k,
        "run.group.start",
        json!({"ws": "w", "group": "nothing"}),
    )
    .await;
    assert!(e.contains("no profiles"), "{e}");
}

/// A saved group with services of a compose file: what runs already stays as
/// it is, what `docker compose` made is started and not made again, and a
/// service that is only built does not stand in the way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_group_uses_the_compose_file_as_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = FakeEngine::start(&tmp.path().join("engine.sock")).await;
    engine.has_image("redis:7-alpine");
    let k = start(tmp.path()).await;
    set(&k, "containers.engine", json!(engine.host()));
    let proj = jvm_project(tmp.path());
    let file = tmp.path().join("shop/compose.yaml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "services:\n  db:\n    image: postgres:16\n  cache:\n    image: redis:7-alpine\n    \
         depends_on: [db]\n  app:\n    build: .\n    depends_on: [db]\n",
    )
    .unwrap();
    let there = call(&k, "containers.compose.services", json!({"file": file})).await;
    assert_eq!(there["builds"], json!(["app"]), "{there}");
    assert_eq!(there["services"].as_array().unwrap().len(), 2, "{there}");
    {
        let mut st = engine.state.lock().unwrap();
        by_compose(&mut st, "db", file.to_str().unwrap());
        let db = st.containers.get_mut("db").unwrap();
        db.body["Labels"]["com.docker.compose.service"] = json!("db");
        db.running = false;
    }
    call(
        &k,
        "run.profile.save",
        json!({"profile": {
            "name": "orders", "root": proj.to_string_lossy(), "main": "demo.Svc",
            "classpath": ["out"], "compile": false,
            "ports": [{ "name": "http", "property": "server.port" }],
            "ready": { "port": "http", "timeout_ms": 30000 },
        }}),
    )
    .await;
    call(
        &k,
        "run.group.save",
        json!({"group": {"name": "Shop, all", "runs": ["orders"],
            "compose": [{"file": file, "services": ["cache"]}]}}),
    )
    .await;
    let g = call(&k, "run.group.start", json!({"group": "Shop, all"})).await;
    assert_eq!(g["failed"], json!([]), "{g}");
    let made: Vec<(&str, &str)> = g["containers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["action"].as_str().unwrap()))
        .collect();
    assert_eq!(made[0], ("db", "started"), "{g}");
    assert_eq!(made[1], ("cache", "created"));
    assert_eq!(g["started"][0]["run"], "orders");

    let s = call(&k, "run.group.stop", json!({"group": "Shop, all"})).await;
    assert_eq!(s["containers"].as_array().unwrap().len(), 2, "{s}");
    let st = engine.state.lock().unwrap();
    assert_eq!(st.containers.len(), 2, "stopped, not removed");
    assert!(st.containers.values().all(|c| !c.running));
}

/// The engine (or its VM) starts when a container is needed and stops once
/// none have run for the idle period.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn engine_starts_on_demand_and_stops_when_idle() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real.sock");
    let vm = tmp.path().join("vm.sock");
    let engine = FakeEngine::start(&real).await;
    engine.has_image("redis:7-alpine");
    let k = start(tmp.path()).await;
    let marker = tmp.path().join("stops");
    set(
        &k,
        "containers.vm",
        json!({
            "kind": "command",
            "start": ["/bin/sh", "-c", format!("ln -sf {} {}", real.display(), vm.display())],
            "stop": ["/bin/sh", "-c", format!("rm -f {} && echo x >> {}", vm.display(), marker.display())],
            "host": format!("unix://{}", vm.display()),
        }),
    );
    set(&k, "containers.idle_stop_seconds", json!(1));

    // Looking never starts it.
    let e = err(&k, "containers.list", json!({})).await;
    assert!(e.contains("containers.engine.start"), "{e}");
    assert!(!vm.exists());

    // Starting a container does.
    let s = call(
        &k,
        "containers.start",
        json!({"spec": {"name": "cache", "image": "redis:7-alpine"}}),
    )
    .await;
    assert_eq!(s["started"][0]["action"], "created");
    assert!(vm.exists());
    let info = call(&k, "containers.engine.info", json!({})).await;
    assert_eq!(info["started_by_ide"], "command");
    let e = err(&k, "containers.engine.stop", json!({})).await;
    assert!(e.contains("still run"), "{e}");

    // While a container runs it stays up; once none do, it goes.
    tokio::time::sleep(Duration::from_millis(1_800)).await;
    assert!(vm.exists(), "a running container keeps the engine up");
    call(&k, "containers.stop", json!({"container": "cache"})).await;
    let mut gone = false;
    for _ in 0..60 {
        if !vm.exists() {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(gone, "the idle engine was stopped");
    assert_eq!(std::fs::read_to_string(&marker).unwrap().lines().count(), 1);
    // The socket goes a moment before the stop is recorded.
    let mut ev = events(&k, "containers.engine.").await;
    for _ in 0..50 {
        if ev.len() > 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        ev = events(&k, "containers.engine.").await;
    }
    assert_eq!(
        ev,
        ["containers.engine.started", "containers.engine.stopped"]
    );

    // Asked again, it starts again; stopping it by hand works too.
    call(&k, "containers.engine.start", json!({})).await;
    assert!(vm.exists());
    let s = call(&k, "containers.engine.stop", json!({})).await;
    assert_eq!(s["stopped"], true);
    assert!(!vm.exists());

    // `none` never starts anything.
    set(&k, "containers.vm", json!("none"));
    let e = err(&k, "containers.engine.start", json!({})).await;
    assert!(e.contains("no container engine answers"), "{e}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_engine_keeps_is_shown_and_removed_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = FakeEngine::start(&tmp.path().join("engine.sock")).await;
    let k = start(tmp.path()).await;
    set(&k, "containers.engine", json!(engine.host()));
    {
        let mut st = engine.state.lock().unwrap();
        st.images.insert("shop:1".to_owned());
        st.volumes.insert("old".to_owned());
        st.networks.insert("shop".to_owned(), json!({}));
        st.networks.insert("bridge".to_owned(), json!({}));
    }
    let all = call(&k, "containers.stock", json!({})).await;
    let image = all["images"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["tags"][0] == "shop:1")
        .unwrap();
    assert_eq!(image["used_by"], Value::Null, "{all}");
    assert_eq!(all["volumes"][0]["name"], "old");
    assert_eq!(all["build_cache_bytes"], 2048);

    call(
        &k,
        "containers.image.tag",
        json!({"image": "shop:1", "tag": "corp/shop:2"}),
    )
    .await;
    assert!(engine.state.lock().unwrap().images.contains("corp/shop:2"));
    call(&k, "containers.image.remove", json!({"image": "shop:1"})).await;
    call(&k, "containers.volume.remove", json!({"name": "old"})).await;
    call(&k, "containers.network.remove", json!({"name": "shop"})).await;
    let e = err(&k, "containers.network.remove", json!({"name": "bridge"})).await;
    assert!(e.contains("belongs to the engine"), "{e}");
    let c = call(&k, "containers.cache.clear", json!({})).await;
    assert_eq!(c["freed_bytes"], 2048);
    let st = engine.state.lock().unwrap();
    assert!(!st.images.contains("shop:1") && st.volumes.is_empty());
}

fn jvm_project(base: &std::path::Path) -> std::path::PathBuf {
    let dir = base.join("svc");
    let src = dir.join("src/demo");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("Svc.java"),
        r#"package demo;
import com.sun.net.httpserver.HttpServer;
import java.net.InetSocketAddress;
public class Svc {
    public static void main(String[] a) throws Exception {
        int port = Integer.parseInt(System.getProperty("server.port", "0"));
        HttpServer s = HttpServer.create(new InetSocketAddress("127.0.0.1", port), 0);
        s.start();
        System.out.println("Started on " + s.getAddress().getPort());
        Thread.sleep(600_000);
    }
}
"#,
    )
    .unwrap();
    let out = std::process::Command::new("javac")
        .args(["-d", "out", "src/demo/Svc.java"])
        .current_dir(&dir)
        .output()
        .expect("javac must be installed for these tests");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    dir
}

/// Containers `docker compose` made itself, of two files whose projects have
/// one name.
fn by_compose(st: &mut common::State, name: &str, file: &str) {
    st.containers.insert(
        name.to_owned(),
        common::Container {
            id: format!("{name}000000000000"),
            name: name.to_owned(),
            running: true,
            body: json!({"Image": "shop:1", "Labels": {
                "com.docker.compose.project": "shop", "com.docker.compose.service": "api",
                "com.docker.compose.project.config_files": file,
            }}),
            ..Default::default()
        },
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn looks_at_what_others_started() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = FakeEngine::start(&tmp.path().join("engine.sock")).await;
    let k = start(tmp.path()).await;
    set(&k, "containers.engine", json!(engine.host()));
    {
        let mut st = engine.state.lock().unwrap();
        st.images.insert("shop:1".to_owned());
        by_compose(&mut st, "one", "/a/compose.yaml");
        by_compose(&mut st, "two", "/b/compose.yaml");
    }
    let l = call(&k, "containers.list", json!({"everything": true})).await;
    let c = &l["containers"][0];
    assert_eq!(
        (&c["project"], &c["service"]),
        (&json!("shop"), &json!("api"))
    );
    assert_eq!(c["file"], "/a/compose.yaml");
    assert_eq!(c["managed"], false);

    // The time of the last line gets only what came after it.
    let all = call(
        &k,
        "containers.logs",
        json!({"container": "one", "stamps": true}),
    )
    .await;
    let lines = all["lines"].as_array().unwrap();
    assert_eq!(lines[0]["line"], "starting shop:1", "{all}");
    let next = call(
        &k,
        "containers.logs",
        json!({"container": "one", "stamps": true, "after": lines[1]["stamp"]}),
    )
    .await;
    assert_eq!(next["lines"].as_array().unwrap().len(), lines.len() - 2);

    // Several at once; one that is gone is left out.
    let s = call(
        &k,
        "containers.stats",
        json!({"containers": ["one", "gone", "two"]}),
    )
    .await;
    assert_eq!(s["stats"].as_array().unwrap().len(), 2, "{s}");

    call(
        &k,
        "containers.pause",
        json!({"container": "one", "on": true}),
    )
    .await;
    assert!(engine.state.lock().unwrap().containers["one"].paused);
    call(
        &k,
        "containers.pause",
        json!({"container": "one", "on": false}),
    )
    .await;
    assert!(!engine.state.lock().unwrap().containers["one"].paused);

    let i = call(&k, "containers.image.inspect", json!({"image": "shop:1"})).await;
    assert_eq!(i["command"], "run it");
    assert_eq!(i["ports"], json!(["5432/tcp"]));
    assert_eq!(i["env"][0]["value"], "••••");
    assert_eq!(i["steps"][0]["step"], "RUN make");

    // Down takes only the containers of this file.
    let dir = tmp.path().join("svc");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("compose.yaml");
    std::fs::write(&file, "name: shop\nservices:\n  api:\n    image: shop:1\n").unwrap();
    by_compose(
        &mut engine.state.lock().unwrap(),
        "three",
        &file.to_string_lossy(),
    );
    let d = call(&k, "containers.compose.down", json!({"file": file})).await;
    assert_eq!(d["removed"], json!(["three"]), "{d}");
    call(&k, "containers.kill", json!({"container": "two"})).await;
    assert!(!engine.state.lock().unwrap().containers["two"].running);
}
