//! Write operations: index (stage, unstage, discard, whole files or single
//! hunks and lines), commit and amend, branches, fetch, pull, push, stash,
//! tags, submodules; and the identity commands.

use std::ffi::OsStr;

use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::diff::{self, Selection};
use crate::history_ops::run_todo;
use crate::identity::{self, Identity, Rule};
use crate::read::{self, reject_option};
use crate::repo::{Repo, g};
use crate::{GitModule, Outcome, R, blocking, fail, open, params, place};

pub(crate) fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

fn no_editor() -> [(&'static str, &'static OsStr); 1] {
    [("GIT_EDITOR", OsStr::new("true"))]
}

// ---------------------------------------------------------------- views

#[derive(Deserialize)]
struct DiffP {
    root: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    staged: bool,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    merge_base: bool,
    #[serde(default)]
    other_root: Option<String>,
}

/// A commit holding the worktree's tracked files as they are now.
fn snapshot(repo: &Repo) -> R<String> {
    let out = repo.run(["stash", "create"])?;
    let s = out.trim();
    if s.is_empty() {
        repo.head()?
            .ok_or_else(|| fail("the worktree has no commits"))
    } else {
        Ok(s.to_owned())
    }
}

fn untracked(repo: &Repo, path: &str) -> R<bool> {
    Ok(!repo
        .exec(["ls-files", "--error-unmatch", "--", path], &[], None)?
        .ok())
}

pub(crate) async fn diff(p: Value) -> R<Value> {
    let ctxl = crate::context_lines(&p);
    let d: DiffP = params(p)?;
    let repo = open(d.root.clone()).await?;
    let other = match &d.other_root {
        Some(o) => Some(open(o.clone()).await?),
        None => None,
    };
    blocking(move || {
        let u = format!("-U{ctxl}");
        let mut args: Vec<String> = vec!["diff".into(), "--no-ext-diff".into(), "-M".into(), u];
        if let Some(other) = &other {
            if repo.common_dir()? != other.common_dir()? {
                return Err(fail(
                    "worktrees of different repositories cannot be compared",
                ));
            }
            args.push(snapshot(&repo)?);
            args.push(snapshot(other)?);
        } else if let Some(from) = &d.from {
            reject_option(from)?;
            match &d.to {
                Some(to) => {
                    reject_option(to)?;
                    let sep = if d.merge_base { "..." } else { ".." };
                    args.push(format!("{from}{sep}{to}"));
                }
                None => args.push(from.clone()),
            }
        } else if d.staged {
            args.push("--cached".into());
        }
        args.push("--".into());
        if let Some(path) = &d.path {
            repo.file(path)?;
            if !d.staged && d.from.is_none() && other.is_none() && untracked(&repo, path)? {
                let out = repo.exec(
                    [
                        "diff",
                        "--no-index",
                        &format!("-U{ctxl}"),
                        "--",
                        "/dev/null",
                        path,
                    ],
                    &[],
                    None,
                )?;
                let mut files = diff::parse(&out.stdout);
                for f in &mut files {
                    f.path.clone_from(path);
                    f.status = "added";
                    f.old_path = None;
                }
                return Ok(json!({ "files": files }));
            }
            args.push(path.clone());
        }
        let out = repo.run(&args)?;
        // Where the two parted: what a view of one file compares with.
        let base = match (&d.from, &d.to) {
            (Some(from), Some(to)) if d.merge_base => repo
                .try_run(["merge-base", from, to])?
                .map(|s| s.trim().to_owned()),
            _ => None,
        };
        Ok(json!({ "files": diff::parse(&out), "base": base }))
    })
    .await
}

#[derive(Deserialize)]
struct LogP {
    root: String,
    #[serde(default)]
    rev: Option<String>,
    #[serde(default)]
    all: bool,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    skip: Option<u32>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    grep: Option<String>,
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    until: Option<String>,
    #[serde(default)]
    changed: Option<String>,
}

pub(crate) async fn log(p: Value) -> R<Value> {
    let q: LogP = params(p)?;
    let repo = open(q.root.clone()).await?;
    blocking(move || {
        read::log(
            &repo,
            &read::LogQuery {
                rev: q.rev,
                all: q.all,
                path: q.path,
                limit: q.limit.unwrap_or(200),
                skip: q.skip.unwrap_or(0),
                author: q.author,
                grep: q.grep,
                since: q.since,
                until: q.until,
                changed: q.changed.filter(|c| !c.is_empty()),
            },
        )
    })
    .await
}

// ---------------------------------------------------------------- index

#[derive(Deserialize)]
struct LineSel {
    hunk: usize,
    line: usize,
}

#[derive(Deserialize)]
struct IndexP {
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    hunks: Vec<usize>,
    #[serde(default)]
    lines: Vec<LineSel>,
    #[serde(default)]
    confirm: bool,
}

/// Content of a file as a stored blob (kept so a discard can be undone).
fn keep(repo: &Repo, path: &str) -> R<Option<String>> {
    let file = repo.file(path)?;
    if !file.is_file() {
        return Ok(None);
    }
    Ok(Some(
        repo.run(["hash-object", "-w", "--no-filters", "--", path])?
            .trim()
            .to_owned(),
    ))
}

fn hash_now(repo: &Repo, path: &str) -> R<Option<String>> {
    let file = repo.file(path)?;
    if !file.is_file() {
        return Ok(None);
    }
    Ok(Some(
        repo.run(["hash-object", "--no-filters", "--", path])?
            .trim()
            .to_owned(),
    ))
}

pub(crate) fn index(repo: &Repo, cmd: &str, p: Value) -> R<Outcome> {
    let q: IndexP = params(p)?;
    let sel = Selection {
        hunks: q.hunks,
        lines: q.lines.iter().map(|l| (l.hunk, l.line)).collect(),
    };
    for path in q.paths.iter().chain(q.path.iter()) {
        repo.file(path)?;
    }
    if !sel.is_empty() {
        let path = q
            .path
            .as_deref()
            .ok_or_else(|| fail("hunks and lines need one `path`"))?;
        return partial(repo, cmd, path, &sel, q.confirm);
    }
    let mut paths = q.paths;
    paths.extend(q.path);
    match cmd {
        "git.stage" => {
            let mut args = vec!["add".to_owned(), "-A".to_owned(), "--".to_owned()];
            args.extend(paths.iter().cloned());
            repo.run(&args)?;
        }
        "git.unstage" => {
            if repo.head()?.is_some() {
                let mut args = vec!["restore".to_owned(), "--staged".to_owned(), "--".to_owned()];
                if paths.is_empty() {
                    args.push(".".into());
                }
                args.extend(paths.iter().cloned());
                repo.run(&args)?;
            } else {
                let mut args = vec![
                    "rm".to_owned(),
                    "--cached".into(),
                    "-r".into(),
                    "-q".into(),
                    "--".into(),
                ];
                if paths.is_empty() {
                    args.push(".".into());
                }
                args.extend(paths.iter().cloned());
                repo.run(&args)?;
            }
        }
        _ => return discard_files(repo, &paths, q.confirm),
    }
    Ok(Outcome::reply(read::status(repo)?))
}

