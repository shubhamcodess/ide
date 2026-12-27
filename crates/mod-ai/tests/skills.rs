#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Skills (ADR-0118), through the kernel: found, agreed to, told, read and
//! picked; one's own are written, copied and removed.

mod common;

use std::path::Path;

use common::*;
use core_kernel::Kernel;
use serde_json::{Value, json};

fn text(name: &str, about: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {about}\n---\n\n{body}\n")
}

async fn all(k: &Kernel, dir: &Path) -> Vec<Value> {
    let v = call(k, "ai.skills.list", json!({ "roots": [dir] })).await;
    let mut l = v["skills"].as_array().unwrap().clone();
    // The person's real folders are not a matter of this test.
    l.retain(|s| s["from"] != "tool");
    l
}

async fn read(k: &Kernel, chat: &str, name: &str) -> (String, bool) {
    let q = json!({ "session": chat, "name": "skill_read", "arguments": { "name": name } });
    let v = call(k, "ai.tools.call", q).await;
    (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
}

/// What the agent was sent last, as one text.
fn sent(log: &Path) -> String {
    let l = received(log);
    let last = l.iter().rev().find(|m| m["method"] == "session/prompt");
    last.unwrap()["params"]["prompt"].to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn skills_are_found_agreed_to_told_and_picked() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let at = ".agents/skills/order-tests";
    let words = text(
        "order-tests",
        "Tests of orders in Java and Kotlin",
        "Use Testcontainers.",
    );
    write(&dir, &format!("{at}/SKILL.md"), &words);
    write(&dir, &format!("{at}/run.sh"), "echo 1\n");
    let k = start(&base).await;

    // One of one's own, and what is wrong with a bad one is said.
    let bad = err(&k, "ai.skills.save", json!({ "text": "# no head" })).await;
    assert!(bad.contains("head"), "{bad}");
    let own = text("release-notes", "Write release notes", "Short lines.");
    call(&k, "ai.skills.save", json!({ "text": own })).await;
    let l = all(&k, &dir).await;
    assert_eq!(
        (&l[0]["stands"], &l[1]["stands"]),
        (&json!("asks"), &json!("on"))
    );

    // A program is not for the agent before the person said yes to it.
    let q = json!({ "agent": "test", "root": dir });
    let c = call(&k, "ai.chat.start", q).await;
    let chat = c["chat"].as_str().unwrap();
    let (t, failed) = read(&k, chat, "order-tests").await;
    assert!(failed && t.contains("agreed"), "{t}");
    let say =
        |t: &str, pieces: Value| json!({ "chat": chat, "text": t, "pieces": pieces, "wait": true });
    call(&k, "ai.chat.send", say("hello", json!([]))).await;
    let s = sent(&log);
    assert!(
        s.contains("- release-notes: Write") && !s.contains("order-tests"),
        "{s}"
    );
    let old = json!({ "roots": [dir], "dir": l[0]["dir"], "sum": "other" });
    assert!(err(&k, "ai.skills.allow", old).await.contains("changed"));
    let yes = json!({ "roots": [dir], "dir": l[0]["dir"], "sum": l[0]["sum"] });
    call(&k, "ai.skills.allow", yes).await;
    let (t, failed) = read(&k, chat, "order-tests").await;
    assert!(
        !failed && t.contains("Testcontainers") && t.contains("run.sh"),
        "{t}"
    );

    // Told anew when the list changed, and not again when it did not.
    call(&k, "ai.chat.send", say("more", json!([]))).await;
    assert!(sent(&log).contains("- order-tests: Tests of orders"));
    let picked = json!([{ "title": "order-tests", "at": { "kind": "skill" } }]);
    call(&k, "ai.chat.send", say("go", picked)).await;
    let s = sent(&log);
    assert!(
        s.contains("work by the skill `order-tests`") && s.contains("Testcontainers"),
        "{s}"
    );
    assert!(!s.contains("Skills you can use"), "{s}");
    let gone = json!([{ "title": "nothing", "at": { "kind": "skill" } }]);
    assert!(
        err(&k, "ai.chat.send", say("go", gone))
            .await
            .contains("no skill")
    );

    // Changed since: it asks again.
    write(&dir, &format!("{at}/run.sh"), "echo 2\n");
    assert!(read(&k, chat, "order-tests").await.1);

    // From the project to one's own, and one's own to the project.
    let l = all(&k, &dir).await;
    let take = json!({ "roots": [dir], "dir": l[0]["dir"], "sum": l[0]["sum"] });
    call(&k, "ai.skills.take", take).await;
    let give = json!({ "name": "release-notes", "root": dir });
    call(&k, "ai.skills.give", give).await;
    assert!(dir.join(".agents/skills/release-notes/SKILL.md").is_file());
    let how: Vec<String> = all(&k, &dir)
        .await
        .iter()
        .map(|s| format!("{} {} {}", s["name"], s["from"], s["stands"]).replace('"', ""))
        .collect();
    assert_eq!(
        how,
        [
            // The yes for the copy is for the same content.
            "order-tests project on",
            "release-notes project on",
            "order-tests own behind",
            "release-notes own behind",
        ]
    );
    // Renamed, then removed.
    let new = text("notes", "Write release notes", "Short.");
    call(
        &k,
        "ai.skills.save",
        json!({ "text": new, "was": "release-notes" }),
    )
    .await;
    call(&k, "ai.skills.remove", json!({ "name": "notes" })).await;
    let l = all(&k, &dir).await;
    assert_eq!(l.iter().filter(|s| s["from"] == "own").count(), 1);

    // From a repository: looked at first, taken after.
    let far = repo(&base, "far");
    commit(
        &far,
        "skills/flyway/SKILL.md",
        &text("flyway", "Migrations", "One file each."),
        "s",
    );
    let q = json!({ "source": far.with_extension("none") });
    assert!(!err(&k, "ai.skills.fetch", q).await.is_empty());
    let url = format!("file://{}", far.display());
    let v = call(&k, "ai.skills.fetch", json!({ "source": url })).await;
    let one = &v["skills"][0];
    assert_eq!(
        (&one["name"], &one["problem"]),
        (&json!("flyway"), &Value::Null)
    );
    call(
        &k,
        "ai.skills.take",
        json!({ "dir": one["dir"], "sum": one["sum"] }),
    )
    .await;

    // Written by an agent: the person sees all of it first.
    let args = json!({ "name": "sagas", "about": "Sagas: \"when\" to use", "text": "Kotlin body" });
    let q = json!({ "session": chat, "name": "skill_write", "arguments": args });
    // Only an agent at work asks.
    let (h, turn) = (k.handle(), json!({ "chat": chat, "text": "wait" }));
    let turn = tokio::spawn(async move { h.plugins().invoke("ai.chat.send", turn).await });
    wait_for("the turn", || async {
        let l = call(&k, "ai.chat.list", json!({})).await.to_string();
        l.contains("\"running\":true").then_some(())
    })
    .await;
    let h = k.handle();
    let work = tokio::spawn(async move { h.plugins().invoke("ai.tools.call", q).await.unwrap() });
    let q = wait_for("the question", || async {
        assert!(!work.is_finished(), "it did not ask");
        let q = call(&k, "ai.chat.questions", json!({ "chat": chat })).await;
        q["questions"].as_array().unwrap().first().cloned()
    })
    .await;
    assert!(
        q["tool_call"]["title"]
            .as_str()
            .unwrap()
            .contains("Kotlin body"),
        "{q}"
    );
    let yes = json!({ "id": q["id"], "option": "allow_once" });
    call(&k, "ai.chat.answer", yes).await;
    let done = work.await.unwrap();
    assert_eq!(done["failed"], false, "{done}");
    call(&k, "ai.chat.cancel", json!({ "chat": chat })).await;
    let _ = turn.await.unwrap();
    let l = all(&k, &dir).await;
    let s = l.iter().find(|s| s["name"] == "sagas").unwrap();
    assert_eq!(s["about"], "Sagas: \"when\" to use");
    k.shutdown().await.unwrap();
}
