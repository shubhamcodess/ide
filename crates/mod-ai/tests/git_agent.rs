#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The git agent: an agent-proposed rebase is confirmed, then executed step
//! by step with ledger entries as `agent:git`; conflicts stop the plan
//! until the user resolves them; a plan for an old HEAD refuses to start.
//! And AI-drafted commit messages that follow the commit rules.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use serde_json::json;

/// An origin, a clone on `feature/pay-42` with two commits, and two new
/// commits on origin's `main`. `clash` makes the second feature commit
/// conflict with main.
fn setup(base: &Path, clash: bool) -> PathBuf {
    let origin = repo(base, "origin");
    git(&origin, &["checkout", "-q", "-b", "side"]);
    git(base, &["clone", "-q", &origin.to_string_lossy(), "work"]);
    let work = canonical(&base.join("work"));
    git(
        &work,
        &["checkout", "-q", "-b", "feature/pay-42", "origin/main"],
    );
    commit(&work, "a.txt", "feature a\n", "Add a");
    commit(&work, "shared.txt", "feature version\n", "Edit shared");
    git(&origin, &["checkout", "-q", "main"]);
    commit(&origin, "b.txt", "main b\n", "Add b on main");
    let shared = if clash { "main version\n" } else { "x\n" };
    let file = if clash { "shared.txt" } else { "other.txt" };
    commit(&origin, file, shared, "Main change");
    work
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_rebase_runs_step_by_step_in_the_ledger() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = setup(&base, false);
    let k = start(&base).await;
    me(&k, &work).await;

    let plan = call(
        &k,
        "ai.git.plan",
        json!({ "root": work, "goal": "rebase", "onto": "origin/main" }),
    )
    .await;
    let id = plan["id"].as_str().unwrap().to_owned();
    assert_eq!(plan["state"], "proposed");
    assert_eq!(plan["summary"], "Rebase feature/pay-42 onto origin/main");
    let commands: Vec<&str> = plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["command"].as_str().unwrap())
        .collect();
    assert_eq!(commands, ["git.fetch", "git.rebase"]);
    assert_eq!(plan["steps"][1]["destructive"], true);

    // Nothing runs before the user confirms.
    assert!(
        err(&k, "ai.git.step", json!({ "plan": id }))
            .await
            .contains("confirm the plan first")
    );
    assert_eq!(
        call(&k, "ai.git.confirm", json!({ "plan": id })).await["state"],
        "confirmed"
    );

    let p = call(&k, "ai.git.step", json!({ "plan": id })).await;
    assert_eq!(p["steps"][0]["status"], "done");
    assert_eq!(p["steps"][1]["status"], "pending");
    assert_eq!(p["state"], "confirmed");
    let p = call(&k, "ai.git.step", json!({ "plan": id })).await;
    assert_eq!(p["state"], "done");
    let log = git(&work, &["log", "--format=%s", "origin/main..HEAD"]);
    assert_eq!(log, "Edit shared\nAdd a\n");
    assert!(
        git(
            &work,
            &["merge-base", "--is-ancestor", "origin/main", "HEAD"]
        )
        .is_empty()
    );
    assert!(
        err(&k, "ai.git.step", json!({ "plan": id }))
            .await
            .contains("Done")
    );

    // The ledger: the plan's own events and the git module's rebase, all as
    // agent:git under the plan id; the confirmation is the user's.
    let ai = events(&k, "ai").await;
    let types: Vec<&str> = ai.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        types,
        [
            "ai.plan.proposed",
            "ai.plan.confirmed",
            "ai.plan.step",
            "ai.plan.step"
        ]
    );
    for r in &ai {
        let want = if r.0 == "ai.plan.confirmed" {
            "plugin:dev.core.ai"
        } else {
            "agent:git"
        };
        assert_eq!(r.1, want, "{r:?}");
    }
    assert!(
        ai.iter()
            .filter(|r| r.0 != "ai.plan.confirmed")
            .all(|r| r.2.as_deref() == Some(id.as_str()))
    );
    let git_rows = events(&k, "git").await;
    let rebased = git_rows
        .iter()
        .find(|r| r.0 == "git.rebased")
        .expect("the rebase is in the ledger");
    assert_eq!(rebased.1, "agent:git");
    assert_eq!(rebased.2.as_deref(), Some(id.as_str()));
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicts_stop_the_plan_and_old_plans_refuse() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = setup(&base, true);
    let k = start(&base).await;
    me(&k, &work).await;

    // A plan made before HEAD moved refuses to start.
    let old = call(
        &k,
        "ai.git.plan",
        json!({ "root": work, "goal": "rebase", "onto": "origin/main" }),
    )
    .await;
    commit(&work, "c.txt", "c\n", "Add c");
    let e = err(&k, "ai.git.confirm", json!({ "plan": old["id"] })).await;
    assert!(e.contains("changed since this plan was made"), "{e}");
    assert_eq!(
        call(&k, "ai.git.show", json!({ "plan": old["id"] })).await["state"],
        "cancelled"
    );

    let plan = call(
        &k,
        "ai.git.plan",
        json!({ "root": work, "goal": "rebase", "onto": "origin/main" }),
    )
    .await;
    let id = plan["id"].as_str().unwrap().to_owned();
    call(&k, "ai.git.confirm", json!({ "plan": id })).await;
    let p = call(&k, "ai.git.run", json!({ "plan": id })).await;
    assert_eq!(p["state"], "stopped");
    assert_eq!(p["stop"]["kind"], "conflicts");
    assert!(
        err(&k, "ai.git.step", json!({ "plan": id }))
            .await
            .contains("stopped")
    );
    // Planning anything else waits for the rebase in progress.
    assert!(
        err(&k, "ai.git.plan", json!({ "root": work, "goal": "sync" }))
            .await
            .contains("in progress")
    );

    call(
        &k,
        "git.resolve",
        json!({ "root": work, "path": "shared.txt", "text": "both versions\n" }),
    )
    .await;
    let p = call(&k, "ai.git.continue", json!({ "plan": id })).await;
    assert_eq!(p["state"], "done", "{p}");
    assert_eq!(
        std::fs::read_to_string(work.join("shared.txt")).unwrap(),
        "both versions\n"
    );
    let ai = events(&k, "ai").await;
    assert!(
        ai.iter()
            .any(|r| r.0 == "ai.plan.stopped" && r.1 == "agent:git")
    );

    // Cancelling a stopped plan aborts the operation it left.
    let second = base.join("second");
    std::fs::create_dir_all(&second).unwrap();
    let work = setup(&second, true);
    me(&k, &work).await;
    let head = git(&work, &["rev-parse", "HEAD"]);
    let plan = call(
        &k,
        "ai.git.plan",
        json!({ "root": work, "goal": "rebase", "onto": "origin/main" }),
    )
    .await;
    let id = plan["id"].as_str().unwrap().to_owned();
    call(&k, "ai.git.confirm", json!({ "plan": id })).await;
    assert_eq!(
        call(&k, "ai.git.run", json!({ "plan": id })).await["state"],
        "stopped"
    );
    let ask = call(&k, "ai.git.cancel", json!({ "plan": id })).await;
    assert_eq!(ask["confirm_required"], true, "{ask}");
    assert_eq!(
        call(&k, "ai.git.show", json!({ "plan": id })).await["state"],
        "stopped"
    );
    let c = call(&k, "ai.git.cancel", json!({ "plan": id, "confirm": true })).await;
    assert_eq!(c["state"], "cancelled");
    assert_eq!(c["steps"][1]["status"], "skipped");
    assert_eq!(
        git(&work, &["rev-parse", "HEAD"]),
        head,
        "the rebase was aborted"
    );
    assert!(call(&k, "git.state", json!({ "root": work })).await["state"].is_null());
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn commit_drafts_follow_the_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        "[settings.git.commit_rules]\ntitle = \"{branch.ticket}: {summary}\"\nrequire_ticket = true\n",
    );
    let work = repo(&base, "svc");
    git(&work, &["checkout", "-q", "-b", "feature/pay-42-retry"]);
    write(&work, "Retry.java", "class Retry {}\n");
    git(&work, &["add", "Retry.java"]);
    let k = start(&base).await;
    me(&k, &work).await;

    // An agent writes the summary from the staged diff.
    let d = call(
        &k,
        "ai.commit.draft",
        json!({ "root": work, "agent": "test" }),
    )
    .await;
    assert_eq!(d["summary_source"], "agent", "{d}");
    assert_eq!(d["title"], "PAY-42: Add retries to payments");
    assert!(d["problems"].as_array().unwrap().is_empty(), "{d}");
    // The chat it used is gone, and it could not write.
    assert!(
        call(&k, "ai.chat.list", json!({})).await["chats"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Without an agent the rules' own fallback is used.
    let d = call(&k, "ai.commit.draft", json!({ "root": work })).await;
    assert_eq!(d["summary_source"], "rules");
    assert!(d["title"].as_str().unwrap().starts_with("PAY-42: "), "{d}");
    // A given summary wins.
    let d = call(
        &k,
        "ai.commit.draft",
        json!({ "root": work, "summary": "Retry payments", "agent": "test" }),
    )
    .await;
    assert_eq!(d["summary_source"], "given");
    assert_eq!(d["title"], "PAY-42: Retry payments");
    // The user commits the draft.
    call(
        &k,
        "git.commit",
        json!({ "root": work, "message": d["message"] }),
    )
    .await;
    assert_eq!(
        git(&work, &["log", "-1", "--format=%s"]),
        "PAY-42: Retry payments\n"
    );
    k.shutdown().await.unwrap();
}

/// Without rules: lines below the title, nobody credited, a stop, and an
/// organisation that lets no agent write.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_writes_a_whole_message_and_can_be_stopped() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = repo(&base, "svc");
    write(&work, "Retry.kt", "class Retry // BODY\n");
    git(&work, &["add", "Retry.kt"]);
    let k = start(&base).await;
    me(&k, &work).await;
    let ask = json!({ "root": work, "agent": "test", "begun": "retries" });
    let d = call(&k, "ai.commit.draft", ask).await;
    assert_eq!(
        d["message"], "Add retries\n\n- Begun true, titles true",
        "{d}"
    );

    write(&work, "Retry.kt", "class Retry // wait\n");
    git(&work, &["add", "Retry.kt"]);
    let ask = json!({ "root": work, "agent": "test" });
    let stop = async {
        for _ in 0..200 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            if call(&k, "ai.commit.stop", json!({ "root": work })).await["stopped"] == true {
                return;
            }
        }
        panic!("nothing was being written");
    };
    let (d, ()) = tokio::join!(call(&k, "ai.commit.draft", ask), stop);
    assert_eq!(d["stopped"], true, "{d}");
    let left = call(&k, "ai.commit.stop", json!({ "root": work })).await;
    assert_eq!(left["stopped"], false);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organisation_can_keep_agents_from_commit_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        "locked = [\"ai.commit.agent\"]\n[settings.ai.commit]\nagent = \"rules\"\n",
    );
    let work = repo(&base, "svc");
    write(&work, "Retry.java", "class Retry {}\n");
    git(&work, &["add", "Retry.java"]);
    let k = start(&base).await;
    me(&k, &work).await;
    let ask = json!({ "root": work, "agent": "test" });
    assert!(
        err(&k, "ai.commit.draft", ask)
            .await
            .contains("lets no agent write")
    );
    let d = call(&k, "ai.commit.draft", json!({ "root": work })).await;
    assert_eq!(d["summary_source"], "rules");
    k.shutdown().await.unwrap();
}