fn discard_files(repo: &Repo, paths: &[String], confirm: bool) -> R<Outcome> {
    let st = read::parse_status(&repo.run([
        "status",
        "--porcelain=v2",
        "-z",
        "--untracked-files=all",
    ])?);
    let targets: Vec<&read::StatusFile> = st
        .files
        .iter()
        .filter(|f| !f.conflicted && (f.untracked || f.worktree != '.'))
        .filter(|f| {
            paths.is_empty()
                || paths.iter().any(|p| {
                    f.path == *p || f.path.starts_with(&format!("{}/", p.trim_end_matches('/')))
                })
        })
        .collect();
    if targets.is_empty() {
        return Ok(Outcome::reply(json!({ "discarded": [] })));
    }
    if !confirm {
        let lost: Vec<Value> = targets
            .iter()
            .map(|f| json!({ "path": f.path, "untracked": f.untracked, "change": f.worktree.to_string() }))
            .collect();
        return Ok(Outcome::reply(
            json!({ "confirm_required": true, "will_lose": lost }),
        ));
    }
    let mut kept = Vec::new();
    for f in &targets {
        let before = keep(repo, &f.path)?;
        if f.untracked {
            let file = repo.file(&f.path)?;
            std::fs::remove_file(&file).map_err(|e| fail(e.to_string()))?;
        } else {
            repo.run(["restore", "--worktree", "--", &f.path])?;
        }
        kept.push(json!({ "path": f.path, "blob": before, "left": hash_now(repo, &f.path)? }));
    }
    let n = kept.len();
    let names: Vec<&str> = targets.iter().map(|f| f.path.as_str()).collect();
    Ok(Outcome::with(
        json!({ "discarded": names }),
        "git.discarded",
        json!({
            "branch": repo.branch()?,
            "summary": format!("Discarded changes to {n} file{}", if n == 1 { "" } else { "s" }),
            "undo": { "files": kept },
        }),
    ))
}

fn partial(repo: &Repo, cmd: &str, path: &str, sel: &Selection, confirm: bool) -> R<Outcome> {
    let staged = cmd == "git.unstage";
    if cmd == "git.stage" && untracked(repo, path)? {
        repo.run(["add", "--intent-to-add", "--", path])?;
    }
    let mut args = vec!["diff", "--no-ext-diff", "-U3"];
    if staged {
        args.push("--cached");
    }
    args.extend(["--", path]);
    let files = diff::parse(&repo.run(&args)?);
    let file = files.iter().find(|f| f.path == path).ok_or_else(|| {
        fail(format!(
            "{path} has no {} changes",
            if staged { "staged" } else { "unstaged" }
        ))
    })?;
    if file.binary {
        return Err(fail(format!("{path} is binary; act on the whole file")));
    }
    if file.status == "renamed" || file.status == "copied" {
        return Err(fail(format!("{path} was renamed; act on the whole file")));
    }
    for (h, l) in &sel.lines {
        let ok = file.hunks.get(*h).is_some_and(|hk| *l < hk.lines.len());
        if !ok {
            return Err(fail(format!("no line {l} in hunk {h}")));
        }
    }
    if let Some(h) = sel.hunks.iter().find(|h| **h >= file.hunks.len()) {
        return Err(fail(format!("no hunk {h}")));
    }
    let reverse = cmd != "git.stage";
    let patch =
        diff::select(file, sel, reverse).ok_or_else(|| fail("the selection holds no change"))?;
    let mut apply = vec!["apply", "--recount", "--whitespace=nowarn"];
    match cmd {
        "git.stage" => apply.push("--cached"),
        "git.unstage" => apply.extend(["--cached", "--reverse"]),
        _ => {
            if !confirm {
                let lost: Vec<&str> = patch
                    .lines()
                    .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
                    .collect();
                return Ok(Outcome::reply(json!({
                    "confirm_required": true,
                    "will_lose": { "path": path, "lines": lost },
                })));
            }
            apply.push("--reverse");
        }
    }
    apply.push("-");
    let before = if cmd == "git.discard" {
        keep(repo, path)?
    } else {
        None
    };
    repo.exec(&apply, &[], Some(patch.as_bytes()))?
        .into_result()
        .map_err(g)?;
    if cmd != "git.discard" {
        return Ok(Outcome::reply(read::status(repo)?));
    }
    Ok(Outcome::with(
        json!({ "discarded": [path] }),
        "git.discarded",
        json!({
            "branch": repo.branch()?,
            "summary": format!("Discarded part of the changes to {path}"),
            "undo": { "files": [{ "path": path, "blob": before, "left": hash_now(repo, path)? }] },
        }),
    ))
}

// ---------------------------------------------------------------- commit

#[derive(Deserialize)]
struct CommitP {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    amend: bool,
    #[serde(default)]
    all: bool,
    #[serde(default)]
    allow_empty: bool,
    #[serde(default)]
    confirm: bool,
}

pub(crate) fn commit(repo: &Repo, p: Value) -> R<Outcome> {
    let q: CommitP = params(p)?;
    // Inside a stopped rebase (an `edit` step) committing or amending is the
    // normal flow; with conflicts left, continue is the way forward.
    let rebasing = repo.in_progress()? == Some(crate::repo::InProgress::Rebase);
    if rebasing && !repo.conflicted()?.is_empty() {
        return Err(fail(
            "a rebase has conflicts; resolve them and use continue",
        ));
    }
    let before = repo.head()?;
    let message = q
        .message
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty());
    if message.is_none() && !q.amend {
        return Err(fail("a commit needs a message"));
    }
    if q.amend {
        let Some(head) = &before else {
            return Err(fail("there is no commit to amend"));
        };
        if !q.confirm {
            let pushed = repo
                .run(["branch", "-r", "--contains", head])?
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.contains("->"))
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if !pushed.is_empty() {
                return Ok(Outcome::reply(json!({
                    "confirm_required": true,
                    "reason": "this commit is already on a remote; amending it means the next push must force",
                    "on": pushed,
                })));
            }
        }
    }
    let mut args = vec!["commit".to_owned(), "--quiet".to_owned()];
    if q.amend {
        args.push("--amend".into());
    }
    if q.all {
        args.push("--all".into());
    }
    if q.allow_empty {
        args.push("--allow-empty".into());
    }
    let input = match message {
        Some(m) => {
            args.push("--file=-".into());
            Some(m.as_bytes())
        }
        None => {
            args.push("--no-edit".into());
            None
        }
    };
    let out = repo.exec(&args, &no_editor(), input)?;
    if !out.ok() {
        let why = if out.stderr.is_empty() {
            out.stdout.trim().to_owned()
        } else {
            out.stderr
        };
        return Err(fail(why));
    }
    let after = repo.head()?;
    let sha = after.clone().unwrap_or_default();
    let subject = repo
        .run(["log", "-1", "--format=%s", &sha])?
        .trim()
        .to_owned();
    let branch = repo.branch()?;
    let (event, summary) = if q.amend {
        ("git.amended", format!("Amended {}: {subject}", short(&sha)))
    } else {
        (
            "git.committed",
            format!("Committed {}: {subject}", short(&sha)),
        )
    };
    // Mid-rebase the rebase itself is what gets undone, not each step.
    let undo = if rebasing {
        Value::Null
    } else {
        before.as_ref().map_or_else(
            || json!({ "unborn": branch }),
            |b| json!({ "reset": b, "mode": "soft" }),
        )
    };
    Ok(Outcome::with(
        json!({ "sha": after, "before": before, "subject": subject }),
        event,
        json!({ "branch": branch, "before": before, "after": after, "summary": summary, "undo": undo }),
    ))
}

