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
    desk: Arc<Mutex<Desk>>,
}

/// Reviews as the server keeps them.
#[derive(Default)]
struct Desk {
    /// Each with `id`, `state`, `threads`, `replies`, `body`.
    reviews: Vec<Value>,
    resolved: bool,
    head: String,
    own: bool,
    /// The question with this word is carried out, and its answer lost.
    lose: Option<&'static str>,
    /// The question with this word is refused.
    refuse: Option<&'static str>,
}

/// What a review asks of the server; `None` for any other question.
fn at_desk(d: &mut Desk, body: &str) -> Option<Value> {
    let q: Value = serde_json::from_str(body).unwrap();
    let text = q["query"].as_str().unwrap();
    let v = &q["variables"];
    let input = &v["input"];
    if let Some(w) = d.refuse
        && text.contains(w)
    {
        return Some(
            json!({ "data": { "x": null }, "errors": [{ "type": "FORBIDDEN", "message": "Not this one" }] }),
        );
    }
    let find = |d: &Desk, id: &Value| d.reviews.iter().position(|r| r["id"] == *id);
    let missing = json!({ "data": { "x": null }, "errors": [{ "type": "NOT_FOUND", "message": "Could not resolve" }] });
    let data = if text.contains("reviewThreads(") {
        let second = v["after"] == "c1";
        let thread = |id: &str, more: Value| {
            let mut t = json!({ "id": id, "isResolved": d.resolved, "isOutdated": false, "path": "a", "line": 2,
                "startLine": null, "diffSide": "RIGHT", "viewerCanReply": true, "viewerCanResolve": true,
                "comments": { "totalCount": 2, "nodes": [
                    { "body": "Why?", "author": { "login": "bo" }, "state": "SUBMITTED", "originalCommit": { "oid": "old1" } },
                    { "body": "not said yet", "author": { "login": "ann" }, "state": "PENDING" } ] } });
            t.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            t
        };
        let nodes = if second {
            json!([thread(
                "t2",
                json!({ "isOutdated": true, "line": null, "originalLine": 7, "originalStartLine": 5 })
            )])
        } else {
            json!([thread("t1", json!({}))])
        };
        json!({ "viewer": { "login": "ann" }, "repository": { "pullRequest": { "state": "OPEN", "headRefOid": d.head,
            "viewerDidAuthor": d.own,
            "reviewThreads": { "pageInfo": { "hasNextPage": !second, "endCursor": if second { "c2" } else { "c1" } }, "nodes": nodes } } } })
    } else if text.contains("states: PENDING") {
        let open: Vec<Value> = d.reviews.iter().filter(|r| r["state"] == "PENDING").map(|r| {
            json!({ "id": r["id"], "url": "https://web/pending", "comments": { "nodes": r["threads"] } })
        }).collect();
        json!({ "repository": { "pullRequest": { "id": "PR", "state": "OPEN", "reviews": { "nodes": open } } } })
    } else if text.contains("node(id") {
        let Some(i) = find(d, &v["id"]) else {
            return Some(missing);
        };
        json!({ "node": { "state": d.reviews[i]["state"], "url": "https://web/review" } })
    } else if text.contains("addPullRequestReview(") {
        let id = format!("R{}", d.reviews.len() + 1);
        let threads = input["threads"].clone();
        d.reviews.push(json!({ "id": id, "state": "PENDING", "commit": input["commitOID"], "threads": threads, "replies": [] }));
        json!({ "addPullRequestReview": { "pullRequestReview": { "id": id } } })
    } else if text.contains("addPullRequestReviewThreadReply(") {
        let i = find(d, &input["pullRequestReviewId"]).unwrap();
        d.reviews[i]["replies"]
            .as_array_mut()
            .unwrap()
            .push(input["body"].clone());
        json!({ "addPullRequestReviewThreadReply": { "comment": { "id": "C" } } })
    } else if text.contains("submitPullRequestReview(") {
        let i = find(d, &input["pullRequestReviewId"]).unwrap();
        d.reviews[i]["state"] = input["event"].clone();
        d.reviews[i]["body"] = input["body"].clone();
        json!({ "submitPullRequestReview": { "pullRequestReview": { "url": "https://web/review" } } })
    } else if text.contains("deletePullRequestReview(") {
        let i = find(d, &v["id"]).unwrap();
        assert_eq!(d.reviews[i]["state"], "PENDING");
        d.reviews.remove(i);
        json!({ "deletePullRequestReview": { "pullRequestReview": { "id": "x" } } })
    } else if text.contains("esolveReviewThread(") {
        d.resolved = !text.contains("unresolve");
        json!({ "thread": { "id": "t1" } })
    } else {
        return None;
    };
    if let Some(w) = d.lose
        && text.contains(w)
    {
        d.lose = None;
        return Some(Value::Null);
    }
    Some(json!({ "data": data }))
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
    let desk = Arc::new(Mutex::new(Desk::default()));
    let at = Arc::clone(&desk);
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
            let text = String::from_utf8_lossy(&body).into_owned();
            let said = (token == "tok-ann" && path == "/api/graphql")
                .then(|| at_desk(&mut at.lock().unwrap(), &text))
                .flatten();
            let (status, headers, body) = match said {
                Some(Value::Null) => continue,
                Some(v) => ("200 OK", String::new(), v),
                None => reply(&path, &token, &text),
            };
            let body = body.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
                body.len()
            );
        }
    });
    Fake { base, asked, desk }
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
            mod_pulls::PullsModule::bundle(),
        ] {
            c.modules.push(m);
            c.projectors.extend(p);
        }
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

