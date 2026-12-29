#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Git for agents (ADR-0119), through the kernel: plans the person sees and
//! agrees to, conflicts, the local history, other worktrees and repositories,
//! and the skill that comes with the IDE.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use core_kernel::Kernel;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError};
use serde_json::{Value, json};

struct Talk<'a> {
    k: &'a Kernel,
    chat: String,
}

impl Talk<'_> {
    /// Uses a tool that must not ask.
    async fn free(&self, name: &str, args: Value) -> (String, bool) {
        let q = json!({ "session": self.chat, "name": name, "arguments": args });
        let v = call(self.k, "ai.tools.call", q).await;
        (v["text"].as_str().unwrap().to_owned(), v["failed"] == true)
    }

    /// Uses a tool and answers each of its questions; gives the questions too.
    async fn asked(&self, name: &str, args: Value, answers: &[&str]) -> (Vec<Value>, String, bool) {
        let handle = self.k.handle();
        let q = json!({ "session": self.chat, "name": name, "arguments": args });
        let work =
            tokio::spawn(async move { handle.plugins().invoke("ai.tools.call", q).await.unwrap() });
        let mut seen: Vec<Value> = Vec::new();
        for a in answers {
            let last = seen.last().map(|q| q["id"].clone());
            let q = wait_for("a question", || async {
                assert!(!work.is_finished(), "it did not ask");
                let q = call(self.k, "ai.chat.questions", json!({ "chat": self.chat })).await;
                let q = q["questions"].as_array().unwrap().first().cloned();
                q.filter(|q| Some(&q["id"]) != last.as_ref())
            })
            .await;
            let yes = json!({ "id": q["id"], "option": a });
            call(self.k, "ai.chat.answer", yes).await;
            seen.push(q);
        }
        let Ok(v) = tokio::time::timeout(Duration::from_secs(20), work).await else {
            let q = call(self.k, "ai.chat.questions", json!({ "chat": self.chat })).await;
            panic!("{name} waits still: {q}");
        };
        let v = v.unwrap();
        (
            seen,
            v["text"].as_str().unwrap().to_owned(),
            v["failed"] == true,
        )
    }
}

/// A session at work, as one that does nothing has nobody to ask.
async fn at_work<'a>(k: &'a Kernel, repo: &Path) -> Talk<'a> {
    let c = call(k, "ai.chat.start", json!({ "agent": "test", "root": repo })).await;
    let chat = c["chat"].as_str().unwrap().to_owned();
    let handle = k.handle();
    let say = json!({ "chat": chat, "text": "wait" });
    tokio::spawn(async move { handle.plugins().invoke("ai.chat.send", say).await });
    wait_for("the turn", || async {
        let l = call(k, "ai.chat.list", json!({})).await;
        (l["chats"][0]["state"] == "works").then_some(())
    })
    .await;
    Talk { k, chat }
}

