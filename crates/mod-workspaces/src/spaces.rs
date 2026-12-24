//! Workspaces: create, list, switch and per-workspace settings overrides.

use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{R, fail, params, query, record, slug, str_field};

#[derive(Deserialize)]
struct Create {
    name: String,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct SetParams {
    ws: String,
    key: String,
    value: Value,
}

#[derive(Deserialize)]
struct GetParams {
    ws: String,
    #[serde(default)]
    key: Option<String>,
}

/// Fails unless the workspace exists; returns its name.
pub(crate) async fn require(ctx: &ModuleContext, ws: &str) -> R<String> {
    query(
        ctx,
        "SELECT name FROM workspace_spaces WHERE id = ?1",
        vec![json!(ws)],
    )
    .await?
    .first()
    .and_then(|r| str_field(r, "name").map(str::to_owned))
    .ok_or_else(|| fail(format!("no workspace `{ws}`")))
}

/// A workspace override, if set.
pub(crate) async fn override_of(ctx: &ModuleContext, ws: &str, key: &str) -> R<Option<Value>> {
    Ok(query(
        ctx,
        "SELECT value FROM workspace_settings WHERE ws = ?1 AND key = ?2",
        vec![json!(ws), json!(key)],
    )
    .await?
    .first()
    .and_then(|r| str_field(r, "value"))
    .and_then(|v| serde_json::from_str(v).ok()))
}

pub(crate) async fn create(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Create = params(p)?;
    let name = p.name.trim();
    if name.is_empty() {
        return Err(fail("workspace name is empty"));
    }
    let id = slug(p.id.as_deref().unwrap_or(name), 24);
    if id.is_empty() {
        return Err(fail("workspace name needs at least one letter or digit"));
    }
    if require(ctx, &id).await.is_ok() {
        return Err(fail(format!("workspace `{id}` already exists")));
    }
    record(
        ctx,
        "workspace.created",
        Some(&id),
        json!({ "id": id, "name": name }),
    )
    .await?;
    // The folder exists from the start, so the workspace can be opened before
    // its first repository.
    let root = crate::repos::worktree_root(ctx, &id).await?;
    std::fs::create_dir_all(&root)
        .map_err(|e| fail(format!("cannot create {}: {e}", root.display())))?;
    let active = query(ctx, "SELECT ws FROM workspace_active", vec![]).await?;
    if active.is_empty() {
        record(ctx, "workspace.switched", Some(&id), json!({ "id": id })).await?;
    }
    Ok(json!({ "id": id, "name": name, "root": root }))
}

pub(crate) async fn list(ctx: &ModuleContext) -> R<Value> {
    let rows = query(
        ctx,
        "SELECT s.id, s.name,
                (SELECT COUNT(*) FROM workspace_worktrees w WHERE w.ws = s.id) AS worktrees,
                (SELECT COUNT(DISTINCT repo) FROM workspace_worktrees w WHERE w.ws = s.id) AS repos,
                (SELECT COUNT(*) FROM workspace_active a WHERE a.ws = s.id) AS active
         FROM workspace_spaces s ORDER BY s.name",
        vec![],
    )
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for mut r in rows {
        let active = r.get("active").and_then(Value::as_i64) == Some(1);
        r["active"] = json!(active);
        let root =
            crate::repos::worktree_root(ctx, str_field(&r, "id").unwrap_or_default()).await?;
        r["root"] = json!(root);
        out.push(r);
    }
    Ok(Value::Array(out))
}

pub(crate) async fn switch(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Id = params(p)?;
    require(ctx, &p.id).await?;
    record(
        ctx,
        "workspace.switched",
        Some(&p.id),
        json!({ "id": p.id }),
    )
    .await?;
    Ok(json!({ "active": p.id }))
}

/// Takes a workspace that holds nothing off the list, and its empty folder.
pub(crate) async fn remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Id = params(p)?;
    let name = require(ctx, &p.id).await?;
    let held = query(
        ctx,
        "SELECT path FROM workspace_worktrees WHERE ws = ?1",
        vec![json!(p.id)],
    )
    .await?
    .len();
    if held > 0 {
        return Err(fail(format!(
            "`{name}` still holds {held} repositories; remove them first"
        )));
    }
    // Only an empty folder goes: what somebody put there stays on disk.
    let root = crate::repos::worktree_root(ctx, &p.id).await?;
    let _ = std::fs::remove_dir(&root);
    record(
        ctx,
        "workspace.removed",
        Some(&p.id),
        json!({ "id": p.id, "name": name }),
    )
    .await?;
    Ok(json!({ "removed": p.id, "left": root.exists().then_some(root) }))
}

pub(crate) async fn settings_set(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: SetParams = params(p)?;
    require(ctx, &p.ws).await?;
    if p.key.is_empty() {
        return Err(fail("setting key is empty"));
    }
    if ctx.setting_locked(&p.key) {
        return Err(fail(format!(
            "`{}` is locked by organisation policy",
            p.key
        )));
    }
    record(
        ctx,
        "workspace.setting.set",
        Some(&p.ws),
        json!({ "ws": p.ws, "key": p.key, "value": p.value }),
    )
    .await?;
    Ok(json!({ "ok": true }))
}

pub(crate) async fn settings_get(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GetParams = params(p)?;
    require(ctx, &p.ws).await?;
    if let Some(key) = p.key {
        let (value, source) = if ctx.setting_locked(&key) {
            (ctx.setting(&key), "policy")
        } else if let Some(v) = override_of(ctx, &p.ws, &key).await? {
            (Some(v), "workspace")
        } else {
            (ctx.setting(&key), "global")
        };
        return Ok(json!({ "key": key, "value": value, "source": source }));
    }
    let rows = query(
        ctx,
        "SELECT key, value FROM workspace_settings WHERE ws = ?1 ORDER BY key",
        vec![json!(p.ws)],
    )
    .await?;
    let mut overrides = serde_json::Map::new();
    for r in rows {
        if let (Some(k), Some(v)) = (str_field(&r, "key"), str_field(&r, "value")) {
            overrides.insert(k.to_owned(), serde_json::from_str(v).unwrap_or(Value::Null));
        }
    }
    Ok(json!({ "ws": p.ws, "overrides": overrides }))
}
