//! Instructions of the person (ADR-0130): for just the agents and places
//! chosen, counting from the next message, never told twice, and brought by an
//! agent only after the person read them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::path::Path;

use common::*;
use core_kernel::Kernel;
use serde_json::{Value, json};

const SERVER: &str = env!("CARGO_BIN_EXE_ai-test-server");

fn account(base: &Path, id: &str, kind: &str) -> String {
    format!(
        "[settings.ai.agents.{id}]\nkind = \"{kind}\"\ncommand = [{}, \"acp\"]\nenv = {{ AI_TEST_LOG = {} }}\n",
        toml_str(SERVER),
        toml_str(&base.join("server.log").to_string_lossy()),
    )
}

async fn told(k: &Kernel, agent: &str, dir: &Path) -> Value {
    call(k, "ai.instructions", json!({ "agent": agent, "repo": dir })).await
}

async fn keep(k: &Kernel, rule: Value) -> String {
    let r = call(k, "ai.rules.save", json!({ "rule": rule })).await;
    r["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_counts_from_the_next_message_for_those_chosen() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let more = [
        account(&base, "work", "copilot"),
        account(&base, "mine", "codex"),
    ]
    .concat();
    policy(&base, 0, &more);
    let dir = repo(&base, "shop");
    let other = repo(&base, "other");
    write(&dir, "AGENTS.md", "## Build\nUse Gradle.\n");
    let k = start(&base).await;
    set(
        &k,
        "ai.ready.instructions",
        json!({ "tools": false, "reading": false }),
    );

    let words = json!({ "title": "Words", "text": "Answer in short.", "agents": ["kind:codex"] });
    let id = keep(&k, words.clone()).await;
    assert_eq!(id, "words");
    let here = json!({ "title": "Tests", "text": "Kotest and JUnit.", "projects": [other], "files": ["*.kt"] });
    keep(&k, here).await;

    // Codex reads AGENTS.md by itself; an agent nobody knows does not.
    let mine = told(&k, "mine", &dir).await;
    let text = mine["text"].as_str().unwrap();
    assert!(
        text.contains("Answer in short.") && !text.contains("Gradle"),
        "{text}"
    );
    assert!(!text.contains("Kotest"), "{text}");
    let test = told(&k, "test", &dir).await;
    let text = test["text"].as_str().unwrap();
    assert!(
        text.contains("Gradle") && !text.contains("Answer in short."),
        "{text}"
    );
    let there = told(&k, "test", &other).await;
    let text = there["text"].as_str().unwrap();
    assert!(
        text.contains("files like `*.kt`") && text.contains("Kotest"),
        "{text}"
    );
    let l = call(&k, "ai.rules.list", json!({ "roots": [dir] })).await;
    let of = |id: &str| {
        let t = l["told"].as_array().unwrap();
        t.iter().find(|t| t["agent"] == id).cloned().unwrap()
    };
    assert_eq!(of("work")["letters"], 0);
    assert_eq!(of("work")["itself"], json!([dir.join("AGENTS.md")]));

    // A session is told once, and again only what changed.
    let q = json!({ "agent": "mine", "root": dir });
    let chat = call(&k, "ai.chat.start", q).await["chat"].clone();
    let say = async || {
        let q = json!({ "chat": chat, "text": "hello", "wait": true });
        call(&k, "ai.chat.send", q).await;
    };
    let sent = async || {
        let r = call(&k, "ai.chat.rules", json!({ "chat": chat })).await;
        r["text"].as_str().map(str::to_owned)
    };
    assert_eq!(sent().await, None);
    say().await;
    assert!(sent().await.unwrap().contains("Answer in short."));
    say().await;
    let rule = |more: Value| {
        let mut r = words.clone();
        r["id"] = json!(id);
        for (key, v) in more.as_object().unwrap() {
            r[key] = v.clone();
        }
        r
    };
    keep(&k, rule(json!({ "text": "Answer at length." }))).await;
    say().await;
    assert!(sent().await.unwrap().contains("Answer at length."));
    // Not for this one any more: it is told that the earlier ones ended.
    keep(&k, rule(json!({ "agents": ["kind:copilot"] }))).await;
    say().await;
    assert_eq!(sent().await.unwrap(), "");
    let log = std::fs::read_to_string(base.join("server.log")).unwrap();
    let count = |w: &str| log.matches(w).count();
    assert_eq!(count("Answer in short."), 1, "once");
    assert_eq!(count("Answer at length."), 1, "once");
    assert_eq!(count("do not count any more"), 1);

    // One that is off, all of them off, and the files of projects off.
    let one = rule(json!({ "agents": [] }));
    keep(&k, one).await;
    assert!(
        told(&k, "work", &dir).await["text"]
            .to_string()
            .contains("Answer")
    );
    keep(&k, rule(json!({ "agents": [], "off": true }))).await;
    assert_eq!(told(&k, "work", &dir).await["text"], "");
    set(&k, "ai.instructions.from_projects", json!(false));
    assert_eq!(told(&k, "test", &dir).await["text"], "");
    set(&k, "ai.instructions.own", json!(false));
    assert_eq!(told(&k, "test", &other).await["text"], "");
    call(&k, "ai.rules.remove", json!({ "id": id })).await;
    assert!(
        !base
            .join("home/settings/instructions/own/words.md")
            .exists()
    );
    let gone = err(&k, "ai.rules.save", json!({ "rule": rule(json!({})) })).await;
    assert!(gone.contains("is gone"), "{gone}");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn what_an_agent_writes_is_read_by_the_person_first() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let k = start(&base).await;
    let q = json!({ "agent": "test", "root": dir });
    let chat = call(&k, "ai.chat.start", q).await["chat"].clone();
    let (h, turn) = (k.handle(), json!({ "chat": chat, "text": "wait" }));
    let turn = tokio::spawn(async move { h.plugins().invoke("ai.chat.send", turn).await });
    wait_for("the turn", || async {
        let l = call(&k, "ai.chat.list", json!({})).await.to_string();
        l.contains("\"running\":true").then_some(())
    })
    .await;
    // Asks, answers as told, and gives the question and what came of it.
    let write = async |args: Value, pick: &str| {
        let q = json!({ "session": chat, "name": "instruction_write", "arguments": args });
        let h = k.handle();
        let work =
            tokio::spawn(async move { h.plugins().invoke("ai.tools.call", q).await.unwrap() });
        let q = wait_for("a question", || async {
            assert!(!work.is_finished(), "it did not ask");
            let q = call(&k, "ai.chat.questions", json!({ "chat": chat })).await;
            q["questions"].as_array().unwrap().first().cloned()
        })
        .await;
        let a = json!({ "id": q["id"], "option": pick });
        call(&k, "ai.chat.answer", a).await;
        (q.to_string(), work.await.unwrap())
    };
    let file = dir.join("AGENTS.md");
    let read = || std::fs::read_to_string(&file).unwrap();

    let draft = json!({ "text": "# Shop\n\n## Build\nGradle, Java 21 and Kotlin." });
    let (_, r) = write(draft.clone(), "reject_once").await;
    assert_eq!((&r["failed"], file.exists()), (&json!(true), false));
    let (q, r) = write(draft, "allow_once").await;
    assert!(
        q.contains("Java 21 and Kotlin") && q.contains("Into AGENTS.md"),
        "{q}"
    );
    assert_eq!(r["failed"], false, "{r}");
    assert_eq!(read(), "# Shop\n\n## Build\nGradle, Java 21 and Kotlin.\n");

    // One section more, and one in place of another.
    let tests = json!({ "title": "Tests", "text": "JUnit.", "project": true });
    let (q, _) = write(tests, "project").await;
    assert!(q.find("\"project\"") < q.find("\"everywhere\""), "{q}");
    let (q, _) = write(json!({ "title": "build", "text": "Maven." }), "project").await;
    assert!(q.contains("would be replaced"), "{q}");
    assert_eq!(
        read(),
        "# Shop\n\n## build\n\nMaven.\n\n## Tests\n\nJUnit.\n"
    );

    // Only here, for the person; then changed without asking where again.
    let (_, r) = write(json!({ "title": "Words", "text": "Short." }), "here").await;
    assert_eq!(r["failed"], false, "{r}");
    let (q, _) = write(json!({ "title": "Words", "text": "Long." }), "allow_once").await;
    assert!(
        q.contains("It changes your instruction") && !q.contains("everywhere"),
        "{q}"
    );
    let l = call(&k, "ai.rules.list", json!({ "roots": [dir] })).await;
    let own = l["own"].as_array().unwrap();
    assert_eq!(own.len(), 1);
    assert_eq!(
        (&own[0]["text"], &own[0]["projects"]),
        (&json!("Long."), &json!([dir]))
    );
    call(&k, "ai.chat.cancel", json!({ "chat": chat })).await;
    let _ = turn.await.unwrap();
    k.shutdown().await.unwrap();
}

/// A session of before the instructions, or one marked as told without being
/// so, hears them with its next message, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_of_before_is_told_too() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let k = start(&base).await;
    let q = json!({ "agent": "test", "root": dir });
    let chat = call(&k, "ai.chat.start", q).await["chat"].clone();
    let q = json!({ "chat": chat, "text": "hello", "wait": true });
    call(&k, "ai.chat.send", q.clone()).await;
    k.shutdown().await.unwrap();

    let at = base.join("home/agents/sessions");
    let at = at.join(chat.as_str().unwrap()).join("about.json");
    let mut about: Value = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
    let told = about.as_object_mut().unwrap().remove("rules_said").unwrap();
    about["rules_told"] = told;
    std::fs::write(&at, about.to_string()).unwrap();
    std::fs::write(&log, "").unwrap();

    let k = start(&base).await;
    call(&k, "ai.chat.send", q.clone()).await;
    call(&k, "ai.chat.send", q).await;
    let said: Vec<bool> = received(&log)
        .iter()
        .filter(|m| m["method"] == "session/prompt")
        .map(|m| m.to_string().contains("Read only what is needed"))
        .collect();
    assert_eq!(said, [true, false]);
    k.shutdown().await.unwrap();
}