// ---------------------------------------------------------------- branches

#[derive(Deserialize)]
struct BranchP {
    name: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    confirm: bool,
}

pub(crate) fn valid_branch(repo: &Repo, name: &str) -> R<()> {
    if name.starts_with('-')
        || !repo
            .exec(["check-ref-format", "--branch", name], &[], None)?
            .ok()
    {
        return Err(fail(format!("`{name}` is not a valid branch name")));
    }
    Ok(())
}

/// Commits only `branch` holds: what deleting it would lose.
pub(crate) fn only_on(repo: &Repo, refname: &str) -> R<Vec<Value>> {
    let out = repo.run([
        "log",
        "--format=%H%x00%s",
        refname,
        "--not",
        // Relative to refs/heads, as --branches expects.
        &format!("--exclude={}", refname.trim_start_matches("refs/heads/")),
        "--branches",
        "--remotes",
        "--tags",
    ])?;
    Ok(out
        .lines()
        .filter_map(|l| l.split_once('\0'))
        .map(|(s, m)| json!({ "sha": s, "subject": m }))
        .collect())
}

pub(crate) fn branch(repo: &Repo, cmd: &str, p: Value) -> R<Outcome> {
    let q: BranchP = params(p)?;
    valid_branch(repo, &q.name)?;
    let refname = format!("refs/heads/{}", q.name);
    match cmd {
        "git.branch.create" => {
            let from = q.from.as_deref().unwrap_or("HEAD");
            reject_option(from)?;
            let sha = repo
                .sha(from)?
                .ok_or_else(|| fail(format!("`{from}` is not a commit")))?;
            repo.run(["branch", "--no-track", &q.name, &sha])?;
            Ok(Outcome::with(
                json!({ "branch": q.name, "sha": sha }),
                "git.branch.created",
                json!({
                    "branch": q.name, "after": sha,
                    "summary": format!("Created branch {} at {}", q.name, short(&sha)),
                    "undo": { "delete_branch": q.name, "sha": sha },
                }),
            ))
        }
        "git.branch.switch" => {
            // Git itself refuses what would lose work: files the other branch
            // changes too, a merge under way, a branch open in another worktree.
            let lost = crate::travel::detached_only(repo)?;
            if !lost.is_empty() && !q.confirm {
                return Ok(Outcome::reply(json!({
                    "confirm_required": true,
                    "will_lose": { "commits": lost },
                })));
            }
            let from = repo.branch()?;
            let local = repo.sha(&refname)?.is_some();
            let branch = if local {
                q.name.clone()
            } else {
                // `origin/x` starts a local `x` that follows it.
                let known = repo.sha(&format!("refs/remotes/{}", q.name))?.is_some();
                match q.name.split_once('/') {
                    Some((_, short)) if known => short.to_owned(),
                    _ => return Err(fail(format!("no branch `{}`", q.name))),
                }
            };
            let out = if local {
                repo.exec(["switch", "--quiet", &q.name], &[], None)?
            } else {
                repo.exec(["switch", "--quiet", "--track", &q.name], &[], None)?
            };
            if !out.ok() {
                return Err(fail(out.stderr.trim().to_owned()));
            }
            Ok(Outcome::with(
                json!({ "branch": branch, "from": from }),
                "git.branch.switched",
                json!({ "branch": branch, "summary": format!("Switched to {branch}") }),
            ))
        }
        "git.branch.rename" => {
            let to = q.to.as_deref().ok_or_else(|| fail("`to` is required"))?;
            valid_branch(repo, to)?;
            let sha = repo
                .sha(&refname)?
                .ok_or_else(|| fail(format!("no branch `{}`", q.name)))?;
            repo.run(["branch", "-m", &q.name, to])?;
            Ok(Outcome::with(
                json!({ "branch": to }),
                "git.branch.renamed",
                json!({
                    "branch": to, "before": sha, "after": sha,
                    "summary": format!("Renamed branch {} to {to}", q.name),
                    "undo": { "rename_branch": [to, q.name] },
                }),
            ))
        }
        _ => {
            let sha = repo
                .sha(&refname)?
                .ok_or_else(|| fail(format!("no branch `{}`", q.name)))?;
            if repo.branch()?.as_deref() == Some(q.name.as_str()) {
                return Err(fail("this worktree has the branch checked out"));
            }
            let lost = only_on(repo, &refname)?;
            if !lost.is_empty() && !q.confirm {
                return Ok(Outcome::reply(json!({
                    "confirm_required": true,
                    "will_lose": { "commits": lost },
                })));
            }
            let out = repo.exec(["branch", "-D", &q.name], &[], None)?;
            if !out.ok() {
                return Err(fail(out.stderr));
            }
            Ok(Outcome::with(
                json!({ "deleted": q.name, "sha": sha, "commits_only_there": lost.len() }),
                "git.branch.deleted",
                json!({
                    "branch": q.name, "before": sha,
                    "summary": format!("Deleted branch {} (was {})", q.name, short(&sha)),
                    "undo": { "restore_branch": q.name, "sha": sha },
                }),
            ))
        }
    }
}

// ---------------------------------------------------------------- remotes

#[derive(Deserialize, Default)]
struct RemoteP {
    #[serde(default)]
    remote: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    confirm: bool,
    #[serde(default)]
    tag: Option<String>,
    /// A branch other than the one that is checked out (pull, push).
    #[serde(default)]
    branch: Option<String>,
    /// Asked by the app itself while the person works: never asks anything,
    /// gives up soon, takes nothing away and leaves no trace in the history.
    #[serde(default)]
    quiet: bool,
    /// Every branch of every remote, also those a narrow clone does not follow.
    #[serde(default)]
    all: bool,
}

/// Settings kept in the repository's own folder that make `git fetch` start a
/// program. A folder that came from elsewhere may hold any of them.
pub(crate) fn names_programs(repo: &Repo) -> R<bool> {
    let ext = ["remote.origin.url", "remote.origin.pushurl"]
        .iter()
        .any(|k| {
            repo.try_run(["config", "--get", k])
                .ok()
                .flatten()
                .is_some_and(|u| u.trim_start().starts_with("ext::"))
        });
    Ok(ext
        || repo
            .try_run([
                "config",
                "--local",
                "--includes",
                "--name-only",
                "--get-regexp",
                r"^(core\.(sshcommand|gitproxy|askpass|fsmonitor|alternaterefscommand)|credential\..*helper|credential\.helper|remote\..*\.(uploadpack|vcs)|url\..*|protocol\..*)$",
            ])?
            .is_some_and(|l| !l.trim().is_empty()))
}

