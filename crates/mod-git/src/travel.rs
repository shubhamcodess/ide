//! Going to another place in the history and back (northstar §9.5, U4a):
//! reset, looking at an old commit, moving commits to another branch, the
//! reflog with the commits no branch holds any more, and linked worktrees.
//!
//! Whatever could be lost is told first and runs only with `confirm: true`;
//! a hard reset keeps the uncommitted text in the object store, so its undo
//! brings that back too.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::ops::{short, valid_branch};
use crate::read::reject_option;
use crate::repo::Repo;
use crate::{Outcome, R, fail, params};

fn commit_of(repo: &Repo, rev: &str) -> R<String> {
    reject_option(rev)?;
    repo.sha(rev)?
        .ok_or_else(|| fail(format!("`{rev}` is not a commit")))
}

/// Tracked files that differ from the last commit.
fn dirty(repo: &Repo) -> R<Vec<String>> {
    Ok(repo
        .run(["diff", "--name-only", "-z", "HEAD"])?
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

fn subjects(repo: &Repo, range: &str) -> R<Vec<Value>> {
    Ok(repo
        .run(["log", "--format=%H%x00%s", range])?
        .lines()
        .filter_map(|l| l.split_once('\0'))
        .map(|(s, m)| json!({ "sha": s, "subject": m }))
        .collect())
}

/// Commits held only by a detached head: what leaving it would lose.
pub(crate) fn detached_only(repo: &Repo) -> R<Vec<Value>> {
    if repo.branch()?.is_some() || repo.head()?.is_none() {
        return Ok(Vec::new());
    }
    Ok(repo
        .run([
            "log",
            "--format=%H%x00%s",
            "HEAD",
            "--not",
            "--branches",
            "--remotes",
            "--tags",
        ])?
        .lines()
        .filter_map(|l| l.split_once('\0'))
        .map(|(s, m)| json!({ "sha": s, "subject": m }))
        .collect())
}

/// The branch that was checked out before this one or this commit.
pub(crate) fn previous_branch(repo: &Repo) -> R<Option<String>> {
    Ok(repo
        .try_run(["rev-parse", "--abbrev-ref", "@{-1}"])?
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s != "HEAD" && s != "@{-1}"))
}

#[derive(Deserialize)]
struct ResetP {
    to: String,
    /// `soft`, `mixed` or `hard`.
    mode: String,
    #[serde(default)]
    confirm: bool,
}

pub(crate) fn reset(repo: &Repo, p: Value) -> R<Outcome> {
    let q: ResetP = params(p)?;
    let flag = match q.mode.as_str() {
        "soft" => "--soft",
        "mixed" => "--mixed",
        "hard" => "--hard",
        m => return Err(fail(format!("unknown reset mode `{m}`"))),
    };
    repo.ensure_idle()?;
    let to = commit_of(repo, &q.to)?;
    let before = repo.head()?.ok_or_else(|| fail("there is no commit yet"))?;
    let hard = q.mode == "hard";
    let files = if hard { dirty(repo)? } else { Vec::new() };
    let commits = subjects(repo, &format!("{to}..{before}"))?;
    if hard && !q.confirm && !(files.is_empty() && commits.is_empty()) {
        return Ok(Outcome::reply(json!({
            "confirm_required": true,
            "will_lose": { "commits": commits, "files": files },
        })));
    }
    let kept = if files.is_empty() {
        None
    } else {
        Some(repo.run(["stash", "create"])?.trim().to_owned()).filter(|s| !s.is_empty())
    };
    repo.run(["reset", "--quiet", flag, &to])?;
    let undo_mode = if hard { "keep" } else { q.mode.as_str() };
    Ok(Outcome::with(
        json!({ "head": to, "before": before, "commits": commits.len() }),
        "git.reset",
        json!({
            "branch": repo.branch()?, "before": before, "after": to,
            "summary": format!("Reset to {} ({})", short(&to), q.mode),
            "undo": { "reset": before, "mode": undo_mode, "changes": kept },
        }),
    ))
}

#[derive(Deserialize)]
struct CheckoutP {
    rev: String,
    #[serde(default)]
    confirm: bool,
}

/// Looks at a commit without a branch (a detached head).
pub(crate) fn checkout(repo: &Repo, p: Value) -> R<Outcome> {
    let q: CheckoutP = params(p)?;
    repo.ensure_idle()?;
    let sha = commit_of(repo, &q.rev)?;
    let lost = detached_only(repo)?;
    if !lost.is_empty() && !q.confirm {
        return Ok(Outcome::reply(
            json!({ "confirm_required": true, "will_lose": { "commits": lost } }),
        ));
    }
    let from = repo.branch()?;
    let out = repo.exec(["switch", "--quiet", "--detach", &sha], &[], None)?;
    if !out.ok() {
        return Err(fail(out.stderr.trim().to_owned()));
    }
    Ok(Outcome::with(
        json!({ "head": sha, "from": from }),
        "git.detached",
        json!({ "after": sha, "summary": format!("Looked at {}", short(&sha)) }),
    ))
}

#[derive(Deserialize)]
struct MoveP {
    /// The oldest commit to move; it and all after it go.
    first: String,
    to: String,
    #[serde(default)]
    confirm: bool,
}

/// Moves the newest commits of this branch to another one, new or existing.
/// The worktree ends on that branch.
pub(crate) fn move_commits(repo: &Repo, p: Value) -> R<Outcome> {
    let q: MoveP = params(p)?;
    valid_branch(repo, &q.to)?;
    repo.ensure_idle()?;
    let from = repo
        .branch()?
        .ok_or_else(|| fail("no branch is checked out here"))?;
    if from == q.to {
        return Err(fail("the commits are on that branch already"));
    }
    let head = repo.head()?.ok_or_else(|| fail("there is no commit yet"))?;
    let first = commit_of(repo, &q.first)?;
    if !repo
        .exec(["merge-base", "--is-ancestor", &first, "HEAD"], &[], None)?
        .ok()
    {
        return Err(fail("that commit is not on this branch"));
    }
    let base = repo
        .sha(&format!("{first}^"))?
        .ok_or_else(|| fail("the first commit of a repository cannot be moved"))?;
    let range = format!("{base}..{head}");
    if !repo
        .run(["rev-list", "--merges", &range])?
        .trim()
        .is_empty()
    {
        return Err(fail("there is a merge among these commits"));
    }
    let count = subjects(repo, &range)?.len();
    let pushed = match repo.upstream()? {
        Some(up) => {
            let not_there: usize = repo
                .run(["rev-list", "--count", &format!("{up}..{head}")])?
                .trim()
                .parse()
                .unwrap_or(0);
            count.saturating_sub(not_there)
        }
        None => 0,
    };
    if pushed > 0 && !q.confirm {
        return Ok(Outcome::reply(
            json!({ "confirm_required": true, "pushed": pushed, "commits": count }),
        ));
    }
    let from_ref = format!("refs/heads/{from}");
    let target = repo.sha(&format!("refs/heads/{}", q.to))?;
    let undo = if let Some(old) = &target {
        if !dirty(repo)?.is_empty() {
            return Err(fail(
                "commit or stash your changes first: moving to an existing branch changes files",
            ));
        }
        let out = repo.exec(["switch", "--quiet", &q.to], &[], None)?;
        if !out.ok() {
            return Err(fail(out.stderr.trim().to_owned()));
        }
        let picked = repo.exec(
            ["cherry-pick", "--allow-empty", &range],
            &[("GIT_EDITOR", std::ffi::OsStr::new("true"))],
            None,
        )?;
        if !picked.ok() {
            // Everything goes back to where it was.
            repo.exec(["cherry-pick", "--abort"], &[], None)?;
            repo.run(["switch", "--quiet", &from])?;
            return Err(fail(format!(
                "these commits clash with {}; nothing was changed",
                q.to
            )));
        }
        json!({ "reset": old, "mode": "keep",
                "refs": [{ "name": from_ref, "sha": head, "expect": base }], "switch": from })
    } else {
        // The new branch starts at the same commit: no file changes.
        repo.run(["switch", "--quiet", "--no-track", "--create", &q.to])?;
        json!({ "refs": [{ "name": from_ref, "sha": head, "expect": base }],
                "switch": from, "drop_branch": q.to })
    };
    repo.run(["update-ref", &from_ref, &base, &head])?;
    let after = repo.head()?;
    Ok(Outcome::with(
        json!({ "branch": q.to, "from": from, "moved": count, "head": after }),
        "git.commits.moved",
        json!({
            "branch": q.to, "before": head, "after": after,
            "summary": format!(
                "Moved {count} {} from {from} to {}",
                if count == 1 { "commit" } else { "commits" },
                q.to
            ),
            "undo": undo,
        }),
    ))
}

/// Where HEAD has been, newest first, each commit once; `lost` marks those
/// that no branch, tag or remote holds.
pub(crate) fn reflog(repo: &Repo) -> R<Value> {
    let out = repo
        .try_run([
            "log",
            "--walk-reflogs",
            "--max-count=500",
            "--format=%H%x00%gs%x00%cI%x00%s%x00%an",
            "HEAD",
        ])?
        .unwrap_or_default();
    let held = |sha: &HashSet<String>| -> R<HashSet<String>> {
        if sha.is_empty() {
            return Ok(HashSet::new());
        }
        let mut args: Vec<String> = ["rev-list", "--no-walk=unsorted"].map(str::to_owned).into();
        args.extend(sha.iter().cloned());
        args.extend(["--not", "HEAD", "--branches", "--remotes", "--tags"].map(str::to_owned));
        Ok(repo.run(&args)?.lines().map(str::to_owned).collect())
    };
    let mut seen = HashSet::new();
    let rows: Vec<Vec<&str>> = out
        .lines()
        .map(|l| l.split('\0').collect::<Vec<_>>())
        .filter(|f| f.len() == 5 && seen.insert(f[0].to_owned()))
        .collect();
    let lost = held(&seen)?;
    let list: Vec<Value> = rows
        .iter()
        .map(|f| {
            json!({ "sha": f[0], "action": f[1], "date": f[2], "subject": f[3],
                    "author": f[4], "lost": lost.contains(f[0]) })
        })
        .collect();
    Ok(json!({ "entries": list }))
}

/// One commit as a mail patch.
pub(crate) fn patch(repo: &Repo, rev: &str) -> R<Value> {
    let sha = commit_of(repo, rev)?;
    let text = repo.run(["format-patch", "--stdout", "-1", &sha])?;
    if text.is_empty() {
        return Err(fail("a merge has no patch of its own"));
    }
    Ok(json!({ "sha": sha, "patch": text }))
}

// --------------------------------------------------------------- worktrees

pub(crate) fn worktrees(repo: &Repo) -> R<Value> {
    let out = repo.run(["worktree", "list", "--porcelain"])?;
    let mut list = Vec::new();
    for block in out.split("\n\n").filter(|b| !b.trim().is_empty()) {
        let get = |k: &str| {
            block
                .lines()
                .find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(' ')))
        };
        let has = |k: &str| {
            block
                .lines()
                .any(|l| l == k || l.starts_with(&format!("{k} ")))
        };
        if has("bare") {
            continue;
        }
        let path = get("worktree").unwrap_or_default();
        list.push(json!({
            "path": path,
            "sha": get("HEAD"),
            "branch": get("branch").map(|b| b.trim_start_matches("refs/heads/")),
            "locked": has("locked"),
            "missing": has("prunable"),
            "current": Path::new(path) == repo.root,
            // The first one is the repository's own folder.
            "main": list.is_empty() && repo.common_dir()? == PathBuf::from(path).join(".git"),
            // The pull request a review copy is of.
            "review": crate::review::record_at(Path::new(path)).map(|r| r.number),
        }));
    }
    Ok(json!({ "worktrees": list }))
}

