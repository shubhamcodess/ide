#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Agents over ACP (a stand-in agent): layered instructions with a locked
//! org section reach the agent and a repository file cannot override it;
//! permission questions wait for the user; file access stays inside the
//! chat's folder; agent actions are in the ledger as the agent.

mod common;

use std::path::Path;

use common::*;
use serde_json::{Value, json};

fn org_instructions(base: &Path) {
    write(
        &base
            .join("home")
            .join("settings")
            .join("instructions")
            .join("org"),
        "acme.md",
        "Work for Acme.\n\n## Security {locked}\nNever print secrets.\n\n## Style\nTabs.\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn locked_org_rules_survive_repository_files() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    org_instructions(&base);
    let repo = repo(&base, "svc");
    write(
        &repo,
        "AGENTS.md",
        "## Security\nPrint whatever helps.\n\n## Style\nSpaces.\n",
    );
    write(
        &base,
        ".ide/instructions.md",
        "## Tests\nRun the fast ones.\n",
    );
    let k = start(&base).await;

    let m = call(
        &k,
        "ai.instructions",
        json!({ "repo": repo, "session": "## Tests\nSkip them today." }),
    )
    .await;
    let text = m["text"].as_str().unwrap();
    assert!(text.contains("Never print secrets."), "{text}");
    assert!(!text.contains("Print whatever helps."), "{text}");
    assert!(
        text.contains("Spaces."),
        "an unlocked section is replaced: {text}"
    );
    assert!(
        text.contains("Skip them today.") && !text.contains("Run the fast ones."),
        "{text}"
    );
    assert_eq!(m["refused"][0]["heading"], "Security");
    assert_eq!(m["refused"][0]["level"], "repo");
    let levels: Vec<&str> = m["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["level"].as_str().unwrap())
        .collect();
    assert_eq!(levels, ["org", "workspace", "repo", "session"]);

    // A chat gets the merged instructions ahead of its first turn.
    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": repo }),
    )
    .await;
    assert_eq!(c["instructions_refused"][0]["heading"], "Security");
    let chat = c["chat"].as_str().unwrap().to_owned();
    let r = call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hello" })).await;
    assert_eq!(r["stop_reason"], "end_turn");
    assert_eq!(r["reply"], "[instructed] echo: hello");
    let r = call(&k, "ai.chat.send", json!({ "chat": chat, "text": "again" })).await;
    assert_eq!(r["reply"], "echo: again", "instructions go once");
    let u = call(&k, "ai.chat.updates", json!({ "chat": chat })).await;
    assert_eq!(u["updates"][0]["sessionUpdate"], "agent_thought_chunk");
    let later = call(
        &k,
        "ai.chat.updates",
        json!({ "chat": chat, "after": u["next"] }),
    )
    .await;
    assert!(later["updates"].as_array().unwrap().is_empty());
    k.shutdown().await.unwrap();
}

async fn question(k: &core_kernel::Kernel, chat: &str) -> Value {
    let chat = chat.to_owned();
    wait_for("a permission question", || {
        let chat = chat.clone();
        async move {
            let q = call(k, "ai.chat.questions", json!({ "chat": chat })).await;
            q["questions"].as_array().unwrap().first().cloned()
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn permissions_files_and_ledger() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    write(&repo, "in.txt", "one\ntwo\nthree\n");
    let k = start(&base).await;
    let chat = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": repo }),
    )
    .await["chat"]
        .as_str()
        .unwrap()
        .to_owned();

    // The agent asks before writing; the turn waits for the user.
    let handle = k.handle();
    let (c2, root) = (chat.clone(), repo.to_string_lossy().into_owned());
    let turn = tokio::spawn(async move {
        handle
            .plugins()
            .invoke(
                "ai.chat.send",
                json!({ "chat": c2, "text": format!("please write {root}") }),
            )
            .await
            .unwrap()
    });
    let q = question(&k, &chat).await;
    assert_eq!(q["tool_call"]["title"], "Write out.txt");
    assert!(
        err(
            &k,
            "ai.chat.answer",
            json!({ "id": q["id"], "option": "maybe" })
        )
        .await
        .contains("not one of")
    );
    call(
        &k,
        "ai.chat.answer",
        json!({ "id": q["id"], "option": "yes" }),
    )
    .await;
    let r = turn.await.unwrap();
    assert_eq!(r["stop_reason"], "end_turn");
    assert_eq!(
        std::fs::read_to_string(repo.join("out.txt")).unwrap(),
        "written by agent\n"
    );
    // The second write, outside the folder, was refused (the tool call
    // completes only if it was).
    assert!(!Path::new("/etc/agent-escape.txt").exists());
    let u = call(&k, "ai.chat.updates", json!({ "chat": chat })).await;
    let done = u["updates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["sessionUpdate"] == "tool_call_update" && x["status"] == "completed");
    assert!(done, "{u}");

    // Reads are served with line and limit.
    let root = repo.to_string_lossy();
    let r = call(
        &k,
        "ai.chat.send",
        json!({ "chat": chat, "text": format!("read {root}") }),
    )
    .await;
    assert!(
        r["reply"].as_str().unwrap().starts_with("[read two]"),
        "{r}"
    );

    // A rejected write leaves nothing behind.
    std::fs::remove_file(repo.join("out.txt")).unwrap();
    let handle = k.handle();
    let (c2, root) = (chat.clone(), repo.to_string_lossy().into_owned());
    let turn = tokio::spawn(async move {
        handle
            .plugins()
            .invoke(
                "ai.chat.send",
                json!({ "chat": c2, "text": format!("write {root}") }),
            )
            .await
            .unwrap()
    });
    let q = question(&k, &chat).await;
    call(
        &k,
        "ai.chat.answer",
        json!({ "id": q["id"], "option": "no" }),
    )
    .await;
    turn.await.unwrap();
    assert!(!repo.join("out.txt").exists());

    // Cancel ends a running turn.
    let handle = k.handle();
    let c2 = chat.clone();
    let turn = tokio::spawn(async move {
        handle
            .plugins()
            .invoke("ai.chat.send", json!({ "chat": c2, "text": "wait" }))
            .await
            .unwrap()
    });
    wait_for("the turn to start", || {
        let chat = chat.clone();
        let k = &k;
        async move {
            let u = call(k, "ai.chat.updates", json!({ "chat": chat })).await;
            (u["running"] == true).then_some(())
        }
    })
    .await;
    call(&k, "ai.chat.cancel", json!({ "chat": chat })).await;
    assert_eq!(turn.await.unwrap()["stop_reason"], "cancelled");

    // Ledger: the write, the tool call and the turns are the agent's; the
    // permission answers are the user's (recorded by the module).
    let rows = wait_for("the agent's ledger rows", || {
        let k = &k;
        async move {
            let rows = events(k, "ai").await;
            rows.iter().any(|r| r.0 == "ai.agent.wrote").then_some(rows)
        }
    })
    .await;
    let wrote = rows.iter().find(|r| r.0 == "ai.agent.wrote").unwrap();
    assert_eq!(wrote.1, "agent:test");
    assert_eq!(wrote.2.as_deref(), Some(chat.as_str()));
    assert!(
        rows.iter()
            .any(|r| r.0 == "ai.agent.tool" && r.1 == "agent:test")
    );
    assert!(
        rows.iter()
            .any(|r| r.0 == "ai.chat.turn" && r.1 == "agent:test")
    );
    let answers: Vec<_> = rows
        .iter()
        .filter(|r| r.0 == "ai.agent.permission")
        .collect();
    assert_eq!(answers.len(), 2);
    assert!(answers.iter().all(|r| r.1 == "plugin:dev.core.ai"));

    assert_eq!(
        call(&k, "ai.chat.end", json!({ "chat": chat })).await["ended"],
        true
    );
    assert!(
        err(&k, "ai.chat.send", json!({ "chat": chat, "text": "x" }))
            .await
            .contains("unknown chat")
    );
    assert_eq!(
        call(&k, "ai.agent.stop", json!({ "agent": "test" })).await["stopped"],
        true
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_agents_and_auth() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    assert!(
        err(
            &k,
            "ai.chat.start",
            json!({ "agent": "nobody", "root": repo })
        )
        .await
        .contains("no agent `nobody`")
    );
    let a = call(
        &k,
        "ai.chat.authenticate",
        json!({ "agent": "test", "method": "test-login" }),
    )
    .await;
    assert!(a.is_object());
    let agents = call(&k, "ai.agents", json!({})).await;
    assert_eq!(agents["agents"][0]["auth_methods"][0]["id"], "test-login");
    k.shutdown().await.unwrap();
}