/// `git fetch` that nobody waits for.
fn fetch_quietly(repo: &Repo, remote: &str) -> R<()> {
    // The person's own way to call ssh stays theirs.
    let own_ssh = std::env::var_os("GIT_SSH_COMMAND").is_some()
        || repo
            .try_run(["config", "--get", "core.sshCommand"])?
            .is_some();
    let ssh = std::ffi::OsString::from("ssh -o BatchMode=yes -o ConnectTimeout=10");
    let never = std::ffi::OsString::from("never");
    let mut env: Vec<(&str, &std::ffi::OsStr)> = vec![
        ("GCM_INTERACTIVE", never.as_os_str()),
        ("SSH_ASKPASS_REQUIRE", never.as_os_str()),
    ];
    if !own_ssh && !repo.has_key() {
        env.push(("GIT_SSH_COMMAND", ssh.as_os_str()));
    }
    repo.exec(
        [
            "-c",
            "http.lowSpeedLimit=1",
            "-c",
            "http.lowSpeedTime=15",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            "core.hooksPath=/dev/null",
            "fetch",
            "--quiet",
            "--no-recurse-submodules",
            remote,
        ],
        &env,
        None,
    )?
    .into_result()
    .map_err(g)?;
    Ok(())
}

fn remote_name(q: &RemoteP) -> R<String> {
    let r = q.remote.clone().unwrap_or_else(|| "origin".into());
    if r.starts_with('-') || r.contains(['/', ' ', ':']) {
        return Err(fail(format!("invalid remote `{r}`")));
    }
    Ok(r)
}

/// Gives a remote another address (SSH to HTTPS and back). The answer has the
/// one before, for the way back.
pub(crate) fn remote_set(repo: &Repo, p: Value) -> R<Outcome> {
    let q: RemoteP = params(p.clone())?;
    let remote = remote_name(&q)?;
    let url = p.get("url").and_then(Value::as_str).unwrap_or_default();
    let parts = core_git::remote_parts(url);
    let secret = url.split_once("://").is_some_and(|(_, r)| {
        r.split('/')
            .next()
            .unwrap_or(r)
            .split('@')
            .next()
            .is_some_and(|u| u.contains(':') && r.contains('@'))
    });
    if url.starts_with('-') || parts.full().is_none() || url.contains(char::is_whitespace) || secret
    {
        return Err(fail(
            "this is not an address of a repository, or it holds a password",
        ));
    }
    let before = repo
        .remote_url(&remote)?
        .ok_or_else(|| fail(format!("no remote `{remote}`")))?;
    repo.run(["remote", "set-url", &remote, url])?;
    Ok(Outcome::with(
        json!({ "url": url, "before": before }),
        "git.remote.changed",
        json!({ "summary": format!("{remote} is now at {}", parts.full().unwrap_or_default()) }),
    ))
}

fn remote_refs(repo: &Repo, remote: &str) -> R<Vec<String>> {
    Ok(repo
        .run([
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            &format!("refs/remotes/{remote}/"),
        ])?
        .lines()
        // Another name of the default branch, not one more.
        .filter(|l| !l.contains("/HEAD "))
        .map(str::to_owned)
        .collect())
}

/// Everything of every remote. The first one has to answer; another that does
/// not (a fork that is gone) is named and does not stand in the way.
fn fetch_all(repo: &Repo) -> R<Outcome> {
    let mut names: Vec<String> = repo.run(["remote"])?.lines().map(str::to_owned).collect();
    names.sort_by_key(|n| n != "origin");
    let (mut updated, mut missed) = (0, Vec::new());
    for (i, remote) in names.iter().enumerate() {
        let before = remote_refs(repo, remote)?;
        let refs = format!("+refs/heads/*:refs/remotes/{remote}/*");
        let out = repo.exec(
            ["fetch", "--prune", "--quiet", "--", remote, &refs],
            &[],
            None,
        )?;
        if i == 0 {
            out.into_result().map_err(g)?;
        } else if !out.ok() {
            missed.push(remote.clone());
            continue;
        }
        updated += changed_refs(&before, &remote_refs(repo, remote)?);
    }
    let reply = json!({ "remotes": names, "updated": updated, "missed": missed });
    if updated == 0 {
        return Ok(Outcome::reply(reply));
    }
    Ok(Outcome::with(
        reply,
        "git.fetched",
        json!({
            "branch": repo.branch()?,
            "summary": format!("Fetched all: {updated} branch{} updated", if updated == 1 { "" } else { "es" }),
        }),
    ))
}

/// How many are new, moved or gone.
fn changed_refs(before: &[String], after: &[String]) -> usize {
    let gone = |r: &&String| {
        let name = r.split(' ').next();
        !after.iter().any(|a| a.split(' ').next() == name)
    };
    after.iter().filter(|r| !before.contains(r)).count() + before.iter().filter(gone).count()
}

pub(crate) fn fetch(repo: &Repo, p: Value) -> R<Outcome> {
    let q: RemoteP = params(p)?;
    if q.all {
        return fetch_all(repo);
    }
    let remote = remote_name(&q)?;
    let before = remote_refs(repo, &remote)?;
    if q.quiet {
        fetch_quietly(repo, &remote)?;
    } else {
        repo.exec(["fetch", "--prune", "--quiet", &remote], &[], None)?
            .into_result()
            .map_err(g)?;
    }
    let after = remote_refs(repo, &remote)?;
    let changed = changed_refs(&before, &after);
    let reply = json!({ "remote": remote, "updated": changed });
    if changed == 0 || q.quiet {
        return Ok(Outcome::reply(reply));
    }
    Ok(Outcome::with(
        reply,
        "git.fetched",
        json!({
            "branch": repo.branch()?,
            "summary": format!("Fetched {remote}: {changed} branch{} updated", if changed == 1 { "" } else { "es" }),
        }),
    ))
}

#[derive(Deserialize)]
struct PullP {
    number: u64,
    #[serde(default)]
    remote: Option<String>,
    /// The branch it goes into; the default branch when not known.
    #[serde(default)]
    base: Option<String>,
    /// Where that branch was; needed once the pull request is merged.
    #[serde(default)]
    base_sha: Option<String>,
    /// Take what was fetched before: there is no network now.
    #[serde(default)]
    kept: bool,
}

