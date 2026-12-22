//! Worktree removal with safety rules, ghost refs, drift checks and
//! restore (§8.5). Removal never deletes local branches, so commits stay
//! reachable from the bare store even after the worktree is gone.

use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::{SystemTime, UNIX_EPOCH};

use core_git::Start;
use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::repos::{inspect, store_row, worktree_path, worktree_root};
use crate::spaces::require;
use crate::{R, WorkspacesModule, blocking, fail, git_for, params, query, record, slug, str_field};

#[derive(Deserialize)]
struct Remove {
    ws: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    branch: Option<String>,
    /// `push`, `stash` or `discard` when the worktree holds work.
    #[serde(default)]
    resolution: Option<String>,
    /// For `discard`: the branch name typed by the user.
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    notes: Option<String>,
}

/// A ticket key such as `PAY-1423` in a branch name.
pub(crate) fn ticket(branch: &str) -> Option<String> {
    let b: Vec<char> = branch.chars().collect();
    for start in 0..b.len() {
        if start > 0 && b[start - 1].is_ascii_alphanumeric() || !b[start].is_ascii_uppercase() {
            continue;
        }
        let mut i = start;
        while i < b.len() && (b[i].is_ascii_uppercase() || b[i].is_ascii_digit()) {
            i += 1;
        }
        if i - start < 2 || i >= b.len() || b[i] != '-' {
            continue;
        }
        let digits = i + 1;
        let mut j = digits;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > digits && (j == b.len() || !b[j].is_ascii_alphanumeric()) {
            return Some(b[start..j].iter().collect());
        }
    }
    None
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) async fn remove(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Remove = params(p)?;
    require(ctx, &p.ws).await?;
    let rows = query(
        ctx,
        "SELECT path, repo, branch, linked,
                (SELECT COUNT(*) FROM workspace_worktrees o WHERE o.path = w.path AND o.ws <> w.ws) AS shared
         FROM workspace_worktrees w
         WHERE ws = ?1 AND (path = ?2 OR (repo = ?3 AND branch = ?4))",
        vec![json!(p.ws), json!(p.path), json!(p.repo), json!(p.branch)],
    )
    .await?;
    let row = match rows.as_slice() {
        [one] => one,
        [] => return Err(fail("no such worktree in this workspace")),
        _ => return Err(fail("more than one worktree matches; give `path`")),
    };
    let path = str_field(row, "path").unwrap_or_default().to_owned();
    let repo = str_field(row, "repo").unwrap_or_default().to_owned();
    let branch = str_field(row, "branch").unwrap_or_default().to_owned();
    let linked = row.get("linked").and_then(Value::as_i64) == Some(1);
    let shared = row.get("shared").and_then(Value::as_i64).unwrap_or(0) > 0;
    let base = json!({ "ws": p.ws, "repo": repo, "branch": branch, "path": path });

    if linked || shared {
        // Another workspace still uses this checkout: only unlink.
        let mut data = base.clone();
        data["ghost"] = Value::Null;
        record(ctx, "workspace.worktree.removed", Some(&p.ws), data).await?;
        return Ok(json!({ "removed": true, "unlinked": true }));
    }

    let store = store_row(ctx, &repo)
        .await?
        .ok_or_else(|| fail(format!("no bare store for `{repo}`")))?;
    let git = git_for(ctx, &repo, None).await?;
    let lock = m.repo_lock(&repo);
    let _guard = lock.lock().await;
    let wt = PathBuf::from(&path);
    let (g, w) = (git.clone(), wt.clone());
    let status = blocking(move || Ok(inspect(&g, &w))).await?;
    let exists = status["exists"] == json!(true);
    if exists && status.get("error").is_some() {
        return Err(fail(format!(
            "cannot read worktree status: {}",
            status["error"]
        )));
    }
    let dirty = status["dirty"] == json!(true);
    let unpushed = status["unpushed"].as_u64().unwrap_or(0);

    let mut safe_ref = None;
    let mut force = false;
    if exists && (dirty || unpushed > 0) {
        let reason = match (dirty, unpushed) {
            (true, 0) => "uncommitted changes".to_owned(),
            (false, n) => format!("{n} unpushed commit(s)"),
            (true, n) => format!("uncommitted changes and {n} unpushed commit(s)"),
        };
        match p.resolution.as_deref() {
            None => {
                return Ok(json!({
                    "removed": false, "blocked": true, "reason": reason, "status": status,
                    "options": ["push", "stash", "discard"],
                }));
            }
            Some("push") => {
                if dirty {
                    return Err(fail("commit or stash uncommitted changes before pushing"));
                }
                let (g, w, b) = (git.clone(), wt.clone(), branch.clone());
                let left = blocking(move || {
                    g.push_set_upstream(&w, &b)?;
                    g.unpushed(&w)
                })
                .await?;
                if left > 0 {
                    return Err(fail(format!("{left} commit(s) still unpushed after push")));
                }
            }
            Some("stash") => {
                let refname = format!("refs/safe/{}/{}/{}", p.ws, slug(&branch, 48), now_secs());
                if dirty {
                    let (g, w, r) = (git.clone(), wt.clone(), refname.clone());
                    blocking(move || g.stash_to_ref(&w, &r)).await?;
                    safe_ref = Some(refname);
                }
            }
            Some("discard") => {
                if p.confirm.as_deref() != Some(branch.as_str()) {
                    return Err(fail(format!(
                        "discarding {reason} needs `confirm` set to the branch name `{branch}`"
                    )));
                }
                force = true;
            }
            Some(other) => return Err(fail(format!("unknown resolution `{other}`"))),
        }
    }

    let (g, bare, w) = (git.clone(), store.path.clone(), wt.clone());
    let after = blocking(move || {
        let st = inspect(&g, &w);
        if w.exists() {
            g.worktree_remove(&bare, &w, force)?;
        } else {
            let _ = g.check(Some(&bare), ["worktree", "prune"]);
        }
        Ok(st)
    })
    .await?;
    let pushed = after["unpushed"].as_u64().unwrap_or(0) == 0 && after["upstream"].is_string();
    let mut data = base;
    data["resolution"] = json!(p.resolution);
    data["ghost"] = json!({
        "last_sha": after["head"].as_str().or_else(|| status["head"].as_str()),
        "upstream": after["upstream"].as_str().or_else(|| status["upstream"].as_str()),
        "pushed": pushed,
        "ticket": ticket(&branch),
        "notes": p.notes,
        "safe_ref": safe_ref,
    });
    let seq = record(ctx, "workspace.worktree.removed", Some(&p.ws), data).await?;
    Ok(json!({ "removed": true, "ghost": seq, "safe_ref": safe_ref }))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct GhostFilter {
    ws: Option<String>,
    id: Option<i64>,
    include_restored: bool,
}

async fn ghosts(ctx: &ModuleContext, f: &GhostFilter) -> R<Vec<Value>> {
    query(
        ctx,
        "SELECT g.*, s.path AS store, s.default_branch, s.source FROM workspace_ghosts g
         LEFT JOIN workspace_stores s ON s.repo = g.repo
         WHERE (?1 IS NULL OR g.ws = ?1) AND (?2 IS NULL OR g.id = ?2) AND (?3 = 1 OR g.restored_seq IS NULL)
         ORDER BY g.id DESC",
        vec![json!(f.ws), json!(f.id), json!(f.include_restored)],
    )
    .await
}

pub(crate) async fn ghost_list(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let f: GhostFilter = params(p)?;
    let drift = m
        .drift
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let rows = ghosts(ctx, &f).await?;
    Ok(Value::Array(
        rows.into_iter()
            .map(|mut g| {
                let id = g["id"].as_i64().unwrap_or(-1);
                g["drift"] = drift.get(&id).cloned().unwrap_or(Value::Null);
                g
            })
            .collect(),
    ))
}

/// Cheap drift check with `ls-remote`; fetches only when a branch vanished,
/// to tell "merged" from "deleted".
pub(crate) async fn ghost_check(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let f: GhostFilter = params(p)?;
    let mut out = Vec::new();
    for g in ghosts(ctx, &f).await? {
        let id = g["id"].as_i64().unwrap_or(-1);
        let (Some(store), Some(branch)) = (str_field(&g, "store"), str_field(&g, "branch")) else {
            continue;
        };
        let git = git_for(ctx, str_field(&g, "repo").unwrap_or_default(), None).await?;
        let (bare, branch) = (PathBuf::from(store), branch.to_owned());
        let last = str_field(&g, "last_sha").map(str::to_owned);
        let default = str_field(&g, "default_branch").unwrap_or("main").to_owned();
        let drift = blocking(move || {
            let remote = git.ls_remote_branch(&bare, &branch)?;
            let state = match (&remote, &last) {
                (Some(r), Some(l)) if r == l => "unchanged",
                (Some(_), _) => "moved",
                (None, Some(l)) => {
                    git.fetch(&bare)?;
                    if git.is_ancestor(&bare, l, &format!("origin/{default}"))? {
                        "merged"
                    } else {
                        "deleted"
                    }
                }
                (None, None) => "deleted",
            };
            Ok(json!({ "state": state, "remote_sha": remote }))
        })
        .await
        .unwrap_or_else(|e| json!({ "state": "unknown", "error": e.to_string() }));
        m.drift
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, drift.clone());
        out.push(json!({ "id": id, "repo": g["repo"], "branch": g["branch"], "drift": drift }));
    }
    Ok(Value::Array(out))
}

