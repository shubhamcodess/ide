#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A session gets its name from its agent (ADR-0122).

mod common;

use std::time::Duration;

use common::*;
use serde_json::json;

async fn title_after(set: &str, text: &str, other: &str) -> (Vec<String>, String) {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, set);
    let work = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &work).await;
    let q = json!({ "agent": "test", "root": work, "text": text });
    let chat = call(&k, "ai.chat.start", q).await["chat"].clone();
    let mut last = String::new();
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let l = call(&k, "ai.chat.list", json!({})).await;
        last = l["chats"][0]["title"].as_str().unwrap().to_owned();
        if last == other {
            break;
        }
    }
    if last != other {
        // By hand it works also where it does not go by itself.
        let n = call(&k, "ai.chat.name", json!({ "chat": chat })).await;
        assert_eq!(n["title"], "Round the prices");
    }
    let l = call(&k, "ai.chat.list", json!({})).await;
    let all = l["chats"].as_array().unwrap();
    let ids = all.iter().map(|c| c["chat"].to_string()).collect();
    (ids, last)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_names_a_session_beside_its_first_turn() {
    let name = "Round the prices";
    let (all, title) = title_after("", "please round all prices", name).await;
    assert_eq!(title, name);
    assert_eq!(all.len(), 1, "the question leaves no session");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_greeting_or_a_setting_leaves_the_first_words() {
    let off = "[settings.ai.sessions]\nnames = false\n";
    let ((_, hi), (_, set)) = tokio::join!(
        title_after("", "hello", "Round the prices"),
        title_after(off, "please round all prices", "Round the prices"),
    );
    assert_eq!(
        (hi.as_str(), set.as_str()),
        ("hello", "please round all prices")
    );
}