/// One's own words become a plan: plain ones at once, others through an agent,
/// which may only choose goals of the list.
#[tokio::test(flavor = "multi_thread")]
async fn words_become_a_plan() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let work = setup(&base, false);
    let k = start(&base).await;
    me(&k, &work).await;
    let say = |t: &str| json!({ "root": work, "say": t, "agent": "test" });

    // Plain words ask nobody. The server's branch was changed since: the first
    // push is refused, which stops the plan and is not taken for done.
    let p = call(
        &k,
        "ai.git.plan",
        json!({ "root": work, "say": "rebase onto main and push" }),
    )
    .await;
    assert_eq!(p["by"], json!(null));
    assert_eq!(
        p["steps"].as_array().unwrap().len(),
        3,
        "one fetch for both: {p}"
    );
    assert_eq!(p["steps"][2]["lasting"], true);
    call(&k, "ai.git.confirm", json!({ "plan": p["id"] })).await;
    let p = call(&k, "ai.git.run", json!({ "plan": p["id"] })).await;
    assert_ne!(p["state"], "failed", "{p}");

    let says = call(&k, "ai.git.plan", say("make it nice")).await;
    assert_eq!(says["says"], "Which branch do you mean?");
    let e = err(&k, "ai.git.plan", say("do harm")).await;
    assert!(e.contains("no answer that can be used"), "{e}");
    let says = call(
        &k,
        "ai.git.plan",
        json!({ "root": work, "say": "make it nice" }),
    )
    .await;
    assert!(says["says"].as_str().unwrap().contains("Without an agent"));

    // A new branch, and commits by topic; a password file is only named.
    write(&work, "a.txt", "feature a\nmore\n");
    write(&work, "b.txt", "new words\n");
    write(&work, ".env", "PASSWORD=hunter2\n");
    let p = call(&k, "ai.git.plan", say("tidy this up")).await;
    assert_eq!(p["by"], "test");
    assert_eq!(p["note"], "Left out: .env.");
    let before = git(&work, &["rev-parse", "HEAD"]);
    call(&k, "ai.git.confirm", json!({ "plan": p["id"] })).await;
    let p = call(&k, "ai.git.run", json!({ "plan": p["id"] })).await;
    assert_eq!(p["state"], "done", "{p}");
    assert_eq!(
        git(&work, &["log", "-2", "--format=%s|%b"]).trim(),
        "Change a|\nAdd b|- For the trial"
    );
    assert_eq!(git(&work, &["rev-parse", "HEAD~2"]), before);
    assert_eq!(git(&work, &["status", "--porcelain"]).trim(), "?? .env");

    let t = call(
        &k,
        "ai.pull.draft",
        json!({ "root": work, "base": "origin/main", "branch": "tidy/up", "agent": "test" }),
    )
    .await;
    assert_eq!(t["title"], "Add retries");
    assert_eq!(t["body"], "## Why\nPayments fail.");
    k.shutdown().await.unwrap();
}

