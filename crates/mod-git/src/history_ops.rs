//! Operations that replay or combine commits: cherry-pick, revert, merge
//! and rebase (including interactive), with continue, skip, abort and
//! conflict resolution.
//!
//! An operation that stops on a conflict is recorded only when it
//! finishes. Until then a small marker in the worktree's git directory
//! keeps the SHA it started from, so the finished event carries the right
//! `before` whichever call completes it.

use std::ffi::OsStr;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::repo::{InProgress, Repo, g};
use crate::{Outcome, R, fail, params};

const MARKER: &str = "pending-operation.json";
const TODO_INPUT: &str = "rebase-todo-input";

#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    event: String,
    before: Option<String>,
    branch: Option<String>,
    summary: String,
}

fn marker(repo: &Repo) -> R<PathBuf> {
    Ok(repo.git_dir()?.join(MARKER))
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// Quotes for the POSIX shell git runs editors and `exec` lines with.
pub(crate) fn sh_quote(p: &std::path::Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn no_editor() -> [(&'static str, &'static OsStr); 1] {
    [("GIT_EDITOR", OsStr::new("true"))]
}

/// The answer when an operation stopped half way.
fn stopped(repo: &Repo) -> R<Value> {
    let mut v = crate::read::state(repo)?;
    if let Value::Object(map) = &mut v {
        map.insert("stopped".into(), json!(true));
    }
    Ok(v)
}

/// Runs an operation; finishes it or leaves the marker for later.
fn finish_or_stop(
    repo: &Repo,
    out: &core_git::Exec,
    event: &'static str,
    before: Option<String>,
    summary: String,
) -> R<Outcome> {
    if repo.in_progress()?.is_some() {
        let pending = Pending {
            event: event.to_owned(),
            before,
            branch: repo.branch()?,
            summary,
        };
        let text = serde_json::to_string(&pending).map_err(|e| fail(e.to_string()))?;
        std::fs::write(marker(repo)?, text).map_err(|e| fail(e.to_string()))?;
        return Ok(Outcome::reply(stopped(repo)?));
    }
    if !out.ok() {
        return Err(fail(if out.stderr.is_empty() {
            out.stdout.trim().to_owned()
        } else {
            out.stderr.clone()
        }));
    }
    finished(repo, event, before, repo.branch()?, summary)
}

fn finished(
    repo: &Repo,
    event: &'static str,
    before: Option<String>,
    branch: Option<String>,
    summary: String,
) -> R<Outcome> {
    let after = repo.head()?;
    let changed = before != after;
    let reply = json!({ "done": true, "before": before, "after": after, "changed": changed });
    if !changed && event != "git.merged" {
        return Ok(Outcome::reply(reply));
    }
    let undo = before.as_ref().map(|b| json!({ "reset": b }));
    Ok(Outcome::with(
        reply,
        event,
        json!({ "branch": branch, "before": before, "after": after, "summary": summary, "undo": undo }),
    ))
}

#[derive(Deserialize)]
struct Picks {
    commits: Vec<String>,
    #[serde(default)]
    record_origin: bool,
    #[serde(default)]
    mainline: Option<u32>,
}

#[derive(Deserialize)]
struct MergeP {
    branch: String,
    /// `auto` (default), `only` or `no`.
    #[serde(default)]
    ff: Option<String>,
    #[serde(default)]
    squash: bool,
    #[serde(default)]
    message: Option<String>,
}

/// One line of an interactive rebase.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TodoItem {
    pub(crate) action: String,
    pub(crate) sha: String,
    #[serde(default)]
    pub(crate) message: Option<String>,
}

#[derive(Deserialize)]
struct RebaseP {
    onto: String,
    #[serde(default)]
    todo: Option<Vec<TodoItem>>,
    #[serde(default = "yes")]
    autostash: bool,
}

fn yes() -> bool {
    true
}

fn resolve_all(repo: &Repo, revs: &[String]) -> R<Vec<String>> {
    revs.iter()
        .map(|r| {
            crate::read::reject_option(r)?;
            repo.sha(r)?
                .ok_or_else(|| fail(format!("`{r}` is not a commit")))
        })
        .collect()
}

pub(crate) fn start(repo: &Repo, cmd: &str, p: Value) -> R<Outcome> {
    repo.ensure_idle()?;
    let before = repo.head()?;
    let branch = repo.branch()?;
    let on = branch.clone().unwrap_or_else(|| "a detached HEAD".into());
    match cmd {
        "git.cherry_pick" | "git.revert" => {
            let p: Picks = params(p)?;
            if p.commits.is_empty() {
                return Err(fail("no commits given"));
            }
            let shas = resolve_all(repo, &p.commits)?;
            let pick = cmd == "git.cherry_pick";
            let mut args: Vec<String> = vec![if pick { "cherry-pick" } else { "revert" }.into()];
            if pick && p.record_origin {
                args.push("-x".into());
            }
            if !pick {
                args.push("--no-edit".into());
            }
            if let Some(m) = p.mainline {
                args.push(format!("--mainline={m}"));
            }
            args.extend(shas.iter().cloned());
            let out = repo.replay(&args, &no_editor())?;
            let list = shas.iter().map(|s| short(s)).collect::<Vec<_>>().join(", ");
            let (event, summary) = if pick {
                (
                    "git.cherry_picked",
                    format!("Cherry-picked {list} onto {on}"),
                )
            } else {
                ("git.reverted", format!("Reverted {list} on {on}"))
            };
            finish_or_stop(repo, &out, event, before, summary)
        }
        "git.merge" => {
            let p: MergeP = params(p)?;
            crate::read::reject_option(&p.branch)?;
            let mut args: Vec<String> = vec!["merge".into()];
            match p.ff.as_deref().unwrap_or("auto") {
                "auto" => {}
                "only" => args.push("--ff-only".into()),
                "no" => args.push("--no-ff".into()),
                other => return Err(fail(format!("unknown ff mode `{other}`"))),
            }
            if p.squash {
                args.push("--squash".into());
            }
            match &p.message {
                Some(m) if !p.squash => {
                    args.push("-m".into());
                    args.push(m.clone());
                }
                _ => args.push("--no-edit".into()),
            }
            args.push(p.branch.clone());
            let out = repo.replay(&args, &no_editor())?;
            let summary = if p.squash {
                format!("Squashed {} into the index of {on}", p.branch)
            } else {
                format!("Merged {} into {on}", p.branch)
            };
            finish_or_stop(repo, &out, "git.merged", before, summary)
        }
        "git.rebase" => {
            let p: RebaseP = params(p)?;
            crate::read::reject_option(&p.onto)?;
            let onto = repo
                .sha(&p.onto)?
                .ok_or_else(|| fail(format!("`{}` is not a commit", p.onto)))?;
            match p.todo {
                None => {
                    let mut args = vec!["rebase".to_owned()];
                    if p.autostash {
                        args.push("--autostash".into());
                    }
                    args.push(onto.clone());
                    let out = repo.replay(&args, &no_editor())?;
                    let summary = format!("Rebased {on} onto {}", p.onto);
                    finish_or_stop(repo, &out, "git.rebased", before, summary)
                }
                Some(items) => {
                    let (todo, kinds) = build_todo(repo, &onto, &items)?;
                    let out = run_todo(repo, Some(&onto), &todo, p.autostash)?;
                    let summary = format!("Rebased {on} onto {} ({kinds})", p.onto);
                    finish_or_stop(repo, &out, "git.rebased", before, summary)
                }
            }
        }
        other => Err(fail(format!("unknown operation `{other}`"))),
    }
}

fn msg_file(repo: &Repo, n: usize, text: &str) -> R<PathBuf> {
    let path = repo.git_dir()?.join(format!("rebase-message-{n}"));
    std::fs::write(&path, text).map_err(|e| fail(e.to_string()))?;
    Ok(path)
}

/// Checks the items cover every commit between `onto` and HEAD exactly
/// once (so nothing is dropped by omission) and writes the todo.
pub(crate) fn build_todo(repo: &Repo, onto: &str, items: &[TodoItem]) -> R<(String, String)> {
    let range = repo.run([
        "rev-list",
        "--reverse",
        "--parents",
        &format!("{onto}..HEAD"),
    ])?;
    let mut expected: Vec<String> = Vec::new();
    for l in range.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        if f.len() > 2 {
            return Err(fail(
                "the range holds merge commits; rebase it without a todo list",
            ));
        }
        if let Some(s) = f.first() {
            expected.push((*s).to_owned());
        }
    }
    let mut seen: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut pending_msg: Option<String> = None;
    let mut kinds: Vec<&str> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        crate::read::reject_option(&item.sha)?;
        let sha = repo
            .sha(&item.sha)?
            .ok_or_else(|| fail(format!("`{}` is not a commit", item.sha)))?;
        if !expected.contains(&sha) {
            return Err(fail(format!(
                "{} is not between the target and HEAD",
                short(&sha)
            )));
        }
        if seen.contains(&sha) {
            return Err(fail(format!("{} appears twice", short(&sha))));
        }
        seen.push(sha.clone());
        let action = item.action.as_str();
        if matches!(action, "squash" | "fixup") && lines.iter().all(|l| l.starts_with("drop ")) {
            return Err(fail("the first kept commit cannot be squash or fixup"));
        }
        match action {
            "pick" | "edit" | "drop" => lines.push(format!("{action} {sha}")),
            "reword" => {
                let msg = item
                    .message
                    .as_deref()
                    .filter(|m| !m.trim().is_empty())
                    .ok_or_else(|| fail(format!("reword {} needs a message", short(&sha))))?;
                lines.push(format!("pick {sha}"));
                let f = msg_file(repo, i, msg)?;
                lines.push(format!(
                    "exec git commit --amend --quiet -F {}",
                    crate::history_ops::sh_quote(&f)
                ));
            }
            "squash" => {
                lines.push(format!("squash {sha}"));
                if let Some(m) = item.message.as_deref().filter(|m| !m.trim().is_empty()) {
                    pending_msg = Some(m.to_owned());
                }
            }
            "fixup" => lines.push(format!("fixup {sha}")),
            other => return Err(fail(format!("unknown todo action `{other}`"))),
        }
        if !kinds.contains(&action) && action != "pick" {
            kinds.push(action);
        }
        let next_joins = items
            .get(i + 1)
            .is_some_and(|n| matches!(n.action.as_str(), "squash" | "fixup"));
        if !next_joins && let Some(m) = pending_msg.take() {
            let f = msg_file(repo, i, &m)?;
            lines.push(format!(
                "exec git commit --amend --quiet -F {}",
                sh_quote(&f)
            ));
        }
    }
    if let Some(missing) = expected.iter().find(|s| !seen.contains(s)) {
        return Err(fail(format!(
            "{} is missing from the todo list; list every commit (use drop to remove one)",
            short(missing)
        )));
    }
    let reordered = seen != expected;
    if reordered {
        kinds.insert(0, "reordered");
    }
    let kinds = if kinds.is_empty() {
        "picked".to_owned()
    } else {
        kinds.join(", ")
    };
    Ok((lines.join("\n") + "\n", kinds))
}

