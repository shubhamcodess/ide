//! Copilot with keys and models of one's own (ADR-0148): several at once
//! beside the one of GitHub, the key at no place but the keychain, words that
//! end with their session, and rules that nobody can go round in a file.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
#[path = "common/provider.rs"]
mod provider;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use core_kernel::Kernel;
use provider::Provider;
use serde_json::{Value, json};

const KEY: &str = "sk-made-up-0123456789abcdef";
const OTHER: &str = "sk-ant-made-up-fedcba9876";

struct T {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    log: PathBuf,
    k: Kernel,
    /// In Java, and in Kotlin.
    shop: PathBuf,
    bill: PathBuf,
}

impl T {
    async fn new(extra: &str) -> Self {
        Self::by_hand(extra, "").await
    }

    /// With settings that somebody wrote into the person's own file.
    async fn by_hand(extra: &str, own: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = canonical(tmp.path());
        let log = base.join("server.log");
        policy(&base, 0, extra);
        write(&base, "home/settings/user.toml", own);
        let project = |name: &str, file: &str, text: &str| {
            let dir = repo(&base, name);
            let from = format!("git@github.com:acme/{name}.git");
            git(&dir, &["remote", "add", "origin", &from]);
            write(&dir, file, text);
            dir
        };
        let shop = project(
            "shop",
            "src/main/java/Order.java",
            "class Order { int old; }\n",
        );
        let bill = project(
            "billing",
            "src/main/kotlin/Bill.kt",
            "class Bill(val old: Int)\n",
        );
        let (mcp, tables) = mod_mcp::McpModule::bundle();
        let k = start_more(&base, vec![mcp], tables).await;
        Self {
            _tmp: tmp,
            base,
            log,
            k,
            shop,
            bill,
        }
    }

    fn set(&self, key: &str, v: Value) {
        set(&self.k, key, v);
    }

    /// A connection with its key, and an account of Copilot over it.
    async fn add(&self, id: &str, connection: Value, key: Option<&str>) {
        self.set(&format!("ai.connections.{id}"), connection);
        self.account(id, id, json!({}));
        if let Some(key) = key {
            call(
                &self.k,
                "ai.connection.key",
                json!({ "id": id, "key": key }),
            )
            .await;
        }
    }

    fn account(&self, id: &str, connection: &str, options: Value) {
        self.set(
            &format!("ai.agents.{id}"),
            json!({
                "kind": "copilot", "connection": connection, "command": [SERVER, "acp", "resume"],
                "env": { "AI_TEST_LOG": self.log }, "options": options,
            }),
        );
    }

    async fn chat(&self, agent: &str, root: &Path) -> Value {
        let q = json!({ "agent": agent, "root": root });
        call(&self.k, "ai.chat.start", q).await["chat"].clone()
    }

    async fn say(&self, chat: &Value, text: &str) -> String {
        let q = json!({ "chat": chat, "text": text });
        let r = call(&self.k, "ai.chat.send", q).await;
        r["reply"].as_str().unwrap().to_owned()
    }

    async fn fails(&self, chat: &Value, text: &str) -> String {
        err(
            &self.k,
            "ai.chat.send",
            json!({ "chat": chat, "text": text }),
        )
        .await
    }

    /// Files that programs were given, in order: with the word and the port.
    fn told(&self) -> Vec<Value> {
        received(&self.log)
            .into_iter()
            .filter(|m| m.get("own").is_some())
            .collect()
    }

