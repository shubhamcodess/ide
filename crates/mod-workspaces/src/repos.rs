//! Bare stores, the clone/open decision flow (§8.3), service groups, and the
//! repo dashboard / Estate view (§8.4).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use core_git::{Git, Start};
use futures_util::future::join_all;
use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::spaces::{override_of, require};
use crate::{
    R, WorkspacesModule, blocking, data_dir, fail, git_for, params, query, record, slug, str_field,
};

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Open {
    pub ws: String,
    pub repo: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    /// `link` or `new` when the branch is already checked out in another workspace.
    #[serde(default)]
    pub mode: Option<String>,
    /// Where a branch that does not exist yet starts; the default branch if absent.
    #[serde(default)]
    pub from: Option<String>,
}

/// A bare store as recorded in state.
#[derive(Debug, Clone)]
pub(crate) struct Store {
    pub path: PathBuf,
    pub default_branch: Option<String>,
}

pub(crate) async fn store_row(ctx: &ModuleContext, repo: &str) -> R<Option<Store>> {
    Ok(query(
        ctx,
        "SELECT repo, path, default_branch FROM workspace_stores WHERE repo = ?1",
        vec![json!(repo)],
    )
    .await?
    .first()
    .map(|r| Store {
        path: PathBuf::from(str_field(r, "path").unwrap_or_default()),
        default_branch: str_field(r, "default_branch").map(str::to_owned),
    }))
}

fn host_dir(url: &str) -> String {
    if url.starts_with("file://") || !url.contains("://") && !url.contains('@') {
        return "local".to_owned();
    }
    let rest = url.split("://").nth(1).unwrap_or(url);
    let rest = rest.rsplit('@').next().unwrap_or(rest);
    let host = rest.split(['/', ':']).next().unwrap_or("unknown");
    slug(host, 64).replace('-', ".")
}

