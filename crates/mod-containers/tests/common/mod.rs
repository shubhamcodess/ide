#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
//! Shared helpers: a kernel with the containers and run modules, and a fake
//! container engine that speaks the Docker Engine API over a Unix socket.
//! Containers in it "listen" on their published ports (real loopback
//! sockets), report health, write logs and run exec commands.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UnixListener, UnixStream};

pub async fn start(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(home.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (containers, mut projectors) = mod_containers::ContainersModule::bundle();
    let (run, run_proj) = mod_run::RunModule::bundle();
    projectors.extend(run_proj);
    c.modules = vec![containers, run];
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

/// Ledger event types recorded so far, in order.
pub async fn events(k: &Kernel, prefix: &str) -> Vec<String> {
    let like = format!("{prefix}%");
    k.handle()
        .query(move |st| {
            let mut s = st
                .conn()
                .prepare("SELECT type FROM core_events WHERE type LIKE ?1 ORDER BY seq")?;
            let rows = s
                .query_map([like], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await
        .unwrap()
}

#[derive(Default)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub body: Value,
    pub running: bool,
    pub paused: bool,
    pub exit_code: i64,
    pub inspects: u32,
    pub ports: BTreeMap<String, u16>,
    pub listeners: Vec<tokio::task::JoinHandle<()>>,
}

#[derive(Default)]
pub struct State {
    pub containers: BTreeMap<String, Container>,
    pub images: BTreeSet<String>,
    pub networks: BTreeMap<String, Value>,
    pub volumes: BTreeSet<String>,
    pub execs: HashMap<String, (String, Vec<String>, i64)>,
    /// `X-Registry-Auth` headers seen on pulls, decoded.
    pub pull_auth: Vec<Value>,
    pub requests: Vec<String>,
    pub next: u64,
}

pub struct FakeEngine {
    pub socket: PathBuf,
    pub state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeEngine {
    fn drop(&mut self) {
        self.task.abort();
        let mut st = self.state.lock().unwrap();
        for c in st.containers.values_mut() {
            for l in c.listeners.drain(..) {
                l.abort();
            }
        }
    }
}

impl FakeEngine {
    pub async fn start(socket: &Path) -> Self {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket).unwrap();
        let state = Arc::new(Mutex::new(State::default()));
        let st = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let st = st.clone();
                tokio::spawn(async move {
                    let _ = serve(stream, st).await;
                });
            }
        });
        Self {
            socket: socket.to_path_buf(),
            state,
            task,
        }
    }

    pub fn host(&self) -> String {
        format!("unix://{}", self.socket.display())
    }

    pub fn has_image(&self, image: &str) {
        self.state.lock().unwrap().images.insert(image.to_owned());
    }
}

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn read_req(s: &mut UnixStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split(' ');
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_owned()))
        .collect();
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    let (path, qs) = target.split_once('?').unwrap_or((&target, ""));
    // Strip a /v1.xx prefix.
    let path = if path.starts_with("/v1.") {
        path.splitn(3, '/')
            .nth(2)
            .map(|p| format!("/{p}"))
            .unwrap_or_default()
    } else {
        path.to_owned()
    };
    let query = qs
        .split('&')
        .filter(|x| !x.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (decode(k), decode(v))
        })
        .collect();
    Some(Req {
        method,
        path: decode(&path),
        query,
        headers,
        body,
    })
}

async fn respond(s: &mut UnixStream, code: u16, ctype: &str, body: &[u8]) {
    let reason = match code {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        304 => "Not Modified",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nApi-Version: 1.41\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes()).await;
    let _ = s.write_all(body).await;
    let _ = s.shutdown().await;
}

async fn json_resp(s: &mut UnixStream, code: u16, v: &Value) {
    respond(s, code, "application/json", v.to_string().as_bytes()).await;
}

async fn msg(s: &mut UnixStream, code: u16, m: &str) {
    json_resp(s, code, &json!({ "message": m })).await;
}

fn frame(stream: u8, text: &str) -> Vec<u8> {
    let mut out = vec![stream, 0, 0, 0];
    out.extend_from_slice(&u32::try_from(text.len()).unwrap().to_be_bytes());
    out.extend_from_slice(text.as_bytes());
    out
}

fn labels_match(labels: &Value, filters: &Value) -> bool {
    let Some(want) = filters.get("label").and_then(Value::as_array) else {
        return true;
    };
    want.iter()
        .filter_map(Value::as_str)
        .all(|f| match f.split_once('=') {
            Some((k, v)) => labels[k] == v,
            None => labels.get(f).is_some(),
        })
}

