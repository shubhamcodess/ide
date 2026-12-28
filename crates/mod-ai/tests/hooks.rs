//! Hooks (ADR-0131): new moments, a change of a step, a trial, the last runs,
//! switching off what fails again and again, and hooks of a project.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::path::Path;

use common::*;
use core_kernel::Kernel;
use serde_json::{Value, json};

async fn chat_in(k: &Kernel, repo: &Path) -> String {
    let c = call(k, "ai.chat.start", json!({ "agent": "test", "root": repo })).await;
    c["chat"].as_str().unwrap().to_owned()
}

async fn runs(k: &Kernel) -> Vec<Value> {
    let v = call(k, "ai.hooks.list", json!({})).await;
    v["runs"].as_array().unwrap().clone()
}

async fn ran(k: &Kernel, name: &str) -> Value {
    wait_for(name, || async {
        runs(k).await.into_iter().find(|r| r["name"] == name)
    })
    .await
}

fn prompts(log: &Path) -> Vec<String> {
    received(log)
        .iter()
        .filter(|m| m["method"] == "session/prompt")
        .map(|m| m["params"]["prompt"].to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn hooks_speak_at_every_moment_and_can_be_seen() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(
        &base,
        0,
        r#"[[settings.ai.hooks]]
name = "Words"
on = "sent"
do = "say"
text = "Work in {folder}."

[[settings.ai.hooks]]
name = "No secrets"
on = "sent"
run = 'case "$IDE_HOOK_TEXT" in *hunter2*) echo a secret; exit 2;; esac'

[[settings.ai.hooks]]
name = "Elsewhere"
on = "sent"
do = "say"
text = "Not for you."
agents = ["kind:codex"]

[[settings.ai.hooks]]
name = "Quiet"
on = "before"
do = "change"
match = "mvn *"
text = "{command} -q"

[[settings.ai.hooks]]
name = "Done"
on = "after"
run = "echo seen"

[[settings.ai.hooks]]
name = "Bye"
on = "close"
run = "echo bye"
"#
        .replace("IDE_HOOK", &core_product::env_var("HOOK"))
        .as_str(),
    );
    let repo = repo(&base, "svc");
    write(&repo, "a.txt", "old\n");
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;

    let text = format!("edit {}", repo.join("a.txt").display());
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": text })).await;
    let told = prompts(&log);
    assert!(
        told[0].contains("Work in ") && !told[0].contains("Not for you"),
        "{told:?}"
    );
    let done = ran(&k, "Done").await;
    assert_eq!(
        (&done["result"], &done["output"]),
        (&json!("ok"), &json!("seen"))
    );

    // A message that is refused does not go out.
    let p = json!({ "chat": chat, "text": "the password is hunter2" });
    let e = k
        .handle()
        .plugins()
        .invoke("ai.chat.send", p)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("No secrets"), "{e}");
    assert_eq!(prompts(&log).len(), 1);

    let ask = json!({ "session": chat, "command": "mvn test", "tool": "Bash" });
    let v = call(&k, "ai.hook", ask).await;
    assert_eq!(
        (&v["says"], &v["command"]),
        (&Value::Null, &json!("mvn test -q"))
    );
    assert_eq!(ran(&k, "Quiet").await["about"], "mvn test");

    call(&k, "ai.chat.end", json!({ "chat": chat })).await;
    assert_eq!(ran(&k, "Bye").await["output"], "bye");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn what_fails_again_and_again_is_switched_off_but_for_a_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        r#"[[settings.ai.hooks]]
name = "Gone"
on = "sent"
run = "/no/such/program"

[[settings.ai.hooks]]
name = "Guard"
on = "before"
run = "/no/such/program"
"#,
    );
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;
    for _ in 0..4 {
        call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hi" })).await;
        let ask = json!({ "session": chat, "command": "ls", "tool": "Bash" });
        let v = call(&k, "ai.hook", ask).await;
        assert_eq!(v["says"], "ask", "{v}");
    }
    let of = |v: &[Value], n: &str| v.iter().filter(|r| r["name"] == n).count();
    let all = runs(&k).await;
    assert_eq!((of(&all, "Gone"), of(&all, "Guard")), (3, 4), "{all:?}");
    let v = call(&k, "ai.hooks.list", json!({})).await;
    assert!(v["own"][0]["off_since"].is_u64(), "{v}");
    assert!(v["own"][1]["off_since"].is_null(), "{v}");
    call(&k, "ai.hooks.again", json!({ "id": v["own"][0]["id"] })).await;
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hi" })).await;
    assert_eq!(of(&runs(&k).await, "Gone"), 4);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn hooks_of_a_project_wait_for_a_yes_and_stay_as_they_were_seen() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    let file = |m: &str| {
        json!({ "hooks": [{ "name": "Hands off", "on": "before", "do": "refuse", "match": m }] })
            .to_string()
    };
    write(&repo, ".ide/hooks.json", &file("git push*"));
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;
    let push = || async {
        let ask = json!({ "session": chat, "command": "git push", "tool": "Bash" });
        call(&k, "ai.hook", ask).await["says"].clone()
    };
    let state = || async {
        call(&k, "ai.hooks.list", json!({ "roots": [repo] })).await["projects"][0].clone()
    };
    assert_eq!(push().await, Value::Null);
    let seen = state().await;
    assert_eq!(seen["stands"], "waits", "{seen}");
    let yes = json!({ "root": repo, "sum": seen["sum"] });
    call(&k, "ai.hooks.project", yes.clone()).await;
    assert_eq!(
        (push().await, state().await["stands"].clone()),
        (json!("refuse"), json!("on"))
    );

    // An agent that changes or deletes the file takes no rule away.
    write(&repo, ".ide/hooks.json", &file("nothing"));
    assert_eq!(
        (push().await, state().await["stands"].clone()),
        (json!("refuse"), json!("changed"))
    );
    let e = k
        .handle()
        .plugins()
        .invoke("ai.hooks.project", yes)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("changed since"), "{e}");
    std::fs::remove_file(repo.join(".ide/hooks.json")).unwrap();
    assert_eq!(
        (push().await, state().await["stands"].clone()),
        (json!("refuse"), json!("gone"))
    );
    call(&k, "ai.hooks.project", json!({ "root": repo })).await;
    assert_eq!(push().await, Value::Null);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hook_is_tried_before_it_counts() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    let chat = chat_in(&k, &repo).await;
    let try_it = |hook: Value, more: Value| {
        let mut q = json!({ "hook": hook, "root": repo, "chat": chat });
        q.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        call(&k, "ai.hooks.try", q)
    };
    let refuse = json!({ "on": "before", "do": "refuse", "match": "rm *", "text": "By hand." });
    let v = try_it(refuse.clone(), json!({ "command": "ls" })).await;
    assert_eq!(v["fits"], false);
    let v = try_it(refuse, json!({ "command": "rm x" })).await;
    assert_eq!(v["result"], "refused");

    // One that was made for Claude Code reads its input and answers in its words.
    let theirs = json!({
        "on": "before", "match": "Bash", "like": "claude",
        "run": r#"grep -q '"command":"git push"' && echo '{"hookSpecificOutput":{"permissionDecision":"deny","permissionDecisionReason":"no push"}}'"#,
    });
    let v = try_it(theirs, json!({ "command": "git push" })).await;
    assert_eq!(
        (&v["result"], &v["output"]),
        (&json!("refused"), &json!("no push")),
        "{v}"
    );
    assert_eq!(v["gets"]["tool_name"], "Bash");

    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", server.local_addr().unwrap());
    let answer = tokio::spawn(async move {
        let (mut s, _) = server.accept().await.unwrap();
        let mut got = vec![0; 4096];
        let n = s.read(&mut got).await.unwrap();
        s.write_all(b"HTTP/1.0 403 No\r\n\r\nnot now")
            .await
            .unwrap();
        String::from_utf8_lossy(&got[..n]).into_owned()
    });
    let v = try_it(
        json!({ "on": "before", "do": "call", "url": url }),
        json!({ "command": "ls" }),
    )
    .await;
    assert_eq!(
        (&v["result"], &v["output"]),
        (&json!("refused"), &json!("not now")),
        "{v}"
    );
    let got = answer.await.unwrap();
    assert!(
        got.starts_with("POST /hook ") && got.contains("\"command\":\"ls\""),
        "{got}"
    );

    let tool = json!({ "on": "edit", "do": "tool", "tool": "git_status", "args": {} });
    let v = try_it(tool, json!({ "files": ["a.kt"] })).await;
    assert_eq!(v["result"], "ok", "{v}");
    // A trial is no run.
    assert!(runs(&k).await.is_empty());
    k.shutdown().await.unwrap();
}