#[derive(Deserialize)]
struct Restore {
    id: i64,
    /// `remote` (branch as it is on the remote now), `remembered` (new branch
    /// at the last local commit) or `base` (new branch from the default branch).
    mode: String,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    ws: Option<String>,
}

pub(crate) async fn ghost_restore(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Restore = params(p)?;
    let g = ghosts(
        ctx,
        &GhostFilter {
            id: Some(p.id),
            ..GhostFilter::default()
        },
    )
    .await?
    .into_iter()
    .next()
    .ok_or_else(|| fail(format!("no open ghost ref {}", p.id)))?;
    let ws =
        p.ws.clone()
            .or_else(|| str_field(&g, "ws").map(str::to_owned))
            .unwrap_or_default();
    require(ctx, &ws).await?;
    let repo = str_field(&g, "repo").unwrap_or_default().to_owned();
    let old_branch = str_field(&g, "branch").unwrap_or_default().to_owned();
    let store = store_row(ctx, &repo)
        .await?
        .ok_or_else(|| fail(format!("no bare store for `{repo}`")))?;
    let default = store
        .default_branch
        .clone()
        .unwrap_or_else(|| "main".to_owned());
    let last_sha = str_field(&g, "last_sha").map(str::to_owned);
    let (branch, start_kind) = match p.mode.as_str() {
        "remote" => (old_branch.clone(), "remote"),
        "remembered" => (
            p.branch
                .clone()
                .unwrap_or_else(|| format!("{old_branch}-restored")),
            "remembered",
        ),
        "base" => (
            p.branch
                .clone()
                .unwrap_or_else(|| format!("{old_branch}-fresh")),
            "base",
        ),
        other => {
            return Err(fail(format!(
                "unknown mode `{other}`; use remote, remembered or base"
            )));
        }
    };
    let path = worktree_path(&worktree_root(ctx, &ws).await?, &repo, &branch);
    let git = git_for(ctx, &repo, None).await?;
    let lock = m.repo_lock(&repo);
    let _guard = lock.lock().await;
    let (bare, pth, b, ob) = (
        store.path.clone(),
        path.clone(),
        branch.clone(),
        old_branch.clone(),
    );
    let status = blocking(move || {
        git.fetch(&bare)?;
        let start = match start_kind {
            "remote" => {
                if !git.remote_branch_exists(&bare, &ob)? {
                    return Err(core_git::GitError::Parse(format!(
                        "remote branch `{ob}` no longer exists; restore from the remembered point or the base"
                    )));
                }
                if git.local_branch_exists(&bare, &b)? { Start::Existing } else { Start::Track }
            }
            "remembered" => Start::From(last_sha.ok_or_else(|| core_git::GitError::Parse("no remembered commit".into()))?),
            _ => Start::From(format!("origin/{default}")),
        };
        let existing = start == Start::Existing;
        git.worktree_add(&bare, &pth, &b, &start)?;
        if existing {
            // Catch up with the remote only if that cannot lose local work.
            let _ = git.fast_forward(&pth);
        }
        Ok(inspect(&git, &pth))
    })
    .await?;
    record(
        ctx,
        "workspace.worktree.added",
        Some(&ws),
        json!({ "ws": ws, "repo": repo, "branch": branch, "path": path.to_string_lossy(), "linked": false, "start": format!("restore:{}", p.mode) }),
    )
    .await?;
    record(
        ctx,
        "workspace.ghost.restored",
        Some(&ws),
        json!({ "ghost": p.id, "ws": ws, "repo": repo, "branch": branch, "path": path.to_string_lossy() }),
    )
    .await?;
    m.drift
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&p.id);
    Ok(
        json!({ "action": "restored", "repo": repo, "branch": branch, "path": path.to_string_lossy(), "status": status }),
    )
}

#[cfg(test)]
mod tests {
    use super::ticket;

    #[test]
    fn tickets_from_branch_names() {
        assert_eq!(
            ticket("feature/PAY-1423-retry").as_deref(),
            Some("PAY-1423")
        );
        assert_eq!(ticket("PAY-7").as_deref(), Some("PAY-7"));
        assert_eq!(ticket("fix/login-12"), None);
        assert_eq!(ticket("main"), None);
    }
}
