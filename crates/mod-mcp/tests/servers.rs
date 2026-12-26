#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Through the kernel: servers over pipes, over HTTP in all three ways and
//! behind a sign-in, all made up here.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::{MemoryStore, SecretStore as _};
use core_settings::Paths;
use serde_json::{Value, json};

const SERVER: &str = env!("CARGO_BIN_EXE_mcp-test-server");

struct Trial {
    dir: tempfile::TempDir,
    kernel: Kernel,
    secrets: Arc<MemoryStore>,
}

impl Trial {
    async fn start(policy: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("home/settings");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(settings.join("policy.toml"), policy).unwrap();
        let mut c = KernelConfig::new(Paths::under(dir.path().join("home")));
        let secrets = Arc::new(MemoryStore::default());
        c.secrets = secrets.clone();
        c.api_enabled = false;
        c.snapshot_every = 0;
        let (module, projectors) = mod_mcp::McpModule::bundle();
        c.modules = vec![module];
        c.projectors = projectors;
        let kernel = Kernel::start(c).await.unwrap();
        Self {
            dir,
            kernel,
            secrets,
        }
    }
    async fn ask(&self, cmd: &str, p: Value) -> Result<Value, String> {
        self.kernel
            .handle()
            .plugins()
            .invoke(cmd, p)
            .await
            .map_err(|e| e.to_string())
    }
    async fn call(&self, cmd: &str, p: Value) -> Value {
        self.ask(cmd, p)
            .await
            .unwrap_or_else(|e| panic!("{cmd}: {e}"))
    }
    async fn save(&self, server: Value) -> Value {
        self.call("mcp.save", json!({ "server": server })).await
    }
    /// As the bridge of an agent asks.
    async fn agent(&self, server: &str, method: &str, params: Value) -> Value {
        self.call("mcp.forward", json!({ "server": server, "session": "c1", "agent": "claude", "method": method, "params": params })).await
    }
    async fn echo(&self, server: &str) -> String {
        let v = self
            .agent(
                server,
                "tools/call",
                json!({ "name": "echo", "arguments": { "say": "hi" } }),
            )
            .await;
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{v}"))
            .to_owned()
    }
    async fn one(&self, name: &str) -> Value {
        let l = self.call("mcp.list", json!({})).await;
        l["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["server"]["name"] == name)
            .unwrap()
            .clone()
    }
    async fn until(&self, name: &str, is: &str) -> Value {
        for _ in 0..100 {
            let v = self.one(name).await;
            if v["is"] == is {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{name} is never {is}: {}", self.one(name).await)
    }
    fn on_disk(&self) -> String {
        fn all(dir: &Path, out: &mut String) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                // What a program prints is in the log of processes, as it is.
                if e.file_name() == "logs" {
                    continue;
                }
                if e.path().is_dir() {
                    all(&e.path(), out);
                } else {
                    out.push_str(&String::from_utf8_lossy(
                        &std::fs::read(e.path()).unwrap_or_default(),
                    ));
                }
            }
        }
        let mut out = String::new();
        all(&self.dir.path().join("home"), &mut out);
        out
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn programs_old_and_new_serve_all_agents_with_one_process() {
    let t = Trial::start("").await;
    for era in ["old", "new"] {
        t.save(json!({ "name": era, "command": SERVER, "args": [era, "--token", "made-up-argument"], "env": { "MADE_UP": "made-up-value" } })).await;
        // Nothing runs before somebody needs it.
        assert_eq!(t.one(era).await["is"], "off");
        let v = t.agent(era, "initialize", json!({})).await;
        assert_eq!(v["result"]["capabilities"], json!({ "tools": {} }), "{v}");
        assert_eq!(v["result"]["serverInfo"]["name"], format!("{era} one"));
        let v = t.agent(era, "tools/list", json!({})).await;
        assert_eq!(v["result"]["tools"].as_array().unwrap().len(), 3);
        let (a, b) = (t.echo(era).await, t.echo(era).await);
        assert!(a.starts_with("hi --token "), "{a}");
        assert_eq!(a, b, "it is one process");
        let seen = t.one(era).await;
        assert_eq!(seen["is"], "on");
        assert_eq!(seen["links"][0], json!({ "chat": "c1", "agent": "claude" }));
        assert_eq!(seen["calls"]["n"], 2);
        assert_eq!(seen["server"]["args"][2], "${SECRET_1}");
    }
    assert_eq!(
        t.agent("old", "initialize", json!({})).await["result"]["instructions"],
        "Be kind."
    );

    // One that ends says why, without the secrets, and begins again.
    let v = t
        .agent("new", "tools/call", json!({ "name": "boom" }))
        .await;
    let why = v["result"]["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("it broke over •••"), "{why}");
    assert_eq!(t.one("new").await["is"], "failed");
    assert!(t.echo("new").await.starts_with("hi"));
    t.agent("new", "tools/call", json!({ "name": "bad" })).await;
    let h = t.call("mcp.history", json!({ "server": "new" })).await;
    let whats: Vec<(&str, bool)> = h["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["what"].as_str().unwrap(), c["failed"] == 1))
        .collect();
    assert_eq!(
        whats,
        [
            ("bad", true),
            ("echo", false),
            ("boom", true),
            ("echo", false),
            ("echo", false)
        ]
    );
    let log = t.call("mcp.log", json!({ "name": "new" })).await;
    assert!(log.to_string().contains("started with •••"), "{log}");
    let disk = t.on_disk();
    assert!(!disk.contains("made-up-value") && !disk.contains("made-up-argument"));

    // A tool that is switched off is neither told nor called.
    t.call("mcp.set", json!({ "name": "new", "without": ["echo"] }))
        .await;
    assert!(
        !t.agent("new", "tools/list", json!({}))
            .await
            .to_string()
            .contains("echo")
    );
    assert!(
        t.agent("new", "tools/call", json!({ "name": "echo" }))
            .await["error"]
            .is_object()
    );
    t.call("mcp.left", json!({ "server": "new", "session": "c1" }))
        .await;
    assert_eq!(t.one("new").await["links"], json!([]));
    t.call("mcp.remove", json!({ "name": "new" })).await;
    assert!(t.secrets.get("mcp/new").unwrap().is_none());
    assert!(t.ask("mcp.tools", json!({ "name": "new" })).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_for_each_session_and_a_new_name() {
    let t = Trial::start("").await;
    t.save(json!({ "name": "own", "command": SERVER, "args": ["new"], "each": true, "env": { "MADE_UP": "x-value" } })).await;
    let a = t.echo("own").await;
    let p = json!({ "server": "own", "session": "c2", "agent": "copilot", "method": "tools/call", "params": { "name": "echo", "arguments": { "say": "hi" } } });
    let b = t.call("mcp.forward", p).await;
    assert_ne!(json!(a), b["result"]["content"][0]["text"]);
    assert_eq!(t.one("own").await["runs"].as_array().unwrap().len(), 2);
    // The form sends no value that was not changed.
    let v = t.call("mcp.save", json!({ "was": "own", "server": { "name": "mine", "type": "stdio", "command": SERVER, "args": ["new"], "env": { "MADE_UP": null } } })).await;
    assert_eq!(v["server"]["name"], "mine");
    assert!(t.secrets.get("mcp/own").unwrap().is_none());
    assert!(
        t.secrets
            .get("mcp/mine")
            .unwrap()
            .unwrap()
            .expose()
            .contains("x-value")
    );
    assert!(t.echo("mine").await.starts_with("hi"));
    assert_eq!(
        t.call("mcp.history", json!({ "server": "mine" })).await["calls"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(
        t.ask(
            "mcp.save",
            json!({ "server": { "name": "MINE", "command": "x" } })
        )
        .await
        .unwrap_err()
        .contains("already")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn one_is_tried_before_it_is_kept() {
    let t = Trial::start("[settings.mcp]\ndenied = [\"bad*\"]\n").await;
    let one = |name: &str, args: Value| json!({ "server": { "name": name, "command": SERVER, "args": args, "env": { "MADE_UP": "made-up-value" } } });
    for era in ["old", "new"] {
        let v = t.call("mcp.try", one(era, json!([era]))).await;
        assert_eq!(v["is"], "on", "{v}");
        assert_eq!(v["told"]["tools"], 3);
        assert_eq!(v["names"][0], "echo");
    }
    let nothing = json!({ "name": "none", "command": "/no/such/program" });
    let v = t.call("mcp.try", json!({ "server": nothing })).await;
    assert_eq!(v["is"], "failed");
    assert!(
        v["why"].as_str().unwrap().contains("there is no program"),
        "{v}"
    );
    assert!(
        t.ask("mcp.try", one("bad", json!(["new"])))
            .await
            .unwrap_err()
            .contains("refused")
    );
    // Nothing of it stays: no server, no value, no process.
    assert_eq!(t.call("mcp.list", json!({})).await["servers"], json!([]));
    assert!(t.secrets.get("mcp/new").unwrap().is_none());
    assert!(!t.on_disk().contains("made-up-value"));

    // One that is changed is tried with the value that is kept, and what runs goes on.
    t.save(one("kept", json!(["new"]))["server"].clone()).await;
    let before = t.echo("kept").await;
    let again = json!({ "was": "kept", "server": { "name": "other", "command": SERVER, "args": ["new"], "env": { "MADE_UP": null } } });
    assert_eq!(t.call("mcp.try", again).await["is"], "on");
    assert_eq!(t.echo("kept").await, before);
    assert_eq!(t.one("kept").await["server"]["name"], "kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organisation_decides() {
    let line = SERVER.replace('\\', "\\\\");
    let t = Trial::start(&format!(
        "locked = [\"mcp.allowed\"]\n[settings.mcp]\nallowed = [\"https://*.corp.example/*\", \"{line} new\"]\ndenied = [\"bad*\"]\n[settings.mcp.servers.given]\ncommand = \"{line}\"\nargs = [\"new\"]\nenv = {{ MADE_UP = \"y\" }}\n"
    ))
    .await;
    let e = t
        .ask(
            "mcp.save",
            json!({ "server": { "name": "x", "url": "https://mcp.other.example/" } }),
        )
        .await
        .unwrap_err();
    assert!(e.contains("not among those allowed"), "{e}");
    assert!(
        t.ask(
            "mcp.save",
            json!({ "server": { "name": "badly", "url": "https://a.corp.example/" } })
        )
        .await
        .unwrap_err()
        .contains("refused")
    );
    t.save(json!({ "name": "ok", "url": "https://a.corp.example/mcp", "agents": ["copilot"] }))
        .await;
    let names = |v: Value| v["servers"].clone();
    assert_eq!(
        names(t.call("mcp.handed", json!({ "agent": "claude" })).await),
        json!(["given"])
    );
    assert_eq!(
        names(t.call("mcp.handed", json!({ "agent": "copilot" })).await),
        json!(["given", "ok"])
    );
    assert!(t.echo("given").await.starts_with("hi"));
    assert!(
        t.ask("mcp.remove", json!({ "name": "given" }))
            .await
            .unwrap_err()
            .contains("settings")
    );
    t.kernel
        .handle()
        .settings()
        .write()
        .unwrap()
        .set_user("mcp.enabled", json!(false))
        .unwrap();
    assert_eq!(
        names(t.call("mcp.handed", json!({ "agent": "copilot" })).await),
        json!([])
    );
    assert!(t.agent("given", "tools/list", json!({})).await["error"].is_object());
}

// ------------------------------------------------------------------- HTTP

#[derive(Debug, Clone)]
struct Asked {
    method: String,
    path: String,
    heads: BTreeMap<String, String>,
    body: String,
}

struct Site {
    url: String,
    asked: Arc<Mutex<Vec<Asked>>>,
}

fn reply(s: &mut TcpStream, status: &str, more: &str, body: &str) {
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{more}\r\n{body}",
        body.len()
    );
}

const JSON: &str = "Content-Type: application/json\r\n";

/// A web server that lets `with` answer.
fn site(with: impl Fn(&Asked, &mut TcpStream, &str) + Send + Sync + 'static) -> Site {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<Asked>>> = Arc::default();
    let (all, base, with) = (Arc::clone(&asked), url.clone(), Arc::new(with));
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let (all, base, with) = (Arc::clone(&all), base.clone(), Arc::clone(&with));
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let mut w = line.split(' ');
                let (method, path) = (w.next().unwrap().to_owned(), w.next().unwrap().to_owned());
                let mut heads = BTreeMap::new();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    let Some((k, v)) = h.trim().split_once(':') else {
                        break;
                    };
                    heads.insert(k.to_ascii_lowercase(), v.trim().to_owned());
                }
                let n = heads
                    .get("content-length")
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
                let mut body = vec![0; n];
                r.read_exact(&mut body).unwrap();
                let a = Asked {
                    method,
                    path,
                    heads,
                    body: String::from_utf8(body).unwrap(),
                };
                all.lock().unwrap().push(a.clone());
                with(&a, &mut s, &base);
            });
        }
    });
    Site { url, asked }
}

/// What a made-up server answers to a message.
fn answers(m: &Value) -> Value {
    let result = match m["method"].as_str().unwrap() {
        "initialize" => {
            json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} }, "serverInfo": { "name": "web", "version": "1" } })
        }
        "server/discover" => {
            json!({ "supportedVersions": ["2026-07-28"], "capabilities": { "tools": {} }, "resultType": "complete" })
        }
        "tools/list" => {
            json!({ "tools": [{ "name": "echo", "inputSchema": { "type": "object", "properties": { "say": { "type": "string", "x-mcp-header": "Say" } } } }] })
        }
        "tools/call" => {
            json!({ "resultType": "complete", "content": [{ "type": "text", "text": m["params"]["arguments"]["say"] }] })
        }
        _ => {
            return json!({ "jsonrpc": "2.0", "id": m["id"], "error": { "code": -32601, "message": "unknown" } });
        }
    };
    json!({ "jsonrpc": "2.0", "id": m["id"], "result": result })
}

fn head<'a>(a: &'a Asked, k: &str) -> &'a str {
    a.heads.get(k).map_or("", String::as_str)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_way_of_today_over_http() {
    let s = site(|a, s, _| {
        let m: Value = serde_json::from_str(&a.body).unwrap();
        reply(s, "200 OK", JSON, &answers(&m).to_string());
    });
    let t = Trial::start("").await;
    t.save(json!({ "name": "web", "url": format!("{}/mcp", s.url), "headers": { "Authorization": "Bearer made-up-value" } })).await;
    assert_eq!(t.echo("web").await, "hi");
    let asked = s.asked.lock().unwrap().clone();
    assert!(asked.iter().all(|a| !a.body.contains("\"initialize\"")));
    let last = asked.last().unwrap();
    assert_eq!(head(last, "authorization"), "Bearer made-up-value");
    assert_eq!(head(last, "mcp-protocol-version"), "2026-07-28");
    assert_eq!(
        (
            head(last, "mcp-method"),
            head(last, "mcp-name"),
            head(last, "mcp-param-say")
        ),
        ("tools/call", "echo", "hi")
    );
    assert!(!t.on_disk().contains("made-up-value"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_is_lost_is_begun_again() {
    let live = Arc::new(Mutex::new(0_u32));
    let now = Arc::clone(&live);
    let s = site(move |a, s, _| {
        if a.method == "DELETE" {
            return reply(s, "200 OK", "", "");
        }
        let m: Value = serde_json::from_str(&a.body).unwrap();
        let name = |n: u32| format!("s{n}");
        if m["method"] == "initialize" {
            let mut n = now.lock().unwrap();
            *n += 1;
            return reply(
                s,
                "200 OK",
                &format!("{JSON}Mcp-Session-Id: {}\r\n", name(*n)),
                &answers(&m).to_string(),
            );
        }
        if m["method"] == "server/discover" {
            return reply(
                s,
                "400 Bad Request",
                JSON,
                r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32000,"message":"no session"}}"#,
            );
        }
        if head(a, "mcp-session-id") != name(*now.lock().unwrap()) {
            return reply(s, "404 Not Found", "", "");
        }
        assert_eq!(head(a, "mcp-protocol-version"), "2025-06-18");
        if m.get("id").is_none() {
            return reply(s, "202 Accepted", "", "");
        }
        // As a stream, with something else before the answer.
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": {} });
        let text = format!(
            "event: message\ndata: {note}\n\nevent: message\ndata: {}\n\n",
            answers(&m)
        );
        reply(s, "200 OK", "Content-Type: text/event-stream\r\n", &text);
    });
    let t = Trial::start("").await;
    t.save(json!({ "name": "web", "type": "http", "url": format!("{}/mcp", s.url) }))
        .await;
    assert_eq!(t.echo("web").await, "hi");
    *live.lock().unwrap() += 10;
    // The number moved on: the first answer is 404, the next begins anew.
    assert_eq!(t.echo("web").await, "hi");
    t.call("mcp.close", json!({ "name": "web" })).await;
    assert_eq!(t.one("web").await["is"], "off");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_older_way_with_a_stream_of_events() {
    for kind in ["sse", "http"] {
        let line: Arc<Mutex<Option<mpsc::Sender<String>>>> = Arc::default();
        let s = site(move |a, s, _| {
            if a.method == "GET" {
                let (send, got) = mpsc::channel::<String>();
                *line.lock().unwrap() = Some(send);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nevent: endpoint\ndata: /messages?s=1\n\n"
                );
                for m in got {
                    if write!(s, "event: message\ndata: {m}\n\n").is_err() {
                        return;
                    }
                }
                return;
            }
            if a.path != "/messages?s=1" {
                return reply(s, "405 Method Not Allowed", "", "");
            }
            let m: Value = serde_json::from_str(&a.body).unwrap();
            if m.get("id").is_some() {
                line.lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .send(answers(&m).to_string())
                    .unwrap();
            }
            reply(s, "202 Accepted", "", "Accepted");
        });
        let t = Trial::start("").await;
        t.save(json!({ "name": "web", "type": kind, "url": format!("{}/sse", s.url) }))
            .await;
        assert_eq!(t.echo("web").await, "hi", "{kind}");
        assert_eq!(t.one("web").await["runs"][0]["events"], true);
        let e = t
            .agent("web", "resources/read", json!({ "uri": "x://y" }))
            .await;
        assert_eq!(e["error"]["code"], -32601);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_signs_in_and_stays_signed_in() {
    // The token that counts; an older one is refused.
    let good = Arc::new(Mutex::new(1_u32));
    let now = Arc::clone(&good);
    let s = site(move |a, s, base| {
        let path = a.path.split('?').next().unwrap();
        match path {
            "/.well-known/oauth-protected-resource/mcp" => reply(s, "200 OK", JSON, &json!({
                "resource": format!("{base}/mcp"), "authorization_servers": [base], "scopes_supported": ["read"] }).to_string()),
            "/.well-known/oauth-authorization-server" => reply(s, "200 OK", JSON, &json!({
                "issuer": base, "authorization_endpoint": format!("{base}/authorize"), "token_endpoint": format!("{base}/token"),
                "registration_endpoint": format!("{base}/register"), "code_challenge_methods_supported": ["S256"] }).to_string()),
            "/register" => reply(s, "201 Created", JSON, r#"{"client_id":"made-up-client"}"#),
            "/token" => {
                assert!(a.body.contains("client_id=made-up-client") && a.body.contains("resource="));
                assert!(a.body.contains("code=made-up-code&") && a.body.contains("code_verifier=") || a.body.contains("refresh_token=made-up-refresh"));
                let n = *now.lock().unwrap();
                reply(s, "200 OK", JSON, &json!({ "access_token": format!("made-up-token-{n}"), "token_type": "Bearer", "refresh_token": "made-up-refresh", "expires_in": 3600 }).to_string());
            }
            "/mcp" => {
                if head(a, "authorization") != format!("Bearer made-up-token-{}", now.lock().unwrap()) {
                    let to = format!("WWW-Authenticate: Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource/mcp\"\r\n");
                    return reply(s, "401 Unauthorized", &to, "");
                }
                let m: Value = serde_json::from_str(&a.body).unwrap();
                reply(s, "200 OK", JSON, &answers(&m).to_string());
            }
            _ => reply(s, "404 Not Found", "", ""),
        }
    });
    let t = Trial::start("").await;
    let web = json!({ "server": { "name": "web", "url": format!("{}/mcp", s.url) } });
    assert_eq!(t.call("mcp.try", web).await["is"], "sign_in");
    t.save(json!({ "name": "web", "url": format!("{}/mcp", s.url) }))
        .await;
    let v = t
        .agent("web", "tools/call", json!({ "name": "echo" }))
        .await;
    assert!(
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("sign in"),
        "{v}"
    );
    assert_eq!(t.one("web").await["is"], "sign_in");

    let v = t.call("mcp.sign_in", json!({ "name": "web" })).await;
    let url = v["url"].as_str().unwrap();
    assert!(
        url.starts_with(&format!(
            "{}/authorize?response_type=code&client_id=made-up-client",
            s.url
        )),
        "{url}"
    );
    let part = |k: &str| {
        url.split(['?', '&'])
            .find_map(|p| p.strip_prefix(&format!("{k}=")))
            .unwrap()
            .to_owned()
    };
    assert_eq!(part("scope"), "read");
    let back = part("redirect_uri").replace("%3A", ":").replace("%2F", "/");
    let browser = |query: String| {
        let host = back
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap()
            .to_owned();
        let mut c = TcpStream::connect(host).unwrap();
        write!(c, "GET /callback?{query} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut text = String::new();
        c.read_to_string(&mut text).unwrap();
        text
    };
    // An answer that nobody asked for ends nothing.
    assert!(browser("code=evil&state=no".to_owned()).contains("400"));
    assert!(browser(format!("code=made-up-code&state={}", part("state"))).contains("signed in"));
    t.until("web", "on").await;
    assert_eq!(t.echo("web").await, "hi");
    assert_eq!(t.one("web").await["signed_in"], true);
    // It is over early: a new one is got without the person.
    *good.lock().unwrap() = 2;
    assert_eq!(t.echo("web").await, "hi");
    assert!(!t.on_disk().contains("made-up-token") && !t.on_disk().contains("made-up-refresh"));
    t.call("mcp.sign_out", json!({ "name": "web" })).await;
    assert_eq!(t.one("web").await["signed_in"], false);
}
