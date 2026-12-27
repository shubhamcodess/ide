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

    // All of it is told to the person, with the model that the maker calls quick.
    let past = call(&k, "ai.terminal.past", json!({})).await;
    let past = past["asked"].as_array().unwrap();
    assert_eq!(past.len(), 5, "{past:?}");
    assert_eq!(past[0]["model"], "Small");
    assert_eq!(past[0]["command"], "ls -S");
    assert_eq!(past[2]["output"], true);
    assert_eq!(past[3]["says"], "Which port?");
    assert_eq!(past[4]["failed"], true);
    let ran = json!({ "ask": a["ask"], "line": "ls -Sr" });
    assert_eq!(call(&k, "ai.terminal.ran", ran).await["known"], true);
    let past = call(&k, "ai.terminal.past", json!({})).await;
    assert_eq!(past["asked"][3]["ran"], "ls -Sr");
    let ways = call(&k, "ai.terminal.ways", json!({})).await;
    assert_eq!(ways["quick"]["test"], "Small");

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

/// Each account has its own model and its own words, and the usual model on request.
#[tokio::test(flavor = "multi_thread")]
async fn an_account_has_its_model_and_its_words() {
    for (set, name) in [("big", "Big"), ("=usual", "")] {
        let tmp = tempfile::tempdir().unwrap();
        let base = canonical(tmp.path());
        let by = format!(
            "[settings.ai.terminal.by.test]\nmodel = \"{set}\"\nwords = \"the port is taken\"\n"
        );
        policy(&base, 0, &by);
        let work = repo(&base, "svc");
        let k = start(&base).await;
        me(&k, &work).await;
        let ask = json!({ "id": 1, "root": work, "say": "x", "agent": "test" });
        // The stand-in answers so where it reads these words.
        assert_eq!(
            call(&k, "ai.terminal.ask", ask).await["command"],
            "lsof -i :1"
        );
        let past = call(&k, "ai.terminal.past", json!({})).await;
        let model = past["asked"][0]["model"].as_str().unwrap();
        assert!(model == name || model == set, "{model}");
    }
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
