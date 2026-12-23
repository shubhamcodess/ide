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
    talk: comments(last: 50) {{ nodes {{ author {{ login }} body createdAt url }} }}
    said: reviews(last: 50) {{ nodes {{ author {{ login }} body state submittedAt url }} }}
    last: commits(last: 1) {{ totalCount nodes {{ commit {{ statusCheckRollup {{ contexts(first: 100) {{ totalCount nodes {{ __typename
      ... on CheckRun {{ name status conclusion detailsUrl startedAt completedAt checkSuite {{ workflowRun {{ workflow {{ name }} }} }} }}
      ... on StatusContext {{ context state targetUrl description }} }} }} }} }} }} }}
  }} }} }}\n{BRIEF}"
    )
}

/// Threads on lines, a hundred at a time.
#[must_use]
pub fn threads() -> String {
    "query($owner: String!, $name: String!, $number: Int!, $after: String) { viewer { login }
  repository(owner: $owner, name: $name) { pullRequest(number: $number) { state headRefOid viewerDidAuthor
    reviewThreads(first: 100, after: $after) { pageInfo { hasNextPage endCursor } nodes {
      id isResolved isOutdated path line startLine originalLine originalStartLine diffSide subjectType
      viewerCanReply viewerCanResolve viewerCanUnresolve resolvedBy { login }
      comments(first: 50) { totalCount nodes { body createdAt url author { login ... on User { databaseId } } viewerDidAuthor state
        diffHunk originalCommit { oid } } } } }
  } } }"
        .to_owned()
}

/// What has to be known right before a review is sent.
#[must_use]
pub fn before_sending() -> String {
    "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) {
  pullRequest(number: $number) { id state reviews(states: PENDING, first: 1) { nodes {
    id url comments(first: 100) { nodes { path body } } } } } } }"
        .to_owned()
}

/// How a review stands that was begun before.
#[must_use]
pub fn review() -> String {
    "query($id: ID!) { node(id: $id) { ... on PullRequestReview { state url } } }".to_owned()
}

/// Begins a review; without an event only its author sees it.
#[must_use]
pub fn begin() -> String {
    "mutation($input: AddPullRequestReviewInput!) { addPullRequestReview(input: $input) { pullRequestReview { id } } }".to_owned()
}

#[must_use]
pub fn reply() -> String {
    "mutation($input: AddPullRequestReviewThreadReplyInput!) { addPullRequestReviewThreadReply(input: $input) { comment { id } } }".to_owned()
}

#[must_use]
pub fn submit() -> String {
    "mutation($input: SubmitPullRequestReviewInput!) { submitPullRequestReview(input: $input) { pullRequestReview { state url } } }".to_owned()
}

/// Only a review that was not published can be taken back.
#[must_use]
pub fn take_back() -> String {
    "mutation($id: ID!) { deletePullRequestReview(input: { pullRequestReviewId: $id }) { pullRequestReview { id } } }".to_owned()
}

#[must_use]
pub fn resolve(done: bool) -> String {
    let what = if done {
        "resolveReviewThread"
    } else {
        "unresolveReviewThread"
    };
    format!("mutation($id: ID!) {{ {what}(input: {{ threadId: $id }}) {{ thread {{ id }} }} }}")
}