/// Fetches a pull request to look at it: no branch, no worktree and nothing
/// of the person's own changes. Works without the server's API.
pub(crate) fn fetch_pull(repo: &Repo, p: Value) -> R<Outcome> {
    let q: PullP = params(p)?;
    let remote = remote_name(&RemoteP {
        remote: q.remote,
        ..RemoteP::default()
    })?;
    let at = format!("refs/pulls/{remote}/{}", q.number);
    let (head, into) = (format!("{at}/head"), format!("{at}/base"));
    if q.kept
        && repo
            .try_run(["rev-parse", "--verify", "--quiet", &head])?
            .is_none()
    {
        return Err(fail(format!("#{} was not fetched before", q.number)));
    }
    let base = match q.base {
        Some(b) => b,
        None if q.kept => String::new(),
        None => {
            let said = repo.run(["ls-remote", "--symref", &remote, "HEAD"])?;
            said.lines()
                .find_map(|l| l.strip_prefix("ref: refs/heads/")?.split('\t').next())
                .ok_or_else(|| fail("the server names no default branch"))?
                .to_owned()
        }
    };
    let sha = q
        .base_sha
        .filter(|s| s.len() >= 40 && s.chars().all(|c| c.is_ascii_hexdigit()));
    if base.starts_with('-') || base.contains([':', '*', ' ', '\n']) {
        return Err(fail(format!("invalid branch `{base}`")));
    }
    let from = sha.unwrap_or_else(|| format!("refs/heads/{base}"));
    if !q.kept {
        repo.exec(
            [
                "fetch",
                "--quiet",
                "--no-tags",
                &remote,
                &format!("+refs/pull/{}/head:{head}", q.number),
                &format!("+{from}:{into}"),
            ],
            &[],
            None,
        )?
        .into_result()
        .map_err(g)?;
    }
    let tip = repo.run(["rev-parse", &head])?.trim().to_owned();
    let fork = repo
        .try_run(["merge-base", &into, &head])?
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            fail(format!(
                "#{} has no history in common with {base}",
                q.number
            ))
        })?;
    // A light clone fetches file contents when they are read: now, with the key.
    let _ = repo.try_run(["diff", "--numstat", &fork, &tip]);
    Ok(Outcome::reply(json!({
        "number": q.number, "head": tip, "from": fork, "base": base,
    })))
}

/// Brings a branch that is nowhere checked out to where the server has it.
/// Only forward: no file and no commit of the person is touched.
fn pull_other(repo: &Repo, branch: &str) -> R<Outcome> {
    let at = format!("refs/heads/{branch}");
    let before = repo
        .sha(&at)?
        .ok_or_else(|| fail(format!("no branch `{branch}`")))?;
    let follows = repo.run([
        "for-each-ref",
        "--format=%(upstream:remotename)%00%(upstream:remoteref)%00%(worktreepath)",
        &at,
    ])?;
    let f: Vec<&str> = follows.trim_end().splitn(3, '\0').collect();
    let (Some(remote), Some(theirs)) = (
        f.first().filter(|s| !s.is_empty()),
        f.get(1).filter(|s| !s.is_empty()),
    ) else {
        return Err(fail(format!("{branch} follows no branch of a server")));
    };
    if let Some(open) = f.get(2).filter(|s| !s.is_empty()) {
        return Err(fail(format!("{branch} is open in {open}; pull it there")));
    }
    // Not `--quiet`: that also hides why a branch was not moved.
    let out = repo.exec(
        ["fetch", "--", remote, &format!("{theirs}:{at}")],
        &[],
        None,
    )?;
    if !out.ok() {
        let text = format!("{}\n{}", out.stdout, out.stderr);
        if text.contains("[rejected]") || text.contains("non-fast-forward") {
            return Err(fail(format!(
                "{branch} has commits of its own and the server has others; switch to it to bring them together"
            )));
        }
        return Err(fail(out.stderr));
    }
    let after = repo.sha(&at)?.unwrap_or_default();
    let n = repo
        .run(["rev-list", "--count", &format!("{before}..{after}")])?
        .trim()
        .parse::<u32>()
        .unwrap_or(0);
    let reply =
        json!({ "before": before, "after": after, "changed": before != after, "commits": n });
    if before == after {
        return Ok(Outcome::reply(reply));
    }
    Ok(Outcome::with(
        reply,
        "git.pulled",
        json!({
            "branch": branch, "before": before, "after": after,
            "summary": format!("Pulled {n} commit{} into {branch}, which was not checked out", if n == 1 { "" } else { "s" }),
        }),
    ))
}

pub(crate) fn pull(repo: &Repo, p: Value) -> R<Outcome> {
    let q: RemoteP = params(p)?;
    if let Some(b) = &q.branch
        && repo.branch()?.as_ref() != Some(b)
    {
        return pull_other(repo, b);
    }
    repo.ensure_idle()?;
    let remote = remote_name(&q)?;
    let branch = repo
        .branch()?
        .ok_or_else(|| fail("pull needs a branch; HEAD is detached"))?;
    let before = repo.head()?;
    let mode = q.mode.as_deref().unwrap_or("ff");
    let mut args: Vec<String> = vec!["pull".into(), "--quiet".into()];
    match mode {
        "ff" => args.push("--ff-only".into()),
        "rebase" => args.extend(["--rebase".into(), "--autostash".into()]),
        "merge" => args.extend(["--no-rebase".into(), "--no-edit".into()]),
        other => {
            return Err(fail(format!(
                "unknown pull mode `{other}` (ff, rebase, merge)"
            )));
        }
    }
    if repo.upstream()?.is_none() {
        args.push(remote.clone());
        args.push(branch.clone());
    }
    let out = repo.replay(&args, &no_editor())?;
    if let Some(op) = repo.in_progress()? {
        let pending = json!({
            "event": "git.pulled", "before": before, "branch": branch,
            "summary": format!("Pulled {remote}/{branch} into {branch} ({mode})"),
        });
        let _ = std::fs::write(
            repo.git_dir()?.join("pending-operation.json"),
            pending.to_string(),
        );
        let mut v = read::state(repo)?;
        v["stopped"] = json!(true);
        v["operation"] = json!(op.name());
        return Ok(Outcome::reply(v));
    }
    if !out.ok() {
        let why = if out.stderr.is_empty() {
            out.stdout.trim().to_owned()
        } else {
            out.stderr
        };
        return Err(fail(why));
    }
    let after = repo.head()?;
    let reply = json!({ "before": before, "after": after, "changed": before != after });
    if before == after {
        return Ok(Outcome::reply(reply));
    }
    Ok(Outcome::with(
        reply,
        "git.pulled",
        json!({
            "branch": branch, "before": before, "after": after,
            "summary": format!("Pulled {remote}/{branch} into {branch} ({mode})"),
            "undo": before.as_ref().map(|b| json!({ "reset": b })),
        }),
    ))
}