/// Runs `git rebase -i` with our todo list in place of an editor.
pub(crate) fn run_todo(
    repo: &Repo,
    onto: Option<&str>,
    todo: &str,
    autostash: bool,
) -> R<core_git::Exec> {
    let input = repo.git_dir()?.join(TODO_INPUT);
    std::fs::write(&input, todo).map_err(|e| fail(e.to_string()))?;
    let editor = format!("cp {}", sh_quote(&input));
    let mut args = vec!["rebase".to_owned(), "-i".to_owned()];
    if autostash {
        args.push("--autostash".into());
    }
    match onto {
        Some(o) => args.push(o.to_owned()),
        None => args.push("--root".into()),
    }
    let env = [
        ("GIT_SEQUENCE_EDITOR", OsStr::new(&editor)),
        ("GIT_EDITOR", OsStr::new("true")),
    ];
    let out = repo.replay(&args, &env);
    let _ = std::fs::remove_file(&input);
    out
}

fn read_pending(repo: &Repo) -> R<Option<Pending>> {
    let path = marker(repo)?;
    Ok(std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok()))
}

fn clear_pending(repo: &Repo) -> R<()> {
    let _ = std::fs::remove_file(marker(repo)?);
    let dir = repo.git_dir()?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            if e.file_name()
                .to_string_lossy()
                .starts_with("rebase-message-")
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}