/// The threads of one answer, each with the commit its lines are of.
#[must_use]
pub fn talk(pull: &Value) -> Vec<Value> {
    nodes(&pull["reviewThreads"])
        .iter()
        .filter_map(|t| {
            // What the person began on the web is not said yet.
            let said: Vec<&Value> = nodes(&t["comments"])
                .iter()
                .filter(|c| c["state"] != "PENDING")
                .collect();
            let first = said.first()?;
            let moved = t["isOutdated"] == true || t["line"].is_null();
            let (line, start, sha) = if moved {
                (&t["originalLine"], &t["originalStartLine"], &first["originalCommit"]["oid"])
            } else {
                (&t["line"], &t["startLine"], &pull["headRefOid"])
            };
            Some(json!({
                "id": t["id"], "path": t["path"], "sha": sha, "outdated": t["isOutdated"],
                "side": if t["diffSide"] == "LEFT" { "old" } else { "new" },
                "whole": t["subjectType"] == "FILE",
                "to": line, "from": if start.is_null() { line } else { start },
                "resolved": t["isResolved"], "by": t["resolvedBy"]["login"],
                "can_reply": t["viewerCanReply"],
                "can_resolve": t["viewerCanResolve"] == true || t["viewerCanUnresolve"] == true,
                "hunk": first["diffHunk"], "total": t["comments"]["totalCount"],
                "comments": said.iter().map(|c| json!({
                    "who": c["author"]["login"].as_str().unwrap_or("ghost"),
                    "body": c["body"], "at": c["createdAt"], "url": c["url"], "mine": c["viewerDidAuthor"],
                    "who_id": c["author"]["databaseId"],
                })).collect::<Vec<_>>(),
            }))
        })
        .collect()
}

/// Whether a comment suggests exactly this code.
#[must_use]
pub fn suggests(body: &str, code: &str) -> bool {
    let body = body.replace("\r\n", "\n");
    let mut lines = body.split('\n');
    while let Some(l) = lines.next() {
        let l = l.trim();
        let fence = l.len() - l.trim_start_matches('`').len();
        if fence < 3 || l[fence..].trim() != "suggestion" {
            continue;
        }
        let end = |x: &&str| {
            let x = x.trim();
            !(x.len() >= fence && x.bytes().all(|b| b == b'`'))
        };
        let inside: Vec<&str> = lines.by_ref().take_while(end).collect();
        if inside.join("\n") == code {
            return true;
        }
    }
    false
}

/// The run and the job of GitHub Actions a check's address leads to. The
/// numbers of the question itself end at two thousand million, and these do not.
fn action(url: &Value) -> (Option<u64>, Option<u64>) {
    let Some((_, rest)) = url.as_str().and_then(|u| u.split_once("/actions/runs/")) else {
        return (None, None);
    };
    let mut parts = rest.split(['/', '?', '#']);
    let run = parts.next().and_then(|n| n.parse().ok());
    let job = (parts.next() == Some("job"))
        .then(|| parts.next()?.parse().ok())
        .flatten();
    (run, job)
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
    let mut talk: Vec<Value> = nodes(&p["talk"])
        .iter()
        .map(|c| (c, &c["createdAt"], Value::Null))
        .chain(nodes(&p["said"]).iter().map(|r| {
            let how = r["state"].as_str().unwrap_or_default().to_ascii_lowercase();
            (r, &r["submittedAt"], json!(how))
        }))
        .filter(|(c, _, how)| {
            how != "pending" && c["body"].as_str().is_some_and(|b| !b.trim().is_empty())
        })
        .map(|(c, at, how)| {
            json!({ "who": c["author"]["login"].as_str().unwrap_or("ghost"), "body": c["body"],
                    "at": at, "url": c["url"], "how": how })
        })
        .collect();
    talk.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    v["talk"] = json!(talk);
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
    let (run, job) = action(&c["detailsUrl"]);
    json!({ "name": c["name"], "state": how, "url": c["detailsUrl"], "run": run, "job": job,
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
    fn a_suggestion_is_known_by_its_code_and_a_job_by_its_address() {
        let body =
            "Try\r\n```suggestion\r\nlet a = 1;\r\n\r\nb\r\n```\nor\n````suggestion\n```x\n````";
        assert!(suggests(body, "let a = 1;\n\nb") && suggests(body, "```x"));
        assert!(!suggests(body, "let a = 1;") && !suggests("```rust\nx\n```", "x"));
        let u = json!("https://github.com/a/b/actions/runs/30000000000/job/40000000001?pr=3");
        assert_eq!(action(&u), (Some(30_000_000_000), Some(40_000_000_001)));
        assert_eq!(action(&json!("https://ci/x/1")), (None, None));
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