pub(crate) fn push(repo: &Repo, id: Option<&Identity>, own: &[String], p: Value) -> R<Outcome> {
    let q: RemoteP = params(p)?;
    let remote = remote_name(&q)?;
    if let Some(tag) = &q.tag {
        let refname = format!("refs/tags/{tag}");
        let sha = repo
            .try_run(["rev-parse", "--verify", "--quiet", &refname])?
            .ok_or_else(|| fail(format!("no tag `{tag}`")))?;
        repo.exec(["push", "--quiet", &remote, &refname], &[], None)?
            .into_result()
            .map_err(g)?;
        return Ok(Outcome::with(
            json!({ "pushed": tag }),
            "git.pushed",
            json!({ "after": sha.trim(), "summary": format!("Pushed tag {tag} to {remote}") }),
        ));
    }
    let branch = match &q.branch {
        Some(b) => b.clone(),
        None => repo
            .branch()?
            .ok_or_else(|| fail("push needs a branch; HEAD is detached"))?,
    };
    let head = repo
        .sha(&format!("refs/heads/{branch}"))?
        .ok_or_else(|| fail(format!("nothing to push on `{branch}`")))?;
    if let Some(id) = id {
        let foreign = identity::foreign_authors(repo, Some(&branch), &id.email, own)?;
        if !foreign.is_empty() {
            return Ok(Outcome::reply(json!({
                "blocked": "author_mismatch",
                "message": format!(
                    "{} commit{} to push {} authored with another of your identities; this worktree pushes as {}",
                    foreign.len(),
                    if foreign.len() == 1 { "" } else { "s" },
                    if foreign.len() == 1 { "is" } else { "are" },
                    id.email
                ),
                "commits": foreign,
                "fix": { "command": "git.identity.rewrite", "params": { "root": repo.root.to_string_lossy() } },
            })));
        }
    }
    let tracking = format!("refs/remotes/{remote}/{branch}");
    let seen = repo.sha(&tracking)?;
    let upstream = repo.upstream_of(Some(&branch))?;
    // Nothing to send: answer so and record nothing, so a no-op push never
    // shows up as work in the history.
    if upstream.is_some() && seen.as_deref() == Some(head.as_str()) {
        return Ok(Outcome::reply(
            json!({ "up_to_date": true, "pushed": branch, "sha": head }),
        ));
    }
    let mut args: Vec<String> = vec!["push".into(), "--quiet".into(), "--porcelain".into()];
    let mut rewrites = false;
    if upstream.is_none() {
        args.push("--set-upstream".into());
    }
    if q.force {
        // What the remote has that this push would remove.
        let lost: Vec<Value> = match &seen {
            Some(s) => repo
                .run(["log", "--format=%H%x00%an%x00%s", &format!("{head}..{s}")])?
                .lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.splitn(3, '\0').collect();
                    (f.len() == 3).then(|| json!({ "sha": f[0], "author": f[1], "subject": f[2] }))
                })
                .collect(),
            None => Vec::new(),
        };
        rewrites = !lost.is_empty();
        if rewrites && !q.confirm {
            return Ok(Outcome::reply(json!({
                "confirm_required": true,
                "will_lose": { "remote_commits": lost },
                "note": "only these commits, as last fetched; the push fails if the remote moved since",
            })));
        }
        args.push(format!(
            "--force-with-lease=refs/heads/{branch}:{}",
            seen.clone().unwrap_or_default()
        ));
    }
    args.push(remote.clone());
    args.push(format!("refs/heads/{branch}:refs/heads/{branch}"));
    let out = repo.exec(&args, &[], None)?;
    if !out.ok() {
        let text = format!("{}\n{}", out.stdout, out.stderr);
        let rejected = text.contains("[rejected]")
            || text.contains("non-fast-forward")
            || text.contains("stale info");
        if rejected {
            return Ok(Outcome::reply(json!({
                "rejected": true,
                "message": if q.force {
                    "the remote branch moved since the last fetch; fetch and look again".to_owned()
                } else {
                    "the remote has commits this branch does not; pull first, or push with force".to_owned()
                },
            })));
        }
        return Err(fail(out.stderr));
    }
    let n = match &seen {
        Some(s) => repo
            .run(["rev-list", "--count", &format!("{s}..{head}")])?
            .trim()
            .parse::<u32>()
            .unwrap_or(0),
        None => 0,
    };
    let summary = if rewrites {
        format!("Force-pushed {branch} to {remote} (with lease)")
    } else if seen.is_none() {
        format!("Pushed new branch {branch} to {remote}")
    } else {
        format!(
            "Pushed {n} commit{} to {remote}/{branch}",
            if n == 1 { "" } else { "s" }
        )
    };
    Ok(Outcome::with(
        json!({ "pushed": branch, "sha": head, "forced": rewrites }),
        "git.pushed",
        json!({ "branch": branch, "before": seen, "after": head, "summary": summary, "forced": rewrites }),
    ))
}

// ---------------------------------------------------------------- stash

#[derive(Deserialize)]
struct StashP {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    include_untracked: bool,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    index: Option<u32>,
    /// The one that is meant: the numbers move when another is made or goes.
    #[serde(default)]
    sha: Option<String>,
    #[serde(default)]
    restore_index: bool,
    #[serde(default)]
    confirm: bool,
}

fn stash_sha(repo: &Repo, n: u32) -> R<String> {
    repo.try_run([
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("refs/stash@{{{n}}}"),
    ])?
    .map(|s| s.trim().to_owned())
    .ok_or_else(|| fail(format!("no stash {n}")))
}

fn stash_message(repo: &Repo, n: u32) -> R<String> {
    Ok(repo
        .run([
            "log",
            "-g",
            "-1",
            "--format=%gs",
            &format!("--skip={n}"),
            "refs/stash",
        ])?
        .trim()
        .to_owned())
}

