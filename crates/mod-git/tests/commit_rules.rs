#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Commit rules through the kernel: a locked org template blocks a bad
//! message with a fix, the fix drafts a compliant one, a repository file
//! cannot loosen locked rules, and without rules nothing changes.

mod common;

use common::*;
use serde_json::json;

/// Writes an org policy that sets and locks the commit rules.
fn org_policy(base: &std::path::Path) {
    let dir = base.join("home").join("settings");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("policy.toml"),
        r#"
locked = ["git.commit_rules"]

[settings.git.commit_rules]
title = "{branch.ticket}: {summary}"
summary_source = ["ticket.title", "summary", "diff.summary"]
body = "{diff.bullets}"
ticket_pattern = "[A-Z]+-\\d+"
require_ticket = true
max_title_length = 60
trailers = { signed_off_by = true }
"#,
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn locked_org_rules_block_and_fix() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    org_policy(&base);
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    git(&dir, &["checkout", "-q", "-b", "feature/pay-42-retry"]);
    // The repository tries to loosen the rules; the org lock wins.
    write(
        &dir,
        ".ide/commit.toml",
        "[commit]\nrequire_ticket = false\n",
    );
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    let rules = call(&k, "git.commit_rules", json!({ "root": r })).await;
    assert_eq!(rules["sources"], json!(["org"]));
    assert_eq!(rules["locked"], true);
    assert_eq!(rules["rules"]["require_ticket"], true);
    assert!(rules["ignored"][0].as_str().unwrap().contains("locks"));

    write(&dir, "a.txt", "a\nb\n");
    write(&dir, "Retry.java", "class Retry {}\n");
    git(&dir, &["add", "-A"]);
    let before = git(&dir, &["rev-parse", "HEAD"]);

    let blocked = call(&k, "git.commit", json!({ "root": r, "message": "wip" })).await;
    assert_eq!(blocked["blocked"], "commit_rules");
    let codes: Vec<&str> = blocked["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["missing_ticket", "missing_sign_off"]);
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD"]),
        before,
        "nothing committed"
    );

    // The fix drafts a message that passes, from the branch and the diff.
    let fix = &blocked["fix"];
    assert_eq!(fix["command"], "git.commit_template");
    let mut params = fix["params"].clone();
    params["ticket_title"] = json!("Retry failed payments");
    let draft = call(&k, "git.commit_template", params).await;
    let message = draft["message"].as_str().unwrap();
    assert_eq!(
        message,
        "PAY-42: Retry failed payments\n\n- Add .ide/commit.toml\n- Add Retry.java\n- Update a.txt\n\nSigned-off-by: Test Person <me@example.com>"
    );
    assert_eq!(draft["problems"], json!([]));
    let ok = call(
        &k,
        "git.commit_validate",
        json!({ "root": r, "message": message }),
    )
    .await;
    assert_eq!(ok["ok"], true);

    let done = call(&k, "git.commit", json!({ "root": r, "message": message })).await;
    assert!(done.get("blocked").is_none(), "{done}");
    assert_eq!(subjects(&dir, "-1"), ["PAY-42: Retry failed payments"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn repository_rules_apply_when_nothing_is_locked() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let dir = repo(&base, "svc", &[("a.txt", "a\n")]);
    let k = start(&base).await;
    me(&k, &dir).await;
    let r = root(&dir);

    // No rules: any message goes through, as before.
    commit(&dir, "a.txt", "a\nb\n", "setup");
    write(&dir, "a.txt", "a\nb\nc\n");
    git(&dir, &["add", "-A"]);
    let plain = call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "anything" }),
    )
    .await;
    assert!(plain.get("blocked").is_none());

    // A repository file with conventional types, warn-only.
    write(
        &dir,
        ".ide/commit.toml",
        "[commit]\ntypes = [\"feat\", \"fix\"]\nenforce = false\n",
    );
    git(&dir, &["add", "-A"]);
    let warned = call(
        &k,
        "git.commit",
        json!({ "root": r, "message": "add rules" }),
    )
    .await;
    assert!(warned.get("blocked").is_none());
    assert_eq!(warned["rule_warnings"][0]["code"], "bad_type");

    let v = call(
        &k,
        "git.commit_validate",
        json!({ "root": r, "message": "feat: add retries" }),
    )
    .await;
    assert_eq!(v["problems"], json!([]));
}
