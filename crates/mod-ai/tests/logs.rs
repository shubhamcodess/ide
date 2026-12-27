#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Logs of what runs here, attached to a session (ADR-0112), through the
//! kernel: found by the agent or given by the person, read in parts, without
//! secrets, and new errors told as it is set.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::*;
use core_kernel::Kernel;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde_json::{Value, json};

/// Plays the run module: `pay` runs on 8080, `till` does not run.
#[derive(Default)]
struct Runs {
    root: Mutex<String>,
    lines: Mutex<Vec<String>>,
    /// Processes above an application started in a terminal.
    above: Mutex<Vec<u64>>,
    /// The last line before the newest start.
    began: Mutex<u64>,
}

impl Runs {
    fn say(&self, line: &str) {
        self.lines.lock().unwrap().push(line.to_owned());
    }
}

#[async_trait]
impl Module for Runs {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(
            r#"
            [plugin]
            id = "test.runs"
            version = "0.1.0"
            api = "^1.5"
            kind = "builtin"
            [contributes]
            commands = ["run.profile.list", "run.list", "run.logs", "run.outside"]
            "#,
        )
        .unwrap()
    }

    async fn invoke(
        &self,
        _: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        let root = self.root.lock().unwrap().clone();
        Ok(match command {
            "run.profile.list" => json!({ "profiles": [
                { "run": "w/pay", "name": "pay", "ws": "w", "root": root, "main": "shop.PayApp" },
                { "run": "w/till", "name": "till", "ws": "w", "root": root, "main": "shop.TillKt" },
            ]}),
            "run.list" => json!({ "runs": [
                { "run": "w/pay", "name": "pay", "status": "running", "ports": { "http": 8080 },
                  "command": "java -cp x shop.PayApp" },
            ]}),
            "run.outside" => {
                let above = self.above.lock().unwrap().clone();
                if above.is_empty() {
                    json!({ "outside": [] })
                } else {
                    json!({ "outside": [{ "pid": 1, "name": "shop.StockApp", "root": root,
                        "ports": [9090], "above": above }] })
                }
            }
            "run.logs" => {
                if p["run"] != "w/pay" {
                    return Err(PluginError::Failed("has not been started".to_owned()));
                }
                let after = p["after"].as_u64().unwrap_or(0);
                let word = p["query"].as_str().unwrap_or_default().to_owned();
                let lines = self.lines.lock().unwrap().clone();
                let list: Vec<Value> = (1u64..)
                    .zip(&lines)
                    .filter(|(n, l)| *n > after && l.contains(&word))
                    .map(|(n, l)| json!({ "n": n, "text": l }))
                    .collect();
                json!({ "status": "running", "lines": list, "last": lines.len(),
                    "began": *self.began.lock().unwrap() })
            }
            other => return Err(PluginError::UnknownCommand(other.to_owned())),
        })
    }
}

async fn begin(base: &Path, more: &str) -> (Kernel, Arc<Runs>, String, PathBuf) {
    policy(base, 0, more);
    let repo = repo(base, "svc");
    let runs = Arc::new(Runs::default());
    *runs.root.lock().unwrap() = repo.to_string_lossy().into_owned();
    let k = start_with(base, vec![Arc::clone(&runs) as Arc<dyn Module>]).await;
    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": repo }),
    )
    .await;
    (k, runs, c["chat"].as_str().unwrap().to_owned(), repo)
}

