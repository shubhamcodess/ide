//! What changes a pull request besides its review: opening one, merging it,
//! running its checks again, and taking a suggestion over as a commit
//! (ADR-0060). Each reads how things stand first, so that asking twice, or
//! after a lost answer, does nothing twice.

use base64::Engine as _;
use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::talk::{at, is_sha};
use crate::{Place, PullsModule, R, Ready, ask, fail, params, post, read, ready};

/// The type of an ordinary file, as git writes it.
const PLAIN_FILE: u64 = 0o100_644;

#[derive(Deserialize)]
struct New {
    root: String,
    branch: String,
}

#[derive(Deserialize)]
struct People {
    root: String,
    text: String,
}

#[derive(Deserialize)]
struct Open {
    root: String,
    branch: String,
    /// The last commit the person saw; the server has to have it.
    head: String,
    base: String,
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    /// Ids, as `pulls.new` gave them.
    #[serde(default)]
    reviewers: Vec<String>,
    #[serde(default)]
    labels: Vec<String>,
}

#[derive(Deserialize)]
struct Which {
    root: String,
    number: u64,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum How {
    Merge,
    Squash,
    Rebase,
}

impl How {
    fn name(self) -> &'static str {
        match self {
            Self::Merge => "MERGE",
            Self::Squash => "SQUASH",
            Self::Rebase => "REBASE",
        }
    }
}

#[derive(Deserialize)]
struct Merge {
    root: String,
    number: u64,
    /// The commit the person decided on; a newer one is not merged unseen.
    head: String,
    how: How,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    /// As soon as the rules of the repository allow it.
    #[serde(default)]
    later: bool,
    #[serde(default)]
    delete_branch: bool,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Turn {
    Ready,
    Draft,
    Close,
    Reopen,
    /// Brings the newest of its base into it.
    Update,
    /// Does not merge by itself any more.
    Wait,
}

#[derive(Deserialize)]
struct Change {
    root: String,
    number: u64,
    head: String,
    to: Turn,
}

#[derive(Deserialize)]
struct Again {
    root: String,
    /// The run of a workflow, and one job of it; without one, all that failed.
    run: u64,
    #[serde(default)]
    job: Option<u64>,
}

#[derive(Deserialize)]
struct Take {
    root: String,
    number: u64,
    head: String,
    thread: String,
    /// Which comment of the thread, and the code it suggests.
    comment: usize,
    code: String,
    title: String,
}

const NEW: &str = "query($owner: String!, $name: String!, $branch: String!) { viewer { login }
  repository(owner: $owner, name: $name) { id viewerPermission defaultBranchRef { name }
    pullRequestTemplates { filename body }
    assignableUsers(first: 100) { totalCount nodes { id login name } }
    labels(first: 100, orderBy: { field: NAME, direction: ASC }) { nodes { id name } }
    pullRequests(headRefName: $branch, states: OPEN, first: 20) { nodes {
      id number url title baseRefName headRepository { nameWithOwner } } } } }";

const PEOPLE: &str = "query($owner: String!, $name: String!, $text: String!) {
  repository(owner: $owner, name: $name) { assignableUsers(first: 20, query: $text) { nodes { id login name } } } }";

const HEAD: &str = "query($owner: String!, $name: String!, $ref: String!) {
  repository(owner: $owner, name: $name) { id ref(qualifiedName: $ref) { target { oid } } } }";

const CREATE: &str = "mutation($input: CreatePullRequestInput!) { createPullRequest(input: $input) { pullRequest { id number url } } }";

const ASK_FOR: &str = "mutation($id: ID!, $who: [ID!]) { requestReviews(input: { pullRequestId: $id, userIds: $who, union: true }) { clientMutationId } }";

const LABEL: &str = "mutation($id: ID!, $labels: [ID!]) { addLabelsToLabelable(input: { labelableId: $id, labelIds: $labels }) { clientMutationId } }";