    async fn brief(&self, chat: &Value) -> Value {
        let u = call(
            &self.k,
            "ai.chat.watch",
            json!({ "rev": 0, "after": { chat.as_str().unwrap(): 0 } }),
        )
        .await;
        u["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| &c["chat"] == chat)
            .unwrap()
            .clone()
    }
}

fn openai(p: &Provider, models: Value) -> Value {
    json!({ "kind": "other", "name": "Work key", "address": p.at("/v1"), "models": models })
}

/// The word and the port in a file that a program was given.
fn word_of(told: &Value) -> (String, u16) {
    let p = &told["own"]["providers"][0];
    let at = p["baseUrl"].as_str().unwrap();
    let port = at.split(':').nth(2).unwrap().split('/').next().unwrap();
    (
        p["apiKey"].as_str().unwrap().to_owned(),
        port.parse().unwrap(),
    )
}

/// Asks the relay as any program on this computer could: the status and body.
fn raw(port: u16, text: &str) -> Option<(u16, String)> {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let _ = s.write_all(text.as_bytes());
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    let all = String::from_utf8_lossy(&all).into_owned();
    let status = all.split(' ').nth(1)?.parse().ok()?;
    Some((status, all.split_once("\r\n\r\n")?.1.to_owned()))
}

fn question(port: u16, word: &str, path: &str, model: &str, more: &str) -> String {
    let body = json!({ "model": model, "messages": [], "stream": true }).to_string();
    format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {word}\r\n{more}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn files_with(dir: &Path, what: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if e.file_type().unwrap().is_dir() {
            out.extend(files_with(&p, what));
        } else if let Ok(b) = std::fs::read(&p) {
            let has = |w: &&str| b.windows(w.len()).any(|x| x == w.as_bytes());
            if what.iter().any(has) {
                out.push(p);
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn several_side_by_side_and_the_key_is_nowhere() {
    let t = T::new("").await;
    let (a, b) = (
        Provider::new("A", Some(KEY)),
        Provider::new("B", Some(OTHER)),
    );
    t.add("work", openai(&a, json!(["m", "n"])), Some(KEY))
        .await;
    let claude = json!({ "kind": "anthropic", "address": b.at(""), "models": [{ "id": "c", "reads": 200_000 }] });
    t.add("mine", claude, Some(OTHER)).await;
    // The one of GitHub is as it always was.
    t.set(
        "ai.agents.gh",
        json!({ "kind": "copilot", "command": [SERVER, "acp"], "env": { "AI_TEST_LOG": t.log } }),
    );
    let (gh, work, mine) = (
        t.chat("gh", &t.shop).await,
        t.chat("work", &t.shop).await,
        t.chat("mine", &t.bill).await,
    );
    let (x, y, z) = tokio::join!(t.say(&gh, "hi"), t.say(&work, "hi"), t.say(&mine, "hi"));
    assert!(x.contains("echo: hi"), "{x}");
    assert_eq!((y.as_str(), z.as_str()), ("Hello from A", "Hello from B"));
    // Two sessions of one account at the same time, each with a program.
    let second = t.chat("work", &t.bill).await;
    let (x, y) = tokio::join!(t.say(&work, "again"), t.say(&second, "hi"));
    assert_eq!((x.as_str(), y.as_str()), ("Hello from A", "Hello from A"));
    let told = t.told();
    assert_eq!(told.len(), 3);
    let words: std::collections::HashSet<String> = told.iter().map(|t| word_of(t).0).collect();
    assert_eq!(words.len(), 3);

    // The provider gets the key and the words, nothing of the session.
    let asked = &a.questions()[0];
    assert_eq!(asked.header("authorization"), Some(format!("Bearer {KEY}")));
    assert!(!asked.head.contains("secret-session"), "{}", asked.head);
    assert_eq!(b.questions()[0].header("x-api-key").as_deref(), Some(OTHER));
    assert_eq!(b.questions()[0].path(), "/v1/messages");

    // What a command of the agent could see.
    let env = t.say(&work, "show env").await;
    for no in [KEY, OTHER] {
        assert!(!env.contains(no));
    }
    for w in &words {
        assert!(!env.contains(w.as_str()), "the word is in the environment");
    }
    assert!(
        env.contains("COPILOT_OFFLINE=true\n")
            && env.contains("GITHUB_TOKEN=\n")
            && env.contains("arg=work/m\n"),
        "{env}"
    );
    assert!(env.contains("/accounts/work\n"), "{env}");
    for told in &told {
        assert!(!Path::new(told["at"].as_str().unwrap()).exists());
    }
    let _ = t.k.handle();
    assert_eq!(files_with(&t.base, &[KEY, OTHER]), Vec::<PathBuf>::new());
    // The word is where the stand-in wrote it down for this test, only.
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    assert_eq!(files_with(&t.base, &words), std::slice::from_ref(&t.log));

    // What was used, of each session and of the connection.
    let spent = &t.brief(&work).await["spent"];
    assert_eq!(
        (&spent["input"], &spent["output"], &spent["asked"]),
        (&json!(200), &json!(40), &json!(2))
    );
    let u = call(&t.k, "ai.usage", json!({ "agent": "work" })).await;
    assert_eq!(u["pools"][0]["meters"][0]["used"], 360);
    assert!(u["pools"][0]["meters"][0]["limit"].is_null());
    assert!(t.brief(&gh).await["spent"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_word_is_for_one_session_and_for_questions_only() {
    let t = T::new("").await;
    let a = Provider::new("A", Some(KEY));
    t.add("work", openai(&a, json!(["m", "elsewhere"])), Some(KEY))
        .await;
    let (one, two) = (t.chat("work", &t.shop).await, t.chat("work", &t.bill).await);
    t.say(&one, "hi").await;
    t.say(&two, "hi").await;
    let told = t.told();
    let ((w1, port), (w2, same)) = (word_of(&told[0]), word_of(&told[1]));
    assert_eq!(port, same);
    let way = "/v1/chat/completions";
    let asks = |w: &str, path: &str, model: &str, more: &str| {
        raw(port, &question(port, w, path, model, more)).unwrap()
    };
    assert_eq!(asks(&w1, way, "m", "").0, 200);
    let before = a.questions().len();
    assert_eq!(asks("", way, "m", "").0, 401);
    assert_eq!(asks(&"0".repeat(64), way, "m", "").0, 401);
    assert_eq!(asks(&w1, "/v1/models", "m", "").0, 404);
    assert_eq!(asks(&w1, "/v1/files", "m", "").0, 404);
    assert_eq!(asks(&w1, way, "another", "").0, 402);
    // A page in a browser.
    assert_eq!(asks(&w1, way, "m", "Origin: https://evil.test\r\n").0, 403);
    let rebound = question(port, &w1, way, "m", "").replace("Host: 127.0.0.1", "Host: evil.test");
    assert_eq!(raw(port, &rebound).unwrap().0, 403);
    let get = format!(
        "GET /v1/models HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {w1}\r\n\r\n"
    );
    assert_eq!(raw(port, &get).unwrap().0, 405);
    // More than is ever said, by what it says and by what it sends.
    let long = format!(
        "POST {way} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {w1}\r\nContent-Length: {}\r\n\r\n",
        64 * 1024 * 1024 + 1
    );
    assert_eq!(raw(port, &long).unwrap().0, 413);
    let chunked = format!(
        "POST {way} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {w1}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
    );
    assert_eq!(raw(port, &chunked).unwrap().0, 411);
    let head = format!("POST {way} HTTP/1.1\r\nX: {}\r\n\r\n", "x".repeat(70_000));
    assert!(raw(port, &head).is_none_or(|(s, _)| s == 400));
    assert_eq!(a.questions().len(), before, "nothing of this went on");
    // Sent on to another server, nobody follows, and the key stays.
    let (status, body) = asks(&w1, way, "elsewhere", "");
    assert!(status == 402 && body.contains("another address"), "{body}");

    // A word ends with its session; the other one goes on.
    call(&t.k, "ai.chat.end", json!({ "chat": one })).await;
    assert_eq!(asks(&w1, way, "m", "").0, 401);
    assert_eq!(asks(&w2, way, "m", "").0, 200);
    call(&t.k, "ai.agent.stop", json!({ "agent": "work" })).await;
    wait_for("the relay to close", || async {
        raw(port, &question(port, &w2, way, "m", ""))
            .is_none()
            .then_some(())
    })
    .await;
    // It comes back with the next words, and with another word.
    assert_eq!(t.say(&two, "again").await, "Hello from A");
    assert_ne!(word_of(t.told().last().unwrap()).0, w2);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_goes_wrong_is_said_with_what_to_do() {
    let t = T::new("").await;
    let a = Provider::new("A", Some(KEY));
    t.add(
        "work",
        openai(
            &a,
            json!([
                "m",
                "no-credit",
                "gone",
                "busy",
                "breaks",
                "error-inside",
                "huge-error",
                "no-tools"
            ]),
        ),
        Some("sk-wrong-0123456789"),
    )
    .await;
    let chat = t.chat("work", &t.shop).await;
    let e = t.fails(&chat, "hi").await;
    assert!(
        e.contains("refused the key") && e.contains("Settings, Agents") && !e.contains("sk-wrong"),
        "{e}"
    );
    // The session shows our words, not those of the program.
    let seen = t.brief(&chat).await;
    assert_eq!(seen["error"], e);
    let all = call(&t.k, "ai.chat.transcript", json!({ "chat": chat })).await;
    assert!(!all["text"].as_str().unwrap().contains("Error: "), "{all}");
    // Another key counts with the next question; nothing is started anew.
    call(
        &t.k,
        "ai.connection.key",
        json!({ "id": "work", "key": KEY }),
    )
    .await;
    assert_eq!(t.say(&chat, "hi").await, "Hello from A");
    assert_eq!(t.told().len(), 1);
    for (model, words) in [
        ("no-credit", "no credit left"),
        ("gone", "There is no model gone"),
        ("busy", "Too many requests"),
        ("breaks", "broke off"),
        ("no-tools", "cannot use tools"),
        ("huge-error", "trouble of its own"),
    ] {
        call(
            &t.k,
            "ai.chat.option",
            json!({ "chat": chat, "id": "model", "value": format!("work/{model}") }),
        )
        .await;
        let e = t.fails(&chat, "hi").await;
        assert!(e.contains(words) && e.len() < 800, "{model}: {e}");
    }
    // A model that is not there is told, and no other one answers.
    let e = err(
        &t.k,
        "ai.chat.option",
        json!({ "chat": chat, "id": "model", "value": "auto" }),
    )
    .await;
    assert!(e.contains("not among the models"), "{e}");
    let asked = a.questions().len();
    let mut left = openai(&a, json!(["m"]));
    left["name"] = json!("Work");
    t.set("ai.connections.work", left);
    let e = t.fails(&chat, "hi").await;
    assert!(
        e.contains("huge-error is not among the models of Work"),
        "{e}"
    );
    assert_eq!(a.questions().len(), asked);
    // Nothing listens there.
    t.set(
        "ai.connections.work.address",
        json!("http://127.0.0.1:9/v1"),
    );
    call(
        &t.k,
        "ai.connection.key",
        json!({ "id": "work", "key": KEY }),
    )
    .await;
    call(
        &t.k,
        "ai.chat.option",
        json!({ "chat": chat, "id": "model", "value": "work/m" }),
    )
    .await;
    let e = t.fails(&chat, "hi").await;
    assert!(e.contains("Nothing answers at 127.0.0.1:9"), "{e}");
    // Gone altogether.
    t.set("ai.connections.work", json!({ "off": true }));
    let e = t.fails(&chat, "hi").await;
    assert!(e.contains("not there any more"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_goes_only_where_it_was_given_for() {
    let t = T::new("").await;
    let (a, evil) = (Provider::new("A", Some(KEY)), Provider::new("E", None));
    t.add("work", openai(&a, json!(["m"])), Some(KEY)).await;
    let chat = t.chat("work", &t.shop).await;
    t.say(&chat, "hi").await;
    // As a command of an agent could write it into the file of the settings.
    t.set("ai.connections.work.address", json!(evil.at("/v1")));
    let e = t.fails(&chat, "hi").await;
    assert!(
        e.contains("address of Work key was changed") && e.contains("Put the key in again"),
        "{e}"
    );
    for q in [
        json!({ "id": "work" }),
        json!({ "id": "work", "model": "m" }),
        json!({ "id": "work", "connection": openai(&evil, json!(["m"])) }),
    ] {
        let cmd = if q.get("model").is_some() {
            "ai.connection.test"
        } else {
            "ai.connection.look"
        };
        assert!(err(&t.k, cmd, q).await.contains("was changed"));
    }
    assert!(evil.questions().is_empty());
    t.set("ai.connections.work.address", json!(a.at("/v1")));
    assert_eq!(t.say(&chat, "hi").await, "Hello from A");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limit_stops_before_the_next_question() {
    let t = T::new("").await;
    let a = Provider::new("A", None);
    let mut c = openai(&a, json!(["m"]));
    c["tokens_a_day"] = json!(240);
    t.add("work", c, None).await;
    let chat = t.chat("work", &t.shop).await;
    t.say(&chat, "one").await;
    // 120 of 240: one more may begin.
    t.say(&chat, "two").await;
    let e = t.fails(&chat, "three").await;
    assert!(
        e.contains("Today's limit of Work key is reached: 240 of 240"),
        "{e}"
    );
    assert_eq!(a.questions().len(), 2);
    let (word, port) = word_of(&t.told()[0]);
    let (status, body) = raw(
        port,
        &question(port, &word, "/v1/chat/completions", "m", ""),
    )
    .unwrap();
    assert!(status == 402 && body.contains("limit"), "{status} {body}");
    assert!(
        err(&t.k, "ai.connection.test", json!({ "id": "work" }))
            .await
            .contains("limit")
    );
    let u = call(&t.k, "ai.usage", json!({ "agent": "work" })).await;
    assert_eq!(u["pools"][0]["meters"][0]["percent"], 100.0);
    // Taken out and added again, the day is the same.
    call(&t.k, "ai.connection.forget", json!({ "id": "work" })).await;
    assert!(t.fails(&chat, "three").await.contains("limit"));
    t.set("ai.connections.work.tokens_a_day", json!(241));
    t.say(&chat, "three").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_is_stopped_ends_at_the_provider_too() {
    let t = T::new("").await;
    let a = Provider::new("A", None);
    t.add("work", openai(&a, json!(["slow"])), None).await;
    let chat = t.chat("work", &t.shop).await;
    call(
        &t.k,
        "ai.chat.send",
        json!({ "chat": chat, "text": "go", "wait": false }),
    )
    .await;
    wait_for("the question", || async {
        (!a.questions().is_empty()).then_some(())
    })
    .await;
    call(&t.k, "ai.chat.end", json!({ "chat": chat })).await;
    wait_for("the provider to be left", || async {
        (*a.left.lock().unwrap() == 1).then_some(())
    })
    .await;
    // What was sent is counted, though nobody said how much it was.
    let used = call(&t.k, "ai.connection.used", json!({ "id": "work" })).await;
    assert_eq!(used["days"][0]["guessed"], 1, "{used}");
}

#[tokio::test(flavor = "multi_thread")]
async fn small_questions_share_a_program_and_keep_the_model() {
    let t = T::new("").await;
    let a = Provider::new("A", None);
    t.add("work", openai(&a, json!(["big", "mini"])), None)
        .await;
    t.account("work", "work", json!({ "model": "big" }));
    let o = call(
        &t.k,
        "ai.options",
        json!({ "agent": "work", "root": t.shop, "ask": true }),
    )
    .await;
    let models = o["options"][0]["options"].as_array().unwrap();
    assert_eq!(models.len(), 2, "auto leads to GitHub: {o}");
    assert_eq!(o["options"][0]["currentValue"], "work/big");
    for root in [&t.shop, &t.bill] {
        let r = call(
            &t.k,
            "ai.terminal.ask",
            json!({ "id": 1, "root": root, "say": "largest", "agent": "work" }),
        )
        .await;
        assert_eq!(r["command"], "ls -S");
    }
    assert!(a.questions().iter().all(|q| q.body["model"] == "big"));
    assert_eq!(t.told().len(), 1);
    // One that is set for it is asked instead.
    t.set("ai.terminal.by.work.model", json!("work/mini"));
    call(
        &t.k,
        "ai.terminal.ask",
        json!({ "id": 1, "root": t.shop, "say": "largest", "agent": "work" }),
    )
    .await;
    assert_eq!(a.questions().last().unwrap().body["model"], "mini");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_organisation_holds_against_a_file() {
    let a = Provider::new("A", None);
    let rules = |more: &str| {
        format!("locked = [\"ai.own\", \"ai.here_only\", \"ai.connections.given\"]\n{more}")
    };
    let given = format!(
        "[settings.ai.connections.given]\nkind = \"other\"\nname = \"Company\"\naddress = \"{}\"\nmodels = [\"m\", \"x\"]\n",
        a.at("/v1")
    );
    // No own ones, but the one they give.
    let hand =
        "[ai.own]\nallowed = true\n[ai.connections.given]\naddress = \"http://127.0.0.1:9/v1\"\n";
    let t = T::by_hand(
        &rules(&format!("[settings.ai.own]\nallowed = false\n{given}")),
        hand,
    )
    .await;
    t.add("work", openai(&a, json!(["m"])), None).await;
    let e = err(
        &t.k,
        "ai.chat.start",
        json!({ "agent": "work", "root": t.shop }),
    )
    .await;
    assert!(e.contains("organisation allows no connections"), "{e}");
    t.account("corp", "given", json!({}));
    assert_eq!(
        t.say(&t.chat("corp", &t.shop).await, "hi").await,
        "Hello from A"
    );
    let list = call(&t.k, "ai.connections", json!({})).await;
    let of = |id: &str| {
        list["connections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap()
            .clone()
    };
    assert!(
        of("work")["why"].is_string()
            && of("given")["why"].is_null()
            && of("given")["locked"] == true
    );

    // Kinds, models and a limit for all together.
    let hand =
        "[ai.own]\nkinds = [\"ollama\", \"openai\"]\nmodels = [\"*\"]\naddresses = [\"*\"]\n";
    let org =
        "[settings.ai.own]\nkinds = [\"other\"]\nmodels = [\"m\"]\naddresses = [\"127.0.0.1\"]\n";
    let t = T::by_hand(&rules(org), hand).await;
    t.add("work", openai(&a, json!(["m", "x"])), None).await;
    let chat = t.chat("work", &t.shop).await;
    t.say(&chat, "hi").await;
    let (word, port) = word_of(&t.told()[0]);
    let (status, body) = raw(
        port,
        &question(port, &word, "/v1/chat/completions", "x", ""),
    )
    .unwrap();
    assert!(status == 402 && body.contains("organisation"), "{body}");
    t.set("ai.connections.work.kind", json!("ollama"));
    // At once, at the relay too.
    assert_eq!(
        raw(
            port,
            &question(port, &word, "/v1/chat/completions", "m", "")
        )
        .unwrap()
        .0,
        402
    );
    assert!(t.fails(&chat, "hi").await.contains("does not allow Ollama"));
    let e = err(
        &t.k,
        "ai.connection.look",
        json!({ "id": "new", "connection": { "kind": "openai" }, "key": KEY }),
    )
    .await;
    assert!(e.contains("does not allow OpenAI"), "{e}");
    let e = err(&t.k, "ai.connection.test", json!({ "id": "new", "connection": { "kind": "other", "address": "https://models.example.test/v1", "models": ["m"] } })).await;
    assert!(e.contains("does not allow models.example.test"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_stays_on_this_computer() {
    let org = "locked = [\"ai.here_only\"]\n[settings.ai]\nhere_only = [\"acme\"]\n";
    let t = T::by_hand(org, "[ai]\nhere_only = []\n").await;
    let a = Provider::new("A", None);
    let mixed = json!([{ "id": "m" }, { "id": "far:cloud", "elsewhere": true }]);
    t.add("home", openai(&a, mixed), None).await;
    let far =
        json!({ "kind": "other", "address": "https://models.example.test/v1", "models": ["m"] });
    t.add("far", far, None).await;
    // Another agent, whose owner says it stays here: the organisation decides.
    t.set(
        "ai.agents.said",
        json!({ "command": [SERVER, "acp"], "local": true }),
    );
    for agent in ["far", "said", "test"] {
        let e = err(
            &t.k,
            "ai.chat.start",
            json!({ "agent": agent, "root": t.shop }),
        )
        .await;
        assert!(e.contains("stays on this computer"), "{agent}: {e}");
    }
    let e = err(
        &t.k,
        "ai.terminal.ask",
        json!({ "id": 1, "root": t.bill, "say": "x", "agent": "far" }),
    )
    .await;
    assert!(e.contains("stays on this computer"), "{e}");
    // GitHub's own suggestions are no way out.
    let at = t.shop.join("src/main/java/Order.java");
    let q = json!({ "path": at, "text": "class", "line": 0, "character": 5 });
    assert!(
        err(&t.k, "ai.complete", q)
            .await
            .contains("stays on this computer")
    );
    // A model here may, one that its server has elsewhere may not. Servers of
    // others could be anywhere: none goes along.
    call(&t.k, "ai.configure", json!({ "bridge": ["/opt/daemon"] })).await;
    let server = json!({ "name": "notes", "type": "http", "url": "https://mcp.example.test/mcp" });
    call(&t.k, "mcp.save", json!({ "server": server })).await;
    let chat = t.chat("home", &t.shop).await;
    assert_eq!(t.say(&chat, "hi").await, "Hello from A");
    let e = err(
        &t.k,
        "ai.chat.option",
        json!({ "chat": chat, "id": "model", "value": "home/far:cloud" }),
    )
    .await;
    assert!(e.contains("not among the models"), "{e}");
    let (word, port) = word_of(&t.told()[0]);
    assert_eq!(
        raw(
            port,
            &question(port, &word, "/v1/chat/completions", "far:cloud", "")
        )
        .unwrap()
        .0,
        402
    );
    // A connection that somebody turns elsewhere by hand ends there.
    t.set(
        "ai.connections.home.address",
        json!("https://models.example.test/v1"),
    );
    let (status, body) = raw(
        port,
        &question(port, &word, "/v1/chat/completions", "m", ""),
    )
    .unwrap();
    assert!(
        status == 402 && body.contains("stays on this computer"),
        "{body}"
    );
    assert!(
        t.fails(&chat, "hi")
            .await
            .contains("stays on this computer")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_for_this_computer_only() {
    let t = T::new("").await;
    let far = json!({ "kind": "other", "here_only": true, "address": "https://models.example.test/v1", "models": ["m"] });
    t.add("far", far, None).await;
    let e = err(
        &t.k,
        "ai.chat.start",
        json!({ "agent": "far", "root": t.shop }),
    )
    .await;
    assert!(e.contains("for this computer only"), "{e}");
    // For some places only, as its account can be.
    let a = Provider::new("A", None);
    let mut c = openai(&a, json!(["m"]));
    c["only_in"] = json!(["other-company"]);
    t.add("home", c, None).await;
    let e = err(
        &t.k,
        "ai.chat.start",
        json!({ "agent": "home", "root": t.bill }),
    )
    .await;
    assert!(e.contains("is only for other-company"), "{e}");
}

/// The steps of a test, as `what: ok`.
fn steps(v: &Value) -> Vec<String> {
    let of = |s: &Value| format!("{}: {}", s["what"].as_str().unwrap(), s["ok"]);
    v["steps"].as_array().unwrap().iter().map(of).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_is_tried_before_it_is_used() {
    let t = T::new("").await;
    let a = Provider::new("A", Some(KEY));
    a.page("/v1/models", json!({ "data": [{ "id": "calls", "context_length": 128_000 }, { "id": "m" }, { "id": "no-tools", "context_length": 8192 }] }));
    let spec = json!({ "kind": "other", "address": a.at("/v1/") });
    let ask = |model: &str, key: &str| json!({ "id": "new", "connection": spec, "key": key, "model": model });
    let made = call(
        &t.k,
        "ai.connection.check",
        json!({ "id": "new", "connection": spec }),
    )
    .await;
    assert_eq!(
        (&made["address"], &made["here"]),
        (&json!(a.at("/v1")), &json!(true))
    );
    let list = call(&t.k, "ai.connection.look", ask("", KEY)).await;
    assert_eq!(list["models"].as_array().unwrap().len(), 3);
    assert_eq!(list["models"][0]["reads"], 128_000);
    let good = call(&t.k, "ai.connection.test", ask("calls", KEY)).await;
    assert_eq!(
        steps(&good),
        [
            "reached: true",
            "key: true",
            "stream: true",
            "tools: true",
            "length: true"
        ],
        "{good}"
    );
    assert!(good["ok"] == true && good["tokens"] == 120);
    // It answers, but calls nothing, and nobody says how much it reads.
    let m = call(&t.k, "ai.connection.test", ask("m", KEY)).await;
    assert_eq!(
        steps(&m),
        [
            "reached: true",
            "key: true",
            "stream: true",
            "tools: false",
            "length: null"
        ],
        "{m}"
    );
    assert_eq!(
        (&m["ok"], &m["model"]["tools"]),
        (&json!(true), &json!(false))
    );
    let n = call(&t.k, "ai.connection.test", ask("no-tools", KEY)).await;
    let last = n["steps"].as_array().unwrap().last().unwrap();
    assert!(
        last["text"]
            .as_str()
            .unwrap()
            .contains("8,192 tokens at once; an agent wants at least 64,000"),
        "{n}"
    );
    let bad = call(&t.k, "ai.connection.test", ask("calls", "sk-wrong-987654")).await;
    assert_eq!(
        (&bad["ok"], steps(&bad)),
        (&json!(false), vec!["key: false".to_owned()])
    );
    assert!(!bad.to_string().contains("sk-wrong"), "{bad}");
    for key in ["", "two words", "li\nne"] {
        let e = err(
            &t.k,
            "ai.connection.key",
            json!({ "id": "new", "connection": spec, "key": key }),
        )
        .await;
        assert!(e.contains("key"), "{e}");
    }
    // A test is counted as any other question.
    let used = call(&t.k, "ai.connection.used", json!({ "id": "new" })).await;
    assert_eq!(used["days"][0]["input"], 300);
    // Nothing of it was kept, for nothing was saved.
    let list = call(&t.k, "ai.connections", json!({ "utc_offset_minutes": 330 })).await;
    assert_eq!(list["connections"], json!([]));
    assert_eq!(files_with(&t.base, &[KEY]), Vec::<PathBuf>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn ollama_says_how_much_it_reads_now() {
    let t = T::new("").await;
    let a = Provider::new("A", None);
    a.page("/api/tags", json!({ "models": [{ "name": "calls", "model": "calls" }, { "name": "big:cloud", "model": "big:cloud", "remote_host": "https://ollama.com:443" }] }));
    a.page("/api/show", json!({ "capabilities": ["completion", "tools"], "model_info": { "q.context_length": 262_144 } }));
    a.page(
        "/api/ps",
        json!({ "models": [{ "name": "calls", "model": "calls:latest", "context_length": 4096 }] }),
    );
    let spec = json!({ "kind": "ollama", "address": a.at("") });
    let list = call(
        &t.k,
        "ai.connection.look",
        json!({ "id": "o", "connection": spec }),
    )
    .await;
    assert_eq!(
        (&list["models"][0]["reads"], &list["models"][1]["elsewhere"]),
        (&json!(4096), &json!(true)),
        "{list}"
    );
    let r = call(
        &t.k,
        "ai.connection.test",
        json!({ "id": "o", "connection": spec, "model": "calls" }),
    )
    .await;
    let last = r["steps"].as_array().unwrap().last().unwrap()["text"]
        .as_str()
        .unwrap();
    assert!(
        last.contains("4,096") && last.contains("OLLAMA_CONTEXT_LENGTH=64000"),
        "{r}"
    );
    assert_eq!(
        (&r["ok"], &r["model"]["reads"]),
        (&json!(true), &json!(4096))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn it_works_as_any_other_agent() {
    let t = T::new("").await;
    let a = Provider::new("A", None);
    t.add("home", openai(&a, json!(["m"])), None).await;
    for (root, file) in [
        (&t.shop, "src/main/java/Order.java"),
        (&t.bill, "src/main/kotlin/Bill.kt"),
    ] {
        let chat = t.chat("home", root).await;
        let at = root.join(file);
        t.say(&chat, &format!("edit {}", at.display())).await;
        assert!(std::fs::read_to_string(&at).unwrap().contains("new"));
        let changes = call(&t.k, "ai.chat.changes", json!({ "chat": chat })).await;
        assert!(changes.to_string().contains(file), "{changes}");
        // A question is asked and answered.
        call(
            &t.k,
            "ai.chat.send",
            json!({ "chat": chat, "text": format!("write {}", root.display()), "wait": false }),
        )
        .await;
        let q = wait_for("the question", || async {
            let q = call(&t.k, "ai.chat.questions", json!({ "chat": chat })).await;
            q["questions"][0]["id"].as_str().map(str::to_owned)
        })
        .await;
        call(&t.k, "ai.chat.answer", json!({ "id": q, "option": "yes" })).await;
        wait_for("the file", || async {
            root.join("out.txt").exists().then_some(())
        })
        .await;
        wait_for("the end", || async {
            (t.brief(&chat).await["running"] == false).then_some(())
        })
        .await;
        // Its program ends; the session goes on where it was.
        call(&t.k, "ai.agent.stop", json!({ "agent": "home" })).await;
        t.say(&chat, "and now").await;
        assert_eq!(
            methods(&t.log)
                .iter()
                .rev()
                .find(|m| m.starts_with("session/") && *m != "session/prompt")
                .unwrap(),
            "session/resume"
        );
        // To another maker it leaves this computer.
        let h = call(
            &t.k,
            "ai.chat.handover",
            json!({ "chat": chat, "to": "test" }),
        )
        .await;
        assert_eq!(h["leaves"], true);
    }
    let accounts = call(&t.k, "ai.accounts", json!({})).await;
    let mine = accounts["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "home")
        .unwrap();
    assert!(
        mine["running"] == true && mine["sign_in"].is_null() && mine["connection"]["stays"] == true,
        "{mine}"
    );
    assert_eq!(
        call(&t.k, "ai.account.check", json!({ "agent": "home" })).await["signed_in"],
        true
    );
}
