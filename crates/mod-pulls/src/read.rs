//! The questions to GitHub and what the screen gets of the answers.

use std::fmt::Write as _;

use serde_json::{Value, json};

/// Open pull requests read of one repository; the count says if there are more.
const PER_REPO: u32 = 50;

/// Teams are not asked for by name: that needs a right many keys lack, and
/// the search below knows the person's teams without it.
const BRIEF: &str = "fragment P on PullRequest {
  number title url isDraft state createdAt updatedAt author { login }
  headRefName baseRefName headRefOid baseRefOid isCrossRepository
  changedFiles additions deletions mergeable reviewDecision
  comments { totalCount } repository { nameWithOwner }
  reviewRequests(first: 20) { nodes { requestedReviewer { __typename ... on User { login } } } }
  assignees(first: 10) { nodes { login } }
  commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
}";

/// One question for several repositories; `mine` adds what concerns the
/// person, which also finds it beyond the newest of a busy repository.
#[must_use]
pub fn list(repos: &[String], mine: bool) -> String {
    let mut q = "query { viewer { login }\n".to_owned();
    for (i, r) in repos.iter().enumerate() {
        let (owner, name) = r.split_once('/').unwrap_or((r, ""));
        let _ = writeln!(
            q,
            "r{i}: repository(owner: {}, name: {}) {{ pullRequests(states: OPEN, first: {PER_REPO}, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{ totalCount nodes {{ ...P }} }} }}",
            json!(owner),
            json!(name)
        );
    }
    if mine {
        for (as_, who) in [
            ("asked", "review-requested"),
            ("own", "author"),
            ("given", "assignee"),
        ] {
            let _ = writeln!(
                q,
                "{as_}: search(type: ISSUE, first: 50, query: \"is:pr is:open {who}:@me\") {{ nodes {{ ...P }} }}"
            );
        }
    }
    q + "}\n" + BRIEF
}

/// One pull request with its text and checks.
#[must_use]
pub fn one() -> String {
    format!(
        "query($owner: String!, $name: String!, $number: Int!) {{ viewer {{ login }}
  repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ ...P
    body mergedAt closedAt labels(first: 20) {{ nodes {{ name }} }}
    latestReviews(first: 30) {{ nodes {{ author {{ login }} state submittedAt }} }}
    reviewThreads {{ totalCount }}
    last: commits(last: 1) {{ totalCount nodes {{ commit {{ statusCheckRollup {{ contexts(first: 100) {{ totalCount nodes {{ __typename
      ... on CheckRun {{ name status conclusion detailsUrl startedAt completedAt checkSuite {{ workflowRun {{ workflow {{ name }} }} }} }}
      ... on StatusContext {{ context state targetUrl description }} }} }} }} }} }} }}
  }} }} }}\n{BRIEF}"
    )
}

fn nodes(v: &Value) -> &[Value] {
    v["nodes"].as_array().map_or(&[], Vec::as_slice)
}

/// `pass`, `fail`, `running` or nothing.
fn state(s: &Value) -> Option<&'static str> {
    Some(match s.as_str()? {
        "SUCCESS" => "pass",
        "FAILURE" | "ERROR" => "fail",
        "PENDING" | "EXPECTED" => "running",
        _ => return None,
    })
}

/// A row of the list.
#[must_use]
pub fn brief(p: &Value, me: &str) -> Value {
    let is_me = |v: &Value| v.as_str().is_some_and(|l| l.eq_ignore_ascii_case(me));
    let asked: Vec<&Value> = nodes(&p["reviewRequests"])
        .iter()
        .map(|n| &n["requestedReviewer"])
        .collect();
    json!({
        "number": p["number"], "title": p["title"], "url": p["url"],
        "draft": p["isDraft"], "state": p["state"].as_str().map(str::to_ascii_lowercase),
        // The account of somebody who left GitHub.
        "author": p["author"]["login"].as_str().unwrap_or("ghost"),
        "created": p["createdAt"], "updated": p["updatedAt"],
        "head": p["headRefName"], "base": p["baseRefName"],
        "sha": p["headRefOid"], "base_sha": p["baseRefOid"], "fork": p["isCrossRepository"],
        "files": p["changedFiles"], "added": p["additions"], "removed": p["deletions"],
        "clash": p["mergeable"] == "CONFLICTING",
        "decision": p["reviewDecision"].as_str().map(str::to_ascii_lowercase),
        "checks": nodes(&p["commits"]).first()
            .and_then(|c| state(&c["commit"]["statusCheckRollup"]["state"])),
        "comments": p["comments"]["totalCount"],
        "asked": asked.iter().any(|r| is_me(&r["login"])),
        "own": is_me(&p["author"]["login"]),
        "given": nodes(&p["assignees"]).iter().any(|a| is_me(&a["login"])),
        "reviewers": asked.iter().filter_map(|r| r["login"].as_str()).collect::<Vec<_>>(),
        "teams": asked.iter().filter(|r| r["__typename"] == "Team").count(),
        "assignees": nodes(&p["assignees"]).iter().filter_map(|a| a["login"].as_str()).collect::<Vec<_>>(),
    })
}