pub(crate) fn stash(repo: &Repo, cmd: &str, p: Value) -> R<Outcome> {
    let q: StashP = params(p)?;
    let branch = repo.branch()?;
    if let Some(sha) = &q.sha
        && stash_sha(repo, q.index.unwrap_or(0))? != *sha
    {
        return Err(fail("the stashes changed meanwhile; look again"));
    }
    match cmd {
        // Git's own takes what is staged of the other files along.
        "git.stash.push" if !q.paths.is_empty() => {
            let words = q.message.unwrap_or_else(|| "some files".to_owned());
            let msg = format!("On {}: {words}", branch.as_deref().unwrap_or("(no branch)"));
            let put = crate::shelf::put_aside(repo, &q.paths, &msg, |sha| {
                repo.run(["stash", "store", "--message", &msg, sha])
                    .map(|_| ())
            })?;
            let Some((after, _)) = put else {
                return Ok(Outcome::reply(json!({ "stashed": false })));
            };
            Ok(Outcome::with(
                json!({ "stashed": true, "sha": after }),
                "git.stashed",
                json!({ "branch": branch, "after": after, "summary": format!("Stashed: {msg}"),
                        "undo": { "pop_stash": after } }),
            ))
        }
        "git.stash.push" => {
            let before = repo.sha("refs/stash")?;
            let mut args = vec!["stash".to_owned(), "push".to_owned(), "--quiet".to_owned()];
            if q.include_untracked {
                args.push("--include-untracked".into());
            }
            if let Some(m) = &q.message {
                args.push("--message".into());
                args.push(m.clone());
            }
            repo.run(&args)?;
            let after = repo.sha("refs/stash")?;
            if after == before {
                return Ok(Outcome::reply(json!({ "stashed": false })));
            }
            let msg = stash_message(repo, 0)?;
            Ok(Outcome::with(
                json!({ "stashed": true, "sha": after }),
                "git.stashed",
                json!({ "branch": branch, "after": after, "summary": format!("Stashed: {msg}"),
                        "undo": { "pop_stash": after } }),
            ))
        }
        "git.stash.apply" if !q.paths.is_empty() => {
            let n = q.index.unwrap_or(0);
            let sha = stash_sha(repo, n)?;
            let msg = stash_message(repo, n)?;
            let conflicts = crate::shelf::bring_some(repo, &sha, &q.paths)?;
            Ok(Outcome::with(
                json!({ "applied": sha, "conflicts": conflicts, "dropped": false }),
                "git.stash.applied",
                json!({ "branch": branch, "before": sha,
                        "summary": format!("Applied files of the stash: {msg}"), "undo": Value::Null }),
            ))
        }
        "git.stash.apply" | "git.stash.pop" => {
            let n = q.index.unwrap_or(0);
            let sha = stash_sha(repo, n)?;
            let msg = stash_message(repo, n)?;
            let pop = cmd == "git.stash.pop";
            let new = crate::shelf::loose(repo, &sha)?;
            let mut args = vec![
                "stash".to_owned(),
                if pop { "pop" } else { "apply" }.into(),
                "--quiet".into(),
            ];
            if q.restore_index {
                args.push("--index".into());
            }
            args.push(format!("stash@{{{n}}}"));
            let out = repo.exec(&args, &[], None)?;
            let conflicts = repo.conflicted()?;
            if !out.ok() && conflicts.is_empty() {
                return Err(fail(out.stderr));
            }
            if conflicts.is_empty() && !q.restore_index {
                crate::shelf::untick(repo, &new)?;
            }
            // A pop that conflicts keeps the stash.
            let dropped = pop && conflicts.is_empty();
            let reply = json!({ "applied": sha, "conflicts": conflicts, "dropped": dropped });
            let (event, verb) = if dropped {
                ("git.stash.popped", "Popped")
            } else {
                ("git.stash.applied", "Applied")
            };
            Ok(Outcome::with(
                reply,
                event,
                json!({ "branch": branch, "before": sha, "summary": format!("{verb} stash: {msg}"),
                        "undo": if dropped { json!({ "store_stash": sha, "message": msg }) } else { Value::Null } }),
            ))
        }
        _ => {
            let n = q.index.ok_or_else(|| fail("`index` is required"))?;
            let sha = stash_sha(repo, n)?;
            let msg = stash_message(repo, n)?;
            if !q.confirm {
                let files = repo
                    .try_run([
                        "stash",
                        "show",
                        "--include-untracked",
                        "--name-status",
                        &format!("stash@{{{n}}}"),
                    ])?
                    .or(repo.try_run([
                        "stash",
                        "show",
                        "--name-status",
                        &format!("stash@{{{n}}}"),
                    ])?)
                    .unwrap_or_default();
                return Ok(Outcome::reply(json!({
                    "confirm_required": true,
                    "will_lose": { "stash": msg, "files": files.lines().collect::<Vec<_>>() },
                })));
            }
            repo.run(["stash", "drop", "--quiet", &format!("stash@{{{n}}}")])?;
            Ok(Outcome::with(
                json!({ "dropped": sha }),
                "git.stash.dropped",
                json!({ "branch": branch, "before": sha, "summary": format!("Dropped stash: {msg}"),
                        "undo": { "store_stash": sha, "message": msg } }),
            ))
        }
    }
}

// ---------------------------------------------------------------- tags

#[derive(Deserialize)]
struct TagP {
    name: String,
    #[serde(default)]
    rev: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

pub(crate) fn tag(repo: &Repo, cmd: &str, p: Value) -> R<Outcome> {
    let q: TagP = params(p)?;
    let refname = format!("refs/tags/{}", q.name);
    if q.name.starts_with('-') || !repo.exec(["check-ref-format", &refname], &[], None)?.ok() {
        return Err(fail(format!("`{}` is not a valid tag name", q.name)));
    }
    if cmd == "git.tag.create" {
        let rev = q.rev.as_deref().unwrap_or("HEAD");
        reject_option(rev)?;
        let sha = repo
            .sha(rev)?
            .ok_or_else(|| fail(format!("`{rev}` is not a commit")))?;
        match &q.message {
            Some(m) => {
                repo.exec(
                    ["tag", "--annotate", "--file=-", &q.name, &sha],
                    &no_editor(),
                    Some(m.as_bytes()),
                )?
                .into_result()
                .map_err(g)?;
            }
            None => {
                repo.run(["tag", "--no-sign", &q.name, &sha])?;
            }
        }
        let object = repo.run(["rev-parse", &refname])?.trim().to_owned();
        return Ok(Outcome::with(
            json!({ "tag": q.name, "sha": sha }),
            "git.tag.created",
            json!({ "tag": q.name, "after": sha,
                    "summary": format!("Tagged {} as {}", short(&sha), q.name),
                    "undo": { "delete_tag": q.name, "object": object } }),
        ));
    }
    let object = repo
        .try_run(["rev-parse", "--verify", "--quiet", &refname])?
        .map(|s| s.trim().to_owned())
        .ok_or_else(|| fail(format!("no tag `{}`", q.name)))?;
    repo.run(["tag", "-d", &q.name])?;
    Ok(Outcome::with(
        json!({ "deleted": q.name }),
        "git.tag.deleted",
        json!({ "tag": q.name, "before": object,
                "summary": format!("Deleted tag {}", q.name),
                "undo": { "restore_tag": q.name, "object": object } }),
    ))
}

// ---------------------------------------------------------------- submodules

#[derive(Deserialize)]
struct SubP {
    #[serde(default)]
    paths: Vec<String>,
}

pub(crate) fn submodule_update(repo: &Repo, p: Value) -> R<Outcome> {
    let q: SubP = params(p)?;
    let mut args = vec![
        "submodule".to_owned(),
        "update".to_owned(),
        "--init".to_owned(),
        "--recursive".to_owned(),
        "--".to_owned(),
    ];
    for path in &q.paths {
        repo.file(path)?;
        args.push(path.clone());
    }
    repo.exec(&args, &[], None)?.into_result().map_err(g)?;
    let list = read::submodules(repo)?;
    let n = list["submodules"].as_array().map_or(0, Vec::len);
    Ok(Outcome::with(
        list,
        "git.submodules.updated",
        json!({ "branch": repo.branch()?, "summary": format!("Updated {n} submodule{}", if n == 1 { "" } else { "s" }) }),
    ))
}

// ---------------------------------------------------------------- identities

pub(crate) async fn identity_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    let id: Identity = params(p)?;
    id.validate()?;
    if let Some(c) = &id.credential
        && !(c.starts_with("git/") || c.starts_with("catalog/"))
    {
        return Err(fail(
            "a credential names a secret under `git/` or `catalog/`",
        ));
    }
    let id = Identity {
        email: id.email.trim().to_owned(),
        ..id
    };
    let data = serde_json::to_value(&id).map_err(|e| fail(e.to_string()))?;
    let seq = ctx.record("git.identity.saved", None, data).await?;
    Ok(json!({ "identity": id, "seq": seq }))
}

#[derive(Deserialize)]
struct IdRef {
    id: String,
}

pub(crate) async fn identity_remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let q: IdRef = params(p)?;
    if !crate::identities(ctx).await?.iter().any(|i| i.id == q.id) {
        return Err(fail(format!("no identity `{}`", q.id)));
    }
    let seq = ctx
        .record("git.identity.removed", None, json!({ "id": q.id }))
        .await?;
    Ok(json!({ "removed": q.id, "seq": seq }))
}