const STANDS: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { viewerPermission viewerDefaultMergeMethod
    mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed deleteBranchOnMerge
    pullRequest(number: $number) { id url state isDraft title headRefOid headRefName baseRefName isCrossRepository
      mergeable mergeStateStatus reviewDecision isInMergeQueue isMergeQueueEnabled
      viewerCanClose viewerCanReopen viewerCanUpdate viewerCanUpdateBranch viewerCanDeleteHeadRef
      viewerCanEnableAutoMerge viewerCanDisableAutoMerge autoMergeRequest { mergeMethod enabledBy { login } }
      headRef { id }
      merge_title: viewerMergeHeadlineText(mergeType: MERGE) merge_body: viewerMergeBodyText(mergeType: MERGE)
      squash_title: viewerMergeHeadlineText(mergeType: SQUASH) squash_body: viewerMergeBodyText(mergeType: SQUASH) } } }";

const MERGE: &str = "mutation($input: MergePullRequestInput!) { mergePullRequest(input: $input) { pullRequest { state } } }";
const LATER: &str = "mutation($input: EnablePullRequestAutoMergeInput!) { enablePullRequestAutoMerge(input: $input) { clientMutationId } }";
const QUEUE: &str = "mutation($input: EnqueuePullRequestInput!) { enqueuePullRequest(input: $input) { clientMutationId } }";
const DELETE: &str = "mutation($id: ID!) { deleteRef(input: { refId: $id }) { clientMutationId } }";

const FILE: &str = "query($owner: String!, $name: String!, $number: Int!, $head: GitObjectID!, $path: String!) { viewer { login }
  repository(owner: $owner, name: $name) {
    object(oid: $head) { ... on Commit { file(path: $path) { mode } } }
    pullRequest(number: $number) { state headRefOid headRefName headRepository { nameWithOwner } } } }";

const COMMIT: &str = "mutation($input: CreateCommitOnBranchInput!) { createCommitOnBranch(input: $input) { commit { oid url } } }";

fn who(at: &Place) -> (&str, &str) {
    at.repo.rsplit_once('/').unwrap_or(("", &at.repo))
}

fn gone(at: &Place, number: u64) -> Value {
    json!({ "problem": { "kind": "gone",
        "message": format!("{} has no pull request #{number}.", at.repo) } })
}

fn said(kind: &str, message: impl Into<String>) -> Value {
    json!({ "problem": { "kind": kind, "message": message.into() } })
}

/// Goes on with the answer, or gives the person what is in the way.
macro_rules! or_say {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(why) => return Ok(json!({ "problem": why })),
        }
    };
}

