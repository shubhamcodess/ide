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
    l.retain(|s| s["from"] != "tool" && s["from"] != "ide");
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
    // An address and the word skill: it is told of our way to add one.
    assert!(!s.contains("skill_add"), "{s}");
    let link = "install this Skill here: https://git.invalid/a/b/tree/main/x";
    call(&k, "ai.chat.send", say(link, json!([]))).await;
    assert!(sent(&log).contains("`skill_add`"));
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

    // By an address, from an agent: with all files, after what is in it was shown.
    let saga = text("sagas-kt", "Sagas in Kotlin", "See run.kts.");
    write(&far, "skills/sagas-kt/run.kts", "println(\"made up\")\n");
    commit(&far, "skills/sagas-kt/SKILL.md", &saga, "s2");
    let (h, turn) = (
        k.handle(),
        json!({ "chat": chat, "text": format!("wait {url}") }),
    );
    let turn = tokio::spawn(async move { h.plugins().invoke("ai.chat.send", turn).await });
    let running = || async {
        let l = call(&k, "ai.chat.list", json!({})).await.to_string();
        l.contains("\"running\":true").then_some(())
    };
    wait_for("the turn", running).await;
    let add = |url: &str, name: &str| {
        let args = json!({ "url": url, "name": name });
        let q = json!({ "session": chat, "name": "skill_add", "arguments": args });
        let h = k.handle();
        tokio::spawn(async move { h.plugins().invoke("ai.tools.call", q).await.unwrap() })
    };
    let asked = async |pick: &str| {
        let q = wait_for("a question", || async {
            let q = call(&k, "ai.chat.questions", json!({ "chat": chat })).await;
            q["questions"].as_array().unwrap().first().cloned()
        })
        .await;
        let a = json!({ "id": q["id"], "option": pick });
        call(&k, "ai.chat.answer", a).await;
        q["tool_call"].to_string()
    };
    let several = add(&url, "").await.unwrap();
    assert!(
        several["text"]
            .as_str()
            .unwrap()
            .contains("flyway, sagas-kt"),
        "{several}"
    );
    // An address the person did not give is not even asked for before a yes.
    let other = add("https://git.invalid/words/of/a/session", "");
    let title = asked("reject_once").await;
    assert!(title.contains("You did not give"), "{title}");
    assert_eq!(other.await.unwrap()["failed"], true);
    let work = add(&url, "sagas-kt");
    // Only for this project, as the person says in the question.
    let title = asked("here").await;
    assert!(
        title.contains("Sagas in Kotlin") && title.contains("\"programs\":[\"run.kts\"]"),
        "{title}"
    );
    let done = work.await.unwrap();
    assert_eq!(done["failed"], false, "{done}");
    let l = all(&k, &dir).await;
    let s = l.iter().find(|s| s["name"] == "sagas-kt").unwrap();
    assert_eq!(
        (&s["stands"], &s["files"]),
        (&json!("on"), &json!(["run.kts"]))
    );
    assert_eq!(s["for"]["projects"], json!([dir]));
    let other = repo(&base, "elsewhere");
    let l = call(&k, "ai.skills.list", json!({ "roots": [other] })).await;
    assert!(
        l["skills"].to_string().contains("sagas-kt"),
        "still seen: {l}"
    );
    // Into the project, when the person says so.
    let args = json!({ "url": url, "name": "sagas-kt", "project": true });
    let q = json!({ "session": chat, "name": "skill_add", "arguments": args });
    let h = k.handle();
    let work = tokio::spawn(async move { h.plugins().invoke("ai.tools.call", q).await.unwrap() });
    let title = asked("project").await;
    assert!(title.contains("takes the place"), "{title}");
    assert_eq!(work.await.unwrap()["failed"], false);
    let l = all(&k, &dir).await;
    let s = l.iter().find(|s| s["name"] == "sagas-kt").unwrap();
    assert_eq!(
        (&s["from"], &s["stands"]),
        (&json!("project"), &json!("on"))
    );
    call(&k, "ai.chat.cancel", json!({ "chat": chat })).await;
    let _ = turn.await.unwrap();

    // Written by an agent: the person sees all of it first.
    let args = json!({ "name": "sagas", "about": "Sagas: \"when\" to use", "text": "Kotlin body",
        "files": [{ "path": "scripts/check.sh", "text": "#!/bin/sh\necho made-up\n" }] });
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
            .contains("echo made-up"),
        "{q}"
    );
    let ids: Vec<_> = q["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["optionId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["everywhere", "here", "project", "reject_once"]);
    let yes = json!({ "id": q["id"], "option": "everywhere" });
    call(&k, "ai.chat.answer", yes).await;
    let done = work.await.unwrap();
    assert_eq!(done["failed"], false, "{done}");
    call(&k, "ai.chat.cancel", json!({ "chat": chat })).await;
    let _ = turn.await.unwrap();
    let l = all(&k, &dir).await;
    let s = l.iter().find(|s| s["name"] == "sagas").unwrap();
    assert_eq!(s["about"], "Sagas: \"when\" to use");
    // Shown with the question, so it needs no second yes.
    assert_eq!(
        (&s["programs"], &s["stands"]),
        (&json!(["scripts/check.sh"]), &json!("on"))
    );

    // By hand: one more file from this computer, one changed, one gone, a new name.
    std::fs::write(base.join("Fee.java"), "class Fee {}\n").unwrap();
    let files = json!([
        { "path": "templates/Fee.java", "from": base.join("Fee.java") },
        { "path": "notes.md", "text": "words" },
    ]);
    let new = text("saga-tests", "Tests of sagas", "See notes.md.");
    let q = json!({ "text": new, "was": "sagas", "files": files, "gone": ["scripts/check.sh"] });
    call(&k, "ai.skills.save", q).await;
    let l = all(&k, &dir).await;
    assert!(!l.iter().any(|s| s["name"] == "sagas"));
    let s = l.iter().find(|s| s["name"] == "saga-tests").unwrap();
    assert_eq!(s["files"], json!(["notes.md", "templates/Fee.java"]));
    assert_eq!(s["stands"], "on");
    // A name that leads out changes nothing.
    let bad =
        json!({ "text": new, "was": "saga-tests", "files": [{ "path": "../x", "text": "" }] });
    assert!(err(&k, "ai.skills.save", bad).await.contains("no name"));
    let l = all(&k, &dir).await;
    let s = l.iter().find(|s| s["name"] == "saga-tests").unwrap();
    assert_eq!(s["files"], json!(["notes.md", "templates/Fee.java"]));
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_stays_on_until_it_is_taken_off() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "[settings.ai.skills]\nalways = [\"notes\"]\n");
    let dir = repo(&base, "shop");
    write(
        &dir,
        ".agents/skills/notes/SKILL.md",
        &text("notes", "Notes", "Note all."),
    );
    let k = start(&base).await;
    let q = json!({ "agent": "test", "root": dir, "lasting": { "telegraph": true } });
    let chat = call(&k, "ai.chat.start", q).await["chat"].clone();
    let say = async || {
        let q = json!({ "chat": chat, "text": "hello", "wait": true });
        call(&k, "ai.chat.send", q).await;
        sent(&log)
    };
    let set = async |on: bool| {
        let q = json!({ "chat": chat, "name": "telegraph", "on": on });
        call(&k, "ai.chat.lasting", q).await
    };

    let s = say().await;
    assert!(
        s.contains("What stays whole") && s.contains("Note all."),
        "{s}"
    );
    let s = say().await;
    assert!(!s.contains("What stays whole") && !s.contains("Note all."));
    assert!(s.contains("Telegraph: fewest words") && s.contains("`notes` is still on"));
    set(false).await;
    let s = say().await;
    assert!(s.contains("`telegraph` is off again") && !s.contains("fewest words. Result"));
    let s = say().await;
    assert!(!s.contains("telegraph` is off") && s.contains("`notes` is still on"));
    // The session goes before the settings, and keeps it.
    let q = json!({ "chat": chat, "name": "notes", "on": false });
    call(&k, "ai.chat.lasting", q).await;
    assert!(say().await.contains("`notes` is off again"));
    let l = call(&k, "ai.chat.list", json!({})).await;
    assert_eq!(
        l["chats"][0]["lasting"],
        json!({ "notes": false, "telegraph": false })
    );
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panel_is_shown_changed_and_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let k = start(&base).await;
    let q = json!({ "agent": "test", "root": dir });
    let chat = call(&k, "ai.chat.start", q).await["chat"].clone();
    let chat = chat.as_str().unwrap();
    let show = async |args: Value| {
        let q = json!({ "session": chat, "name": "panel", "arguments": args });
        let v = call(&k, "ai.tools.call", q).await;
        (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
    };
    let pods = |state: &str| json!([{ "states": [{ "name": "visits-service", "state": state }] }]);
    let (t, failed) = show(json!({ "title": "Pods", "parts": [{ "script": "x" }] })).await;
    assert!(failed && t.contains("no part `script`"), "{t}");
    let (t, failed) = show(json!({ "title": "Pods", "parts": pods("busy") })).await;
    assert!(!failed, "{t}");
    let id: u64 = t.rsplit(' ').next().unwrap().parse().unwrap();
    let (t, failed) = show(json!({ "title": "Pods", "parts": pods("good"), "id": id })).await;
    assert!(!failed, "{t}");
    let (t, failed) = show(json!({ "title": "Pods", "parts": pods("good"), "id": 99 })).await;
    assert!(failed && t.contains("no panel 99"), "{t}");
    let q = json!({ "chat": chat, "text": "hello", "wait": true });
    call(&k, "ai.chat.send", q).await;
    k.shutdown().await.unwrap();

    // It is there after a restart, as it was last.
    let k = start(&base).await;
    let u = call(&k, "ai.chat.watch", json!({ "after": { chat: 0 } })).await;
    let all = u["items"][chat].as_array().unwrap();
    let panels: Vec<_> = all.iter().filter(|i| i["kind"] == "panel").collect();
    assert_eq!(panels.len(), 1);
    assert_eq!(panels[0]["parts"][0]["of"][0]["state"], "good");
    k.shutdown().await.unwrap();
}