#[derive(Deserialize)]
struct WorktreeP {
    #[serde(default)]
    branch: Option<String>,
    /// Start of a new branch.
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

fn slug(branch: &str) -> String {
    branch
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// A worktree beside the repository: `<repo>.worktrees/<branch>`.
pub(crate) fn worktree_add(repo: &Repo, p: Value) -> R<Outcome> {
    let q: WorktreeP = params(p)?;
    let branch = q.branch.ok_or_else(|| fail("`branch` is required"))?;
    valid_branch(repo, &branch)?;
    let own = repo.common_dir()?;
    let home = own
        .parent()
        .filter(|_| own.ends_with(".git"))
        .ok_or_else(|| fail("this worktree belongs to a workspace; open the branch there"))?;
    let name = home
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| fail("the repository's folder has no usable name"))?;
    let dir = home
        .with_file_name(format!("{name}.worktrees"))
        .join(slug(&branch));
    if dir.exists() {
        return Err(fail(format!("{} exists already", dir.display())));
    }
    let at = dir.to_string_lossy().into_owned();
    let made = repo.sha(&format!("refs/heads/{branch}"))?.is_none();
    if made {
        let from = commit_of(repo, q.from.as_deref().unwrap_or("HEAD"))?;
        repo.run([
            "worktree",
            "add",
            "--quiet",
            "--no-track",
            "-b",
            &branch,
            &at,
            &from,
        ])?;
    } else {
        repo.run(["worktree", "add", "--quiet", &at, &branch])?;
    }
    Ok(Outcome::with(
        json!({ "path": at, "branch": branch, "created_branch": made }),
        "git.worktree.created",
        json!({ "branch": branch, "summary": format!("Opened {branch} in its own worktree") }),
    ))
}

/// Removes a linked worktree; git refuses one with changes, and so do we.
pub(crate) fn worktree_remove(repo: &Repo, p: Value) -> R<Outcome> {
    let q: WorktreeP = params(p)?;
    let path = q.path.ok_or_else(|| fail("`path` is required"))?;
    let known = worktrees(repo)?;
    let found = known["worktrees"]
        .as_array()
        .and_then(|l| l.iter().find(|w| w["path"] == path.as_str()))
        .cloned()
        .ok_or_else(|| fail("no such worktree"))?;
    if found["main"] == true {
        return Err(fail("this is the repository's own folder"));
    }
    // A review copy knows more about what in it is the person's own.
    if found["missing"] != true && crate::review::record_at(Path::new(&path)).is_some() {
        return crate::review::remove(&Repo::open(&path, repo.git())?);
    }
    if found["branch"].is_null() && found["missing"] != true {
        let sha = found["sha"].as_str().unwrap_or_default();
        let lone = repo.run([
            "rev-list",
            "--count",
            sha,
            "--not",
            "--branches",
            "--remotes",
            "--tags",
            // Fetched pull requests hold their own commits.
            "--glob=refs/pulls/*",
        ])?;
        if lone.trim() != "0" {
            return Err(fail(
                "it holds commits that are on no branch; make a branch of them first",
            ));
        }
    }
    if found["missing"] == true {
        repo.run(["worktree", "prune"])?;
    } else {
        let out = repo.exec(["worktree", "remove", &path], &[], None)?;
        if !out.ok() {
            return Err(fail(if out.stderr.contains("modified or untracked") {
                "it holds changes that are not committed; commit, stash or discard them first"
                    .to_owned()
            } else {
                out.stderr.trim().to_owned()
            }));
        }
    }
    let branch = found["branch"].as_str().unwrap_or("a commit").to_owned();
    Ok(Outcome::with(
        json!({ "removed": path, "branch": found["branch"] }),
        "git.worktree.removed",
        json!({ "branch": found["branch"], "summary": format!("Removed the worktree of {branch}; the branch stays") }),
    ))
}
