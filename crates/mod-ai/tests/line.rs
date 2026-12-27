#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Plain words in a terminal become one command to look at (ADR-0109).

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn words_become_a_command_that_nobody_ran() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &work).await;
    let ask =
        |say: &str| json!({ "id": 1, "root": work, "say": say, "shell": "zsh", "agent": "test" });

    let a = call(&k, "ai.terminal.ask", ask("the largest files")).await;
    assert_eq!(a["command"], "ls -S", "{a}");
    assert_eq!(a["about"], "Largest first.");
    assert_eq!(a["by"], "test");
    let mut again = ask("the largest files");
    again["not"] = json!(["ls -S"]);
    assert_eq!(call(&k, "ai.terminal.ask", again).await["command"], "ls -l");
    let mut why = ask("what went wrong");
    why["output"] = json!("the port is taken");
    let a = call(&k, "ai.terminal.ask", why).await;
    assert_eq!(a["command"], "lsof -i :1");

    let a = call(&k, "ai.terminal.ask", ask("unclear")).await;
    assert_eq!(a["says"], "Which port?");
    let e = err(&k, "ai.terminal.ask", ask("bad")).await;
    assert!(e.contains("no command that can be used"), "{e}");
    // Nothing of it stays: no session is left.
    let chats = call(&k, "ai.chat.list", json!({})).await;
    assert_eq!(chats["chats"], json!([]));

    // It is given up at once.
    let at = Instant::now();
    let (a, ()) = tokio::join!(call(&k, "ai.terminal.ask", ask("wait")), async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        let s = call(&k, "ai.terminal.stop", json!({ "id": 1 })).await;
        assert_eq!(s["stopped"], true);
    });
    assert_eq!(a["stopped"], true);
    assert!(at.elapsed() < Duration::from_secs(4));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organisation_decides_who_helps_and_what_is_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        "locked = [\"ai.terminal.agent\", \"ai.terminal.output\"]\n[settings.ai.terminal]\nagent = \"rules\"\noutput = false\n",
    );
    let work = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &work).await;
    let mut ask = json!({ "id": 1, "root": work, "say": "x", "agent": "test" });
    let e = err(&k, "ai.terminal.ask", ask.clone()).await;
    assert!(e.contains("lets no agent help in terminals"), "{e}");
    ask["output"] = json!("secret");
    let e = err(&k, "ai.terminal.ask", ask).await;
    assert!(e.contains("not to be sent"), "{e}");
}