/// How a pull request may be merged now, for the screen and for the check
/// right before it happens.
fn stands(b: &Value) -> Value {
    let repo = &b["data"]["repository"];
    let p = &repo["pullRequest"];
    let write = matches!(
        repo["viewerPermission"].as_str(),
        Some("ADMIN" | "MAINTAIN" | "WRITE")
    );
    let ways: Vec<&str> = [
        ("merge", "mergeCommitAllowed"),
        ("squash", "squashMergeAllowed"),
        ("rebase", "rebaseMergeAllowed"),
    ]
    .iter()
    .filter(|(_, f)| repo[*f] == true)
    .map(|(n, _)| *n)
    .collect();
    let usual = repo["viewerDefaultMergeMethod"]
        .as_str()
        .map(str::to_ascii_lowercase)
        .filter(|u| ways.contains(&u.as_str()))
        .or_else(|| ways.first().map(|w| (*w).to_owned()));
    let status = p["mergeStateStatus"].as_str().unwrap_or_default();
    // An administrator could go past the rules; that is not done from here.
    let (now, why) = if p["state"] != "OPEN" {
        (false, None)
    } else if p["isDraft"] == true {
        (false, Some("It is a draft."))
    } else if p["mergeable"] == "CONFLICTING" || status == "DIRTY" {
        (false, Some("It conflicts with its base."))
    } else if !write {
        (
            false,
            Some("You may not merge here: it takes the right to write to the repository."),
        )
    } else {
        match status {
            "CLEAN" | "HAS_HOOKS" => (true, None),
            "UNSTABLE" => (
                true,
                Some("Some checks failed or still run; the repository does not require them."),
            ),
            "BEHIND" => (
                false,
                Some("The repository wants the newest of the base in it first."),
            ),
            "BLOCKED" => (
                false,
                Some(match p["reviewDecision"].as_str() {
                    Some("REVIEW_REQUIRED") => "The rules of the repository want an approval.",
                    Some("CHANGES_REQUESTED") => "A reviewer asked for changes.",
                    _ => {
                        "The rules of the repository are not met: a check is missing or failed, or a thread is open."
                    }
                }),
            ),
            _ => (
                false,
                Some("GitHub is still working out whether it can be merged."),
            ),
        }
    };
    let text = |f: &str| p[f].as_str().unwrap_or_default();
    json!({
        "state": p["state"].as_str().map(str::to_ascii_lowercase), "head": p["headRefOid"],
        "branch": p["headRefName"], "base": p["baseRefName"], "draft": p["isDraft"],
        "now": now, "why": why, "unknown": p["state"] == "OPEN" && (status == "UNKNOWN" || p["mergeable"] == "UNKNOWN"),
        "ways": ways, "usual": usual,
        "texts": { "merge": { "title": text("merge_title"), "body": text("merge_body") },
                   "squash": { "title": text("squash_title"), "body": text("squash_body") } },
        "queue": p["isMergeQueueEnabled"] == true, "queued": p["isInMergeQueue"] == true,
        "later": p["viewerCanEnableAutoMerge"] == true && p["autoMergeRequest"].is_null(),
        "waiting": p["autoMergeRequest"].as_object().map(|a| json!({
            "how": a.get("mergeMethod").and_then(Value::as_str).map(str::to_ascii_lowercase),
            "by": a.get("enabledBy").map(|u| &u["login"]) })),
        "can_stop": p["viewerCanDisableAutoMerge"],
        "can_update": p["viewerCanUpdateBranch"] == true && status == "BEHIND",
        "can_change": p["viewerCanUpdate"], "can_close": p["viewerCanClose"], "can_reopen": p["viewerCanReopen"],
        // The server does it by itself when the repository says so.
        "deletes": repo["deleteBranchOnMerge"],
        "can_delete": p["viewerCanDeleteHeadRef"] == true || (write && p["isCrossRepository"] == false && !p["headRef"].is_null()),
    })
}

/// The text with some of its lines, counted from one, replaced; `None` when
/// it does not have them. Line ends stay as the file has them.
fn put(text: &str, from: usize, to: usize, code: &str) -> Option<String> {
    let all: Vec<&str> = text.split_inclusive('\n').collect();
    if from == 0 || from > to || to > all.len() {
        return None;
    }
    let eol = if all[from - 1].ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut out: String = all[..from - 1].concat();
    if !code.is_empty() {
        let new: Vec<&str> = code
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        out += &new.join(eol);
        if all[to - 1].ends_with('\n') {
            out += eol;
        }
    }
    out += &all[to..].concat();
    Some(out)
}

impl PullsModule {
    /// What the form for a new one needs from the server.
    pub(crate) async fn new_pull(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: New = params(p)?;
        let at = at(ctx, &q.root).await?;
        let r = or_say!(ready(ctx, &at, None).await?);
        let (owner, name) = who(&at);
        let vars = json!({ "owner": owner, "name": name, "branch": q.branch });
        let b = or_say!(ask(ctx, &at, &r, NEW.to_owned(), vars).await?);
        let repo = &b["data"]["repository"];
        if repo.is_null() {
            return Ok(said("refused", format!("{} cannot be read.", at.repo)));
        }
        let list = |v: &Value| v["nodes"].as_array().cloned().unwrap_or_default();
        let me = &b["data"]["viewer"]["login"];
        Ok(json!({
            "server": at.server, "repo": at.repo, "remote": at.remote, "from": at.pushes, "me": me,
            "default": repo["defaultBranchRef"]["name"],
            "templates": repo["pullRequestTemplates"].as_array().into_iter().flatten()
                .filter(|t| t["body"].as_str().is_some_and(|b| !b.trim().is_empty()))
                .map(|t| json!({ "name": t["filename"], "body": t["body"] })).collect::<Vec<_>>(),
            // Nobody reviews their own.
            "people": list(&repo["assignableUsers"]).into_iter().filter(|u| u["login"] != *me).collect::<Vec<_>>(),
            "more_people": repo["assignableUsers"]["totalCount"].as_u64() > Some(100),
            "labels": list(&repo["labels"]),
            "there": there(repo, &at),
        }))
    }