fn valid_repo_name(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |p: Option<&str>| {
        p.is_some_and(|s| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// Root folder for a workspace's worktrees (overridable per workspace).
pub(crate) async fn worktree_root(ctx: &ModuleContext, ws: &str) -> R<PathBuf> {
    if let Some(Value::String(root)) = override_of(ctx, ws, "worktree_root").await? {
        return Ok(PathBuf::from(root));
    }
    Ok(data_dir(ctx, "worktrees")?.join(ws))
}

pub(crate) fn worktree_path(root: &Path, repo: &str, branch: &str) -> PathBuf {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    root.join(name).join(slug(branch, 48))
}

/// Ensures a bare store exists (clone, or adopt one already on disk) and is
/// fetched. Returns the store, whether it was cloned now, and a fetch warning.
pub(crate) async fn ensure_store(
    m: &WorkspacesModule,
    ctx: &ModuleContext,
    repo: &str,
    url: Option<String>,
) -> R<(Store, bool, Option<String>)> {
    if let Some(store) = store_row(ctx, repo).await? {
        let git = git_for(ctx, repo, None).await?;
        let path = store.path.clone();
        let warning = blocking(move || git.fetch(&path))
            .await
            .err()
            .map(|e| e.to_string());
        if let Some(w) = &warning {
            tracing::warn!(repo, warning = %w, "fetch failed; continuing with local data");
        }
        return Ok((store, false, warning));
    }
    let (url, source) = match url {
        Some(u) => (u, None),
        None => match m.find_repo(ctx, repo).await? {
            Some((src, r)) => (r.clone_url, Some(src)),
            None => {
                return Err(fail(format!(
                    "`{repo}` is not in the catalog; sync the catalog or give `url`"
                )));
            }
        },
    };
    let path = data_dir(ctx, "repos")?
        .join(host_dir(&url))
        .join(format!("{repo}.git"));
    let git = git_for(ctx, repo, Some((&url, source.as_deref()))).await?;
    let (u, pth) = (url.clone(), path.clone());
    let adopted = path.join("HEAD").exists();
    let default_branch = blocking(move || {
        if adopted {
            git.fetch(&pth)?;
        } else {
            git.clone_bare_partial(&u, &pth)?;
        }
        git.default_branch(&pth)
    })
    .await?;
    record(
        ctx,
        "workspace.store.cloned",
        None,
        json!({ "repo": repo, "url": url, "path": path.to_string_lossy(), "default_branch": default_branch,
                "source": source, "adopted": adopted }),
    )
    .await?;
    Ok((
        Store {
            path,
            default_branch,
        },
        !adopted,
        None,
    ))
}

/// Status of one worktree as JSON (exists=false when missing on disk).
pub(crate) fn inspect(git: &Git, path: &Path) -> Value {
    if !path.exists() {
        return json!({ "exists": false });
    }
    match (git.status(path), git.unpushed(path)) {
        (Ok(s), Ok(unpushed)) => json!({
            "exists": true, "head": s.head, "branch": s.branch, "upstream": s.upstream,
            "ahead": s.ahead, "behind": s.behind, "staged": s.staged, "unstaged": s.unstaged,
            "untracked": s.untracked, "conflicted": s.conflicted, "dirty": s.is_dirty(), "unpushed": unpushed
        }),
        (Err(e), _) | (_, Err(e)) => json!({ "exists": true, "error": e.to_string() }),
    }
}

pub(crate) async fn open(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Open = params(p)?;
    let (repo, url) = (p.repo.clone(), p.url.clone());
    let e = match open_inner(m, ctx, p).await {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    // A refused clone comes back with its repair.
    let url = match url {
        Some(u) => Some(u),
        None => m.find_repo(ctx, &repo).await?.map(|(_, r)| r.clone_url),
    };
    let said = ctx
        .invoke(
            "access.explain",
            json!({ "url": url.unwrap_or_default(), "repo": repo, "text": e.to_string() }),
        )
        .await;
    match said {
        Ok(mut v) if v["blocked"] == "access" => {
            v["action"] = json!("blocked");
            Ok(v)
        }
        _ => Err(e),
    }
}

pub(crate) async fn open_inner(m: &WorkspacesModule, ctx: &ModuleContext, p: Open) -> R<Value> {
    require(ctx, &p.ws).await?;
    if !valid_repo_name(&p.repo) {
        return Err(fail(format!(
            "`{}` is not an owner/name repository",
            p.repo
        )));
    }
    let lock = m.repo_lock(&p.repo);
    let _guard = lock.lock().await;
    let (store, cloned, warning) = ensure_store(m, ctx, &p.repo, p.url.clone()).await?;
    let branch = p
        .branch
        .clone()
        .or_else(|| store.default_branch.clone())
        .ok_or_else(|| fail("repository has no default branch; give `branch`"))?;
    let git = git_for(ctx, &p.repo, None).await?;
    let rows = query(
        ctx,
        "SELECT ws, path FROM workspace_worktrees WHERE repo = ?1 AND branch = ?2 ORDER BY seq",
        vec![json!(p.repo), json!(branch)],
    )
    .await?;
    let here = rows
        .iter()
        .find(|r| str_field(r, "ws") == Some(p.ws.as_str()));
    let respond = |action: &str, path: &Path, status: Value, branch: &str| {
        json!({ "action": action, "repo": p.repo, "branch": branch, "path": path.to_string_lossy(),
                "cloned": cloned, "status": status, "warning": warning })
    };

    // Worktree for B already in W.
    if let Some(row) = here {
        let path = PathBuf::from(str_field(row, "path").unwrap_or_default());
        let (g, pth) = (git.clone(), path.clone());
        let (status, action) = blocking(move || {
            let st = inspect(&g, &pth);
            if st["exists"] == json!(false) {
                return Ok((st, "missing"));
            }
            let (dirty, ahead, behind) = (
                st["dirty"] == json!(true),
                st["ahead"].as_u64().unwrap_or(0),
                st["behind"].as_u64().unwrap_or(0),
            );
            if dirty || (ahead > 0 && behind > 0) {
                Ok((st, "needs_attention"))
            } else if behind > 0 {
                if g.fast_forward(&pth)? {
                    Ok((inspect(&g, &pth), "fast_forwarded"))
                } else {
                    Ok((st, "needs_attention"))
                }
            } else {
                Ok((st, "up_to_date"))
            }
        })
        .await?;
        return Ok(respond(action, &path, status, &branch));
    }

    // Worktree for B in another workspace.
    if let Some(other) = rows.first() {
        let other_ws = str_field(other, "ws").unwrap_or_default().to_owned();
        let other_path = PathBuf::from(str_field(other, "path").unwrap_or_default());
        match p.mode.as_deref() {
            None => {
                return Ok(json!({
                    "action": "choose", "repo": p.repo, "branch": branch, "cloned": cloned,
                    "existing": { "ws": other_ws, "path": other_path.to_string_lossy() },
                    "options": ["link", "new"], "warning": warning
                }));
            }
            Some("link") => {
                record(
                    ctx,
                    "workspace.worktree.added",
                    Some(&p.ws),
                    json!({ "ws": p.ws, "repo": p.repo, "branch": branch, "path": other_path.to_string_lossy(), "linked": true }),
                )
                .await?;
                let (g, pth) = (git.clone(), other_path.clone());
                let status = blocking(move || Ok(inspect(&g, &pth))).await?;
                return Ok(respond("linked", &other_path, status, &branch));
            }
            Some("new") => {
                // git allows a branch in one worktree only: the second copy
                // gets its own branch tracking the same upstream (ADR-0009).
                let new_branch = format!("{branch}-{}", p.ws);
                let path = worktree_path(&worktree_root(ctx, &p.ws).await?, &p.repo, &new_branch);
                let (g, bare, pth, b, nb) = (
                    git.clone(),
                    store.path.clone(),
                    path.clone(),
                    branch.clone(),
                    new_branch.clone(),
                );
                let status = blocking(move || {
                    let has_remote = g.remote_branch_exists(&bare, &b)?;
                    let base = if has_remote {
                        format!("origin/{b}")
                    } else {
                        b.clone()
                    };
                    g.worktree_add(&bare, &pth, &nb, &Start::From(base))?;
                    if has_remote {
                        g.run(
                            Some(&pth),
                            ["branch", &format!("--set-upstream-to=origin/{b}")],
                        )?;
                    }
                    Ok(inspect(&g, &pth))
                })
                .await?;
                record(
                    ctx,
                    "workspace.worktree.added",
                    Some(&p.ws),
                    json!({ "ws": p.ws, "repo": p.repo, "branch": new_branch, "path": path.to_string_lossy(), "linked": false }),
                )
                .await?;
                return Ok(respond("created", &path, status, &new_branch));
            }
            Some(other) => {
                return Err(fail(format!("unknown mode `{other}`; use `link` or `new`")));
            }
        }
    }

    // No worktree for B yet.
    let path = worktree_path(&worktree_root(ctx, &p.ws).await?, &p.repo, &branch);
    let default = store
        .default_branch
        .clone()
        .unwrap_or_else(|| "main".to_owned());
    let from = p.from.clone();
    if from
        .as_deref()
        .is_some_and(|f| f.is_empty() || f.starts_with('-'))
    {
        return Err(fail("`from` is not a branch or commit"));
    }
    let (g, bare, pth, b) = (
        git.clone(),
        store.path.clone(),
        path.clone(),
        branch.clone(),
    );
    let (status, start) = blocking(move || {
        let start = if g.local_branch_exists(&bare, &b)? {
            Start::Existing
        } else if g.remote_branch_exists(&bare, &b)? {
            Start::Track
        } else {
            Start::From(from.unwrap_or_else(|| format!("origin/{default}")))
        };
        g.worktree_add(&bare, &pth, &b, &start)?;
        Ok((inspect(&g, &pth), start))
    })
    .await?;
    let start = match start {
        Start::Track => "track".to_owned(),
        Start::Existing => "existing".to_owned(),
        Start::From(base) => format!("new from {base}"),
    };
    record(
        ctx,
        "workspace.worktree.added",
        Some(&p.ws),
        json!({ "ws": p.ws, "repo": p.repo, "branch": branch, "path": path.to_string_lossy(), "linked": false, "start": start }),
    )
    .await?;
    Ok(respond("created", &path, status, &branch))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum GroupItem {
    Name(String),
    Full {
        repo: String,
        #[serde(default)]
        url: Option<String>,
    },
}

#[derive(Deserialize)]
struct GroupSave {
    name: String,
    repos: Vec<GroupItem>,
}

#[derive(Deserialize)]
struct GroupName {
    name: String,
}

#[derive(Deserialize)]
struct GroupOpen {
    ws: String,
    name: String,
    #[serde(default)]
    branch: Option<String>,
}

pub(crate) async fn group_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupSave = params(p)?;
    let name = p.name.trim();
    if name.is_empty() || p.repos.is_empty() {
        return Err(fail(
            "a service group needs a name and at least one repository",
        ));
    }
    let repos: Vec<Value> = p
        .repos
        .into_iter()
        .map(|i| match i {
            GroupItem::Name(repo) => json!({ "repo": repo }),
            GroupItem::Full { repo, url } => json!({ "repo": repo, "url": url }),
        })
        .collect();
    if let Some(bad) = repos
        .iter()
        .filter_map(|r| str_field(r, "repo"))
        .find(|r| !valid_repo_name(r))
    {
        return Err(fail(format!("`{bad}` is not an owner/name repository")));
    }
    record(
        ctx,
        "workspace.group.saved",
        None,
        json!({ "name": name, "repos": repos }),
    )
    .await?;
    Ok(json!({ "name": name, "repos": repos.len() }))
}

pub(crate) async fn group_list(ctx: &ModuleContext) -> R<Value> {
    let rows = query(
        ctx,
        "SELECT name, repos FROM workspace_groups ORDER BY name",
        vec![],
    )
    .await?;
    Ok(Value::Array(
        rows.iter()
            .map(|r| {
                json!({ "name": str_field(r, "name"),
                        "repos": serde_json::from_str::<Value>(str_field(r, "repos").unwrap_or("[]")).unwrap_or(Value::Null) })
            })
            .collect(),
    ))
}

pub(crate) async fn group_delete(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupName = params(p)?;
    record(
        ctx,
        "workspace.group.deleted",
        None,
        json!({ "name": p.name }),
    )
    .await?;
    Ok(json!({ "ok": true }))
}

/// Opens every repository of a group in one action, in parallel.
pub(crate) async fn group_open(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupOpen = params(p)?;
    require(ctx, &p.ws).await?;
    let row = query(
        ctx,
        "SELECT repos FROM workspace_groups WHERE name = ?1",
        vec![json!(p.name)],
    )
    .await?
    .into_iter()
    .next()
    .ok_or_else(|| fail(format!("no service group `{}`", p.name)))?;
    let items: Vec<Value> =
        serde_json::from_str(str_field(&row, "repos").unwrap_or("[]")).unwrap_or_default();
    let opens = items.iter().map(|i| {
        let open = Open {
            ws: p.ws.clone(),
            repo: str_field(i, "repo").unwrap_or_default().to_owned(),
            url: str_field(i, "url").map(str::to_owned),
            branch: p.branch.clone(),
            mode: None,
            from: None,
        };
        async move {
            let repo = open.repo.clone();
            match open_inner(m, ctx, open).await {
                Ok(v) => json!({ "repo": repo, "ok": true, "result": v }),
                Err(e) => json!({ "repo": repo, "ok": false, "error": e.to_string() }),
            }
        }
    });
    let results = join_all(opens).await;
    let ok = results.iter().filter(|r| r["ok"] == json!(true)).count();
    Ok(json!({ "group": p.name, "ok": ok, "failed": results.len() - ok, "results": results }))
}

#[derive(Deserialize)]
struct Ws {
    ws: String,
}

pub(crate) fn epoch_secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Per-repository view of one workspace.
pub(crate) async fn dashboard_of(ctx: &ModuleContext, ws: &str) -> R<Value> {
    let rows = query(
        ctx,
        "SELECT w.repo, w.branch, w.path, w.linked, s.path AS store
         FROM workspace_worktrees w LEFT JOIN workspace_stores s ON s.repo = w.repo
         WHERE w.ws = ?1 ORDER BY w.repo, w.branch",
        vec![json!(ws)],
    )
    .await?;
    let checks = rows.iter().map(|r| {
        let path = PathBuf::from(str_field(r, "path").unwrap_or_default());
        let git = crate::git_in(ctx);
        async move { blocking(move || Ok(inspect(&git, &path))).await }
    });
    let statuses = join_all(checks).await;
    let mut repos: BTreeMap<String, (Option<String>, Vec<Value>)> = BTreeMap::new();
    for (r, st) in rows.iter().zip(statuses) {
        let repo = str_field(r, "repo").unwrap_or_default().to_owned();
        let entry = repos
            .entry(repo)
            .or_insert_with(|| (str_field(r, "store").map(str::to_owned), Vec::new()));
        entry.1.push(json!({
            "branch": str_field(r, "branch"), "path": str_field(r, "path"),
            "linked": r.get("linked").and_then(Value::as_i64) == Some(1),
            "status": st.unwrap_or_else(|e| json!({ "error": e.to_string() })),
        }));
    }
    let mut out = Vec::new();
    for (repo, (store, worktrees)) in repos {
        let first = worktrees
            .iter()
            .find(|w| w["status"]["exists"] == json!(true))
            .and_then(|w| w["path"].as_str().map(PathBuf::from));
        let stashes = match first {
            Some(p) => {
                let git = crate::git_in(ctx);
                blocking(move || git.stash_count(&p)).await.ok()
            }
            None => None,
        };
        let last_fetch = store
            .as_deref()
            .and_then(|s| Git::last_fetch(Path::new(s)))
            .map(epoch_secs);
        out.push(json!({
            "repo": repo, "worktree_count": worktrees.len(), "worktrees": worktrees,
            "stashes": stashes, "last_fetch": last_fetch,
        }));
    }
    Ok(Value::Array(out))
}

pub(crate) async fn dashboard(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Ws = params(p)?;
    require(ctx, &p.ws).await?;
    Ok(json!({ "ws": p.ws, "repos": dashboard_of(ctx, &p.ws).await? }))
}

/// All workspaces at once, with totals (the Estate view).
pub(crate) async fn estate(ctx: &ModuleContext) -> R<Value> {
    let spaces = query(
        ctx,
        "SELECT id, name FROM workspace_spaces ORDER BY name",
        vec![],
    )
    .await?;
    let mut out = Vec::new();
    let (mut worktrees, mut dirty, mut unpushed, mut missing) = (0, 0, 0, 0);
    for s in &spaces {
        let id = str_field(s, "id").unwrap_or_default();
        let repos = dashboard_of(ctx, id).await?;
        for w in repos
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|r| r["worktrees"].as_array().into_iter().flatten())
        {
            worktrees += 1;
            let st = &w["status"];
            dirty += usize::from(st["dirty"] == json!(true));
            unpushed += usize::from(st["unpushed"].as_u64().unwrap_or(0) > 0);
            missing += usize::from(st["exists"] == json!(false));
        }
        out.push(json!({ "ws": id, "name": str_field(s, "name"), "repos": repos }));
    }
    Ok(json!({
        "totals": { "workspaces": spaces.len(), "worktrees": worktrees, "dirty": dirty, "unpushed": unpushed, "missing": missing },
        "workspaces": out,
    }))
}