/// The page of one.
#[must_use]
pub fn page(p: &Value, me: &str) -> Value {
    let mut v = brief(p, me);
    v["body"] = json!(p["body"].as_str().unwrap_or_default());
    v["merged"] = p["mergedAt"].clone();
    v["closed"] = p["closedAt"].clone();
    v["labels"] = nodes(&p["labels"])
        .iter()
        .map(|l| l["name"].clone())
        .collect();
    v["reviews"] = nodes(&p["latestReviews"])
        .iter()
        .map(|r| {
            json!({ "who": r["author"]["login"].as_str().unwrap_or("ghost"),
                    "state": r["state"].as_str().unwrap_or_default().to_ascii_lowercase(),
                    "at": r["submittedAt"] })
        })
        .collect();
    v["threads"] = p["reviewThreads"]["totalCount"].clone();
    let contexts =
        nodes(&p["last"]).first().map_or(
            &Value::Null,
            |c| &c["commit"]["statusCheckRollup"]["contexts"],
        );
    v["runs"] = nodes(contexts).iter().map(check).collect();
    v["runs_total"] = contexts["totalCount"].clone();
    v
}

fn check(c: &Value) -> Value {
    if c["__typename"] == "StatusContext" {
        return json!({ "name": c["context"], "state": state(&c["state"]).unwrap_or("skipped"),
                       "url": c["targetUrl"], "text": c["description"] });
    }
    let how = match (c["status"].as_str(), c["conclusion"].as_str()) {
        (Some("COMPLETED"), Some("SUCCESS")) => "pass",
        (Some("COMPLETED"), Some("NEUTRAL" | "SKIPPED" | "STALE")) => "skipped",
        (Some("COMPLETED"), _) => "fail",
        _ => "running",
    };
    json!({ "name": c["name"], "state": how, "url": c["detailsUrl"],
            "group": c["checkSuite"]["workflowRun"]["workflow"]["name"],
            "started": c["startedAt"], "ended": c["completedAt"] })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn names_are_quoted_in_the_question() {
        let q = list(&["a/b\"c".to_owned()], false);
        assert!(
            q.contains(r#"r0: repository(owner: "a", name: "b\"c")"#),
            "{q}"
        );
        assert!(!q.contains("search"));
    }

    #[test]
    fn a_page_says_whose_turn_it_is_and_how_the_checks_went() {
        let v = page(
            &json!({
                "number": 7, "title": "T", "author": null, "mergeable": "CONFLICTING",
                "reviewDecision": "CHANGES_REQUESTED",
                "reviewRequests": { "nodes": [
                    { "requestedReviewer": { "__typename": "User", "login": "Ann" } },
                    { "requestedReviewer": { "__typename": "Team" } },
                    { "requestedReviewer": null } ] },
                "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": "FAILURE" } } }] },
                "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "totalCount": 3, "nodes": [
                    { "__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "TIMED_OUT" },
                    { "__typename": "CheckRun", "name": "lint", "status": "IN_PROGRESS" },
                    { "__typename": "StatusContext", "context": "old", "state": "SUCCESS" } ] } } } }] },
            }),
            "ann",
        );
        assert_eq!(
            (
                &v["asked"],
                &v["teams"],
                &v["clash"],
                &v["checks"],
                &v["author"]
            ),
            (
                &json!(true),
                &json!(1),
                &json!(true),
                &json!("fail"),
                &json!("ghost")
            )
        );
        let runs: Vec<_> = v["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["state"].as_str().unwrap())
            .collect();
        assert_eq!(runs, ["fail", "running", "pass"]);
    }
}