    pub(crate) async fn people(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: People = params(p)?;
        let at = at(ctx, &q.root).await?;
        let r = or_say!(ready(ctx, &at, None).await?);
        let (owner, name) = who(&at);
        let vars = json!({ "owner": owner, "name": name, "text": q.text });
        let b = or_say!(ask(ctx, &at, &r, PEOPLE.to_owned(), vars).await?);
        Ok(json!({ "people": b["data"]["repository"]["assignableUsers"]["nodes"] }))
    }

    pub(crate) async fn open_pull(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Open = params(p)?;
        if q.title.trim().is_empty() {
            return Err(fail("a pull request needs a title"));
        }
        if !is_sha(&q.head) {
            return Err(fail("not a commit"));
        }
        let at = at(ctx, &q.root).await?;
        // Two clicks are one pull request.
        let _alone = self.sending.lock().await;
        let r = or_say!(ready(ctx, &at, None).await?);
        let (owner, name) = who(&at);
        let vars = json!({ "owner": owner, "name": name, "branch": q.branch });
        let b = or_say!(ask(ctx, &at, &r, NEW.to_owned(), vars).await?);
        let repo = &b["data"]["repository"];
        // It may be there from a try whose answer got lost.
        if let Some(old) = there(repo, &at).into_iter().find(|p| p["base"] == q.base) {
            return Ok(json!({ "number": old["number"], "url": old["url"], "was_there": true }));
        }
        let Some(into) = repo["id"].as_str() else {
            return Ok(said("refused", format!("{} cannot be read.", at.repo)));
        };
        let (f_owner, f_name) = at.pushes.rsplit_once('/').unwrap_or((owner, name));
        let vars =
            json!({ "owner": f_owner, "name": f_name, "ref": format!("refs/heads/{}", q.branch) });
        let h = or_say!(ask(ctx, &at, &r, HEAD.to_owned(), vars).await?);
        let from = &h["data"]["repository"];
        if from["ref"]["target"]["oid"] != q.head {
            return Ok(said(
                "refused",
                format!(
                    "{} on {} is not at the commit you see here. Push it first.",
                    q.branch, at.pushes
                ),
            ));
        }
        let mut input = json!({ "repositoryId": into, "baseRefName": q.base, "headRefName": q.branch,
                                "title": q.title.trim(), "body": q.body, "draft": q.draft });
        if from["id"] != into {
            input["headRepositoryId"] = from["id"].clone();
        }
        let made = or_say!(ask(ctx, &at, &r, CREATE.to_owned(), json!({ "input": input })).await?);
        let new = &made["data"]["createPullRequest"]["pullRequest"];
        // It is open from here on: what fails now is said, and undoes nothing.
        let mut left = Vec::new();
        for (ids, text, field, what) in [
            (&q.reviewers, ASK_FOR, "who", "The reviewers were not asked"),
            (&q.labels, LABEL, "labels", "The labels were not set"),
        ] {
            if ids.is_empty() {
                continue;
            }
            let vars = json!({ "id": new["id"], field: ids });
            if let Err(why) = ask(ctx, &at, &r, text.to_owned(), vars).await? {
                left.push(format!(
                    "{what}: {}",
                    why["message"].as_str().unwrap_or_default()
                ));
            }
        }
        let summary = format!("Opened pull request {}#{}", at.repo, new["number"]);
        ctx.record(
            "pulls.opened",
            None,
            json!({ "repo": at.repo, "number": new["number"], "summary": summary }),
        )
        .await?;
        Ok(json!({ "number": new["number"], "url": new["url"], "left": left }))
    }