fn event_of(op: InProgress) -> &'static str {
    match op {
        InProgress::Rebase => "git.rebased",
        InProgress::Merge => "git.merged",
        InProgress::CherryPick => "git.cherry_picked",
        InProgress::Revert => "git.reverted",
    }
}

fn static_event(name: &str) -> &'static str {
    match name {
        "git.merged" => "git.merged",
        "git.cherry_picked" => "git.cherry_picked",
        "git.reverted" => "git.reverted",
        "git.pulled" => "git.pulled",
        "git.history.rewritten" => "git.history.rewritten",
        _ => "git.rebased",
    }
}

/// `git.continue` or `git.skip`.
pub(crate) fn proceed(repo: &Repo, cmd: &str) -> R<Outcome> {
    let op = repo
        .in_progress()?
        .ok_or_else(|| fail("no merge, rebase, cherry-pick or revert is in progress"))?;
    let skip = cmd == "git.skip";
    if !skip {
        let left = repo.conflicted()?;
        if !left.is_empty() {
            return Err(fail(format!("conflicts remain in {}", left.join(", "))));
        }
    }
    if skip && op == InProgress::Merge {
        return Err(fail(
            "a merge cannot skip; abort it or resolve and continue",
        ));
    }
    let pending = read_pending(repo)?;
    let fallback_before = match op {
        InProgress::Rebase => {
            std::fs::read_to_string(repo.git_dir()?.join("rebase-merge").join("orig-head"))
                .ok()
                .map(|s| s.trim().to_owned())
        }
        _ => repo.sha("ORIG_HEAD")?,
    };
    let flag = if skip { "--skip" } else { "--continue" };
    let out = repo.replay(&[op.name(), flag], &no_editor())?;
    if repo.in_progress()?.is_some() {
        if !out.ok() && repo.conflicted()?.is_empty() && out.stderr.contains("error") {
            return Err(fail(out.stderr));
        }
        return Ok(Outcome::reply(stopped(repo)?));
    }
    if !out.ok() {
        return Err(fail(out.stderr));
    }
    clear_pending(repo)?;
    let (event, before, branch, summary) = match pending {
        Some(p) => (static_event(&p.event), p.before, p.branch, p.summary),
        None => (
            event_of(op),
            fallback_before,
            repo.branch()?,
            format!("Finished a {}", op.name()),
        ),
    };
    finished(repo, event, before, branch, summary)
}