async fn tool(k: &Kernel, chat: &str, name: &str, args: Value) -> (String, bool) {
    let q = json!({ "session": chat, "name": name, "arguments": args });
    let v = call(k, "ai.tools.call", q).await;
    (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
}

async fn attached(k: &Kernel, chat: &str) -> Vec<Value> {
    let v = call(k, "ai.logs", json!({})).await;
    v["logs"][chat].as_array().cloned().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_finds_the_application_and_reads_on() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let (k, runs, chat, repo) = begin(&base, "").await;
    runs.say("Started PayApp, db.password=made-up");
    for what in ["8080", "PayApp", "pay", ""] {
        let (text, failed) = tool(&k, &chat, "log_attach", json!({ "what": what })).await;
        assert!(!failed && text.contains("run_logs"), "{what}: {text}");
    }
    let of = attached(&k, &chat).await;
    assert_eq!(of.len(), 1);
    assert_eq!(
        (&of[0]["run"], &of[0]["by_agent"]),
        (&json!("w/pay"), &json!(true))
    );
    // A port nobody knows of but the application, which says it.
    runs.say("also listens on 9191");
    let (text, failed) = tool(&k, &chat, "log_attach", json!({ "what": "9191" })).await;
    assert!(!failed, "{text}");
    let (text, failed) = tool(&k, &chat, "log_attach", json!({ "what": "ghost" })).await;
    assert!(failed && text.contains("pay (runs, port 8080)"), "{text}");

    // The whole, then only what is new; secrets are not told.
    let (text, _) = tool(&k, &chat, "run_logs", json!({})).await;
    assert!(
        text.contains("Started") && !text.contains("made-up"),
        "{text}"
    );
    let (text, _) = tool(&k, &chat, "run_logs", json!({ "new": true })).await;
    assert!(text.starts_with("Nothing new"), "{text}");
    runs.say("GET /pay 200");
    let (text, _) = tool(&k, &chat, "run_logs", json!({ "new": true })).await;
    assert_eq!(text.trim(), "GET /pay 200");

    // Started again, it stays attached and says so.
    *runs.began.lock().unwrap() = 3;
    runs.say("Started PayApp again");
    let (text, _) = tool(&k, &chat, "run_logs", json!({ "new": true })).await;
    assert_eq!(text.trim(), "[it was started again]\nStarted PayApp again");

    // New errors are counted until the agent looks.
    runs.say("10:00 ERROR shop.Pay : no card");
    runs.say("\tat shop.Pay.run(Pay.java:4)");
    let one = wait_for("the error", || async {
        attached(&k, &chat)
            .await
            .into_iter()
            .find(|o| o["errors"] == 1)
    })
    .await;
    assert!(one["last_error"].as_str().unwrap().contains("no card"));
    assert_eq!(one["state"], "running");
    tool(&k, &chat, "run_logs", json!({ "new": true })).await;
    assert_eq!(attached(&k, &chat).await[0]["errors"], 0);

    // A new session has what was picked for it from its first words on.
    let start = json!({ "agent": "test", "root": repo, "text": "hello",
        "logs": [{ "run": "w/pay", "name": "pay" }] });
    let new = call(&k, "ai.chat.start", start).await["chat"].clone();
    assert_eq!(attached(&k, new.as_str().unwrap()).await.len(), 1);

    wait_for("its answer", || async {
        let all = events(&k, "ai").await;
        all.iter().any(|(t, ..)| t == "ai.chat.turn").then_some(())
    })
    .await;

    // Taken off by the person.
    let off = json!({ "chat": chat, "run": "w/pay", "on": false });
    call(&k, "ai.logs.attach", off).await;
    assert!(attached(&k, &chat).await.is_empty());
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organisation_leaves_attaching_to_the_person() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let more = "locked = [\"ai.logs\"]\n[settings.ai.logs]\nattach = \"never\"\ntell = \"next\"\n";
    let (k, runs, chat, _) = begin(&base, more).await;
    runs.say("10:00 ERROR shop.Pay : no card");
    for (name, args) in [
        ("log_attach", json!({ "what": "pay" })),
        ("run_logs", json!({ "name": "pay" })),
    ] {
        let (text, failed) = tool(&k, &chat, name, args).await;
        assert!(failed && text.contains("only the person"), "{text}");
    }
    let on = json!({ "chat": chat, "run": "w/pay" });
    call(&k, "ai.logs.attach", on).await;
    assert_eq!(attached(&k, &chat).await[0]["name"], "pay");
    let (text, failed) = tool(&k, &chat, "run_logs", json!({})).await;
    assert!(!failed && text.contains("no card"), "{text}");

    let log = base.join("server.log");
    // The agent is told of it once, with what the person says; the errors too.
    runs.say("10:01 ERROR shop.Pay : no money");
    wait_for("the error", || async {
        (attached(&k, &chat).await[0]["errors"] == 1).then_some(())
    })
    .await;
    let prompts = || -> Vec<String> {
        let all = received(&log).into_iter();
        all.filter(|m| m["method"] == "session/prompt")
            .map(|m| m["params"]["prompt"].to_string())
            .collect()
    };
    let say = json!({ "chat": chat, "text": "hello" });
    let r = call(&k, "ai.chat.send", say.clone()).await;
    assert_eq!(r["reply"], "echo: hello");
    let told = prompts().pop().unwrap();
    assert!(
        told.contains("run_logs") && told.contains("no money"),
        "{told}"
    );
    call(&k, "ai.chat.send", say).await;
    assert!(!prompts().pop().unwrap().contains("run_logs"));
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn asked_first_and_told_by_itself_once() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let more = "[settings.ai.logs]\nattach = \"ask\"\ntell = \"itself\"\n";
    let (k, runs, chat, _) = begin(&base, more).await;
    let (text, failed) = tool(&k, &chat, "run_logs", json!({ "name": "pay" })).await;
    assert!(failed && text.contains("log_attach"), "{text}");
    let (text, failed) = tool(&k, &chat, "log_attach", json!({ "what": "pay" })).await;
    assert!(failed && text.contains("nobody to ask"), "{text}");
    assert!(attached(&k, &chat).await.is_empty());

    call(
        &k,
        "ai.logs.attach",
        json!({ "chat": chat, "run": "w/pay" }),
    )
    .await;
    runs.say("10:00 ERROR shop.Pay : no card");
    let turns = async || {
        let all = events(&k, "ai").await;
        all.iter().filter(|(t, ..)| t == "ai.chat.turn").count()
    };
    wait_for("the agent to be told", || async {
        (turns().await == 1).then_some(())
    })
    .await;
    // Another error does not start another turn before the person speaks.
    runs.say("10:01 ERROR shop.Pay : no card again");
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(turns().await, 1);
    k.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_is_found_by_its_application_and_any_other_is_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let (k, runs, chat, repo) = begin(&base, "").await;
    let open = |title: &str, line: &str| json!({ "cwd": repo, "program": "/bin/sh", "args": ["-c", line], "title": title });
    let app = "echo hello; echo '10:00 ERROR no stock'; echo '  at shop.Stock'; echo bye; sleep 60";
    let app = call(&k, "terminal.open", open("stock", app)).await;
    call(&k, "terminal.open", open("private", "echo mine; sleep 60")).await;

    // Not known as an application, it is asked for as any other.
    let (text, failed) = tool(&k, &chat, "log_attach", json!({ "what": "stock" })).await;
    assert!(failed && text.contains("nobody to ask"), "{text}");
    runs.above
        .lock()
        .unwrap()
        .push(app["pid"].as_u64().unwrap());
    let (text, failed) = tool(&k, &chat, "log_attach", json!({ "what": "9090" })).await;
    assert!(!failed && text.contains("terminal_read"), "{text}");
    let (text, failed) = tool(&k, &chat, "log_attach", json!({ "what": "private" })).await;
    assert!(failed && text.contains("nobody to ask"), "{text}");
    assert_eq!(attached(&k, &chat).await.len(), 1);

    let errors = json!({ "errors": true });
    let text = wait_for("the output", || async {
        let (text, _) = tool(&k, &chat, "terminal_read", errors.clone()).await;
        text.contains("Stock").then_some(text)
    })
    .await;
    assert!(text.contains("no stock") && !text.contains("hello") && !text.contains("bye"));
    let (text, _) = tool(&k, &chat, "terminal_read", json!({ "new": true })).await;
    assert!(text.starts_with("Nothing new"), "{text}");

    // Closed, it is gone here too.
    call(&k, "terminal.close", json!({ "id": app["id"] })).await;
    wait_for("it to go", || async {
        attached(&k, &chat).await.is_empty().then_some(())
    })
    .await;
    k.shutdown().await.unwrap();
}