pub(crate) async fn rule_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    let r: Rule = params(p)?;
    if !identity::SCOPES.contains(&r.scope.as_str()) {
        return Err(fail("scope is repo, group, org or host"));
    }
    if r.value.trim().is_empty() || r.value.contains(['\n', '\0']) {
        return Err(fail("a rule needs a value"));
    }
    if !crate::identities(ctx)
        .await?
        .iter()
        .any(|i| i.id == r.identity)
    {
        return Err(fail(format!("no identity `{}`", r.identity)));
    }
    let data = json!({ "scope": r.scope, "value": r.value.trim(), "identity": r.identity });
    let seq = ctx.record("git.rule.saved", None, data.clone()).await?;
    Ok(json!({ "rule": data, "seq": seq }))
}

#[derive(Deserialize)]
struct RuleRef {
    scope: String,
    value: String,
}

pub(crate) async fn rule_remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let q: RuleRef = params(p)?;
    let seq = ctx
        .record(
            "git.rule.removed",
            None,
            json!({ "scope": q.scope, "value": q.value.trim() }),
        )
        .await?;
    Ok(json!({ "removed": true, "seq": seq }))
}

pub(crate) async fn identity_check(ctx: &ModuleContext, p: Value, check: bool) -> R<Value> {
    let root = p
        .get("root")
        .and_then(Value::as_str)
        .ok_or_else(|| fail("`root` is required"))?
        .to_owned();
    let repo = open(root).await?;
    let place = place(
        ctx,
        &repo,
        p.get("ws").and_then(Value::as_str).map(str::to_owned),
    )
    .await?;
    let want = crate::expected(ctx, &repo, &place).await?;
    // What the rules alone say, for the way back from a choice made by hand.
    let rules = crate::rules(ctx).await?;
    let by_rule = match identity::resolve(&rules, &place.facts) {
        Some(rule) => crate::identities(ctx)
            .await?
            .into_iter()
            .find(|i| i.id == rule.identity),
        None => None,
    };
    let r = repo.clone();
    let eff = blocking(move || identity::effective(&r)).await?;
    let ok = want
        .as_ref()
        .map_or(eff.email.is_some(), |(id, _)| identity::matches(&eff, id));
    let mut v = json!({
        "root": repo.root.to_string_lossy(),
        "expected": want.as_ref().map(|(i, _)| i.brief()),
        "rule": want.as_ref().map(|(_, r)| r),
        "by_rule": by_rule.as_ref().map(crate::Identity::brief),
        "effective": eff,
        "ok": ok,
        "facts": { "repo": place.facts.repo, "owner": place.facts.owner, "host": place.facts.host, "groups": place.facts.groups },
    });
    if check && !ok {
        v["blocked"] = match &want {
            Some((id, rule)) => identity::mismatch(&repo.root, id, rule, &eff),
            None => identity::missing(&repo.root),
        };
    }
    Ok(v)
}

pub(crate) async fn identity_apply(m: &GitModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let root = p
        .get("root")
        .and_then(Value::as_str)
        .ok_or_else(|| fail("`root` is required"))?
        .to_owned();
    let asked = p.get("identity").and_then(Value::as_str).map(str::to_owned);
    let repo = open(root).await?;
    let place = place(
        ctx,
        &repo,
        p.get("ws").and_then(Value::as_str).map(str::to_owned),
    )
    .await?;
    let ids = crate::identities(ctx).await?;
    let rules = crate::rules(ctx).await?;
    let by_rule = identity::resolve(&rules, &place.facts).map(|r| r.identity.clone());
    let chosen = asked
        .clone()
        .or_else(|| by_rule.clone())
        .ok_or_else(|| fail("no rule picks an identity for this worktree; name one"))?;
    let id = ids
        .into_iter()
        .find(|i| i.id == chosen)
        .ok_or_else(|| fail(format!("no identity `{chosen}`")))?;
    let lock = m.lock(&repo.root);
    let _held = lock.lock().await;
    let (r, i) = (repo.clone(), id.clone());
    blocking(move || identity::apply(&r, &i)).await?;
    // A choice that differs from the rules is pinned to this worktree.
    let explicit = asked.is_some() && asked != by_rule;
    let seq = crate::record(
        ctx,
        &repo,
        &place,
        "git.identity.applied",
        json!({ "identity": id.id, "explicit": explicit }),
    )
    .await?;
    Ok(
        json!({ "applied": id.brief(), "root": repo.root.to_string_lossy(), "explicit": explicit, "seq": seq }),
    )
}

/// Re-authors the unpushed commits made under another of the user's
/// identities, as the identity this worktree uses now.
pub(crate) fn rewrite_authors(
    repo: &Repo,
    id: Option<&Identity>,
    own: &[String],
    _p: Value,
) -> R<Outcome> {
    let id = id.ok_or_else(|| fail("no identity applies to this worktree"))?;
    repo.ensure_idle()?;
    let foreign = identity::foreign_authors(repo, None, &id.email, own)?;
    if foreign.is_empty() {
        return Ok(Outcome::reply(json!({ "rewritten": 0 })));
    }
    let flagged: Vec<String> = foreign
        .iter()
        .filter_map(|c| c.get("sha").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let mut args = vec![
        "rev-list".to_owned(),
        "--reverse".to_owned(),
        "--parents".to_owned(),
    ];
    args.extend(identity::unpushed_range(repo, None)?);
    let commits: Vec<Vec<String>> = repo
        .run(&args)?
        .lines()
        .map(|l| l.split(' ').map(str::to_owned).collect())
        .collect();
    if commits.iter().any(|c| c.len() > 2) {
        return Err(fail(
            "the unpushed commits include a merge; re-author them by hand",
        ));
    }
    let first = commits.first().ok_or_else(|| fail("nothing to rewrite"))?;
    let base = first.get(1).cloned();
    let before = repo.head()?;
    let mut todo = String::new();
    for c in &commits {
        let sha = &c[0];
        todo.push_str(&format!("pick {sha}\n"));
        if flagged.contains(sha) {
            todo.push_str(
                "exec git commit --amend --no-edit --reset-author --allow-empty --quiet\n",
            );
        }
    }
    let out = run_todo(repo, base.as_deref(), &todo, true)?;
    if repo.in_progress()?.is_some() || !out.ok() {
        let _ = repo.exec(["rebase", "--abort"], &[], None);
        return Err(fail(format!("could not rewrite: {}", out.stderr)));
    }
    let after = repo.head()?;
    let n = flagged.len();
    Ok(Outcome::with(
        json!({ "rewritten": n, "before": before, "after": after }),
        "git.history.rewritten",
        json!({
            "branch": repo.branch()?, "before": before, "after": after,
            "summary": format!("Re-authored {n} unpushed commit{} as {}", if n == 1 { "" } else { "s" }, id.email),
            "undo": before.as_ref().map(|b| json!({ "reset": b })),
        }),
    ))
}
