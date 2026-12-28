#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What the IDE lends to agents (ADR-0101) and its hooks (ADR-0102), through
//! the kernel: who gets which tools, what waits for the person, what is
//! written down, and that rules come before all of it.

mod common;

use std::path::Path;

use common::*;
use core_kernel::Kernel;
use serde_json::{Value, json};

async fn chat_in(k: &Kernel, repo: &Path) -> String {
    let c = call(k, "ai.chat.start", json!({ "agent": "test", "root": repo })).await;
    c["chat"].as_str().unwrap().to_owned()
}

async fn use_tool(k: &Kernel, chat: &str, name: &str, args: Value) -> (String, bool) {
    let q = json!({ "session": chat, "name": name, "arguments": args });
    let v = call(k, "ai.tools.call", q).await;
    (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
}

/// Uses a tool that asks, and answers its question.
async fn answered(
    k: &Kernel,
    chat: &str,
    name: &str,
    args: Value,
    option: &str,
) -> (Value, String, bool) {
    let handle = k.handle();
    let q = json!({ "session": chat, "name": name, "arguments": args });
    let work =
        tokio::spawn(async move { handle.plugins().invoke("ai.tools.call", q).await.unwrap() });
    let q = wait_for("a question", || async {
        assert!(!work.is_finished(), "it did not ask");
        let q = call(k, "ai.chat.questions", json!({ "chat": chat })).await;
        q["questions"].as_array().unwrap().first().cloned()
    })
    .await;
    call(
        k,
        "ai.chat.answer",
        json!({ "id": q["id"], "option": option }),
    )
    .await;
    let v = work.await.unwrap();
    (
        q,
        v["text"].as_str().unwrap().to_owned(),
        v["failed"] == true,
    )
}

fn names(list: &Value) -> Vec<&str> {
    list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_is_free_and_an_act_waits_for_the_person() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &repo).await;
    let chat = chat_in(&k, &repo).await;
    write(&repo, "a.txt", "one\n");

    let (text, failed) = use_tool(&k, &chat, "git_status", json!({})).await;
    assert!(!failed && text.contains("a.txt"), "{text}");
    let (text, failed) = use_tool(&k, &chat, "git_status", json!({ "colour": 1 })).await;
    assert!(failed && text.contains("colour"), "{text}");
    let (text, failed) = use_tool(&k, &chat, "format_disk", json!({})).await;
    assert!(failed && text.contains("format_disk"), "{text}");

    // Nobody looks at a session that does nothing: nothing is asked there.
    let commit = json!({ "message": "Add a", "files": ["a.txt"] });
    let (text, failed) = use_tool(&k, &chat, "git_commit", commit.clone()).await;
    assert!(failed && text.contains("nobody to ask"), "{text}");
    let handle = k.handle();
    let say = json!({ "chat": chat, "text": "wait" });
    let turn =
        tokio::spawn(async move { handle.plugins().invoke("ai.chat.send", say).await.unwrap() });
    wait_for("the turn", || async {
        let l = call(&k, "ai.chat.list", json!({})).await;
        (l["chats"][0]["state"] == "works").then_some(())
    })
    .await;

    // Refused: nothing is committed, and the agent hears why.
    let (q, text, failed) = answered(&k, &chat, "git_commit", commit.clone(), "reject_once").await;
    assert!(q["tool_call"]["title"].as_str().unwrap().contains("Add a"));
    assert!(failed && text.contains("refused"), "{text}");
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]).trim(), "1");

    // Allowed for the session: the next one does not ask.
    let (_, text, failed) = answered(&k, &chat, "git_commit", commit, "allow_always").await;
    assert!(!failed, "{text}");
    write(&repo, "a.txt", "two\n");
    let again = json!({ "message": "Change a", "files": ["a.txt"] });
    let (text, failed) = use_tool(&k, &chat, "git_commit", again).await;
    assert!(!failed, "{text}");
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]).trim(), "3");

    // The person stops the agent while it asks: nothing waits any more.
    let handle = k.handle();
    let push = json!({ "session": chat, "name": "git_push", "arguments": {} });
    let push = tokio::spawn(async move {
        handle
            .plugins()
            .invoke("ai.tools.call", push)
            .await
            .unwrap()
    });
    wait_for("a question", || async {
        let q = call(&k, "ai.chat.questions", json!({ "chat": chat })).await;
        q["questions"].as_array().unwrap().first().cloned()
    })
    .await;
    call(&k, "ai.chat.cancel", json!({ "chat": chat })).await;
    assert_eq!(push.await.unwrap()["failed"], true);
    assert_eq!(turn.await.unwrap()["stop_reason"], "cancelled");
    let q = call(&k, "ai.chat.questions", json!({ "chat": chat })).await;
    assert_eq!(q["questions"], json!([]));

    // Each use is in the ledger, as the agent's and of this session.
    let used: Vec<_> = events(&k, "ai")
        .await
        .into_iter()
        .filter(|(t, ..)| t == "ai.tool.called")
        .collect();
    assert!(used.len() >= 4, "{used:?}");
    for (_, actor, corr) in &used {
        assert_eq!(actor, "agent:test");
        assert_eq!(corr.as_deref(), Some(chat.as_str()));
    }
    let made = events(&k, "git").await;
    assert!(
        made.iter().any(|(_, actor, _)| actor == "agent:test"),
        "what a tool does is the agent's too: {made:?}"
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_say_who_gets_what() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        "[settings.ai.tools]\nkubernetes = \"off\"\nkafka = \"whatever\"",
    );
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;
    let list = call(&k, "ai.tools.list", json!({ "session": chat })).await;
    let have = names(&list);
    assert!(
        have.contains(&"search_text") && have.contains(&"tool_find"),
        "{have:?}"
    );
    assert!(!have.contains(&"git_status"), "it is only named: {have:?}");
    let all = list["tools"].as_array().unwrap();
    let find = all.iter().find(|t| t["name"] == "tool_find").unwrap();
    let named = find["description"].as_str().unwrap();
    assert!(
        named.contains("git_status") && !named.contains("kube_"),
        "{named}"
    );
    // Those in place of `grep` are there in full from the start, others not.
    let near = |n: &str| {
        let t = all.iter().find(|t| t["name"] == n);
        t.is_some_and(|t| t["_meta"]["anthropic/alwaysLoad"] == true)
    };
    assert!(near("symbol") && near("search_text") && !near("tool_find"));
    println!("{} bytes of tools at the start", list.to_string().len());
    assert!(list.to_string().len() < 12_000);
    let (text, _) = use_tool(
        &k,
        &chat,
        "tool_find",
        json!({ "what": "git_status, runs" }),
    )
    .await;
    assert!(
        text.contains("## git_status") && text.contains("## runs"),
        "{text}"
    );
    assert!(!text.contains("## git_log"), "{text}");
    let (text, _) = use_tool(
        &k,
        &chat,
        "tool_find",
        json!({ "what": "who changed a line" }),
    )
    .await;
    assert!(text.contains("## git_blame"), "{text}");
    let through = json!({ "name": "git_status", "arguments": { "project": "svc" } });
    let (text, failed) = use_tool(&k, &chat, "tool_use", through).await;
    assert!(!failed, "{text}");
    let hidden = json!({ "name": "kube_clusters", "arguments": {} });
    let (text, failed) = use_tool(&k, &chat, "tool_use", hidden).await;
    assert!(failed, "what is off stays off: {text}");
    assert!(!have.iter().any(|n| n.starts_with("kube_")), "{have:?}");
    assert!(
        !have.iter().any(|n| n.starts_with("kafka_")),
        "a word nobody knows opens nothing: {have:?}"
    );
    let (text, failed) = use_tool(&k, &chat, "kube_clusters", json!({})).await;
    assert!(failed, "{text}");
    let groups = call(&k, "ai.tools", json!({})).await;
    let kube = groups["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["key"] == "kubernetes")
        .unwrap()
        .clone();
    assert_eq!(kube["mode"], "off");

    // An agent the IDE did not start gets nothing unless that is allowed.
    let q = json!({ "folder": repo, "name": "git_status", "arguments": {} });
    let v = call(&k, "ai.tools.call", q).await;
    assert_eq!(v["failed"], true, "{v}");
    assert!(names(&call(&k, "ai.tools.list", json!({ "folder": repo })).await).is_empty());
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_come_before_the_question_and_hooks_run() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    // The programs are lines for `sh` or `cmd`.
    let fails = if cfg!(windows) {
        "echo not nice& exit 1"
    } else {
        "echo not nice; exit 1"
    };
    let log = policy(
        &base,
        0,
        &format!(
            r#"[[settings.ai.hooks]]
name = "Ticket"
on = "start"
do = "say"
text = "This is for {{ticket}}."

[[settings.ai.hooks]]
name = "By hand"
on = "before"
do = "refuse"
match = ["git push*", "git_commit"]
text = "The person commits."

[[settings.ai.hooks]]
name = "Style"
on = "edit"
run = "{fails}"
match = "*.txt"
"#
        ),
    );
    let repo = repo(&base, "svc");
    git(&repo, &["checkout", "-qb", "feature/PAY-12-retries"]);
    write(&repo, "a.txt", "old\n");
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;

    let args = json!({ "message": "x", "files": ["a.txt"] });
    let (text, failed) = use_tool(&k, &chat, "git_commit", args).await;
    assert!(
        failed && text.contains("By hand") && text.contains("The person commits."),
        "{text}"
    );
    let ask = |c: &str| json!({ "session": chat, "command": c, "tool": "Bash" });
    let v = call(&k, "ai.hook", ask("cd x && git push origin main")).await;
    assert_eq!(v["says"], "refuse", "{v}");
    let v = call(&k, "ai.hook", ask("ls")).await;
    assert_eq!(v["says"], Value::Null, "{v}");

    // The start is told once; what a check found goes back to the agent.
    let file = repo.join("a.txt");
    let text = format!("edit {}", file.display());
    let r = call(&k, "ai.chat.send", json!({ "chat": chat, "text": text })).await;
    assert_eq!(r["stop_reason"], "end_turn");
    let prompts: Vec<String> = received(&log)
        .iter()
        .filter(|m| m["method"] == "session/prompt")
        .map(|m| m["params"]["prompt"].to_string())
        .collect();
    assert!(prompts[0].contains("This is for PAY-12."), "{prompts:?}");
    assert!(
        prompts.len() > 1 && prompts[1].contains("not nice"),
        "{prompts:?}"
    );
    assert!(
        prompts.len() <= 3,
        "it does not go round for ever: {prompts:?}"
    );
    assert!(
        events(&k, "ai")
            .await
            .iter()
            .any(|(t, ..)| t == "ai.hook.ran")
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_handed_the_server() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    call(
        &k,
        "ai.configure",
        json!({ "bridge": ["/opt/ide/daemon", "--home", "/h"] }),
    )
    .await;
    let chat = chat_in(&k, &repo).await;
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hi" })).await;
    let new = received(&log)
        .into_iter()
        .find(|m| m["method"] == "session/new")
        .unwrap();
    let server = &new["params"]["mcpServers"][0];
    assert_eq!(server["name"], "workbench");
    assert_eq!(server["command"], "/opt/ide/daemon");
    assert_eq!(
        server["args"],
        json!(["--home", "/h", "mcp", "--session", chat])
    );
    k.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_reads_only_the_terminals_it_was_lent() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;
    let open = json!({ "cwd": repo, "program": "/bin/sh" });
    let mine = call(&k, "terminal.open", open.clone()).await["id"].clone();
    let other = call(&k, "terminal.open", open).await["id"].clone();
    call(
        &k,
        "terminal.write",
        json!({ "id": mine, "data": "echo se$((1+1))cret\n" }),
    )
    .await;

    let (text, _) = use_tool(&k, &chat, "terminals", json!({})).await;
    assert!(text.contains("No terminal is attached"), "{text}");
    let (_, failed) = use_tool(&k, &chat, "terminal_read", json!({ "terminal": mine })).await;
    assert!(failed);

    let lend = |on: bool| json!({ "chat": chat, "terminal": mine, "on": on });
    let all = call(&k, "ai.terminal.lend", lend(true)).await;
    assert_eq!(all[&chat], json!([mine]));
    let text = wait_for("the output", || async {
        let (text, failed) = use_tool(&k, &chat, "terminal_read", json!({})).await;
        assert!(!failed, "{text}");
        text.contains("se2cret").then_some(text)
    })
    .await;
    assert!(!text.contains('\u{1b}'), "{text:?}");
    let (text, failed) = use_tool(&k, &chat, "terminal_read", json!({ "terminal": other })).await;
    assert!(failed && text.contains("not attached"), "{text}");
    // Typing asks each time, whatever is set; here there is nobody.
    let run = json!({ "command": "touch made" });
    let (text, failed) = use_tool(&k, &chat, "terminal_run", run).await;
    assert!(failed && text.contains("nobody to ask"), "{text}");
    assert!(!repo.join("made").exists());

    call(&k, "ai.terminal.lend", lend(false)).await;
    let (_, failed) = use_tool(&k, &chat, "terminal_read", json!({})).await;
    assert!(failed);
    call(&k, "ai.terminal.lend", lend(true)).await;
    call(&k, "ai.chat.end", json!({ "chat": chat })).await;
    k.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_opens_a_terminal_of_its_own_when_none_is_lent() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        r#"[[settings.ai.hooks]]
name = "By hand"
on = "before"
do = "refuse"
match = ["git push*"]
"#,
    );
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;
    let (h, c) = (k.handle(), chat.clone());
    let turn = tokio::spawn(async move {
        let p = json!({ "chat": c, "text": "wait" });
        h.plugins().invoke("ai.chat.send", p).await
    });
    let run = async |args: Value| {
        let used = use_tool(&k, &chat, "terminal_run", args);
        let answer = async {
            for _ in 0..200 {
                let v = call(&k, "ai.chat.questions", json!({ "chat": chat })).await;
                if let Some(id) = v["questions"][0]["id"].as_str() {
                    let p = json!({ "id": id, "option": "allow_once" });
                    call(&k, "ai.chat.answer", p).await;
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        };
        tokio::join!(used, answer).0
    };
    let (text, failed) = run(json!({ "command": "echo one-$((1+1)); pwd" })).await;
    assert!(!failed && text.starts_with("[terminal "), "{text}");
    assert!(text.contains("one-2") && text.contains("svc"), "{text}");
    let lent = call(&k, "ai.terminal.lent", json!({})).await;
    assert_eq!(lent[&chat].as_array().unwrap().len(), 1);
    // The window is told, to show it.
    let told = events(&k, "ai").await;
    let opened = told.iter().find(|e| e.0 == "ai.agent.terminal");
    assert!(opened.is_some(), "{told:?}");
    // The same one again, then another.
    run(json!({ "command": "echo two" })).await;
    run(json!({ "command": "echo three", "new": true })).await;
    let lent = call(&k, "ai.terminal.lent", json!({})).await;
    assert_eq!(lent[&chat].as_array().unwrap().len(), 2);
    // A rule about commands holds here, too.
    let push = json!({ "command": "git push origin main" });
    let (text, failed) = use_tool(&k, &chat, "terminal_run", push).await;
    assert!(failed && text.contains("By hand"), "{text}");
    call(&k, "ai.chat.cancel", json!({ "chat": chat })).await;
    let _ = turn.await.unwrap();
    call(&k, "ai.chat.end", json!({ "chat": chat })).await;
    let open = call(&k, "terminal.list", json!({})).await;
    assert_eq!(open["terminals"], json!([]), "they go with the session");
    k.shutdown().await.unwrap();
}