    async fn how_it_stands(
        &self,
        ctx: &ModuleContext,
        at: &Place,
        r: &Ready,
        number: u64,
    ) -> R<Result<Value, Value>> {
        let (owner, name) = who(at);
        let vars = json!({ "owner": owner, "name": name, "number": number });
        ask(ctx, at, r, STANDS.to_owned(), vars).await
    }

    pub(crate) async fn merge_plan(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Which = params(p)?;
        let at = at(ctx, &q.root).await?;
        let r = or_say!(ready(ctx, &at, None).await?);
        let b = or_say!(self.how_it_stands(ctx, &at, &r, q.number).await?);
        if b["data"]["repository"]["pullRequest"].is_null() {
            return Ok(gone(&at, q.number));
        }
        Ok(stands(&b))
    }

    pub(crate) async fn merge(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Merge = params(p)?;
        let at = at(ctx, &q.root).await?;
        let _alone = self.sending.lock().await;
        let r = or_say!(ready(ctx, &at, None).await?);
        let b = or_say!(self.how_it_stands(ctx, &at, &r, q.number).await?);
        let pull = &b["data"]["repository"]["pullRequest"];
        let Some(id) = pull["id"].as_str() else {
            return Ok(gone(&at, q.number));
        };
        let s = stands(&b);
        if pull["headRefOid"] != q.head {
            return Ok(said(
                "refused",
                "There are newer commits than those you see. Read it again first.",
            ));
        }
        // Merged by a try whose answer got lost, or by somebody else.
        let was = s["state"] == "merged";
        if !was {
            if s["state"] != "open" {
                return Ok(said("refused", "It is closed."));
            }
            let queue = s["queue"] == true;
            if !q.later && !queue && s["now"] != true {
                return Ok(said("refused", s["why"].as_str().unwrap_or_default()));
            }
            let mut input = json!({ "pullRequestId": id, "expectedHeadOid": q.head });
            if !queue || q.later {
                input["mergeMethod"] = json!(q.how.name());
                // The commits of a rebase keep their own words.
                if q.how != How::Rebase {
                    input["commitHeadline"] = json!(q.title.trim());
                    input["commitBody"] = json!(q.body);
                }
            }
            let text = if q.later {
                LATER
            } else if queue {
                QUEUE
            } else {
                MERGE
            };
            match ask(ctx, &at, &r, text.to_owned(), json!({ "input": input })).await? {
                Ok(_) => {}
                Err(why) if why["kind"] == "offline" => {
                    return Ok(said(
                        "offline",
                        "The connection broke meanwhile. Trying again first looks whether it was merged.",
                    ));
                }
                Err(why) => return Ok(json!({ "problem": why })),
            }
            if q.later || queue {
                return Ok(
                    json!({ "merged": false, "waits": if q.later { "rules" } else { "queue" } }),
                );
            }
            let summary = format!("Merged pull request {}#{}", at.repo, q.number);
            ctx.record(
                "pulls.merged",
                None,
                json!({ "repo": at.repo, "number": q.number, "summary": summary }),
            )
            .await?;
        }
        let mut out = json!({ "merged": true, "was_there": was });
        if q.delete_branch
            && s["deletes"] != true
            && s["can_delete"] == true
            && let Some(branch) = pull["headRef"]["id"].as_str()
        {
            match ask(ctx, &at, &r, DELETE.to_owned(), json!({ "id": branch })).await? {
                Ok(_) => out["deleted"] = json!(true),
                Err(why) => {
                    out["left"] = json!([format!(
                        "The branch is still there: {}",
                        why["message"].as_str().unwrap_or_default()
                    )]);
                }
            }
        }
        Ok(out)
    }