fn logs_for(c: &Container) -> Vec<(u8, String)> {
    let image = c.body["Image"].as_str().unwrap_or("");
    let mut out = vec![
        (1, format!("starting {image}\n")),
        (2, "a warning on stderr\n".to_owned()),
    ];
    if c.running || c.exit_code == 0 {
        out.push((1, "ready to accept connections\n".to_owned()));
    } else {
        out.push((2, "FATAL: data directory has wrong ownership\n".to_owned()));
    }
    out
}

fn inspect(c: &mut Container) -> Value {
    c.inspects += 1;
    let mut ports = serde_json::Map::new();
    for (k, hp) in &c.ports {
        ports.insert(k.clone(), json!([{"HostIp": "127.0.0.1", "HostPort": hp.to_string()}, {"HostIp": "::", "HostPort": hp.to_string()}]));
    }
    let mut state = json!({
        "Status": if c.running { "running" } else { "exited" },
        "Running": c.running,
        "ExitCode": c.exit_code,
        "StartedAt": "2026-12-16T10:00:00Z",
    });
    if c.body.get("Healthcheck").is_some() && c.running {
        // Healthy from the third look on.
        state["Health"] = json!({"Status": if c.inspects > 2 { "healthy" } else { "starting" }});
    }
    let net = c.body["HostConfig"]["NetworkMode"]
        .as_str()
        .unwrap_or("bridge")
        .to_owned();
    json!({
        "Id": c.id,
        "Name": format!("/{}", c.name),
        "RestartCount": 0,
        "Config": {
            "Image": c.body["Image"],
            "Labels": c.body["Labels"],
            "Env": c.body["Env"],
        },
        "State": state,
        "HostConfig": c.body["HostConfig"],
        "Mounts": [],
        "NetworkSettings": {"Ports": ports, "Networks": {net: {}}},
    })
}

async fn start_container(c: &mut Container) -> Result<(), String> {
    let image = c.body["Image"].as_str().unwrap_or("").to_owned();
    if image.contains("crash") {
        c.running = false;
        c.exit_code = 1;
        return Ok(());
    }
    let mut ports = BTreeMap::new();
    let mut listeners = Vec::new();
    if let Some(b) = c.body["HostConfig"]["PortBindings"].as_object() {
        for (k, v) in b {
            let want = v[0]["HostPort"].as_str().unwrap_or("");
            let addr = format!("127.0.0.1:{}", if want.is_empty() { "0" } else { want });
            let l = TcpListener::bind(&addr)
                .await
                .map_err(|_| format!("Bind for {addr} failed: port is already allocated"))?;
            ports.insert(k.clone(), l.local_addr().unwrap().port());
            listeners.push(tokio::spawn(async move {
                while let Ok((mut s, _)) = l.accept().await {
                    let _ = s.write_all(b"hello\n").await;
                }
            }));
        }
    }
    c.ports = ports;
    c.listeners = listeners;
    c.running = true;
    c.exit_code = 0;
    c.inspects = 0;
    Ok(())
}

fn stop_container(c: &mut Container) {
    for l in c.listeners.drain(..) {
        l.abort();
    }
    c.ports.clear();
    c.running = false;
    c.exit_code = 0;
}

fn find<'a>(st: &'a mut State, key: &str) -> Option<&'a mut Container> {
    let name = st
        .containers
        .values()
        .find(|c| c.name == key || c.id.starts_with(key))
        .map(|c| c.name.clone())?;
    st.containers.get_mut(&name)
}

