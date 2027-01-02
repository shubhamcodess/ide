//! Undo from the ledger. Each recorded operation carries what reverses it;
//! undo runs only while the worktree is still where the operation left it,
//! so it never throws away later work.

use crate::shelf;
use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::repo::Repo;
use crate::{GitModule, Outcome, R, blocking, fail, open, params, place};

#[derive(Deserialize)]
struct ListP {
    root: String,
    #[serde(default)]
    limit: Option<u32>,
}

pub(crate) async fn list(ctx: &ModuleContext, p: Value) -> R<Value> {
    let q: ListP = params(p)?;
    let repo = open(ctx, q.root).await?;
    let rows = ctx
        .query(
            "SELECT seq, ts, type, branch, before, after, summary, undo IS NOT NULL AS undoable, undone_by
             FROM git_ops WHERE root = ?1 ORDER BY seq DESC LIMIT ?2",
            vec![
                json!(repo.root.to_string_lossy()),
                json!(q.limit.unwrap_or(50).min(500)),
            ],
        )
        .await?;
    Ok(json!({ "ops": rows }))
}

#[derive(Deserialize)]
struct UndoP {
    seq: u64,
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn ref_sha(repo: &Repo, refname: &str) -> R<Option<String>> {
    Ok(repo
        .try_run(["rev-parse", "--verify", "--quiet", refname])?
        .map(|x| x.trim().to_owned()))
}

fn hash_now(repo: &Repo, path: &str) -> R<Option<String>> {
    if !repo.file(path)?.is_file() {
        return Ok(None);
    }
    Ok(Some(
        repo.run(["hash-object", "--no-filters", "--", path])?
            .trim()
            .to_owned(),
    ))
}

/// Puts refs back that an operation moved, only if none has moved since.
fn put_back(repo: &Repo, undo: &Value) -> R<()> {
    let refs = undo.get("refs").and_then(Value::as_array);
    for r in refs.into_iter().flatten() {
        let (Some(name), Some(sha), Some(expect)) = (s(r, "name"), s(r, "sha"), s(r, "expect"))
        else {
            return Err(fail("bad undo record"));
        };
        repo.run(["update-ref", name, sha, expect])?;
    }
    if let Some(to) = s(undo, "switch") {
        repo.run(["switch", "--quiet", to])?;
    }
    if let Some(name) = s(undo, "drop_branch") {
        repo.run(["branch", "-D", name])?;
    }
    Ok(())
}

fn perform(repo: &Repo, row: &Value, undo: &Value) -> R<(Option<String>, Option<String>)> {
    let after = s(row, "after").map(str::to_owned);
    let head = repo.head()?;
    if let Some(target) = s(undo, "reset") {
        repo.ensure_idle()?;
        if head != after {
            return Err(fail(
                "HEAD has moved since this operation; undo the later operations first",
            ));
        }
        // A commit or amend comes undone with its changes left staged;
        // anything else returns the worktree exactly to where it was.
        let mode = match s(undo, "mode") {
            Some("soft") => "--soft",
            Some("mixed") => "--mixed",
            _ => "--keep",
        };
        repo.run(["reset", mode, "--quiet", target])?;
        if let Some(changes) = s(undo, "changes") {
            let out = repo.exec(["stash", "apply", "--quiet", "--index", changes], &[], None)?;
            if !out.ok() {
                return Err(fail(format!(
                    "the commits are back, the uncommitted changes are not: {}",
                    out.stderr.trim()
                )));
            }
        }
        put_back(repo, undo)?;
        return Ok((head, repo.head()?));
    }
    if undo.get("refs").is_some() {
        repo.ensure_idle()?;
        if head != after {
            return Err(fail(
                "HEAD has moved since this operation; undo the later operations first",
            ));
        }
        put_back(repo, undo)?;
        return Ok((head, repo.head()?));
    }
    if undo.get("unborn").is_some() {
        let branch = s(undo, "unborn").ok_or_else(|| fail("the first commit had no branch"))?;
        if head != after {
            return Err(fail("HEAD has moved since this commit"));
        }
        let sha = after.clone().unwrap_or_default();
        repo.run(["update-ref", "-d", &format!("refs/heads/{branch}"), &sha])?;
        return Ok((head, None));
    }
    if let Some(name) = s(undo, "delete_branch") {
        let refname = format!("refs/heads/{name}");
        if ref_sha(repo, &refname)?.as_deref() != s(undo, "sha") {
            return Err(fail(format!(
                "branch {name} has moved since it was created"
            )));
        }
        if repo.branch()?.as_deref() == Some(name) {
            return Err(fail(format!("branch {name} is checked out here")));
        }
        repo.run(["branch", "-D", name])?;
        return Ok((s(undo, "sha").map(str::to_owned), None));
    }
    if let Some(name) = s(undo, "restore_branch") {
        let sha = s(undo, "sha").ok_or_else(|| fail("no SHA recorded"))?;
        if ref_sha(repo, &format!("refs/heads/{name}"))?.is_some() {
            return Err(fail(format!("a branch {name} exists again")));
        }
        if !repo
            .exec(["cat-file", "-e", &format!("{sha}^{{commit}}")], &[], None)?
            .ok()
        {
            return Err(fail("the commits are gone (garbage-collected)"));
        }
        repo.run(["branch", name, sha])?;
        return Ok((None, Some(sha.to_owned())));
    }
    if let Some(pair) = undo.get("rename_branch").and_then(Value::as_array) {
        let (Some(now), Some(was)) = (
            pair.first().and_then(Value::as_str),
            pair.get(1).and_then(Value::as_str),
        ) else {
            return Err(fail("bad rename record"));
        };
        repo.run(["branch", "-m", now, was])?;
        return Ok((after.clone(), after));
    }
    if let Some(name) = s(undo, "delete_tag") {
        let refname = format!("refs/tags/{name}");
        if ref_sha(repo, &refname)?.as_deref() != s(undo, "object") {
            return Err(fail(format!("tag {name} has changed")));
        }
        repo.run(["tag", "-d", name])?;
        return Ok((after, None));
    }
    if let Some(name) = s(undo, "restore_tag") {
        let object = s(undo, "object").ok_or_else(|| fail("no object recorded"))?;
        let refname = format!("refs/tags/{name}");
        if ref_sha(repo, &refname)?.is_some() {
            return Err(fail(format!("a tag {name} exists again")));
        }
        repo.run(["update-ref", &refname, object])?;
        return Ok((None, Some(object.to_owned())));
    }
    if let Some(sha) = s(undo, "store_stash") {
        let msg = s(undo, "message").unwrap_or("restored stash");
        repo.run(["stash", "store", "--message", msg, sha])?;
        return Ok((None, Some(sha.to_owned())));
    }
    if let Some(sha) = s(undo, "pop_stash") {
        if ref_sha(repo, "refs/stash")?.as_deref() != Some(sha) {
            return Err(fail("that stash is no longer the newest one"));
        }
        let out = repo.exec(["stash", "pop", "--quiet"], &[], None)?;
        if !out.ok() {
            return Err(fail(out.stderr));
        }
        return Ok((Some(sha.to_owned()), None));
    }
    if let Some(id) = s(undo, "unshelve") {
        return Ok((Some(shelf::take_back(repo, id)?), None));
    }
    if let Some(id) = s(undo, "reshelve") {
        shelf::revive(repo, id)?;
        return Ok((after.clone(), after));
    }
    if let Some(files) = undo.get("files").and_then(Value::as_array) {
        let mut moved = Vec::new();
        for f in files {
            let path = s(f, "path").ok_or_else(|| fail("bad discard record"))?;
            if hash_now(repo, path)?.as_deref() != s(f, "left") {
                moved.push(path.to_owned());
            }
        }
        if !moved.is_empty() {
            return Err(fail(format!(
                "changed since the discard: {}",
                moved.join(", ")
            )));
        }
        for f in files {
            let path = s(f, "path").unwrap_or_default();
            let file = repo.file(path)?;
            match s(f, "blob") {
                Some(blob) => {
                    let bytes = repo.run_bytes(["cat-file", "blob", blob])?;
                    if let Some(dir) = file.parent() {
                        std::fs::create_dir_all(dir).map_err(|e| fail(e.to_string()))?;
                    }
                    std::fs::write(&file, bytes).map_err(|e| fail(e.to_string()))?;
                }
                None => {
                    let _ = std::fs::remove_file(&file);
                }
            }
        }
        return Ok((None, None));
    }
    Err(fail("this operation cannot be undone"))
}

pub(crate) async fn undo(m: &GitModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let q: UndoP = params(p)?;
    let rows = ctx
        .query(
            "SELECT seq, type, root, branch, before, after, summary, undo, undone_by FROM git_ops WHERE seq = ?1",
            vec![json!(q.seq)],
        )
        .await?;
    let row = rows
        .into_iter()
        .next()
        .ok_or_else(|| fail(format!("no git operation {}", q.seq)))?;
    if !row.get("undone_by").is_none_or(Value::is_null) {
        return Err(fail("already undone"));
    }
    let undo: Value = s(&row, "undo")
        .and_then(|u| serde_json::from_str(u).ok())
        .filter(|u: &Value| !u.is_null())
        .ok_or_else(|| {
            fail(format!(
                "{} cannot be undone",
                s(&row, "type").unwrap_or("this")
            ))
        })?;
    let root = s(&row, "root").unwrap_or_default().to_owned();
    let repo = open(ctx, root).await?;
    let place = place(ctx, &repo, None).await?;
    let lock = m.lock(&repo.root);
    let _held = lock.lock().await;
    let (r, rw, u) = (repo.clone(), row.clone(), undo.clone());
    let (before, after) = blocking(move || perform(&r, &rw, &u)).await?;
    let r = repo.clone();
    let branch = blocking(move || r.branch()).await?;
    let summary = format!("Undid: {}", s(&row, "summary").unwrap_or("an operation"));
    let out = Outcome::with(
        json!({ "undone": q.seq, "head": after }),
        "git.undone",
        json!({ "of": q.seq, "branch": branch, "before": before, "after": after, "summary": summary }),
    );
    let mut reply = out.reply;
    for (event, data) in out.events {
        let seq = crate::record(ctx, &repo, &place, event, data).await?;
        reply["seq"] = json!(seq);
    }
    Ok(reply)
}