/// A repository of `acme/pay` with one file changed; `(root, from, head)`.
fn changed(b: &Bench) -> (String, String, String) {
    let root = repo(b, "pay");
    let dir = Path::new(&root);
    let lines = |x: &str| {
        (1..=30)
            .map(|n| {
                if n == 2 {
                    format!("{x}\n")
                } else {
                    format!("{n}\n")
                }
            })
            .collect::<String>()
    };
    std::fs::write(dir.join("a"), lines("two")).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-qm", "one"]);
    let from = git(dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join("a"), lines("zwei")).unwrap();
    git(dir, &["commit", "-qam", "two"]);
    let head = git(dir, &["rev-parse", "HEAD"]);
    b.fake.desk.lock().unwrap().head.clone_from(&head);
    (root, from, head)
}

struct Reviewer<'a> {
    b: &'a Bench,
    root: String,
    from: String,
    head: String,
}

impl Reviewer<'_> {
    async fn write(&self, item: Value) {
        let p = json!({ "root": self.root, "number": 5, "item": item });
        self.b.call("pulls.draft.save", p).await;
    }
    async fn comment(&self, id: &str, line: u32) {
        self.write(json!({ "id": id, "kind": "comment", "path": "a", "side": "new", "from": line, "to": line,
                           "sha": self.head, "body": format!("about {line}") })).await;
    }
    async fn threads(&self) -> Value {
        self.b
            .call("pulls.threads", json!({ "root": self.root, "number": 5 }))
            .await
    }
    async fn plan(&self, verdict: &str) -> Value {
        self.b
            .call("pulls.review.plan", self.as_sent(verdict, &Value::Null))
            .await
    }
    fn as_sent(&self, verdict: &str, stamp: &Value) -> Value {
        json!({ "root": self.root, "number": 5, "head": self.head, "from": self.from, "verdict": verdict, "stamp": stamp })
    }
    async fn send(&self, verdict: &str) -> Result<Value, String> {
        let plan = self.plan(verdict).await;
        self.b
            .ask("pulls.review.send", self.as_sent(verdict, &plan["stamp"]))
            .await
    }
    fn reviews(&self) -> Vec<Value> {
        self.b.fake.desk.lock().unwrap().reviews.clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_is_written_here_and_sent_at_once() {
    let b = Bench::new().await;
    let (root, from, head) = changed(&b);
    let r = Reviewer {
        b: &b,
        root,
        from,
        head,
    };
    // Without a sign-in it is written all the same, and waits.
    r.comment("c1", 2).await;
    assert_eq!(
        r.send("comment").await.unwrap()["problem"]["kind"],
        "sign_in"
    );
    b.sign_in("tok-ann").await;

    let t = r.threads().await;
    let threads = t["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 2, "{t}");
    assert_eq!(
        (&threads[0]["from"], &threads[0]["to"], &threads[0]["sha"]),
        (&json!(2), &json!(2), &json!(r.head))
    );
    assert_eq!(threads[0]["comments"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&threads[1]["from"], &threads[1]["to"], &threads[1]["sha"]),
        (&json!(5), &json!(7), &json!("old1"))
    );
    assert_eq!(t["drafts"][0]["id"], "c1");

    r.comment("c2", 20).await;
    r.write(json!({ "id": "r1", "kind": "reply", "thread": "t1", "body": "Because." }))
        .await;
    r.write(json!({ "id": "summary", "kind": "summary", "body": "Good." }))
        .await;
    let shown = r.plan("approve").await;
    assert_eq!(
        (&shown["beside"], &shown["repo"]),
        (&json!(1), &json!("acme/pay"))
    );
    // Changed after it was shown: not what the person agreed to.
    r.comment("c1", 3).await;
    let e = b
        .ask("pulls.review.send", r.as_sent("approve", &shown["stamp"]))
        .await
        .unwrap_err();
    assert!(e.contains("changed since"), "{e}");
    assert!(r.reviews().is_empty());

    assert_eq!(r.send("approve").await.unwrap()["sent"], true);
    let sent = r.reviews();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (&sent[0]["state"], &sent[0]["commit"]),
        (&json!("APPROVE"), &json!(r.head))
    );
    assert_eq!(
        sent[0]["threads"],
        json!([{ "path": "a", "side": "RIGHT", "line": 3, "body": "about 3" }])
    );
    assert_eq!(sent[0]["replies"], json!(["Because."]));
    let body = sent[0]["body"].as_str().unwrap();
    assert!(
        body.starts_with("Good.\n\n[a, line 20](") && body.ends_with("#L20)\n\nabout 20"),
        "{body}"
    );
    assert_eq!(r.threads().await["drafts"], json!([]));

    let set = json!({ "root": r.root, "thread": "t1", "resolved": true });
    b.call("pulls.thread.resolve", set).await;
    assert_eq!(r.threads().await["threads"][0]["resolved"], true);
    // One's own cannot be approved, and that is known before anything is sent.
    b.fake.desk.lock().unwrap().own = true;
    r.threads().await;
    assert!(r.send("approve").await.unwrap_err().contains("their own"));
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_twice_or_in_part() {
    let b = Bench::new().await;
    let (root, from, head) = changed(&b);
    let r = Reviewer {
        b: &b,
        root,
        from,
        head,
    };
    b.sign_in("tok-ann").await;
    r.comment("c1", 2).await;
    r.write(json!({ "id": "r1", "kind": "reply", "thread": "t1", "body": "Because." }))
        .await;
    let desk = || b.fake.desk.lock().unwrap();

    // Refused halfway: what was begun is taken back, the draft stays.
    desk().refuse = Some("addPullRequestReviewThreadReply(");
    assert_eq!(
        r.send("comment").await.unwrap()["problem"]["kind"],
        "refused"
    );
    assert!(r.reviews().is_empty());
    assert_eq!(r.threads().await["drafts"].as_array().unwrap().len(), 2);
    desk().refuse = None;

    // It was begun, but the answer got lost: found and replaced by the next one.
    desk().lose = Some("addPullRequestReview(");
    assert_eq!(
        r.send("comment").await.unwrap()["problem"]["kind"],
        "offline"
    );
    assert_eq!(r.reviews().len(), 1);
    // It was published, but the answer got lost: the next one sees that.
    desk().lose = Some("submitPullRequestReview(");
    assert_eq!(
        r.send("comment").await.unwrap()["problem"]["kind"],
        "offline"
    );
    assert_eq!(r.reviews().len(), 1);
    assert_eq!(r.send("comment").await.unwrap()["sent"], true);
    let sent = r.reviews();
    assert_eq!((sent.len(), &sent[0]["state"]), (1, &json!("COMMENT")));
    assert_eq!(r.threads().await["drafts"], json!([]));

    // One the person began on the web is theirs: never touched.
    desk()
        .reviews
        .push(json!({ "id": "web", "state": "PENDING", "threads": [] }));
    r.comment("c3", 2).await;
    assert_eq!(
        r.send("comment").await.unwrap()["problem"]["kind"],
        "pending"
    );
    assert_eq!(r.reviews().len(), 2);
    assert_eq!(r.threads().await["drafts"][0]["id"], "c3");
    b.k.shutdown().await.unwrap();
}
