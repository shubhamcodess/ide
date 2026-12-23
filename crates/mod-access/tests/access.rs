#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Keys through the kernel, against a server of our own on this computer that
//! speaks as GitHub does. No real account, keychain or `gh` is touched.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use core_kernel::{Kernel, KernelConfig};
use core_secrets::{MemoryStore, Peek, Secret, SecretError, SecretStore};
use core_settings::Paths;
use serde_json::{Value, json};

#[derive(Clone)]
struct Fake {
    base: String,
    /// `METHOD path token`.
    asked: Arc<Mutex<Vec<String>>>,
}

fn reply(path: &str, method: &str, token: &str, basic: bool) -> (&'static str, String, Value) {
    let ok = "200 OK";
    let none = String::new();
    if path.contains(".git/info/refs") {
        // Git itself: refused as GitHub does.
        return if basic {
            ("403 Forbidden", none, json!("remote says no"))
        } else {
            (
                "401 Unauthorized",
                "WWW-Authenticate: Basic realm=\"x\"\r\n".into(),
                json!(""),
            )
        };
    }
    if path.starts_with("/api/app/installations") {
        return if method == "POST" {
            (
                "201 Created",
                none,
                json!({ "token": "ghs_fresh", "expires_at": "2030-01-01T00:00:00Z", "permissions": {} }),
            )
        } else {
            (
                ok,
                none,
                json!([{ "id": 7, "account": { "login": "acme" } }]),
            )
        };
    }
    let login = match token {
        "tok-ann" => "ann",
        "tok-bo" | "tok-bo-2" => "bo",
        "ghs_fresh" => "app",
        "tok-empty" => {
            return ("403 Forbidden", "X-RateLimit-Remaining: 0\r\nX-RateLimit-Limit: 5000\r\nX-RateLimit-Reset: 4000000000\r\n".into(), json!({ "message": "API rate limit exceeded" }));
        }
        _ => {
            return (
                "401 Unauthorized",
                none,
                json!({ "message": "Bad credentials" }),
            );
        }
    };
    let limits = "X-RateLimit-Limit: 5000\r\nX-RateLimit-Remaining: 4000\r\nX-RateLimit-Reset: 4000000000\r\nX-OAuth-Scopes: repo, read:org\r\n".to_owned();
    match path {
        "/api/user" => (ok, limits, json!({ "login": login })),
        "/api/repos/acme/pay" if login == "bo" => (
            ok,
            limits,
            json!({ "permissions": { "push": false, "pull": true }, "archived": false }),
        ),
        "/api/repos/ann/own" if login == "ann" => (
            ok,
            limits,
            json!({ "permissions": { "push": true }, "archived": false }),
        ),
        "/api/gists" => (
            "403 Forbidden",
            "X-Accepted-OAuth-Scopes: gist\r\n".into(),
            json!({ "message": "Resource not accessible" }),
        ),
        _ => ("404 Not Found", limits, json!({ "message": "Not Found" })),
    }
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
            let (status, headers, body) = reply(&path, &method, &token, auth.starts_with("Basic"));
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

/// A keychain that, once shut, gives nothing unless the person is asked.
#[derive(Debug, Default)]
struct Keychain {
    inner: MemoryStore,
    shut: AtomicBool,
    dialogs: AtomicU32,
}

impl SecretStore for Keychain {
    fn get(&self, key: &str) -> Result<Option<Secret>, SecretError> {
        if self.shut.swap(false, Ordering::SeqCst) {
            self.dialogs.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.get(key)
    }
    fn peek(&self, key: &str) -> Result<Peek, SecretError> {
        if self.shut.load(Ordering::SeqCst) {
            return Ok(Peek::Locked);
        }
        self.inner.peek(key)
    }
    fn set(&self, key: &str, value: &Secret) -> Result<(), SecretError> {
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.inner.delete(key)
    }
}

struct Bench {
    _alone: tokio::sync::MutexGuard<'static, ()>,
    k: Kernel,
    secrets: Arc<Keychain>,
    fake: Fake,
    tmp: tempfile::TempDir,
}

impl Bench {
    async fn new() -> Self {
        let alone = ALONE.lock().await;
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(Keychain::default());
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

#[tokio::test(flavor = "multi_thread")]
async fn a_repository_finds_its_key_and_keeps_it() {
    let b = Bench::new().await;
    let ann = b.sign_in("tok-ann").await;
    assert_eq!(
        (ann["key"]["id"].as_str(), ann["key"]["login"].as_str()),
        (Some("127-0-0-1"), Some("ann"))
    );
    let bo = b.sign_in("tok-bo").await;
    assert_eq!(bo["key"]["id"], "127-0-0-1-bo");
    // No answer and no event ever holds a token.
    let list = b.call("access.list", json!({})).await;
    assert!(!format!("{list}{ann}{bo}").contains("tok-"));
    assert_eq!(list["keys"][0]["scopes"], json!(["repo", "read:org"]));
    assert_eq!(list["keys"][0]["limit"]["remaining"], 4000);

    // Only one of the two sees the repository: found, kept, said once.
    let first = b
        .call("access.for", json!({ "url": b.url("Acme/pay") }))
        .await;
    assert_eq!(
        (
            first["key"]["login"].as_str(),
            first["by"].as_str(),
            first["fresh"].as_bool()
        ),
        (Some("bo"), Some("found"), Some(true))
    );
    let n = b.fake.asked.lock().unwrap().len();
    let then = b
        .call("access.for", json!({ "url": b.url("acme/pay") }))
        .await;
    assert_eq!(
        (then["by"].as_str(), then["fresh"].as_bool()),
        (Some("repo"), Some(false))
    );
    assert_eq!(b.fake.asked.lock().unwrap().len(), n, "asked again");

    // Rights are known before the push.
    let r = b
        .call("access.repo", json!({ "url": b.url("acme/pay") }))
        .await;
    assert_eq!(r["push"], false);
    assert!(r["why"].as_str().unwrap().contains("not push"), "{r}");
    assert_eq!(r["others"][0]["login"], "ann");

    // Rules: owner, then group, then repository win in turn.
    b.call(
        "access.unbind",
        json!({ "scope": "repo", "server": "127.0.0.1", "value": "acme/pay" }),
    )
    .await;
    b.call(
        "access.bind",
        json!({ "scope": "server", "server": "127.0.0.1", "key": "127-0-0-1-bo" }),
    )
    .await;
    b.call(
        "access.bind",
        json!({ "scope": "owner", "server": "127.0.0.1", "value": "ACME", "key": "127-0-0-1" }),
    )
    .await;
    let by_owner = b
        .call("access.for", json!({ "url": b.url("acme/pay") }))
        .await;
    assert_eq!(
        (by_owner["key"]["login"].as_str(), by_owner["by"].as_str()),
        (Some("ann"), Some("owner"))
    );
    let other = b.call("access.for", json!({ "url": b.url("zed/x") })).await;
    assert_eq!(other["by"], "server");

    // A key goes only to its own server, never over plain HTTP to another.
    for url in [
        "https://github.com/acme/pay.git",
        "http://127.0.0.2/acme/pay.git",
        "git@127.0.0.1:acme/pay.git",
    ] {
        assert!(
            b.call("access.for", json!({ "url": url })).await["key"].is_null(),
            "{url}"
        );
    }
    let wrong = b.ask("access.bind", json!({ "scope": "owner", "server": "github.com", "value": "acme", "key": "127-0-0-1" })).await;
    assert!(wrong.unwrap_err().contains("not of github.com"));
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_are_checked_renewed_and_removed_with_care() {
    let b = Bench::new().await;
    // A wrong token is refused and nothing is kept.
    let bad = b.sign_in("nonsense").await;
    assert_eq!(
        (bad["blocked"].as_str(), bad["reason"].as_str()),
        (Some("access"), Some("expired"))
    );
    assert!(
        b.call("access.list", json!({})).await["keys"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let full = b
        .ask(
            "access.key.add",
            json!({ "kind": "token", "server": "127.0.0.1", "api": b.api(), "token": "tok-empty" }),
        )
        .await;
    assert!(full.unwrap_err().contains("hourly limit"));
    let plain = b.ask("access.key.add", json!({ "kind": "token", "server": "git.corp.example", "api": "http://git.corp.example/api", "token": "tok-bo" })).await;
    assert!(plain.unwrap_err().contains("https"));

    b.sign_in("tok-ann").await;
    let bo = b.sign_in("tok-bo").await["key"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    b.call("access.for", json!({ "url": b.url("acme/pay") }))
        .await;
    // The same account again renews the key; its repositories stay with it.
    let again = b.sign_in("tok-bo-2").await;
    assert_eq!(
        (again["renewed"].as_bool(), again["key"]["id"].as_str()),
        (Some(true), Some(bo.as_str()))
    );
    assert_eq!(
        b.secrets
            .get(&format!("catalog/{bo}"))
            .unwrap()
            .unwrap()
            .expose(),
        "tok-bo-2"
    );

    // Removing says who uses it and offers another.
    let ask = b.call("access.key.remove", json!({ "id": bo })).await;
    assert_eq!(
        (
            ask["confirm_required"].as_bool(),
            ask["used_by"][0]["value"].as_str(),
            ask["others"][0]["id"].as_str()
        ),
        (Some(true), Some("acme/pay"), Some("127-0-0-1"))
    );
    b.call(
        "access.key.remove",
        json!({ "id": bo, "sure": true, "other": "127-0-0-1" }),
    )
    .await;
    assert!(b.secrets.get(&format!("catalog/{bo}")).unwrap().is_none());
    let now = b
        .call("access.for", json!({ "url": b.url("acme/pay") }))
        .await;
    assert_eq!(
        (now["key"]["login"].as_str(), now["by"].as_str()),
        (Some("ann"), Some("repo"))
    );
    let sources = b.call("catalog.source.list", json!({})).await;
    assert_eq!(sources["sources"].as_array().unwrap().len(), 1);

    // Organisations.
    let org = b
        .call("access.org.save", json!({ "name": "Acme Corp" }))
        .await;
    b.call(
        "access.key.edit",
        json!({ "id": "127-0-0-1", "org": org["id"], "name": "Ann at work" }),
    )
    .await;
    assert!(
        b.ask("access.org.remove", json!({ "id": "default" }))
            .await
            .unwrap_err()
            .contains("the first one stays")
    );
    let gist = b
        .call(
            "access.gist",
            json!({ "name": "a.txt", "text": "hello", "server": "127.0.0.1" }),
        )
        .await;
    assert_eq!(gist["reason"], "right");
    assert!(
        gist["message"].as_str().unwrap().contains("Ann at work")
            && gist["message"].as_str().unwrap().contains("`gist`"),
        "{gist}"
    );
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn earlier_sign_ins_become_keys() {
    let b = Bench::new().await;
    b.call(
        "catalog.source.add",
        json!({ "id": "work", "api_base": b.api(), "token": "tok-ann" }),
    )
    .await;
    let list = b.call("access.list", json!({})).await;
    assert_eq!(
        (
            list["keys"][0]["id"].as_str(),
            list["keys"][0]["server"].as_str()
        ),
        (Some("work"), Some("127.0.0.1"))
    );
    assert_eq!(list["orgs"][0]["name"], "My accounts");
    let k = b.call("access.key.check", json!({ "id": "work" })).await;
    assert_eq!(k["key"]["login"], "ann");
    b.k.shutdown().await.unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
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
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_push_answers_with_its_repair() {
    let b = Bench::new().await;
    let repo = b.tmp.path().join("pay");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "T"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    // The computer's own sign-in helper must not take part.
    git(&repo, &["config", "credential.helper", ""]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(&repo, &["remote", "add", "origin", &b.url("acme/pay")]);
    let root = repo.to_string_lossy().into_owned();

    let none = b.call("git.push", json!({ "root": root })).await;
    assert_eq!(
        (
            none["blocked"].as_str(),
            none["reason"].as_str(),
            none["repairs"][0]["id"].as_str()
        ),
        (Some("access"), Some("sign_in"), Some("sign_in")),
        "{none}"
    );
    b.sign_in("tok-bo").await;
    let may_not = b.call("git.push", json!({ "root": root })).await;
    assert_eq!(
        (may_not["reason"].as_str(), may_not["key"].as_str()),
        (Some("right"), Some("127-0-0-1")),
        "{may_not}"
    );
    assert_eq!(may_not["url"], b.url("acme/pay"));
    // Not about access: git's own words.
    git(
        &repo,
        &[
            "remote",
            "set-url",
            "origin",
            "http://127.0.0.1:1/acme/pay.git",
        ],
    );
    assert!(b.ask("git.fetch", json!({ "root": root })).await.is_err());
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_signs_in_with_its_own_key() {
    let b = Bench::new().await;
    let pem = b.tmp.path().join("app.pem");
    // Made here: no key lies in the repository.
    if !Command::new("openssl")
        .args(["genrsa", "-out"])
        .arg(&pem)
        .arg("2048")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("openssl is not installed: skipped");
        return;
    }
    let k = b.call("access.key.add", json!({ "kind": "app", "server": "127.0.0.1", "api": b.api(), "app_id": "42", "pem_file": pem })).await;
    assert_eq!(
        (
            k["key"]["login"].as_str(),
            k["key"]["installation"].as_u64()
        ),
        (Some("acme"), Some(7)),
        "{k}"
    );
    let id = k["key"]["id"].as_str().unwrap();
    assert_eq!(
        b.secrets
            .get(&format!("catalog/{id}"))
            .unwrap()
            .unwrap()
            .expose(),
        "ghs_fresh"
    );
    // The note is a signed one of three parts, and the private key is not in it.
    let asked = b.fake.asked.lock().unwrap().clone();
    let note = asked[0].rsplit(' ').next().unwrap();
    assert_eq!(note.split('.').count(), 3);
    let words = b.ask("access.key.add", json!({ "kind": "app", "server": "127.0.0.1", "api": b.api(), "app_id": "42", "pem": "nonsense" })).await;
    assert!(words.unwrap_err().contains("not a private key"));
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_gets_the_key_only_when_it_is_switched_on() {
    let b = Bench::new().await;
    b.sign_in("tok-bo").await;
    let repo = b.tmp.path().join("pay");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["remote", "add", "origin", &b.url("acme/pay")]);
    let at = json!({ "root": repo });
    b.call("access.for", json!({ "url": b.url("acme/pay") }))
        .await;
    assert_eq!(b.call("access.lend", at.clone()).await["env"], json!({}));
    // Git typed there is refused: the key that is known is offered.
    let said = format!(
        "fatal: could not read Username for '{}': terminal prompts disabled",
        b.fake.base
    );
    let typed = b
        .call(
            "access.explain",
            json!({ "root": repo, "text": said, "typed": true }),
        )
        .await;
    assert_eq!(typed["repairs"][0]["id"], "lend", "{typed}");
    assert_eq!(typed["repairs"].as_array().unwrap().len(), 1);
    b.k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("terminal.lend_keys", json!(true))
        .unwrap();
    let env = b.call("access.lend", at.clone()).await["env"].clone();
    assert_eq!(
        env["GIT_CONFIG_KEY_1"],
        format!("credential.{}.helper", b.fake.base)
    );
    assert!(
        env["GIT_CONFIG_VALUE_1"]
            .as_str()
            .unwrap()
            .contains(" credential 127-0-0-1 '")
    );
    assert!(!env.to_string().contains("tok-"));

    // The address of a remote can change, and never holds a password.
    let root = repo.to_string_lossy().into_owned();
    let set = b
        .call(
            "git.remote.set",
            json!({ "root": root, "url": "git@127.0.0.1:acme/pay.git" }),
        )
        .await;
    assert_eq!(set["before"], b.url("acme/pay"));
    for bad in [
        "https://ann:pw@h.example/a/b",
        "--upload-pack=x",
        "https://h.example/a b/c",
    ] {
        assert!(
            b.ask("git.remote.set", json!({ "root": root, "url": bad }))
                .await
                .is_err(),
            "{bad}"
        );
    }
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_says_who_opens_what_and_why_not() {
    let b = Bench::new().await;
    let repo = |name: &str, url: &str| {
        let dir = b.tmp.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        git(&dir, &["remote", "add", "origin", url]);
        dir.to_string_lossy().into_owned()
    };
    let roots = [
        repo("own", &format!("{}/ann/own.git", b.fake.base)),
        repo("one", &format!("{}/corp/one.git", b.fake.base)),
        repo("two", &format!("{}/corp/two.git", b.fake.base)),
        repo("alone", ""),
    ];
    // A token kept before anybody asked whose it is.
    b.call(
        "catalog.source.add",
        json!({ "id": "work", "api_base": b.api(), "token": "tok-ann" }),
    )
    .await;
    let before = b.call("access.list", json!({})).await;
    assert_eq!(before["keys"][0]["takes"], Value::Null);
    let here = b.call("access.here", json!({ "roots": roots })).await;
    let lines = here["owners"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "{here}");
    assert_eq!(lines[0]["owner"], "ann");
    assert_eq!(lines[0]["key"]["login"], "ann");
    assert_eq!(lines[1]["owner"], "corp");
    assert_eq!(lines[1]["key"], Value::Null);
    assert_eq!(lines[1]["repos"].as_array().unwrap().len(), 2);
    assert_eq!(lines[1]["tried"][0]["why"], "unseen");
    // The key itself is fine, says so, and has the name of its account now.
    let list = b.call("access.list", json!({})).await;
    assert_eq!(list["keys"][0]["takes"], true);
    assert_eq!(list["keys"][0]["name"], "ann");
    // What was turned down a moment ago is not asked again, unless one says so.
    let asked = || {
        b.fake
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains("/corp/one"))
            .count()
    };
    assert_eq!(asked(), 1);
    b.call("access.here", json!({ "roots": roots })).await;
    assert_eq!(asked(), 1);
    b.call("access.here", json!({ "roots": roots, "again": true }))
        .await;
    assert_eq!(asked(), 2);
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organisation_opens_its_repositories_with_its_own_accounts() {
    let b = Bench::new().await;
    let ann = b.sign_in("tok-ann").await["key"]["id"].clone();
    let bo = b.sign_in("tok-bo").await["key"]["id"].clone();
    let url = b.url("acme/pay");
    let used = async || b.call("access.for", json!({ "url": url })).await;
    // Found by itself first.
    assert_eq!(used().await["key"]["id"], bo);
    let work = b
        .call(
            "access.org.save",
            json!({ "name": "Work", "owners": ["127.0.0.1/Acme"], "keys": [ann] }),
        )
        .await;
    assert_eq!(work["owners"], json!(["127.0.0.1/acme"]));
    // What the person says goes before what was found.
    let a = used().await;
    assert_eq!((&a["key"]["id"], a["by"].as_str()), (&ann, Some("org")));
    // A rule for the owner goes before both.
    b.call(
        "access.bind",
        json!({ "scope": "owner", "server": "127.0.0.1", "value": "acme", "key": bo }),
    )
    .await;
    b.call(
        "access.unbind",
        json!({ "scope": "repo", "server": "127.0.0.1", "value": "acme/pay" }),
    )
    .await;
    assert_eq!(used().await["key"]["id"], bo);
    b.call(
        "access.unbind",
        json!({ "scope": "owner", "server": "127.0.0.1", "value": "acme" }),
    )
    .await;
    // Of several accounts, the one that opens it.
    b.call(
        "access.org.save",
        json!({ "id": work["id"], "name": "Work", "keys": [ann, bo] }),
    )
    .await;
    let a = used().await;
    assert_eq!((&a["key"]["id"], a["by"].as_str()), (&bo, Some("found")));
    // An owner belongs to one organisation.
    let other = b
        .call(
            "access.org.save",
            json!({ "name": "Other", "owners": ["127.0.0.1/acme"] }),
        )
        .await;
    let orgs = b.call("access.list", json!({})).await["orgs"].clone();
    let of = |id: &Value| {
        orgs.as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == *id)
            .unwrap()["owners"]
            .clone()
    };
    assert_eq!(of(&work["id"]), json!([]));
    assert_eq!(of(&other["id"]), json!(["127.0.0.1/acme"]));
    // Removed, its accounts stay signed in.
    b.call("access.org.remove", json!({ "id": work["id"] }))
        .await;
    let list = b.call("access.list", json!({})).await;
    assert_eq!(list["keys"].as_array().unwrap().len(), 2);
    assert!(
        list["keys"]
            .as_array()
            .unwrap()
            .iter()
            .all(|k| k["org"] == "default")
    );
    b.k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keychain_asks_only_after_a_click() {
    let b = Bench::new().await;
    let ann = b.sign_in("tok-ann").await["key"]["id"].clone();
    let dir = b.tmp.path().join("own");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["remote", "add", "origin", &b.url("ann/own")]);
    b.secrets.shut.store(true, Ordering::SeqCst);
    let dialogs = || b.secrets.dialogs.load(Ordering::SeqCst);

    let a = b
        .call("access.for", json!({ "url": b.url("ann/own") }))
        .await;
    assert_eq!(a["key"], Value::Null);
    assert_eq!(a["tried"][0]["why"], "locked");
    let here = b.call("access.here", json!({ "roots": [dir] })).await;
    assert_eq!(here["owners"][0]["tried"][0]["why"], "locked", "{here}");
    b.call("catalog.source.list", json!({})).await;
    assert!(b.ask("catalog.sync", json!({})).await.is_err());
    let list = b.call("access.list", json!({})).await;
    assert_eq!(list["keys"][0]["locked"], true);
    assert_eq!(dialogs(), 0);

    b.call("access.key.check", json!({ "id": ann })).await;
    assert_eq!(dialogs(), 1);
    let list = b.call("access.list", json!({})).await;
    assert_eq!(list["keys"][0]["locked"], false);
    let a = b
        .call("access.for", json!({ "url": b.url("ann/own") }))
        .await;
    assert_eq!(a["key"]["id"], ann);
    b.k.shutdown().await.unwrap();
}
