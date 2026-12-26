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
    let u = steps(&k, &chat).await;
    assert_eq!(u["items"][0]["who"], "person");
    assert_eq!(u["items"][1]["who"], "thought");
    assert_eq!(u["chats"][0]["title"], "hello");
    assert_eq!(u["chats"][0]["state"], "done");
    // Told before the session was known to us.
    assert_eq!(u["chats"][0]["commands"][0]["name"], "plan");
    k.shutdown().await.unwrap();
}

/// Everything of a chat.
async fn steps(k: &core_kernel::Kernel, chat: &str) -> Value {
    let mut u = call(k, "ai.chat.watch", json!({ "after": { chat: 0 } })).await;
    u["items"] = u["items"][chat].take();
    u
}

/// Waits until a chat is in a state.
async fn state(k: &core_kernel::Kernel, chat: &str, state: &str) -> Value {
    wait_for(state, || async move {
        let u = steps(k, chat).await;
        let c = u["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["chat"] == chat)?;
        (c["state"] == state).then(|| u.clone())
    })
    .await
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
    let u = steps(&k, &chat).await;
    let items = u["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|x| x["kind"] == "did" && x["status"] == "completed"),
        "{u}"
    );
    let asked = items.iter().find(|x| x["kind"] == "asked").unwrap();
    assert_eq!(
        (&asked["answer"], &asked["by"]),
        (&json!("Allow"), &json!("person"))
    );
    assert_eq!(u["chats"][0]["files"], json!(["out.txt"]));
    // Undone: the file was not there before.
    let undo = json!({ "chat": chat, "path": "out.txt", "text": "something else" });
    assert!(
        err(&k, "ai.chat.undo", undo)
            .await
            .contains("changed meanwhile")
    );
    call(&k, "ai.chat.undo", json!({ "chat": chat })).await;
    assert!(!repo.join("out.txt").exists());
    assert_eq!(steps(&k, &chat).await["chats"][0]["files"], json!([]));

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
    state(&k, &chat, "works").await;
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
    // This one never said that it can see pictures.
    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": repo }),
    )
    .await;
    let picture = json!({ "name": "a.png", "mime": "image/png", "data": "iVBORw0KGgo=" });
    assert!(
        err(
            &k,
            "ai.chat.send",
            json!({ "chat": c["chat"], "text": "see", "pictures": [picture] })
        )
        .await
        .contains("does not take pictures")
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

#[tokio::test(flavor = "multi_thread")]
async fn sessions_live_on_with_their_files() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    let repo = repo(&base, "svc");
    write(&repo, "Clean.java", "a old b\n");
    write(&repo, "Dirty.kt", "c old d\n");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "x"]);
    write(&repo, "Dirty.kt", "mine\nc old d\n");
    let k = start(&base).await;

    // The first words come along; the answer is at once.
    let start_it = json!({
        "agent": "test", "root": repo, "options": { "model": "big" },
        "text": format!("slow edit {}", repo.join("Dirty.kt").display()),
        "at": { "path": "Dirty.kt", "from": 2, "to": 2, "quote": "c old d" },
        "pieces": [{ "title": "A log", "text": "boom" }],
    });
    let chat = call(&k, "ai.chat.start", start_it).await["chat"]
        .as_str()
        .unwrap()
        .to_owned();
    state(&k, &chat, "works").await;
    let next = format!("edit {}", repo.join("Clean.java").display());
    let r = call(
        &k,
        "ai.chat.send",
        json!({ "chat": chat, "text": next, "wait": false }),
    )
    .await;
    assert_eq!(r["queued"], true);
    let u = wait_for("both turns", || async {
        let u = steps(&k, &chat).await;
        (u["chats"][0]["turns"] == 2).then_some(u)
    })
    .await;
    assert_eq!(u["chats"][0]["options"][0]["currentValue"], "big");
    let said = received(&log);
    let first = said
        .iter()
        .find(|m| m["method"] == "session/prompt")
        .unwrap();
    let words = first["params"]["prompt"].to_string();
    assert!(words.contains("line 2") && words.contains("A log") && words.contains("boom"));

    // What each file was: the person's own changes are not the agent's.
    let c = call(&k, "ai.chat.changes", json!({ "chat": chat })).await;
    let of = |p: &str| {
        c["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == p)
            .cloned()
            .unwrap_or_else(|| panic!("{p}: {c}"))
    };
    assert_eq!(of("Dirty.kt")["before"], "mine\nc old d\n");
    assert_eq!(of("Clean.java")["before"], "a old b\n");
    assert_eq!(of("Clean.java")["after"], "a new b\n");
    k.shutdown().await.unwrap();

    // Another run: it is still there and goes on.
    let k = start(&base).await;
    let list = call(&k, "ai.chat.list", json!({})).await;
    assert_eq!(list["chats"][0]["chat"], chat.as_str());
    assert_eq!(list["chats"][0]["running"], false);
    let r = call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hello" })).await;
    assert_eq!(r["reply"], "echo: hello");
    let last = received(&log);
    let last = last
        .iter()
        .rfind(|m| m["method"] == "session/prompt")
        .unwrap();
    assert!(
        last["params"]["prompt"]
            .to_string()
            .contains("said in this session before"),
        "{last}"
    );
    call(
        &k,
        "ai.chat.undo",
        json!({ "chat": chat, "path": "Dirty.kt" }),
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(repo.join("Dirty.kt")).unwrap(),
        "mine\nc old d\n"
    );
    call(&k, "ai.chat.keep", json!({ "chat": chat })).await;
    let c = call(&k, "ai.chat.changes", json!({ "chat": chat })).await;
    assert_eq!(c["files"], json!([]));
    assert_eq!(
        std::fs::read_to_string(repo.join("Clean.java")).unwrap(),
        "a new b\n"
    );
    let kept = base.join("home/agents/sessions").join(&chat);
    assert!(kept.is_dir());
    call(&k, "ai.chat.end", json!({ "chat": chat })).await;
    assert!(!kept.exists());
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_setting_answers_and_accounts_keep_to_their_place() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let file = base.join("home/settings/policy.toml");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&format!(
        "\n[settings.ai.agents.work]\ncommand = [{}, \"acp\", \"resume\"]\nonly_in = [\"acme\"]\n",
        serde_json::to_string(SERVER).unwrap()
    ));
    std::fs::write(
        &file,
        text.replacen(
            "[settings.ai.copilot]",
            "[settings.ai]\nallow = [\"edit\"]\n\n[settings.ai.copilot]",
            1,
        ),
    )
    .unwrap();
    let repo = repo(&base, "svc");
    let k = start(&base).await;
    let begin = |agent: &str| json!({ "agent": agent, "root": repo });
    let refused = err(&k, "ai.chat.start", begin("work")).await;
    assert!(refused.contains("only for acme"), "{refused}");
    git(
        &repo,
        &["remote", "add", "origin", "https://github.com/acme/svc.git"],
    );
    let c = call(&k, "ai.chat.start", begin("work")).await;
    let chat = c["chat"].as_str().unwrap();
    // The stand-in names no file for its write, so the person is asked.
    let handle = k.handle();
    let ask = json!({ "chat": chat, "text": format!("write {}", repo.display()) });
    let turn = tokio::spawn(async move { handle.plugins().invoke("ai.chat.send", ask).await });
    let q = question(&k, chat).await;
    call(
        &k,
        "ai.chat.answer",
        json!({ "id": q["id"], "option": "no" }),
    )
    .await;
    turn.await.unwrap().unwrap();
    // Its account is changed: the next turn has a process of the new one.
    let pid = || async {
        let a = call(&k, "ai.agents", json!({})).await;
        a["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["agent"] == "work")
            .map(|a| a["pid"].clone())
            .unwrap()
    };
    let before = pid().await;
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": "same" })).await;
    assert_eq!(pid().await, before, "nothing changed, nothing starts again");
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("ai.agents.work.env", json!({ "WHO": "me" }))
        .unwrap();
    call(
        &k,
        "ai.chat.send",
        json!({ "chat": chat, "text": "changed" }),
    )
    .await;
    assert_ne!(pid().await, before);
    // Its process ends; the session goes on with the agent's own memory.
    call(&k, "ai.agent.stop", json!({ "agent": "work" })).await;
    let r = call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hi" })).await;
    assert_eq!(r["reply"], "echo: hi");
    let a = call(&k, "ai.accounts", json!({})).await;
    let work = a["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "work");
    assert_eq!(work.unwrap()["running"], true);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_works_in_several_folders_and_plans_are_told() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    let file = base.join("home/settings/policy.toml");
    let mut text = std::fs::read_to_string(&file).unwrap();
    let env = format!(
        "env = {{ AI_TEST_LOG = {} }}",
        serde_json::to_string(&log.to_string_lossy()).unwrap()
    );
    let server = serde_json::to_string(SERVER).unwrap();
    text.push_str(&format!(
        "\n[settings.ai.agents.many]\ncommand = [{server}, \"acp\", \"resume\"]\n{env}\n\
         \n[settings.ai.agents.pilot]\nkind = \"copilot\"\ncommand = [{server}, \"acp\"]\n{env}\n"
    ));
    std::fs::write(&file, text).unwrap();
    let (java, kotlin, third) = (
        repo(&base, "orders"),
        repo(&base, "prices"),
        repo(&base, "web"),
    );
    write(&kotlin, "Price.kt", "a old b\n");
    git(&kotlin, &["add", "."]);
    git(&kotlin, &["commit", "-m", "x"]);
    let k = start(&base).await;

    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "many", "root": java, "also": [kotlin, kotlin, java] }),
    )
    .await;
    let chat = c["chat"].as_str().unwrap().to_owned();
    let words = format!("edit {}", kotlin.join("Price.kt").display());
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": words })).await;
    let u = steps(&k, &chat).await;
    assert_eq!(u["chats"][0]["also"], json!([kotlin]));
    let opened = |method: &str| {
        let all = received(&log);
        all.into_iter().rfind(|m| m["method"] == method).unwrap()["params"].clone()
    };
    assert_eq!(
        opened("session/new")["additionalDirectories"],
        json!([kotlin])
    );

    // A change in the second project is seen, kept apart and undone.
    let c = call(&k, "ai.chat.changes", json!({ "chat": chat })).await;
    assert_eq!(c["files"][0]["file"], json!(kotlin.join("Price.kt")));
    assert_eq!(c["files"][0]["before"], "a old b\n");
    let undo = json!({ "chat": chat, "path": c["files"][0]["path"] });
    call(&k, "ai.chat.undo", undo).await;
    let now = std::fs::read_to_string(kotlin.join("Price.kt")).unwrap();
    assert_eq!(now, "a old b\n");

    // One more project later: the same session is opened again with it.
    let more = json!({ "chat": chat, "also": [kotlin, third] });
    call(&k, "ai.chat.folders", more).await;
    call(&k, "ai.chat.send", json!({ "chat": chat, "text": "hi" })).await;
    assert_eq!(
        opened("session/resume")["additionalDirectories"],
        json!([kotlin, third])
    );
    let odd = json!({ "chat": chat, "also": [base.join("nowhere")] });
    assert!(
        err(&k, "ai.chat.folders", odd)
            .await
            .contains("cannot open")
    );

    // An agent whose protocol has no place for them is told in words, once.
    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": java, "also": [kotlin] }),
    )
    .await;
    for _ in 0..2 {
        call(
            &k,
            "ai.chat.send",
            json!({ "chat": c["chat"], "text": "hi" }),
        )
        .await;
    }
    let told = received(&log)
        .iter()
        .filter(|m| {
            m["params"]["prompt"]
                .to_string()
                .contains("works in these folders")
        })
        .count();
    assert_eq!(told, 1);

    // What is used: nothing starts for it unless it is asked for.
    let used = |agent: &str, ask: bool| json!({ "agent": agent, "ask": ask });
    assert_eq!(
        call(&k, "ai.usage", used("pilot", false)).await,
        Value::Null
    );
    let p = call(&k, "ai.usage", used("pilot", true)).await;
    assert_eq!(p["pools"][0]["meters"][0]["percent"], 10.0);
    let m = call(&k, "ai.usage", used("many", false)).await;
    assert_eq!(m["pools"][0]["meters"][0]["percent"], 40.0);
    assert_eq!(
        call(&k, "ai.usage", used("test", true)).await["says"],
        false
    );
    k.shutdown().await.unwrap();
}
