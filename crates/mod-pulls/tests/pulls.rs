#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Pull requests through the kernel, against a server of our own on this
//! computer that answers as GitHub does.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use core_kernel::{Kernel, KernelConfig};
use core_secrets::{MemoryStore, SecretStore};
use core_settings::Paths;
use serde_json::{Value, json};

#[derive(Clone)]
struct Fake {
    base: String,
    asked: Arc<Mutex<Vec<String>>>,
}

fn pull(repo: &str, number: u64, title: &str) -> Value {
    json!({ "number": number, "title": title, "author": { "login": "bo" }, "state": "OPEN",
            "repository": { "nameWithOwner": repo }, "baseRefName": "main" })
}

fn reply(path: &str, token: &str, body: &str) -> (&'static str, String, Value) {
    let limits = "X-RateLimit-Limit: 5000\r\nX-RateLimit-Remaining: 4000\r\nX-RateLimit-Reset: 4000000000\r\n".to_owned();
    if token != "tok-ann" {
        return (
            "401 Unauthorized",
            String::new(),
            json!({ "message": "Bad credentials" }),
        );
    }
    let v = match path {
        "/api/user" => json!({ "login": "ann" }),
        "/api/repos/acme/pay" | "/api/repos/acme/stock" => {
            json!({ "permissions": { "push": true } })
        }
        "/api/graphql" if body.contains("$number") => {
            let n = serde_json::from_str::<Value>(body).unwrap()["variables"]["number"].clone();
            if n == 9 {
                json!({ "data": { "viewer": { "login": "ann" }, "repository": { "pullRequest": null } },
                        "errors": [{ "type": "NOT_FOUND", "message": "Could not resolve" }] })
            } else {
                json!({ "data": { "viewer": { "login": "ann" }, "repository": { "pullRequest": pull("acme/pay", 1, "Retry") } } })
            }
        }
        // Repositories are asked in the order of their names; stock is closed to this key.
        "/api/graphql" => json!({
            "data": {
                "viewer": { "login": "ann" },
                "r0": { "pullRequests": { "totalCount": 60, "nodes": [pull("acme/pay", 1, "Retry")] } },
                "r1": null,
                "asked": { "nodes": [pull("acme/pay", 1, "Retry"), pull("acme/pay", 77, "Old one"), pull("else/where", 3, "Not here")] },
                "own": { "nodes": [] }, "given": { "nodes": [] } },
            "errors": [{ "path": ["r1"], "message": "Resource not accessible" }] }),
        _ => return ("404 Not Found", limits, json!({ "message": "Not Found" })),
    };
    ("200 OK", limits, v)
}

fn serve() -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let mut words = line.split_whitespace();
            let (method, path) = (
                words.next().unwrap_or("").to_owned(),
                words.next().unwrap_or("").to_owned(),
            );
            let (mut auth, mut len) = (String::new(), 0_usize);
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                match k.to_ascii_lowercase().as_str() {
                    "authorization" => auth = v.trim().to_owned(),
                    "content-length" => len = v.trim().parse().unwrap(),
                    _ => {}
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let token = auth.strip_prefix("Bearer ").unwrap_or("").to_owned();
            log.lock().unwrap().push(format!("{method} {path} {token}"));
            let (status, headers, body) = reply(&path, &token, &String::from_utf8_lossy(&body));
            let body = body.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
                body.len()
            );
        }
    });
    Fake { base, asked }
}

/// Limits are counted for the whole program by key id, and every bench has the
/// same ids: one at a time.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Bench {
    _alone: tokio::sync::MutexGuard<'static, ()>,
    k: Kernel,
    secrets: Arc<MemoryStore>,
    fake: Fake,
    tmp: tempfile::TempDir,
}