    pub(crate) async fn change(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Change = params(p)?;
        let at = at(ctx, &q.root).await?;
        let r = or_say!(ready(ctx, &at, None).await?);
        let b = or_say!(self.how_it_stands(ctx, &at, &r, q.number).await?);
        let Some(id) = b["data"]["repository"]["pullRequest"]["id"].as_str() else {
            return Ok(gone(&at, q.number));
        };
        let what = match q.to {
            Turn::Ready => "markPullRequestReadyForReview",
            Turn::Draft => "convertPullRequestToDraft",
            Turn::Close => "closePullRequest",
            Turn::Reopen => "reopenPullRequest",
            Turn::Update => "updatePullRequestBranch",
            Turn::Wait => "disablePullRequestAutoMerge",
        };
        let (more, vars) = if matches!(q.to, Turn::Update) {
            (
                (
                    "($id: ID!, $head: GitObjectID!)",
                    ", expectedHeadOid: $head",
                ),
                json!({ "id": id, "head": q.head }),
            )
        } else {
            (("($id: ID!)", ""), json!({ "id": id }))
        };
        let text = format!(
            "mutation{} {{ {what}(input: {{ pullRequestId: $id{} }}) {{ clientMutationId }} }}",
            more.0, more.1
        );
        or_say!(ask(ctx, &at, &r, text, vars).await?);
        Ok(json!({ "done": true }))
    }

    pub(crate) async fn rerun(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Again = params(p)?;
        let at = at(ctx, &q.root).await?;
        let r = or_say!(ready(ctx, &at, None).await?);
        let path = match q.job {
            Some(job) => format!("repos/{}/actions/jobs/{job}/rerun", at.repo),
            None => format!("repos/{}/actions/runs/{}/rerun-failed-jobs", at.repo, q.run),
        };
        or_say!(post(ctx, &at, &r, path, json!({})).await?);
        Ok(json!({ "started": true }))
    }

    /// Commits a suggestion on the branch of the pull request, on the server:
    /// no folder here is touched.
    pub(crate) async fn take(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        let q: Take = params(p)?;
        if !is_sha(&q.head) {
            return Err(fail("not a commit"));
        }
        if q.title.trim().is_empty() {
            return Err(fail("a commit needs a message"));
        }
        let at = at(ctx, &q.root).await?;
        let _alone = self.sending.lock().await;
        let r = or_say!(ready(ctx, &at, None).await?);
        let talk = or_say!(self.read_threads(ctx, &at, q.number).await?);
        let Some(t) = talk["threads"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["id"] == q.thread)
        else {
            return Ok(said("gone", "This thread is not there any more."));
        };
        let c = &t["comments"][q.comment];
        let code = q.code.replace("\r\n", "\n");
        // Only what a reviewer wrote goes in under the reviewer's name.
        if !read::suggests(c["body"].as_str().unwrap_or_default(), &code) {
            return Ok(said("refused", "The comment was changed. Read it again."));
        }
        let lines = || {
            let n = |f: &str| usize::try_from(t[f].as_u64()?).ok();
            Some((n("from")?, n("to")?))
        };
        let (Some((from, to)), true) = (lines(), t["sha"] == q.head && t["side"] == "new") else {
            return Ok(said(
                "refused",
                "Those lines have changed since the suggestion. Put it into the file by hand.",
            ));
        };
        let path = t["path"].as_str().unwrap_or_default().to_owned();
        let (owner, name) = who(&at);
        let vars = json!({ "owner": owner, "name": name, "number": q.number, "head": q.head, "path": path });
        let b = or_say!(ask(ctx, &at, &r, FILE.to_owned(), vars).await?);
        let repo = &b["data"]["repository"];
        let pull = &repo["pullRequest"];
        if pull["state"] != "OPEN" {
            return Ok(said("refused", "The pull request is not open any more."));
        }
        if pull["headRefOid"] != q.head {
            return Ok(said(
                "refused",
                "There are newer commits than those you see. Read it again first.",
            ));
        }
        // A commit made this way could lose what runs, or follow a link.
        if repo["object"]["file"]["mode"] != PLAIN_FILE {
            return Ok(said(
                "refused",
                "This file can be run, or is a link: put the suggestion into it and commit it yourself.",
            ));
        }
        let file = ctx
            .invoke(
                "git.file",
                json!({ "root": q.root, "rev": q.head, "path": path }),
            )
            .await?;
        let Some(new) = file["text"].as_str().and_then(|x| put(x, from, to, &code)) else {
            return Ok(said(
                "refused",
                "The file is not here as text. Read the pull request again.",
            ));
        };
        if file["text"] == new {
            return Ok(said("refused", "The code is like that already."));
        }
        let mut message = json!({ "headline": q.title.trim() });
        if let (Some(login), Some(n)) = (c["who"].as_str(), c["who_id"].as_u64())
            && b["data"]["viewer"]["login"] != login
        {
            message["body"] = json!(format!(
                "Co-authored-by: {login} <{n}+{login}@users.noreply.{}>",
                at.server
            ));
        }
        let input = json!({
            "branch": { "repositoryNameWithOwner": pull["headRepository"]["nameWithOwner"], "branchName": pull["headRefName"] },
            // Asked twice, the second finds another commit there and does nothing.
            "expectedHeadOid": q.head, "message": message,
            "fileChanges": { "additions": [{ "path": path,
                "contents": base64::engine::general_purpose::STANDARD.encode(new) }] },
        });
        let made = or_say!(ask(ctx, &at, &r, COMMIT.to_owned(), json!({ "input": input })).await?);
        let sha = made["data"]["createCommitOnBranch"]["commit"]["oid"].clone();
        if t["can_resolve"] == true && t["resolved"] != true {
            // The commit is made; an open thread is no reason to say otherwise.
            let _ = ask(ctx, &at, &r, read::resolve(true), json!({ "id": q.thread })).await?;
        }
        Ok(json!({ "sha": sha, "branch": pull["headRefName"] }))
    }
}