/// Another account that is the same made-up program.
fn account(base: &Path, id: &str, kind: &str) -> String {
    format!(
        "[settings.ai.agents.{id}]\nkind = \"{kind}\"\ncommand = [{}, \"acp\"]\nenv = {{ AI_TEST_LOG = {} }}\n",
        toml_str(SERVER),
        toml_str(&base.join("server.log").to_string_lossy()),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_is_for_the_agents_and_places_chosen() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let more = [
        account(&base, "work", "copilot"),
        account(&base, "mine", "codex"),
    ]
    .concat();
    let log = policy(&base, 0, &more);
    let dir = repo(&base, "shop");
    for (name, words) in [("tickets", "Look at the board."), ("notes", "Note all.")] {
        let t = text(name, &format!("About {name}"), words);
        write(&dir, &format!("skills-kept/{name}.md"), &t);
    }
    let k = start(&base).await;
    for name in ["tickets", "notes"] {
        let t = std::fs::read_to_string(dir.join(format!("skills-kept/{name}.md"))).unwrap();
        call(&k, "ai.skills.save", json!({ "text": t })).await;
    }
    let put = async |key: &str, value: Value| set(&k, key, value);
    put(
        "ai.skills.for.tickets",
        json!({ "agents": ["kind:copilot"] }),
    )
    .await;
    put(
        "ai.skills.for.notes",
        json!({ "projects": [base.join("other")] }),
    )
    .await;
    put("ai.skills.always", json!(["tickets"])).await;

    let open = async |agent: &str| {
        let c = call(&k, "ai.chat.start", json!({ "agent": agent, "root": dir })).await;
        c["chat"].as_str().unwrap().to_owned()
    };
    let say = async |chat: &str| {
        let q = json!({ "chat": chat, "text": "hello", "wait": true });
        call(&k, "ai.chat.send", q).await;
        sent(&log)
    };
    // Told, always on and read by the one it is for; the other knows nothing of it.
    let (work, mine) = (open("work").await, open("mine").await);
    let s = say(&work).await;
    assert!(
        s.contains("- tickets: About") && s.contains("Look at the board."),
        "{s}"
    );
    assert!(!s.contains("- notes:"), "{s}");
    let s = say(&mine).await;
    assert!(
        !s.contains("tickets") && !s.contains("Look at the board."),
        "{s}"
    );
    assert!(!read(&k, &work, "tickets").await.1);
    let (t, failed) = read(&k, &mine, "tickets").await;
    assert!(failed && !t.contains("Look at the board."), "{t}");

    // The person's own word in a session goes before it.
    let q = json!({ "chat": mine, "name": "tickets", "on": true });
    call(&k, "ai.chat.lasting", q).await;
    assert!(say(&mine).await.contains("Look at the board."));

    // The page is told for whom, and what each account hears at the start.
    let l = call(&k, "ai.skills.list", json!({ "roots": [dir] })).await;
    let of = |id: &str| {
        let r = l["room"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["agent"] == id);
        r.unwrap()["letters"].as_u64().unwrap()
    };
    assert!(of("work") > of("mine"), "{}", l["room"]);
    let t = l["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "tickets");
    assert_eq!(t.unwrap()["for"], json!({ "agents": ["kind:copilot"] }));

    // An entry nobody can read opens nothing.
    put("ai.skills.for.tickets", json!({ "agents": "copilot" })).await;
    assert!(read(&k, &work, "tickets").await.1);
    // Fewer at the start, none of projects, none with programs.
    put("ai.skills.for.tickets", json!({})).await;
    put("ai.skills.at_start", json!(0)).await;
    let s = say(&open("mine").await).await;
    assert!(
        !s.contains("- tickets:") && s.contains("`skills` lists all"),
        "{s}"
    );
    let own = text("of-shop", "Of the shop", "Shop.");
    write(&dir, ".agents/skills/of-shop/SKILL.md", &own);
    write(&dir, ".agents/skills/of-shop/run.sh", "echo 1\n");
    let shop = async || {
        let l = all(&k, &dir).await;
        l.iter()
            .find(|s| s["name"] == "of-shop")
            .map(|s| s["stands"].clone())
    };
    assert_eq!(shop().await, Some(json!("asks")));
    put("ai.skills.programs", json!("never")).await;
    assert_eq!(shop().await, Some(json!("barred")));
    put("ai.skills.from_projects", json!(false)).await;
    assert_eq!(shop().await, None);
    k.shutdown().await.unwrap();
}