impl Bench {
    async fn new() -> Self {
        let alone = ALONE.lock().await;
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemoryStore::default());
        let mut c = KernelConfig::new(Paths::under(tmp.path().join("home")));
        c.secrets = secrets.clone();
        c.api_enabled = false;
        c.snapshot_every = 0;
        for (m, p) in [
            mod_workspaces::WorkspacesModule::bundle(),
            mod_git::GitModule::bundle(),
            mod_access::AccessModule::bundle(),
        ] {
            c.modules.push(m);
            c.projectors.extend(p);
        }
        c.modules.push(mod_pulls::PullsModule::bundle());
        Self {
            _alone: alone,
            k: Kernel::start(c).await.unwrap(),
            secrets,
            fake: serve(),
            tmp,
        }
    }

    async fn ask(&self, cmd: &str, p: Value) -> Result<Value, String> {
        self.k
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

    async fn sign_in(&self, token: &str) -> Value {
        self.call(
            "access.key.add",
            json!({ "kind": "token", "server": "127.0.0.1", "api": self.api(), "token": token }),
        )
        .await
    }

    fn api(&self) -> String {
        format!("{}/api", self.fake.base)
    }

    fn url(&self, repo: &str) -> String {
        format!("{}/{repo}.git", self.fake.base)
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn repo(b: &Bench, name: &str) -> String {
    let dir = b.tmp.path().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(
        &dir,
        &["remote", "add", "origin", &b.url(&format!("acme/{name}"))],
    );
    dir.to_string_lossy().into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_what_waits_for_me_and_keeps_it() {
    let b = Bench::new().await;
    let roots = [repo(&b, "pay"), repo(&b, "stock")];
    let none = b.call("pulls.list", json!({ "roots": roots })).await;
    assert_eq!(none["repos"][0]["problem"]["kind"], "sign_in");
    b.sign_in("tok-ann").await;
    let l = b.call("pulls.list", json!({ "roots": roots })).await;
    let pay = &l["repos"][0];
    assert_eq!(
        (&pay["repo"], &pay["total"]),
        (&json!("acme/pay"), &json!(60))
    );
    // The second came from the search: it is beyond the newest ones.
    let rows: Vec<_> = pay["pulls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["number"].as_u64().unwrap(), p["asked"].as_bool().unwrap()))
        .collect();
    assert_eq!(rows, [(1, true), (77, true)]);
    assert_eq!(l["repos"][1]["problem"]["kind"], "refused");
    assert!(!l.to_string().contains("tok-ann"));

    // What was read stays without asking anybody, and when the key ends.
    let n = b.fake.asked.lock().unwrap().len();
    let kept = b
        .call("pulls.list", json!({ "roots": roots, "kept": true }))
        .await;
    assert_eq!(kept["repos"][0]["pulls"], pay["pulls"]);
    assert_eq!(b.fake.asked.lock().unwrap().len(), n);
    b.secrets
        .set("catalog/127-0-0-1", &core_secrets::Secret::new("old"))
        .unwrap();
    let ended = b.call("pulls.list", json!({ "roots": roots })).await;
    assert_eq!(ended["repos"][0]["problem"]["kind"], "renew");
    assert_eq!(ended["repos"][0]["pulls"], pay["pulls"]);
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn one_is_read_or_said_to_be_missing() {
    let b = Bench::new().await;
    let root = repo(&b, "pay");
    b.sign_in("tok-ann").await;
    let one = b
        .call("pulls.get", json!({ "root": root, "number": 1 }))
        .await;
    assert_eq!(
        (&one["pull"]["title"], &one["me"]),
        (&json!("Retry"), &json!("ann"))
    );
    let gone = b
        .call("pulls.get", json!({ "root": root, "number": 9 }))
        .await;
    assert!(gone["problem"]["message"].is_string(), "{gone}");
    b.secrets
        .set("catalog/127-0-0-1", &core_secrets::Secret::new("old"))
        .unwrap();
    let kept = b
        .call("pulls.get", json!({ "root": root, "number": 1 }))
        .await;
    assert_eq!(
        (&kept["pull"]["title"], &kept["problem"]["kind"]),
        (&json!("Retry"), &json!("renew"))
    );
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_files_come_through_git_alone() {
    let b = Bench::new().await;
    let far = b.tmp.path().join("far");
    std::fs::create_dir_all(&far).unwrap();
    git(&far, &["init", "-q", "-b", "main"]);
    std::fs::write(far.join("a"), "1\n").unwrap();
    git(&far, &["add", "."]);
    git(&far, &["commit", "-qm", "one"]);
    let from = git(&far, &["rev-parse", "HEAD"]);
    git(&far, &["checkout", "-qb", "work"]);
    std::fs::write(far.join("a"), "2\n").unwrap();
    git(&far, &["commit", "-qam", "two"]);
    let head = git(&far, &["rev-parse", "HEAD"]);
    git(&far, &["update-ref", "refs/pull/5/head", &head]);
    git(&far, &["checkout", "-q", "main"]);
    // Merged since: only the place it started from still shows the change.
    git(&far, &["merge", "-q", "--ff-only", "work"]);
    let near = b.tmp.path().join("near");
    git(
        b.tmp.path(),
        &["clone", "-q", "--single-branch", "far", "near"],
    );
    let root = near.to_string_lossy();
    let r = b
        .call(
            "git.fetch.pull",
            json!({ "root": root, "number": 5, "base": "main", "base_sha": from }),
        )
        .await;
    assert_eq!((&r["head"], &r["from"]), (&json!(head), &json!(from)));
    let d = b
        .call(
            "git.diff",
            json!({ "root": root, "from": r["from"], "to": r["head"] }),
        )
        .await;
    assert_eq!(d["files"][0]["path"], "a");
    let merged = b
        .call("git.fetch.pull", json!({ "root": root, "number": 5 }))
        .await;
    assert_eq!(
        (&merged["base"], &merged["from"]),
        (&json!("main"), &json!(head))
    );
    // Without a network, what was fetched is still there; another one is not.
    std::fs::rename(&far, b.tmp.path().join("away")).unwrap();
    let kept = json!({ "root": root, "number": 5, "kept": true });
    assert_eq!(b.call("git.fetch.pull", kept).await["head"], json!(head));
    let other = json!({ "root": root, "number": 6, "kept": true });
    let e = b.ask("git.fetch.pull", other).await.unwrap_err();
    assert!(e.contains("not fetched"), "{e}");
    // Looking made no branch, and the history of all branches does not show it.
    assert_eq!(git(&near, &["branch", "--list"]), "* main");
    b.k.shutdown().await.unwrap();
}