/// Open ones of this branch, not of one with the same name in a fork.
fn there(repo: &Value, at: &Place) -> Vec<Value> {
    repo["pullRequests"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| {
            p["headRepository"]["nameWithOwner"]
                .as_str()
                .is_some_and(|r| r.eq_ignore_ascii_case(&at.pushes))
        })
        .map(|p| {
            json!({ "number": p["number"], "url": p["url"], "title": p["title"], "base": p["baseRefName"] })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn lines_are_replaced_and_line_ends_stay() {
        assert_eq!(put("a\nb\nc\n", 2, 2, "x\ny").unwrap(), "a\nx\ny\nc\n");
        assert_eq!(put("a\r\nb\r\nc", 1, 2, "x\ny").unwrap(), "x\r\ny\r\nc");
        assert_eq!(put("a\nb", 2, 2, "x").unwrap(), "a\nx");
        assert_eq!(put("a\nb\nc\n", 2, 3, "").unwrap(), "a\n");
        assert_eq!(put("a\n", 2, 2, "x"), None);
        assert_eq!(put("a\n", 0, 0, "x"), None);
    }

    #[test]
    fn rules_are_not_gone_past_even_where_it_would_be_allowed() {
        let one = |status: &str, more: Value| {
            let mut p = json!({ "state": "OPEN", "isDraft": false, "mergeable": "MERGEABLE", "mergeStateStatus": status });
            p.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            stands(
                &json!({ "data": { "repository": { "viewerPermission": "ADMIN", "squashMergeAllowed": true,
                "viewerDefaultMergeMethod": "MERGE", "pullRequest": p } } }),
            )
        };
        let clean = one("CLEAN", json!({}));
        assert_eq!(
            (&clean["now"], &clean["usual"]),
            (&json!(true), &json!("squash"))
        );
        for s in ["BLOCKED", "BEHIND", "DIRTY", "UNKNOWN"] {
            let v = one(s, json!({}));
            assert!(v["now"] == false && v["why"].is_string(), "{s}");
        }
        assert_eq!(one("CLEAN", json!({ "isDraft": true }))["now"], false);
        assert_eq!(one("CLEAN", json!({ "state": "MERGED" }))["now"], false);
        assert!(one("UNSTABLE", json!({}))["why"].is_string());
    }
}