const YES: &str = "allow_once";
const NO: &str = "reject_once";

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_is_seen_agreed_to_and_run() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let k = start_with(&base, vec![mod_localhistory::LocalHistoryModule::bundle()]).await;
    me(&k, &dir).await;
    let t = at_work(&k, &dir).await;
    write(&dir, "src/Order.java", "class Order {}\n");
    write(&dir, "src/Price.kt", "class Price\n");

    // Both languages, each its own commit, on a new branch; a no does nothing.
    let steps = json!([
        { "goal": "branch", "branch": "feature/price" },
        { "goal": "commit", "message": "Add orders", "paths": ["src/Order.java"] },
        { "goal": "commit", "message": "Add prices", "paths": ["src/Price.kt"] },
        { "goal": "tag", "name": "v1" },
    ]);
    let plan = json!({ "steps": steps });
    let (_, text, failed) = t.asked("git_plan", plan.clone(), &[NO]).await;
    assert!(failed && text.contains("refused"), "{text}");
    assert_eq!(git(&dir, &["rev-list", "--count", "--all"]).trim(), "1");
    let (q, text, failed) = t.asked("git_plan", plan, &[YES]).await;
    let shown = &q[0]["tool_call"]["git"];
    assert_eq!(shown["repository"], "shop");
    assert!(shown["steps"].as_array().unwrap().len() >= 4, "{shown}");
    let title = q[0]["tool_call"]["title"].as_str().unwrap();
    assert!(title.contains("git commit"), "{title}");
    assert!(!failed && text.contains("The plan is done"), "{text}");
    let log = git(&dir, &["log", "--format=%s", "-2", "v1"]);
    assert_eq!(log.trim(), "Add prices\nAdd orders");

    // An older one gets better words, and the one after it stays.
    let todo =
        json!([{ "action": "reword", "commit": "HEAD~1", "message": "Add orders of a shop" }]);
    let rework = json!({ "steps": [{ "goal": "rework", "todo": todo }] });
    let (_, text, failed) = t.asked("git_plan", rework, &[YES]).await;
    assert!(!failed, "{text}");
    let log = git(&dir, &["log", "--format=%s", "-2"]);
    assert_eq!(log.trim(), "Add prices\nAdd orders of a shop");

    // What was done is told, and taken back.
    let (text, failed) = t.free("git_look", json!({ "what": "undo" })).await;
    assert!(!failed, "{text}");
    let ops = call(&k, "git.ops", json!({ "root": dir })).await;
    let seq = ops["ops"][0]["seq"].clone();
    let back = json!({ "steps": [{ "goal": "take_back", "number": seq }] });
    let (_, text, failed) = t.asked("git_plan", back, &[YES]).await;
    assert!(!failed, "{text}");
    let log = git(&dir, &["log", "--format=%s", "-2"]);
    assert_eq!(log.trim(), "Add prices\nAdd orders");

    // Work put on a shelf and back.
    write(&dir, "src/Price.kt", "class Price(val cents: Long)\n");
    let shelve = json!({ "steps": [{ "goal": "shelve", "message": "Cents" }] });
    let (_, text, failed) = t.asked("git_plan", shelve, &[YES]).await;
    assert!(!failed, "{text}");
    assert_eq!(git(&dir, &["status", "--porcelain"]), "");
    let kept = call(&k, "git.kept", json!({ "root": dir })).await;
    let (text, _) = t.free("git_look", json!({ "what": "aside" })).await;
    let id = kept["shelves"][0]["id"].as_str().unwrap();
    assert!(text.contains("Cents") && text.contains(id), "{text}");
    let back = json!({ "steps": [{ "goal": "unshelve", "name": id }] });
    let (_, text, failed) = t.asked("git_plan", back, &[YES]).await;
    assert!(!failed, "{text}");
    assert!(git(&dir, &["status", "--porcelain"]).contains("Price.kt"));

    // Every look answers.
    for what in [
        "repositories",
        "state",
        "branches",
        "tags",
        "worktrees",
        "reflog",
        "conflicts",
        "rules",
        "submodules",
    ] {
        let (text, failed) = t.free("git_look", json!({ "what": what })).await;
        assert!(!failed, "{what}: {text}");
    }
    let holds = json!({ "what": "holds", "commit": "HEAD" });
    let (text, _) = t.free("git_look", holds).await;
    assert!(text.contains("feature/price"), "{text}");
    let old = json!({ "what": "file", "commit": "v1", "file": "src/Price.kt" });
    assert_eq!(t.free("git_look", old).await.0.trim(), "class Price");
    let (text, failed) = t
        .free(
            "git_look",
            json!({ "what": "file", "file": "../../etc/hosts" }),
        )
        .await;
    assert!(failed, "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conflict_comes_back_to_the_agent() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let main = git(&dir, &["branch", "--show-current"]).trim().to_owned();
    commit(&dir, "Price.kt", "val tax = 1\n", "Add tax");
    git(&dir, &["switch", "-q", "-c", "work"]);
    commit(&dir, "Price.kt", "val tax = 2\n", "Two");
    git(&dir, &["switch", "-q", &main]);
    commit(&dir, "Price.kt", "val tax = 3\n", "Three");
    git(&dir, &["switch", "-q", "work"]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let t = at_work(&k, &dir).await;

    let before = json!({ "what": "rebase", "commit": main });
    let (text, failed) = t.free("git_look", before).await;
    assert!(!failed && text.contains("Price.kt"), "{text}");
    let go = json!({ "steps": [{ "goal": "rebase", "onto": main }] });
    let (_, text, failed) = t.asked("git_plan", go.clone(), &[YES]).await;
    assert!(!failed && text.contains("clash: Price.kt"), "{text}");
    // Nothing else begins meanwhile.
    let (text, failed) = t.free("git_plan", go).await;
    assert!(failed && text.contains("continue or abort"), "{text}");
    let look = json!({ "what": "conflicts", "file": "Price.kt" });
    let (text, _) = t.free("git_look", look).await;
    assert!(
        text.contains("tax = 2") && text.contains("tax = 3"),
        "{text}"
    );
    let solve = json!({ "file": "Price.kt", "how": "solved" });
    let (_, text, failed) = t.asked("git_solve", solve.clone(), &[YES]).await;
    assert!(failed && text.contains("marks"), "{text}");
    write(&dir, "Price.kt", "val tax = 5\n");
    let (_, text, failed) = t.asked("git_solve", solve, &[YES]).await;
    assert!(!failed && text.contains("No file clashes"), "{text}");
    let on = json!({ "do": "continue" });
    let (_, text, failed) = t.asked("git_plan", on, &[YES]).await;
    assert!(!failed && text.contains("The plan is done"), "{text}");
    assert_eq!(
        git(&dir, &["log", "--format=%s", "-2"]).trim(),
        "Two\nThree"
    );
    assert_eq!(git(&dir, &["show", "HEAD:Price.kt"]).trim(), "val tax = 5");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_worktrees_and_repositories_are_looked_into() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let shop = repo(&base, "shop");
    let lib = repo(&base, "orders-api");
    let far = repo(&base, "stranger");
    for (dir, url) in [
        (&shop, "https://git.example.com/team/shop.git"),
        (&lib, "git@git.example.com:team/orders-api.git"),
        (&far, "https://git.example.com/other/stranger.git"),
    ] {
        git(dir, &["remote", "add", "origin", url]);
    }
    commit(
        &lib,
        "src/Order.java",
        "record Order(long id) {}\n",
        "Order",
    );
    let tree = base.join("shop-fix");
    git(
        &shop,
        &["worktree", "add", "-q", "-b", "fix", tree.to_str().unwrap()],
    );
    write(&tree, "Fix.kt", "fun fix() = Unit\n");
    let k = start(&base).await;
    me(&k, &shop).await;
    let t = at_work(&k, &shop).await;

    let (text, _) = t.free("git_look", json!({ "what": "repositories" })).await;
    assert!(
        text.contains("shop-fix on fix")
            && text.contains("orders-api")
            && !text.contains("stranger"),
        "{text}"
    );
    // The same repository in another folder, with what is not committed there.
    let there = json!({ "project": "shop-fix" });
    let (text, failed) = t.free("git_status", there).await;
    assert!(!failed && text.contains("Fix.kt"), "{text}");
    let file = json!({ "what": "file", "file": "Fix.kt", "project": "shop-fix" });
    assert!(t.free("git_look", file).await.0.contains("fun fix"));
    // Another one is asked about, once.
    let file = json!({ "what": "file", "file": "src/Order.java", "project": "orders-api" });
    let (_, text, failed) = t.asked("git_look", file.clone(), &[NO]).await;
    assert!(failed && text.contains("does not want"), "{text}");
    let (_, text, failed) = t.asked("git_look", file, &[YES]).await;
    assert!(!failed && text.contains("record Order"), "{text}");
    let (text, failed) = t.free("git_log", json!({ "project": "orders-api" })).await;
    assert!(!failed && text.contains("Order"), "{text}");
    // One that has nothing to do with them is none, and nothing is written there by other tools.
    let (text, failed) = t.free("git_status", json!({ "project": "stranger" })).await;
    assert!(failed, "{text}");
    let write = json!({ "message": "x", "project": "orders-api" });
    let (text, failed) = t.free("git_commit", write).await;
    assert!(failed, "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_local_history_gives_a_version_back() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let dir = repo(&base, "shop");
    write(&dir, "Order.java", "class Order { int a; }\n");
    let k = start_with(&base, vec![mod_localhistory::LocalHistoryModule::bundle()]).await;
    me(&k, &dir).await;
    let t = at_work(&k, &dir).await;
    for n in ["b", "c"] {
        let text = format!("class Order {{ int {n}; }}\n");
        let q = json!({ "root": dir, "path": "Order.java", "text": text });
        call(&k, "file.write", q).await;
    }
    let file = dir.join("Order.java");
    let l = wait_for("versions", || async {
        let v = call(&k, "localhistory.timeline", json!({ "path": file })).await;
        let l = v["versions"].as_array().unwrap().clone();
        (l.len() >= 3).then_some(l)
    })
    .await;
    let q = json!({ "what": "versions", "file": "Order.java" });
    let (text, failed) = t.free("local_history", q).await;
    let first = l.last().unwrap()["id"].clone();
    assert!(!failed && text.contains(&format!("id {first}:")), "{text}");
    let q = json!({ "what": "change", "id": l[0]["id"] });
    let (text, _) = t.free("local_history", q).await;
    assert!(text.contains("int b") && text.contains("int c"), "{text}");
    let q = json!({ "file": "Order.java", "id": first });
    let (_, text, failed) = t.asked("local_history_restore", q, &[YES]).await;
    assert!(!failed, "{text}");
    let now = std::fs::read_to_string(&file).unwrap();
    assert!(now.contains("int a"), "{now}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_git_skill_comes_with_the_ide() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let k = start(&base).await;
    let c = call(&k, "ai.chat.start", json!({ "agent": "test", "root": dir })).await;
    let t = Talk {
        k: &k,
        chat: c["chat"].as_str().unwrap().to_owned(),
    };
    let find = || async {
        let v = call(&k, "ai.skills.list", json!({ "roots": [dir] })).await;
        let l = v["skills"].as_array().unwrap().clone();
        l.into_iter().find(|s| s["from"] == "ide").unwrap()
    };
    let s = find().await;
    assert_eq!((&s["stands"], &s["name"]), (&json!("on"), &json!("git")));
    assert!(s["problem"].is_null(), "{s}");
    let (text, failed) = t.free("skill_read", json!({ "name": "git" })).await;
    assert!(!failed && text.contains("git_plan"), "{text}");
    // Each file the skill names is there, and each tool it names exists.
    let tools = call(&k, "ai.tools.list", json!({ "session": t.chat }))
        .await
        .to_string();
    for f in s["files"].as_array().unwrap() {
        let f = f.as_str().unwrap();
        assert!(text.contains(f), "{f}");
        let q = json!({ "name": "git", "file": f });
        let (more, failed) = t.free("skill_read", q).await;
        assert!(!failed, "{more}");
        for word in more.split('`').chain(text.split('`')) {
            let tool = word.contains('_')
                && [
                    "git_", "pull_", "local_", "spring_", "kafka_", "search_", "test_",
                ]
                .iter()
                .any(|p| word.starts_with(p))
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            // Most are only named in the tool that finds them.
            assert!(!tool || tools.contains(word), "{word}");
        }
    }
    // One of one's own goes first; ours is there again without it.
    let own = "---\nname: git\ndescription: My way\n---\n\nMine.\n";
    call(&k, "ai.skills.save", json!({ "text": own })).await;
    assert_eq!(find().await["stands"], "behind");
    let (text, _) = t.free("skill_read", json!({ "name": "git" })).await;
    assert!(text.contains("Mine."), "{text}");
}

/// Answers as the module for pull requests does, and keeps what it was told.
#[derive(Default)]
struct Pulls {
    told: Mutex<Vec<(String, Value)>>,
}

#[plugin_sdk::async_trait]
impl Module for Pulls {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(
            r#"
            [plugin]
            id = "test.pulls"
            version = "0.1.0"
            api = "^1.5"
            kind = "builtin"
            [contributes]
            commands = ["pulls.new", "pulls.open", "pulls.merge.plan", "pulls.merge",
                        "pulls.review.plan", "pulls.review.send", "pulls.threads"]
            "#,
        )
        .unwrap()
    }

    async fn invoke(&self, _: &ModuleContext, c: &str, p: Value) -> Result<Value, PluginError> {
        self.told.lock().unwrap().push((c.to_owned(), p));
        Ok(match c {
            "pulls.new" => json!({ "repo": "team/shop", "default": "main", "there": [],
                "people": [{ "id": "U2", "login": "bo" }], "labels": [{ "id": "L1", "name": "bug" }] }),
            "pulls.open" => json!({ "number": 5, "url": "https://web/5" }),
            "pulls.merge.plan" => {
                json!({ "head": "abc", "now": true, "ways": ["squash"], "usual": "squash",
                "branch": "work", "base": "main",
                "texts": { "squash": { "title": "Prices (#5)", "body": "All of it" } } })
            }
            "pulls.merge" => json!({ "problem": { "kind": "rules", "message": "newer commits" } }),
            _ => json!({}),
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn others_see_nothing_the_person_did_not_read() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let dir = repo(&base, "shop");
    let far = base.join("far.git");
    git(&base, &["init", "-q", "--bare", far.to_str().unwrap()]);
    git(&dir, &["remote", "add", "origin", far.to_str().unwrap()]);
    git(&dir, &["switch", "-q", "-c", "work"]);
    let pulls = Arc::new(Pulls::default());
    let k = start_with(&base, vec![pulls.clone()]).await;
    me(&k, &dir).await;
    let t = at_work(&k, &dir).await;
    let open = json!({ "do": "open", "title": "Prices in cents", "text": "No more floats.",
                       "reviewers": ["bo"], "labels": ["bug"] });
    let (text, failed) = t.free("pull_request_act", open.clone()).await;
    assert!(failed && text.contains("push it first"), "{text}");
    git(&dir, &["push", "-q", "-u", "origin", "work"]);

    let nobody = json!({ "do": "open", "title": "x", "reviewers": ["zed"] });
    let (text, failed) = t.free("pull_request_act", nobody).await;
    assert!(failed && text.contains("zed"), "{text}");
    let done = |c: &str| {
        let told = pulls.told.lock().unwrap();
        told.iter().find(|(n, _)| n == c).map(|(_, p)| p.clone())
    };
    let (q, _, failed) = t.asked("pull_request_act", open.clone(), &[NO]).await;
    assert!(failed && done("pulls.open").is_none());
    let title = q[0]["tool_call"]["title"].as_str().unwrap();
    for words in [
        "work into main",
        "Prices in cents",
        "No more floats.",
        "bo",
        "bug",
    ] {
        assert!(title.contains(words), "{title}");
    }
    let (_, text, failed) = t.asked("pull_request_act", open, &[YES]).await;
    assert!(!failed && text.contains("https://web/5"), "{text}");
    let sent = done("pulls.open").unwrap();
    assert_eq!(
        (&sent["reviewers"], &sent["labels"], &sent["base"]),
        (&json!(["U2"]), &json!(["L1"]), &json!("main"))
    );

    // What the server says no to is told as a no.
    let merge = json!({ "do": "merge", "number": 5 });
    let (q, text, failed) = t.asked("pull_request_act", merge, &[YES]).await;
    let title = q[0]["tool_call"]["title"].as_str().unwrap();
    assert!(
        title.contains("by squash") && title.contains("Prices (#5)"),
        "{title}"
    );
    assert!(failed && text.contains("newer commits"), "{text}");
    assert_eq!(done("pulls.merge").unwrap()["head"], "abc");
}