#[allow(clippy::too_many_lines)]
async fn serve(mut s: UnixStream, st: Arc<Mutex<State>>) -> Option<()> {
    let r = read_req(&mut s).await?;
    st.lock()
        .unwrap()
        .requests
        .push(format!("{} {}", r.method, r.path));
    let seg: Vec<&str> = r.path.trim_start_matches('/').split('/').collect();
    let m = r.method.as_str();
    match (m, seg.as_slice()) {
        ("GET" | "HEAD", ["_ping"]) => respond(&mut s, 200, "text/plain", b"OK").await,
        ("GET", ["version"]) => {
            json_resp(
                &mut s,
                200,
                &json!({
                    "Version": "5.2.0", "ApiVersion": "1.41", "MinAPIVersion": "1.24",
                    "Os": "linux", "Arch": "amd64",
                    "Components": [{"Name": "Podman Engine", "Version": "5.2.0", "Details": {}}],
                }),
            )
            .await;
        }
        ("GET", ["info"]) => {
            let v = {
                let g = st.lock().unwrap();
                let running = g.containers.values().filter(|c| c.running).count();
                json!({
                    "Containers": g.containers.len(), "ContainersRunning": running,
                    "ContainersStopped": g.containers.len() - running, "Images": g.images.len(),
                    "NCPU": 4, "MemTotal": 8_589_934_592_u64, "Driver": "overlay",
                    "CgroupVersion": "2", "HttpProxy": "http://proxy.corp:3128",
                    "HttpsProxy": "http://proxy.corp:3128", "NoProxy": "localhost,127.0.0.1",
                })
            };
            json_resp(&mut s, 200, &v).await;
        }
        ("GET", ["containers", "json"]) => {
            let all = r.query.get("all").is_some_and(|v| v == "true" || v == "1");
            let f: Value = r
                .query
                .get("filters")
                .and_then(|f| serde_json::from_str(f).ok())
                .unwrap_or(Value::Null);
            let v: Vec<Value> = {
                let g = st.lock().unwrap();
                g.containers
                    .values()
                    .filter(|c| all || c.running)
                    .filter(|c| labels_match(&c.body["Labels"], &f))
                    .map(|c| {
                        let ports: Vec<Value> = c
                            .ports
                            .iter()
                            .map(|(k, p)| {
                                let (priv_, t) = k.split_once('/').unwrap();
                                json!({"IP": "127.0.0.1", "PrivatePort": priv_.parse::<u16>().unwrap(), "PublicPort": p, "Type": t})
                            })
                            .collect();
                        json!({
                            "Id": c.id, "Names": [format!("/{}", c.name)], "Image": c.body["Image"],
                            "Labels": c.body["Labels"], "State": if c.paused { "paused" } else if c.running { "running" } else { "exited" },
                            "Status": if c.running { "Up 1 second" } else { "Exited (0)" }, "Ports": ports,
                        })
                    })
                    .collect()
            };
            json_resp(&mut s, 200, &Value::Array(v)).await;
        }
        ("POST", ["containers", "create"]) => {
            let body: Value = serde_json::from_slice(&r.body).unwrap_or_default();
            let name = r.query.get("name").cloned().unwrap_or_default();
            let res = {
                let mut g = st.lock().unwrap();
                let image = body["Image"].as_str().unwrap_or("").to_owned();
                if !g.images.contains(&image) {
                    Err((404, format!("No such image: {image}")))
                } else if g.containers.contains_key(&name) {
                    Err((
                        409,
                        format!("Conflict. The container name \"/{name}\" is already in use"),
                    ))
                } else {
                    g.next += 1;
                    let id = format!("{:x}{:0>56}", g.next * 0x1234_5678_9abc, 0);
                    g.containers.insert(
                        name.clone(),
                        Container {
                            id: id.clone(),
                            name,
                            body,
                            ..Container::default()
                        },
                    );
                    Ok(id)
                }
            };
            match res {
                Ok(id) => json_resp(&mut s, 201, &json!({"Id": id, "Warnings": []})).await,
                Err((c, m)) => msg(&mut s, c, &m).await,
            }
        }
        ("POST", ["containers", name, "start"]) => {
            let found = {
                let mut g = st.lock().unwrap();
                match find(&mut g, name) {
                    Some(c) if c.running => Some(None),
                    Some(c) => Some(Some(std::mem::take(c))),
                    None => None,
                }
            };
            let Some(mut c) = found else {
                msg(&mut s, 404, "no such container").await;
                return Some(());
            };
            match c.as_mut() {
                None => respond(&mut s, 304, "text/plain", b"").await,
                Some(cont) => {
                    let r = start_container(cont).await;
                    let key = cont.name.clone();
                    st.lock().unwrap().containers.insert(key, c.take().unwrap());
                    match r {
                        Ok(()) => respond(&mut s, 204, "text/plain", b"").await,
                        Err(e) => msg(&mut s, 500, &e).await,
                    }
                }
            }
        }
        ("POST", ["containers", name, "stop"]) => {
            let code = {
                let mut g = st.lock().unwrap();
                match find(&mut g, name) {
                    Some(c) if c.running => {
                        stop_container(c);
                        204
                    }
                    Some(_) => 304,
                    None => 404,
                }
            };
            respond(&mut s, code, "text/plain", b"").await;
        }
        ("POST", ["containers", name, "restart"]) => {
            let c = {
                let mut g = st.lock().unwrap();
                find(&mut g, name).map(|c| {
                    stop_container(c);
                    std::mem::take(c)
                })
            };
            if let Some(mut c) = c {
                let _ = start_container(&mut c).await;
                st.lock().unwrap().containers.insert(c.name.clone(), c);
                respond(&mut s, 204, "text/plain", b"").await;
            } else {
                msg(&mut s, 404, "no such container").await;
            }
        }
        ("POST", ["containers", name, what @ ("pause" | "unpause" | "kill")]) => {
            let known = {
                let mut g = st.lock().unwrap();
                find(&mut g, name).map(|c| {
                    c.paused = *what == "pause";
                    if *what == "kill" {
                        stop_container(c);
                    }
                })
            };
            respond(
                &mut s,
                if known.is_some() { 204 } else { 404 },
                "text/plain",
                b"",
            )
            .await;
        }
        ("GET", ["images", .., "history"]) => {
            json_resp(&mut s, 200, &json!([{"Id": "a", "Created": 1, "CreatedBy": "RUN make", "Size": 12, "Tags": [], "Comment": ""}])).await;
        }
        ("DELETE", ["containers", name]) => {
            let force = r
                .query
                .get("force")
                .is_some_and(|v| v == "true" || v == "1");
            let code = {
                let mut g = st.lock().unwrap();
                match find(&mut g, name) {
                    Some(c) if c.running && !force => 409,
                    Some(c) => {
                        stop_container(c);
                        let n = c.name.clone();
                        g.containers.remove(&n);
                        204
                    }
                    None => 404,
                }
            };
            respond(&mut s, code, "text/plain", b"").await;
        }
        ("GET", ["containers", name, "json"]) => {
            let v = {
                let mut g = st.lock().unwrap();
                find(&mut g, name).map(inspect)
            };
            match v {
                Some(v) => json_resp(&mut s, 200, &v).await,
                None => msg(&mut s, 404, &format!("No such container: {name}")).await,
            }
        }
        ("GET", ["containers", name, "logs"]) => {
            let lines = {
                let mut g = st.lock().unwrap();
                find(&mut g, name).map(|c| logs_for(c))
            };
            let Some(lines) = lines else {
                msg(&mut s, 404, "no such container").await;
                return Some(());
            };
            let stamps = r.query.get("timestamps").is_some_and(|v| v == "true");
            let mut body = Vec::new();
            for (i, (stream, text)) in lines.into_iter().enumerate() {
                let text = if stamps {
                    format!("2026-12-16T10:00:0{i}.000000000Z {text}")
                } else {
                    text
                };
                body.extend(frame(stream, &text));
            }
            respond(
                &mut s,
                200,
                "application/vnd.docker.multiplexed-stream",
                &body,
            )
            .await;
        }
        ("GET", ["containers", name, "stats"]) => {
            let ok = {
                let mut g = st.lock().unwrap();
                find(&mut g, name).is_some()
            };
            if !ok {
                msg(&mut s, 404, "no such container").await;
                return Some(());
            }
            json_resp(&mut s, 200, &json!({
                "read": "2026-12-16T10:00:01Z", "preread": "2026-12-16T10:00:00Z",
                "cpu_stats": {"cpu_usage": {"total_usage": 3_000_000_000_u64}, "system_cpu_usage": 20_000_000_000_u64, "online_cpus": 4},
                "precpu_stats": {"cpu_usage": {"total_usage": 2_000_000_000_u64}, "system_cpu_usage": 10_000_000_000_u64, "online_cpus": 4},
                "memory_stats": {"usage": 150_000_000_u64, "limit": 536_870_912_u64, "stats": {"inactive_file": 50_000_000_u64}},
                "pids_stats": {"current": 7},
            }))
            .await;
        }
        ("POST", ["containers", name, "exec"]) => {
            let body: Value = serde_json::from_slice(&r.body).unwrap_or_default();
            let cmd: Vec<String> = body["Cmd"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect();
            let id = {
                let mut g = st.lock().unwrap();
                find(&mut g, name).map(|c| c.name.clone()).map(|cname| {
                    g.next += 1;
                    let id = format!("exec{}", g.next);
                    g.execs.insert(id.clone(), (cname, cmd, -1));
                    id
                })
            };
            match id {
                Some(id) => json_resp(&mut s, 201, &json!({"Id": id})).await,
                None => msg(&mut s, 404, "no such container").await,
            }
        }
        ("POST", ["exec", id, "start"]) => {
            let cmd = st.lock().unwrap().execs.get(*id).map(|e| e.1.clone());
            let Some(cmd) = cmd else {
                msg(&mut s, 404, "no such exec").await;
                return Some(());
            };
            let (code, out) = match cmd.first().map(String::as_str) {
                Some("false") => (1, frame(2, "boom\n")),
                Some("sleep") => {
                    // Never finishes on its own; the caller's timeout ends it.
                    (0, Vec::new())
                }
                _ => (0, frame(1, &format!("{}\n", cmd.join(" ")))),
            };
            if let Some(e) = st.lock().unwrap().execs.get_mut(*id) {
                e.2 = code;
            }
            let head = "HTTP/1.1 101 UPGRADED\r\nContent-Type: application/vnd.docker.multiplexed-stream\r\nConnection: Upgrade\r\nUpgrade: tcp\r\nApi-Version: 1.41\r\n\r\n";
            let _ = s.write_all(head.as_bytes()).await;
            let _ = s.write_all(&out).await;
            if cmd.first().map(String::as_str) == Some("sleep") {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            }
            let _ = s.shutdown().await;
        }
        ("GET", ["exec", id, "json"]) => {
            let e = st.lock().unwrap().execs.get(*id).cloned();
            match e {
                Some((_, _, code)) => {
                    json_resp(
                        &mut s,
                        200,
                        &json!({"ExitCode": code, "Running": false, "ID": id}),
                    )
                    .await;
                }
                None => msg(&mut s, 404, "no such exec").await,
            }
        }
        ("GET", ["images", "json"]) => {
            let v: Vec<Value> = st
                .lock()
                .unwrap()
                .images
                .iter()
                .enumerate()
                .map(|(i, n)| json!({"Id": format!("sha256:{:064x}", i + 1), "RepoTags": [n], "Size": 1000 * (i + 1), "Created": 1_700_000_000, "ParentId": "", "RepoDigests": [], "SharedSize": 0, "Labels": {}, "Containers": 0}))
                .collect();
            json_resp(&mut s, 200, &Value::Array(v)).await;
        }
        ("POST", ["images", "create"]) => {
            let image = r.query.get("fromImage").cloned().unwrap_or_default();
            let tag = r
                .query
                .get("tag")
                .cloned()
                .unwrap_or_else(|| "latest".to_owned());
            let auth = r.headers.get("x-registry-auth").cloned();
            let full = if tag.starts_with("sha256:") {
                format!("{image}@{tag}")
            } else {
                format!("{image}:{tag}")
            };
            let decoded = auth.as_deref().and_then(|a| {
                use base64::Engine as _;
                base64::engine::general_purpose::URL_SAFE
                    .decode(a)
                    .or_else(|_| base64::engine::general_purpose::STANDARD.decode(a))
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            });
            let mut body = String::new();
            let private = image.starts_with("registry.corp.example/");
            if private && decoded.as_ref().and_then(|d| d["password"].as_str()) != Some("s3cret") {
                body.push_str(&json!({"status": "Pulling from x"}).to_string());
                body.push('\n');
                body.push_str(&json!({"error": "unauthorized: authentication required", "errorDetail": {"message": "unauthorized: authentication required"}}).to_string());
                body.push('\n');
            } else if image.contains("unreachable") {
                let e = "Get \"https://registry-1.docker.io/v2/\": proxyconnect tcp: dial tcp 10.0.0.1:3128: i/o timeout";
                body.push_str(&json!({"error": e, "errorDetail": {"message": e}}).to_string());
                body.push('\n');
            } else {
                for (i, l) in ["a1b2c3", "d4e5f6"].iter().enumerate() {
                    body.push_str(&json!({"status": "Downloading", "id": l, "progressDetail": {"current": i, "total": 2}}).to_string());
                    body.push('\n');
                    body.push_str(&json!({"status": "Pull complete", "id": l}).to_string());
                    body.push('\n');
                }
                body.push_str(
                    &json!({"status": format!("Status: Downloaded newer image for {full}")})
                        .to_string(),
                );
                body.push('\n');
                st.lock().unwrap().images.insert(full);
            }
            if let Some(d) = decoded {
                st.lock().unwrap().pull_auth.push(d);
            }
            respond(&mut s, 200, "application/json", body.as_bytes()).await;
        }
        ("GET", ["images", rest @ ..]) if rest.last() == Some(&"json") => {
            let name = rest[..rest.len() - 1].join("/");
            let have = {
                let g = st.lock().unwrap();
                g.images.contains(&name) || g.images.contains(&format!("{name}:latest"))
            };
            if have {
                json_resp(&mut s, 200, &json!({
                    "Id": "sha256:1", "RepoTags": [name], "Os": "linux", "Architecture": "arm64",
                    "Config": {"ExposedPorts": {"5432/tcp": {}}, "Env": ["PG_PASSWORD=x"], "Entrypoint": ["run"], "Cmd": ["it"]},
                })).await;
            } else {
                msg(&mut s, 404, &format!("No such image: {name}")).await;
            }
        }
        ("GET", ["networks"]) => {
            let f: Value = r
                .query
                .get("filters")
                .and_then(|f| serde_json::from_str(f).ok())
                .unwrap_or(Value::Null);
            let want: Vec<String> = f["name"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect();
            let v: Vec<Value> = st
                .lock()
                .unwrap()
                .networks
                .iter()
                .filter(|(n, _)| want.is_empty() || want.iter().any(|w| n.contains(w.as_str())))
                .map(|(n, v)| json!({"Name": n, "Id": n, "Labels": v["Labels"]}))
                .collect();
            json_resp(&mut s, 200, &Value::Array(v)).await;
        }
        ("POST", ["networks", "create"]) => {
            let body: Value = serde_json::from_slice(&r.body).unwrap_or_default();
            let name = body["Name"].as_str().unwrap_or("").to_owned();
            st.lock().unwrap().networks.insert(name.clone(), body);
            json_resp(&mut s, 201, &json!({"Id": name, "Warning": ""})).await;
        }
        ("DELETE", ["networks", name]) => {
            let removed = st.lock().unwrap().networks.remove(*name).is_some();
            respond(&mut s, if removed { 204 } else { 404 }, "text/plain", b"").await;
        }
        ("POST", ["volumes", "create"]) => {
            let body: Value = serde_json::from_slice(&r.body).unwrap_or_default();
            let name = body["Name"].as_str().unwrap_or("").to_owned();
            st.lock().unwrap().volumes.insert(name.clone());
            json_resp(&mut s, 201, &json!({"Name": name, "Driver": "local", "Mountpoint": "/x", "Labels": body["Labels"], "Scope": "local", "Options": {}})).await;
        }
        ("GET", ["volumes"]) => {
            let v: Vec<Value> = st
                .lock()
                .unwrap()
                .volumes
                .iter()
                .map(|n| json!({"Name": n, "Driver": "local", "Mountpoint": "/x", "Labels": {}, "Scope": "local", "Options": {}}))
                .collect();
            json_resp(&mut s, 200, &json!({"Volumes": v, "Warnings": []})).await;
        }
        ("GET", ["system", "df"]) => {
            json_resp(
                &mut s,
                200,
                &json!({"BuildCacheUsage": {"TotalSize": 2048}}),
            )
            .await;
        }
        ("POST", ["build", "prune"]) => {
            json_resp(
                &mut s,
                200,
                &json!({"CachesDeleted": [], "SpaceReclaimed": 2048}),
            )
            .await;
        }
        ("POST", ["images", rest @ .., "tag"]) => {
            let _ = rest;
            let q = |k: &str| r.query.get(k).cloned().unwrap_or_default();
            let name = format!("{}:{}", q("repo"), q("tag"));
            st.lock().unwrap().images.insert(name);
            respond(&mut s, 201, "text/plain", b"").await;
        }
        ("DELETE", ["images", rest @ ..]) => {
            let name = rest.join("/");
            let had = st.lock().unwrap().images.remove(&name);
            if had {
                json_resp(&mut s, 200, &json!([{"Untagged": name}])).await;
            } else {
                msg(&mut s, 404, &format!("No such image: {name}")).await;
            }
        }
        ("DELETE", ["volumes", name]) => {
            let removed = st.lock().unwrap().volumes.remove(*name);
            respond(&mut s, if removed { 204 } else { 404 }, "text/plain", b"").await;
        }
        _ => {
            msg(
                &mut s,
                404,
                &format!("fake engine: no route {} {}", r.method, r.path),
            )
            .await
        }
    }
    Some(())
}
