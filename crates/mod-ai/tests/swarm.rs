#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Several agents on one task (ADR-0115), through the kernel: the person
//! agrees, each part has its own copy, and nothing reaches the person's
//! branch before they say so.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use core_kernel::Kernel;
use serde_json::{Value, json};

async fn lead(k: &Kernel, repo: &Path) -> String {
    let q = json!({ "agent": "test", "root": repo, "team": true });
    let c = call(k, "ai.chat.start", q).await;
    c["chat"].as_str().unwrap().to_owned()
}

async fn use_tool(k: &Kernel, chat: &str, name: &str, args: Value) -> (String, bool) {
    let q = json!({ "session": chat, "name": name, "arguments": args });
    let v = call(k, "ai.tools.call", q).await;
    (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
}

fn part(name: &str, brief: &str, after: &[&str]) -> Value {
    json!({ "name": name, "title": format!("Do {name}"), "brief": brief, "after": after })
}

/// The part as the window sees it.
async fn seen(k: &Kernel, name: &str) -> Value {
    let t = call(k, "ai.swarm.list", json!({})).await;
    let parts = t["teams"][0]["parts"].as_array().cloned();
    parts
        .into_iter()
        .flatten()
        .find(|p| p["name"] == name)
        .unwrap_or_default()
}

async fn stands(k: &Kernel, name: &str, state: &str) -> Value {
    for _ in 0..6000 {
        let p = seen(k, name).await;
        if p["state"] == state {
            return p;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{name} is not {state}: {}", seen(k, name).await);
}

/// Proposes parts; `before` may change the plan, then it is answered.
async fn plan(k: &Kernel, chat: &str, parts: Value, change: Option<Value>, pick: &str) -> String {
    let handle = k.handle();
    let args = json!({ "goal": "Tax and fees", "parts": parts });
    let q = json!({ "session": chat, "name": "propose_plan", "arguments": args });
    let work =
        tokio::spawn(async move { handle.plugins().invoke("ai.tools.call", q).await.unwrap() });
    let q = wait_for("the plan", || async {
        assert!(!work.is_finished(), "it did not ask");
        let q = call(k, "ai.chat.questions", json!({ "chat": chat })).await;
        q["questions"].as_array().unwrap().first().cloned()
    })
    .await;
    assert_eq!(q["tool_call"]["plan"], true);
    if let Some(c) = change {
        call(k, "ai.swarm.change", c).await;
    }
    call(
        k,
        "ai.chat.answer",
        json!({ "id": q["id"], "option": pick }),
    )
    .await;
    work.await.unwrap()["text"].as_str().unwrap().to_owned()
}

fn setup(base: &Path, extra: &str) -> PathBuf {
    policy(base, 0, extra);
    let dir = repo(base, "shop");
    commit(&dir, "Fee.java", "class Fee {}\n", "fee");
    commit(&dir, "Vat.kt", "class Vat\n", "vat");
    dir
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_are_done_apart_and_brought_in_by_the_person() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = setup(&base, "");
    let k = start(&base).await;
    me(&k, &dir).await;

    // Without the switch there are no such tools.
    let c = call(&k, "ai.chat.start", json!({ "agent": "test", "root": dir })).await;
    let plain = c["chat"].as_str().unwrap();
    let (text, failed) = use_tool(&k, plain, "check_workers", json!({})).await;
    assert!(failed && text.contains("does not lead"), "{text}");
    let has = |l: &Value| l.to_string().contains("propose_plan");
    let list = json!({ "session": plain });
    assert!(!has(&call(&k, "ai.tools.list", list.clone()).await));
    call(&k, "ai.swarm.switch", json!({ "chat": plain, "on": true })).await;
    assert!(has(&call(&k, "ai.tools.list", list).await));

    let chat = lead(&k, &dir).await;
    let bad = json!({ "goal": "x", "parts": [part("a", "x", &["b"]), part("b", "x", &["a"])] });
    let (text, failed) = use_tool(&k, &chat, "propose_plan", bad).await;
    assert!(failed && text.contains("circle"), "{text}");
    let text = plan(
        &k,
        &chat,
        json!([part("no", "x", &[])]),
        None,
        "reject_once",
    )
    .await;
    assert!(text.contains("does not want"), "{text}");
    assert_eq!(
        call(&k, "ai.swarm.list", json!({})).await["teams"],
        json!([])
    );

    // A skill it has to work by has to be there; this one is not committed yet.
    let mut vat = part("vat", "put Vat.kt: class Vat(val rate: Int)", &["fee"]);
    vat["skills"] = json!(["money"]);
    let bad = json!({ "goal": "x", "parts": [vat.clone()] });
    let (text, failed) = use_tool(&k, &chat, "propose_plan", bad).await;
    assert!(failed && text.contains("no skill `money`"), "{text}");
    let skill = "---\nname: money\ndescription: Amounts\n---\nWhole cents.\n";
    write(&dir, ".claude/skills/money/SKILL.md", skill);

    // It is asked of the one who does the part, not of the one who leads.
    let whom = |a: &str| set(&k, "ai.skills.for.money", json!({ "agents": [a] }));
    whom("kind:copilot");
    let bad = json!({ "goal": "x", "parts": [vat.clone()] });
    let (text, failed) = use_tool(&k, &chat, "propose_plan", bad).await;
    assert!(
        failed && text.contains("test has no skill `money`"),
        "{text}"
    );
    whom("test");

    write(&dir, "notes.txt", "mine\n");
    let parts = json!([
        vat,
        part("fee", "put Fee.java: class Fee { int cents; }", &[]),
        part("docs", "put README.md: more", &[]),
    ]);
    let without = json!({ "chat": chat, "part": "docs", "leave_out": true });
    let text = plan(&k, &chat, parts, Some(without), "allow_once").await;
    assert!(text.contains("2 of 3"), "{text}");
    let vat = stands(&k, "vat", "done").await;
    let fee = seen(&k, "fee").await;
    assert_eq!(fee["state"], "done", "{fee}");
    assert_eq!(fee["note"], Value::Null, "{fee}");
    assert_eq!(seen(&k, "docs").await, Value::Null);
    let log = std::fs::read_to_string(base.join("server.log")).unwrap();
    assert!(log.contains("Whole cents."));

    // Each on its own branch, the later one with the work of the first.
    let of = |p: &Value, f: &str| {
        let b = p["branch"].as_str().unwrap();
        git(&dir, &["show", &format!("{b}:{f}")])
    };
    assert!(of(&fee, "Fee.java").contains("cents"));
    assert!(!of(&fee, "Vat.kt").contains("rate"));
    assert!(of(&vat, "Fee.java").contains("cents") && of(&vat, "Vat.kt").contains("rate"));
    assert!(
        !std::fs::read_to_string(dir.join("Vat.kt"))
            .unwrap()
            .contains("rate")
    );
    // What is a part's own begins after the parts before it.
    let own = format!(
        "{}..{}",
        vat["base"].as_str().unwrap(),
        vat["branch"].as_str().unwrap()
    );
    assert_eq!(git(&dir, &["diff", "--name-only", &own]).trim(), "Vat.kt");
    let l = call(&k, "ai.chat.list", json!({})).await;
    let worker = l["chats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["chat"] == vat["chat"]);
    assert_eq!(worker.unwrap()["parent"], json!(chat));
    let on = json!({ "chat": vat["chat"], "on": true });
    assert!(err(&k, "ai.swarm.switch", on).await.contains("for another"));

    // The lead hears of it by itself and can read what came of it.
    wait_for("the news", || async {
        let t = call(&k, "ai.chat.transcript", json!({ "chat": chat })).await;
        let t = t["text"].as_str().unwrap().to_owned();
        (t.contains("News of your swarm") && t.contains("Heard.")).then_some(())
    })
    .await;
    let (text, failed) = use_tool(&k, &chat, "get_result", json!({ "part": "vat" })).await;
    assert!(
        !failed && text.contains("I did my part.") && text.contains("Vat.kt"),
        "{text}"
    );

    // Sent back once more: the work goes on in the same copy.
    let at = fee["dir"].as_str().unwrap();
    let more = format!("Again:\nput {at}/Fee.java: class Fee {{ long cents; }}");
    let again = json!({ "part": "fee", "text": more });
    let (text, failed) = use_tool(&k, &chat, "message_worker", again).await;
    assert!(!failed, "{text}");
    wait_for("the change", || async {
        of(&fee, "Fee.java").contains("long").then_some(())
    })
    .await;
    stands(&k, "fee", "done").await;

    // Brought in one after the other; the person's own change stays.
    let q = json!({ "chat": chat, "part": "vat" });
    call(&k, "ai.swarm.bring", q).await;
    assert!(
        std::fs::read_to_string(dir.join("Vat.kt"))
            .unwrap()
            .contains("rate")
    );
    let q = json!({ "chat": chat, "part": "fee", "uncommitted": true });
    let before = git(&dir, &["rev-parse", "HEAD"]);
    call(&k, "ai.swarm.bring", q).await;
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), before);
    assert!(
        std::fs::read_to_string(dir.join("Fee.java"))
            .unwrap()
            .contains("long")
    );
    assert!(dir.join("notes.txt").exists());
    let fee = seen(&k, "fee").await;
    assert_eq!(
        (&fee["state"], &fee["dir"]),
        (&json!("brought"), &Value::Null),
        "{fee}"
    );
    assert_eq!(git(&dir, &["worktree", "list"]).lines().count(), 1);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_has_its_model_and_is_checked_and_reviewed() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = setup(&base, "");
    let k = start(&base).await;
    me(&k, &dir).await;
    let q = json!({ "agent": "test", "root": dir, "team": true, "options": { "model": "big" } });
    let c = call(&k, "ai.chat.start", q).await;
    let chat = c["chat"].as_str().unwrap().to_owned();
    // One word, so that its program has said what it offers.
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hello" })).await;
    let nope = json!({ "goal": "x", "parts": [
        { "name": "a", "title": "A", "brief": "x", "model": "huge" },
    ] });
    let (text, failed) = use_tool(&k, &chat, "propose_plan", nope).await;
    assert!(failed && text.contains("Small, Big"), "{text}");

    // The check of the Kotlin part fails at first and says what is missing;
    // the Java part has a bug that only the reviewer sees.
    let check =
        "grep -q rate Vat.kt || { echo \"put $PWD/Vat.kt: class Vat(val rate: Int)\"; exit 3; }";
    let handle = k.handle();
    let args = json!({ "goal": "Tax and fees", "parts": [
        { "name": "vat", "title": "Tax", "brief": "put Vat.kt: class Vat(val r: Int)",
          "size": "small", "check": check },
        { "name": "fee", "title": "Fees", "brief": "put Fee.java: class Fee { int BUG; }",
          "size": "hard", "check": "nonsense" },
        { "name": "bad", "title": "Never", "brief": "put Bad.kt: class Bad", "check": "echo no; exit 1" },
    ] });
    let q = json!({ "session": chat, "name": "propose_plan", "arguments": args });
    let work =
        tokio::spawn(async move { handle.plugins().invoke("ai.tools.call", q).await.unwrap() });
    let q = wait_for("the plan", || async {
        let q = call(&k, "ai.chat.questions", json!({ "chat": chat })).await;
        q["questions"].as_array().unwrap().first().cloned()
    })
    .await;
    let vat = seen(&k, "vat").await;
    assert_eq!(vat["want"], json!({ "model": "small" }), "{vat}");
    let fee = seen(&k, "fee").await;
    assert_eq!(fee["want"], json!({ "model": "big" }), "{fee}");
    let t = call(&k, "ai.swarm.list", json!({})).await;
    assert_eq!(
        t["teams"][0]["review"],
        json!({ "agent": "test", "want": { "model": "big" } })
    );
    // The person has the last word on all of it.
    let of = |more: Value| {
        let mut q = json!({ "chat": chat });
        q.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        q
    };
    let change = |more: Value| call(&k, "ai.swarm.change", of(more));
    change(json!({ "part": "fee", "check": " ", "want": { "model": "small" } })).await;
    let fee = seen(&k, "fee").await;
    assert_eq!(
        (&fee["check"], &fee["want"]["model"]),
        (&Value::Null, &json!("small"))
    );
    let t = change(json!({ "reviewer": { "agent": "" } })).await;
    assert_eq!(t["teams"][0]["review"], Value::Null);
    let who = json!({ "reviewer": { "agent": "test", "want": { "model": "small" } } });
    let t = change(who).await;
    assert_eq!(t["teams"][0]["review"]["want"]["model"], "small");
    let yes = json!({ "id": q["id"], "option": "allow_once" });
    call(&k, "ai.chat.answer", yes).await;
    work.await.unwrap();

    let vat = stands(&k, "vat", "done").await;
    assert_eq!(
        (
            &vat["checked"]["ok"],
            &vat["reviewed"]["ok"],
            &vat["rounds"]
        ),
        (&json!(true), &json!(true), &json!(1)),
        "{vat}"
    );
    let fee = stands(&k, "fee", "done").await;
    assert_eq!(fee["checked"], Value::Null);
    assert_eq!(
        (&fee["reviewed"]["ok"], &fee["rounds"]),
        (&json!(true), &json!(1)),
        "{fee}"
    );
    let b = fee["branch"].as_str().unwrap();
    assert!(git(&dir, &["show", &format!("{b}:Fee.java")]).contains("fine"));
    // What never passes is not sent back for ever.
    let bad = stands(&k, "bad", "failed").await;
    assert_eq!(
        (&bad["rounds"], &bad["checked"]["said"]),
        (&json!(2), &json!("no")),
        "{bad}"
    );
    assert_eq!(
        bad["reviewer"],
        Value::Null,
        "what does not work is not reviewed"
    );
    // The one session reviewed twice, and does not count as the part's own.
    let l = call(&k, "ai.chat.list", json!({})).await;
    let looks = l["chats"].as_array().unwrap().iter();
    let looks: Vec<_> = looks
        .filter(|c| c["title"].as_str().unwrap().starts_with("Review: Fees"))
        .collect();
    assert_eq!(looks.len(), 1);
    assert_eq!(looks[0]["chat"], fee["reviewer"]);
    let (text, _) = use_tool(&k, &chat, "get_result", json!({ "part": "vat" })).await;
    assert!(
        text.contains(": passed") && text.contains("Nothing to change"),
        "{text}"
    );

    // A check that goes on is stopped with its part, and begins again with it.
    let slow = json!([{ "name": "slow", "title": "Slow", "brief": "put Slow.kt: class Slow",
        "check": "test -f ../go || sleep 60" }]);
    plan(&k, &chat, slow, None, "allow_once").await;
    wait_for("the check", || async {
        (seen(&k, "slow").await["stage"] == "checks").then_some(())
    })
    .await;
    let one = json!({ "chat": chat, "part": "slow" });
    call(&k, "ai.swarm.stop", one.clone()).await;
    let slow = stands(&k, "slow", "stopped").await;
    let copy = PathBuf::from(slow["dir"].as_str().unwrap());
    write(copy.parent().unwrap(), "go", "");
    call(&k, "ai.swarm.go_on", one).await;
    let slow = stands(&k, "slow", "done").await;
    assert_eq!(slow["checked"]["ok"], true, "{slow}");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn what_goes_wrong_is_said_and_a_restart_spends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let rules = "[settings.git.commit_rules]\ntitle = \"{branch.ticket}: {summary}\"\n\
                 summary_source = [\"summary\", \"diff.summary\"]\nticket_pattern = \"[A-Z]+-\\\\d+\"\n\
                 require_ticket = true\nenforce = true\n";
    let dir = setup(&base, rules);
    git(&dir, &["checkout", "-q", "-b", "feature/ABC-12-tax"]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let chat = lead(&k, &dir).await;
    let parts = json!([
        part("one", "put Fee.java: class Fee { int a; }", &[]),
        part("two", "put Fee.java: class Fee { int b; }", &[]),
        part("both", "put Vat.kt: class Vat(val x: Int)", &["one", "two"]),
        part("bad", "\ncrash\n", &[]),
        part("long", "\nhang\n", &[]),
    ]);
    plan(&k, &chat, parts, None, "allow_once").await;
    let one = stands(&k, "one", "done").await;
    // The message follows the rules of the repository.
    let title = git(
        &dir,
        &["log", "-1", "--format=%s", one["branch"].as_str().unwrap()],
    );
    assert_eq!(title.trim(), "ABC-12: Do one");
    let both = stands(&k, "both", "failed").await;
    assert!(
        both["note"].as_str().unwrap().contains("same lines"),
        "{both}"
    );
    // It is taken back whole: neither a copy nor half a merge is left.
    assert_eq!(both["dir"], Value::Null, "{both}");
    let kept = format!("{}:Fee.java", both["branch"].as_str().unwrap());
    assert!(git(&dir, &["show", &kept]).contains("int a"));
    let bad = stands(&k, "bad", "failed").await;
    assert!(
        bad["note"].as_str().unwrap().contains("out of luck"),
        "{bad}"
    );
    let long = stands(&k, "long", "works").await;
    assert!(
        err(
            &k,
            "ai.swarm.bring",
            json!({ "chat": chat, "part": "long" })
        )
        .await
        .contains("not done")
    );
    // Both changed the same line: the person solves it, the branch stays.
    let bring = |part: &str| json!({ "chat": chat, "part": part });
    call(&k, "ai.swarm.bring", bring("one")).await;
    let r = call(&k, "ai.swarm.bring", bring("two")).await;
    assert_eq!(r["stopped"], true, "{r}");
    let two = seen(&k, "two").await;
    assert_eq!(two["state"], "done");
    assert!(two["note"].as_str().unwrap().contains("conflicts"), "{two}");
    git(&dir, &["checkout", "--theirs", "Fee.java"]);
    git(&dir, &["commit", "-qam", "ABC-12: both"]);
    call(&k, "ai.swarm.drop", bring("two")).await;
    let copy = PathBuf::from(long["dir"].as_str().unwrap());
    write(&copy, "Half.kt", "class Half\n");
    k.shutdown().await.unwrap();

    let k = start(&base).await;
    let long = stands(&k, "long", "stopped").await;
    assert!(long["note"].as_str().unwrap().contains("closed"), "{long}");
    assert!(
        copy.join("Half.kt").exists(),
        "half a work is not thrown away"
    );
    let on = json!({ "chat": chat, "part": "long", "text": "Again: enough" });
    call(&k, "ai.swarm.go_on", on).await;
    stands(&k, "long", "done").await;

    // Put away: the copy goes, the branch keeps all of it.
    call(&k, "ai.swarm.drop", json!({ "chat": chat, "part": "long" })).await;
    assert!(!copy.exists());
    let half = format!("{}:Half.kt", long["branch"].as_str().unwrap());
    assert_eq!(git(&dir, &["show", &half]), "class Half\n");

    // Gone with its lead.
    call(&k, "ai.chat.end", json!({ "chat": chat })).await;
    assert_eq!(
        call(&k, "ai.swarm.list", json!({})).await["teams"],
        json!([])
    );
    assert_eq!(git(&dir, &["worktree", "list"]).lines().count(), 1);
    assert_eq!(git(&dir, &["status", "--porcelain"]), "");
    k.shutdown().await.unwrap();
}

/// The copy with all parts once its checks are through.
async fn together(k: &Kernel) -> Value {
    wait_for("the checks of all parts", || async {
        let t = call(k, "ai.swarm.list", json!({})).await;
        let t = t["teams"][0]["trials"][0].clone();
        (t["state"] == "done").then_some(t)
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_are_tried_together_and_a_full_plan_holds_new_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    // The made-up account `many` has used 40 % of its plan.
    let extra = format!(
        "[settings.ai.swarm]\nusage = 40\n[settings.ai.agents.many]\ncommand = [{}, \"acp\", \"resume\"]\n",
        serde_json::to_string(SERVER).unwrap()
    );
    let dir = setup(&base, &extra);
    let k = start(&base).await;
    me(&k, &dir).await;
    let chat = lead(&k, &dir).await;
    // Each is right alone; the two are not right together.
    let not_both = "! { test -f Net.kt && test -f Gross.java; }";
    let one = |name: &str, brief: &str, check: &str| json!({ "name": name, "title": format!("Do {name}"), "brief": brief, "check": check, "agent": "many" });
    let parts = json!([
        one("net", "put Net.kt: class Net", not_both),
        one("gross", "put Gross.java: class Gross {}", not_both),
        one("same", "put Net.kt: class Other", "true"),
    ]);
    plan(&k, &chat, parts, None, "allow_once").await;
    // Nothing is begun by itself, and it says why.
    let held = wait_for("the plan to hold them", || async {
        let p = seen(&k, "same").await;
        (!p["held"].is_null()).then_some(p)
    })
    .await;
    assert_eq!(held["state"], "waits");
    assert_eq!(
        (&held["held"]["percent"], &held["held"]["label"]),
        (&json!(40), &json!("5-hour limit"))
    );
    let early = json!({ "chat": chat });
    assert!(
        err(&k, "ai.swarm.try", early.clone())
            .await
            .contains("ready")
    );
    for name in ["net", "gross", "same"] {
        call(&k, "ai.swarm.go_on", json!({ "chat": chat, "part": name })).await;
    }
    for name in ["net", "gross", "same"] {
        stands(&k, name, "done").await;
    }

    let before = git(&dir, &["rev-parse", "HEAD"]);
    call(&k, "ai.swarm.try", early.clone()).await;
    let t = together(&k).await;
    assert_eq!(
        (&t["parts"], &t["clash"]),
        (&json!(["net", "gross"]), &json!(["same"])),
        "{t}"
    );
    assert_eq!(
        (&t["old"], &t["checks"][0]["ok"]),
        (&json!(false), &json!(false)),
        "{t}"
    );
    assert_eq!(
        t["checks"].as_array().unwrap().len(),
        1,
        "the same check runs once"
    );
    let copy = PathBuf::from(t["dir"].as_str().unwrap());
    assert!(copy.join("Net.kt").exists() && copy.join("Gross.java").exists());
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), before);
    assert!(!dir.join("Net.kt").exists());

    // What the person wrote there is not thrown away.
    write(&copy, "Mine.kt", "class Mine\n");
    assert!(
        err(&k, "ai.swarm.untry", early.clone())
            .await
            .contains("not committed")
    );
    std::fs::remove_file(copy.join("Mine.kt")).unwrap();
    // Without the one that clashes it is another try; the old one goes away.
    call(&k, "ai.swarm.drop", json!({ "chat": chat, "part": "same" })).await;
    let old = call(&k, "ai.swarm.list", json!({})).await;
    assert_eq!(old["teams"][0]["trials"][0]["old"], true);
    call(&k, "ai.swarm.try", early.clone()).await;
    let t = together(&k).await;
    assert_eq!(t["clash"], json!([]), "{t}");
    assert!(!copy.exists());
    // Brought in, there is nothing left to try and nothing of it stays.
    for name in ["net", "gross"] {
        call(&k, "ai.swarm.bring", json!({ "chat": chat, "part": name })).await;
    }
    let l = call(&k, "ai.swarm.list", json!({})).await;
    assert_eq!(l["teams"][0]["trials"], json!([]));
    assert!(!git(&dir, &["branch", "--list"]).contains("together"));
    assert!(dir.join("Net.kt").exists() && dir.join("Gross.java").exists());
    k.shutdown().await.unwrap();
}