#[derive(Deserialize)]
struct AbortP {
    #[serde(default)]
    confirm: bool,
}

pub(crate) fn abort(repo: &Repo, p: Value) -> R<Outcome> {
    let p: AbortP = params(p)?;
    let op = repo
        .in_progress()?
        .ok_or_else(|| fail("nothing to abort"))?;
    let state = crate::read::state(repo)?;
    if !p.confirm {
        let resolved = repo.run(["diff", "--cached", "--name-only"])?;
        return Ok(Outcome::reply(json!({
            "confirm_required": true,
            "operation": op.name(),
            "will_lose": {
                "resolved_files": resolved.lines().collect::<Vec<_>>(),
                "replayed": state.get("done"),
            },
        })));
    }
    let before = repo.head()?;
    let pending = read_pending(repo)?;
    repo.exec([op.name(), "--abort"], &[], None)?
        .into_result()
        .map_err(g)?;
    clear_pending(repo)?;
    let after = repo.head()?;
    let what = pending.map_or_else(|| op.name().to_owned(), |p| p.summary);
    Ok(Outcome::with(
        json!({ "aborted": op.name(), "head": after }),
        "git.aborted",
        json!({
            "branch": repo.branch()?, "before": before, "after": after,
            "summary": format!("Aborted: {what}"),
        }),
    ))
}

#[derive(Deserialize)]
struct ResolveP {
    path: String,
    #[serde(default)]
    take: Option<String>,
    #[serde(default)]
    text: Option<String>,
    /// The file as it was read; when it changed since, nothing is written.
    #[serde(default)]
    expect: Option<String>,
}

pub(crate) fn resolve(repo: &Repo, p: Value) -> R<Outcome> {
    let p: ResolveP = params(p)?;
    let conflicted = repo.conflicted()?;
    if !conflicted.contains(&p.path) {
        return Err(fail(format!("{} has no conflict", p.path)));
    }
    let file = repo.file(&p.path)?;
    if let Some(expect) = &p.expect
        && std::fs::read(&file).ok().as_deref() != Some(expect.as_bytes())
    {
        return Err(fail(format!(
            "{} changed on disk since it was opened here",
            p.path
        )));
    }
    match (p.take.as_deref(), p.text) {
        (_, Some(text)) => {
            std::fs::write(&file, text).map_err(|e| fail(e.to_string()))?;
            repo.run(["add", "--", &p.path])?;
        }
        (Some(side @ ("ours" | "theirs" | "base")), None) => {
            let stage = match side {
                "ours" => 2,
                "theirs" => 3,
                _ => 1,
            };
            let exists = repo
                .exec(
                    ["cat-file", "-e", &format!(":{stage}:{}", p.path)],
                    &[],
                    None,
                )?
                .ok();
            if exists {
                // Writes that stage's bytes over the file, binary included.
                repo.run([
                    "checkout-index",
                    "-f",
                    &format!("--stage={stage}"),
                    "--",
                    &p.path,
                ])?;
                repo.run(["add", "--", &p.path])?;
            } else {
                // That side deleted the file.
                repo.run(["rm", "--quiet", "--", &p.path])?;
            }
        }
        (Some("delete"), None) => {
            repo.run(["rm", "--quiet", "--", &p.path])?;
        }
        _ => return Err(fail("give `text`, or `take`: ours, theirs, base or delete")),
    }
    Ok(Outcome::reply(
        json!({ "resolved": p.path, "remaining": repo.conflicted()? }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_for_sh() {
        assert_eq!(sh_quote(std::path::Path::new("/a b/c")), "'/a b/c'");
        assert_eq!(sh_quote(std::path::Path::new("/it's")), "'/it'\\''s'");
    }
}
