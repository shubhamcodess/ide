#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Code at the cursor from any agent (ADR-0111).

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::{Value, json};

fn ask(work: &std::path::Path, text: &str) -> Value {
    json!({
        "root": work, "path": "src/Sum.java", "text": text, "line": 1, "character": 9,
        "invoked": true, "agent": "test",
    })
}
const SUM: &str = "int sum(int a, int b) {\n  return \n}\n";

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_goes_on_where_the_cursor_is() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &work).await;

    let a = call(&k, "ai.suggest", ask(&work, SUM)).await;
    assert_eq!(a["text"], "a + b;", "{a}");
    assert_eq!((&a["by"], &a["model"]), (&json!("test"), &json!("Small")));
    let mut more = ask(&work, SUM);
    more["not"] = json!(["a + b;"]);
    assert_eq!(call(&k, "ai.suggest", more).await["text"], "a - b;");
    let a = call(&k, "ai.suggest", ask(&work, &format!("{SUM}// NOTHING"))).await;
    assert_eq!((&a["text"], &a["why"]), (&Value::Null, &json!("nothing")));

    // No session is seen, and what was taken is told without the code.
    let chats = call(&k, "ai.chat.list", json!({})).await;
    assert_eq!(chats["chats"], json!([]));
    let taken = json!({ "agent": "test", "model": "Small", "path": "src/Sum.java", "lines": 1 });
    call(&k, "ai.suggest.taken", taken).await;
    let s = call(&k, "ai.suggest.state", json!({})).await;
    assert_eq!(s["paces"]["test"]["shown"], 2, "{s}");
    assert_eq!(s["paces"]["test"]["taken"], 1);
    assert!(s["paces"]["test"]["ms"].is_u64());

    // It comes by itself only where that is wished, and secrets stay here.
    let mut own = ask(&work, SUM);
    own["invoked"] = json!(false);
    assert_eq!(call(&k, "ai.suggest", own.clone()).await["why"], "off");
    own["wished"] = json!(true);
    assert_eq!(call(&k, "ai.suggest", own).await["text"], "a + b;");
    let mut env = ask(&work, SUM);
    env["path"] = json!(".env");
    assert_eq!(call(&k, "ai.suggest", env).await["why"], "secret");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_question_ends_an_older_one() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &work).await;
    call(
        &k,
        "ai.suggest.ready",
        json!({ "root": work, "agent": "test" }),
    )
    .await;
    let at = Instant::now();
    let (old, new) = tokio::join!(
        call(&k, "ai.suggest", ask(&work, &format!("{SUM}// SLOW"))),
        async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            call(&k, "ai.suggest", ask(&work, SUM)).await
        }
    );
    assert_eq!(old["superseded"], true, "{old}");
    assert_eq!(new["text"], "a + b;", "{new}");
    assert!(at.elapsed() < Duration::from_secs(4));

    let (a, ()) = tokio::join!(
        call(&k, "ai.suggest", ask(&work, &format!("{SUM}// SLOW"))),
        async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let s = call(&k, "ai.suggest.stop", json!({})).await;
            assert_eq!(s["stopped"], true);
        }
    );
    assert_eq!(a["superseded"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn when_and_how_is_set_and_can_be_locked() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let more = "locked = [\"ai.suggest.when\"]\n[settings.ai.suggest]\nagent = \"test\"\nwhen = \"pause\"\nnot_in = [\"java\"]\n\
                [settings.ai.suggest.by.test]\nwords = \"Write in capitals.\"\n";
    policy(&base, 0, more);
    let work = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &work).await;
    let mut own = ask(&work, SUM);
    own["invoked"] = json!(false);
    assert_eq!(call(&k, "ai.suggest", own.clone()).await["why"], "off");
    // The switch of a file does not go past what the organisation has set.
    own["wished"] = json!(true);
    assert_eq!(call(&k, "ai.suggest", own.clone()).await["why"], "off");
    own["path"] = json!("src/Sum.kt");
    own["agent"] = Value::Null;
    assert_eq!(call(&k, "ai.suggest", own).await["text"], "A + B;");
}

/// Copilot's own program is asked where it is there, also by itself.
#[tokio::test(flavor = "multi_thread")]
async fn copilot_is_asked_through_its_own_program() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = repo(&base, "svc");
    let k = start(&base).await;
    me(&k, &work).await;
    let mut q = ask(&work, SUM);
    q["agent"] = json!("copilot");
    q["invoked"] = json!(false);
    let here = json!({ "agent": "copilot", "path": "src/Sum.java" });
    let s = call(&k, "ai.suggest.state", here).await;
    assert_eq!(
        s["here"],
        json!({ "agent": "copilot", "itself": true, "may": true })
    );
    let a = call(&k, "ai.suggest", q).await;
    assert_eq!(
        (&a["text"], &a["behind"]),
        (&json!("1:9"), &json!(0)),
        "{a}"
    );
    let taken = json!({
        "agent": "copilot", "path": "src/Sum.java", "lines": 1, "item": a["item"], "length": 2,
    });
    call(&k, "ai.suggest.taken", taken).await;
}