/// Finished or aborted in the conflict editor, the plan knows it.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_goes_on_after_the_person_solved_it_elsewhere() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    for finish in [true, false] {
        let base = canonical(tmp.path()).join(format!("at-{finish}"));
        std::fs::create_dir_all(&base).unwrap();
        policy(&base, 0, "");
        let work = setup(&base, true);
        me(&k, &work).await;
        let p = call(
            &k,
            "ai.git.plan",
            json!({ "root": work, "goals": [
                { "goal": "rebase", "onto": "origin/main" }, { "goal": "fetch", "remote": "origin" },
                { "goal": "branch", "branch": "after/it" }
            ] }),
        )
        .await;
        let id = p["id"].clone();
        call(&k, "ai.git.confirm", json!({ "plan": id })).await;
        let p = call(&k, "ai.git.run", json!({ "plan": id })).await;
        assert_eq!(p["stop"]["kind"], "conflicts", "{p}");
        let e = err(&k, "ai.git.continue", json!({ "plan": id })).await;
        assert!(e.contains("still clash"), "{e}");
        if finish {
            let solved = json!({ "root": work, "path": "shared.txt", "text": "both\n" });
            call(&k, "git.resolve", solved).await;
            call(&k, "git.continue", json!({ "root": work })).await;
            let p = call(&k, "ai.git.continue", json!({ "plan": id })).await;
            assert_eq!(p["steps"][1]["status"], "done", "{p}");
            assert_eq!(p["state"], "confirmed");
        } else {
            call(&k, "git.abort", json!({ "root": work, "confirm": true })).await;
            let p = call(&k, "ai.git.continue", json!({ "plan": id })).await;
            assert_eq!(p["state"], "cancelled", "{p}");
            assert_eq!(p["steps"][2]["status"], "skipped");
        }
    }
    k.shutdown().await.unwrap();
}
