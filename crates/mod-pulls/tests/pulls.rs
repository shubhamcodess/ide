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
    /// Said first in the thread, when it is not the usual.
    said: Option<String>,
    /// Pull requests opened, merges and commits, as they were asked for.
    opened: Vec<Value>,
    merged: Vec<Value>,
    commits: Vec<Value>,
    /// What stands on the server's branch, and how the merge stands.
    status: Option<&'static str>,
    mode: Option<u64>,
    deleted: bool,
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
                    { "body": d.said.as_deref().unwrap_or("Why?"), "author": { "login": "bo", "databaseId": 42 }, "state": "SUBMITTED", "originalCommit": { "oid": "old1" } },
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
    } else if text.contains("pullRequestTemplates") {
        json!({ "viewer": { "login": "ann" }, "repository": { "id": "REPO", "viewerPermission": "WRITE",
            "defaultBranchRef": { "name": "main" }, "pullRequestTemplates": [{ "filename": "t.md", "body": "## Why" }],
            "assignableUsers": { "totalCount": 2, "nodes": [{ "id": "U1", "login": "ann" }, { "id": "U2", "login": "bo" }] },
            "labels": { "nodes": [{ "id": "L1", "name": "bug" }] },
            "pullRequests": { "nodes": d.opened.iter().map(|o| json!({ "number": 5, "url": "https://web/5",
                "baseRefName": o["baseRefName"], "headRepository": { "nameWithOwner": "acme/pay" } }))
                .chain([json!({ "number": 4, "baseRefName": "main", "headRepository": { "nameWithOwner": "else/pay" } })])
                .collect::<Vec<_>>() } } })
    } else if text.contains("ref(qualifiedName") {
        json!({ "repository": { "id": "REPO", "ref": { "target": { "oid": d.head } } } })
    } else if text.contains("createPullRequest(") {
        d.opened.push(input.clone());
        json!({ "createPullRequest": { "pullRequest": { "id": "PR5", "number": 5, "url": "https://web/5" } } })
    } else if text.contains("requestReviews(") || text.contains("addLabelsToLabelable(") {
        d.opened.push(v.clone());
        json!({ "x": { "clientMutationId": null, "ok": true } })
    } else if text.contains("mergeStateStatus") {
        json!({ "repository": { "viewerPermission": "WRITE", "squashMergeAllowed": true, "mergeCommitAllowed": true,
            "viewerDefaultMergeMethod": "SQUASH", "deleteBranchOnMerge": false,
            "pullRequest": { "id": "PR", "state": if d.merged.is_empty() { "OPEN" } else { "MERGED" }, "isDraft": false,
                "headRefOid": d.head, "headRefName": "feature", "baseRefName": "main", "isCrossRepository": false,
                "mergeable": "MERGEABLE", "mergeStateStatus": d.status.unwrap_or("CLEAN"),
                "viewerCanEnableAutoMerge": true, "autoMergeRequest": null,
                "headRef": if d.deleted { Value::Null } else { json!({ "id": "REF" }) },
                "squash_title": "Retry (#1)", "squash_body": "" } } })
    } else if text.contains("mergePullRequest(") {
        d.merged.push(input.clone());
        json!({ "mergePullRequest": { "pullRequest": { "state": "MERGED" } } })
    } else if text.contains("deleteRef(") {
        d.deleted = true;
        json!({ "deleteRef": { "clientMutationId": null } })
    } else if text.contains("on Commit { file(") {
        json!({ "viewer": { "login": "ann" }, "repository": {
            "object": { "file": { "mode": d.mode.unwrap_or(0o100_644) } },
            "pullRequest": { "state": "OPEN", "headRefOid": d.head, "headRefName": "feature",
                "headRepository": { "nameWithOwner": "acme/pay" } } } })
    } else if text.contains("createCommitOnBranch(") {
        d.commits.push(input.clone());
        json!({ "createCommitOnBranch": { "commit": { "oid": "new1" } } })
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
        "/api/repos/acme/pay/actions/runs/30000000000/rerun-failed-jobs"
        | "/api/repos/acme/pay/actions/jobs/7/rerun" => json!({}),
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
    // A key is there and opens nothing of that owner: said, not "sign in".
    let far = b.tmp.path().join("far");
    std::fs::create_dir_all(&far).unwrap();
    git(&far, &["init", "-q", "-b", "main"]);
    git(&far, &["remote", "add", "origin", &b.url("corp/far")]);
    let shut = b.call("pulls.list", json!({ "roots": [far] })).await;
    let why = &shut["repos"][0]["problem"];
    assert_eq!(why["kind"], "unseen", "{why}");
    assert_eq!(
        why["message"],
        "None of your keys opens the repositories of corp. ann on 127.0.0.1 has no access."
    );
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
    assert_eq!(l["repos"][1]["problem"]["kind"], "unseen");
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

#[tokio::test(flavor = "multi_thread")]
async fn one_comment_goes_out_alone_and_the_rest_waits() {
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
    r.comment("c2", 3).await;
    r.write(json!({ "id": "summary", "kind": "summary", "body": "Not yet." }))
        .await;
    let alone = async |id: &str| {
        let mut q = r.as_sent("comment", &Value::Null);
        q["only"] = json!([id]);
        let plan = b.call("pulls.review.plan", q.clone()).await;
        assert_eq!(
            (&plan["body"], plan["threads"].as_array().unwrap().len()),
            (&json!(""), 1)
        );
        q["stamp"] = plan["stamp"].clone();
        b.call("pulls.review.send", q).await
    };
    let left = async || -> Vec<String> {
        r.threads().await["drafts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(alone("c1").await["sent"], true);
    let sent = r.reviews();
    assert_eq!((sent.len(), &sent[0]["state"]), (1, &json!("COMMENT")));
    assert_eq!(sent[0]["threads"][0]["line"], 2);
    assert_eq!(left().await, ["c2", "summary"]);

    // It arrived, but the answer got lost: the next one must not be taken for it.
    r.comment("c3", 2).await;
    b.fake.desk.lock().unwrap().lose = Some("submitPullRequestReview(");
    assert_eq!(alone("c3").await["problem"]["kind"], "offline");
    assert_eq!(alone("c2").await["sent"], true);
    let sent = r.reviews();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[2]["threads"][0]["line"], 3);
    assert_eq!(left().await, ["summary"]);
    b.k.shutdown().await.unwrap();
}

/// A repository with one commit, which the server has as the branch too.
async fn with_commit(b: &Bench) -> (String, String) {
    b.sign_in("tok-ann").await;
    let root = repo(b, "pay");
    std::fs::write(Path::new(&root).join("a"), "one\r\ntwo\r\nthree\r\n").unwrap();
    // Whatever this computer is set to, the file goes in as it is.
    git(Path::new(&root), &["-c", "core.autocrlf=false", "add", "."]);
    git(Path::new(&root), &["commit", "-qm", "First"]);
    let head = git(Path::new(&root), &["rev-parse", "HEAD"]);
    b.fake.desk.lock().unwrap().head.clone_from(&head);
    (root, head)
}

#[tokio::test(flavor = "multi_thread")]
async fn one_is_opened_once_with_its_reviewers() {
    let b = Bench::new().await;
    let (root, head) = with_commit(&b).await;
    let form = b
        .call("pulls.new", json!({ "root": root, "branch": "feature" }))
        .await;
    assert_eq!(form["default"], "main", "{form}");
    assert_eq!(form["templates"][0]["body"], "## Why");
    assert_eq!(form["people"], json!([{ "id": "U2", "login": "bo" }]));
    assert_eq!(
        form["there"],
        json!([]),
        "a fork's branch of the same name is another one"
    );

    let new = |head: &str| {
        json!({ "root": root, "branch": "feature", "head": head, "base": "main", "title": " Retry ",
                "body": "Because", "draft": true, "reviewers": ["U2"], "labels": ["L1"] })
    };
    let early = b.call("pulls.open", new(&"0".repeat(40))).await;
    assert!(
        early["problem"]["message"]
            .as_str()
            .unwrap()
            .contains("Push it first"),
        "{early}"
    );
    assert!(b.fake.desk.lock().unwrap().opened.is_empty());

    // The answer to the first try is lost after it was opened; the second finds it.
    b.fake.desk.lock().unwrap().lose = Some("createPullRequest(");
    let lost = b.call("pulls.open", new(&head)).await;
    assert_eq!(lost["problem"]["kind"], "offline", "{lost}");
    let again = b.call("pulls.open", new(&head)).await;
    assert_eq!(
        (&again["number"], &again["was_there"]),
        (&json!(5), &json!(true))
    );
    assert_eq!(b.fake.desk.lock().unwrap().opened.len(), 1);

    b.fake.desk.lock().unwrap().opened.clear();
    b.fake.desk.lock().unwrap().refuse = Some("requestReviews(");
    let done = b.call("pulls.open", new(&head)).await;
    assert_eq!(done["number"], 5);
    assert_eq!(
        done["left"],
        json!(["The reviewers were not asked: Not this one (status 403)"]).clone(),
        "{done}"
    );
    let d = b.fake.desk.lock().unwrap();
    assert_eq!(d.opened[0]["title"], "Retry");
    assert_eq!(d.opened[0]["draft"], true);
    assert!(d.opened[0].get("headRepositoryId").is_none());
    assert_eq!(d.opened[1]["labels"], json!(["L1"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merge_keeps_to_the_rules_and_happens_once() {
    let b = Bench::new().await;
    let (root, head) = with_commit(&b).await;
    let go = |head: &str| {
        json!({ "root": root, "number": 1, "head": head, "how": "squash", "title": "Retry (#1)",
                "body": "", "delete_branch": true })
    };
    b.fake.desk.lock().unwrap().status = Some("BLOCKED");
    let plan = b
        .call("pulls.merge.plan", json!({ "root": root, "number": 1 }))
        .await;
    assert_eq!(
        (&plan["now"], &plan["later"]),
        (&json!(false), &json!(true)),
        "{plan}"
    );
    let no = b.call("pulls.merge", go(&head)).await;
    assert!(
        no["problem"]["message"].as_str().unwrap().contains("rules"),
        "{no}"
    );
    b.fake.desk.lock().unwrap().status = None;
    let old = b.call("pulls.merge", go(&"0".repeat(40))).await;
    assert!(
        old["problem"]["message"]
            .as_str()
            .unwrap()
            .contains("newer"),
        "{old}"
    );
    assert!(b.fake.desk.lock().unwrap().merged.is_empty());

    b.fake.desk.lock().unwrap().lose = Some("mergePullRequest(");
    let lost = b.call("pulls.merge", go(&head)).await;
    assert_eq!(lost["problem"]["kind"], "offline", "{lost}");
    let done = b.call("pulls.merge", go(&head)).await;
    assert_eq!(
        done,
        json!({ "merged": true, "was_there": true, "deleted": true })
    );
    let d = b.fake.desk.lock().unwrap();
    assert_eq!(d.merged.len(), 1);
    assert_eq!(d.merged[0]["mergeMethod"], "SQUASH");
    assert_eq!(d.merged[0]["expectedHeadOid"], head);
}

#[tokio::test(flavor = "multi_thread")]
async fn checks_run_again_and_a_suggestion_becomes_a_commit() {
    let b = Bench::new().await;
    let (root, head) = with_commit(&b).await;
    b.call(
        "pulls.checks.rerun",
        json!({ "root": root, "run": 30_000_000_000_u64 }),
    )
    .await;
    let one = json!({ "root": root, "run": 30_000_000_000_u64, "job": 7 });
    assert_eq!(
        b.call("pulls.checks.rerun", one).await,
        json!({ "started": true })
    );

    b.fake.desk.lock().unwrap().said = Some("So:\n```suggestion\nTWO\n2\n```".to_owned());
    let take = |code: &str| {
        json!({ "root": root, "number": 1, "head": head, "thread": "t1", "comment": 0, "code": code,
                "title": "Apply suggestion" })
    };
    let other = b
        .call("pulls.suggestion.commit", take("not what they wrote"))
        .await;
    assert_eq!(other["problem"]["kind"], "refused", "{other}");
    b.fake.desk.lock().unwrap().mode = Some(0o100_755);
    let script = b.call("pulls.suggestion.commit", take("TWO\n2")).await;
    assert_eq!(script["problem"]["kind"], "refused", "{script}");
    b.fake.desk.lock().unwrap().mode = None;
    let done = b.call("pulls.suggestion.commit", take("TWO\n2")).await;
    assert_eq!(done, json!({ "sha": "new1", "branch": "feature" }));
    let d = b.fake.desk.lock().unwrap();
    assert_eq!(d.commits.len(), 1);
    let c = &d.commits[0];
    // one, TWO, 2, three, each with the line ends of the file.
    assert_eq!(
        c["fileChanges"]["additions"][0]["contents"],
        "b25lDQpUV08NCjINCnRocmVlDQo="
    );
    assert_eq!(
        c["message"]["body"],
        "Co-authored-by: bo <42+bo@users.noreply.127.0.0.1>"
    );
    assert_eq!(c["expectedHeadOid"], head);
    assert!(d.resolved);
}
