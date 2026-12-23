//! Catalog: GitHub / GitHub Enterprise sources, sync, filtering, pins, tags.
//! Repository metadata is a disposable cache; only sources (without
//! tokens), pins and tags go to the ledger.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError};

use catalog_github::{CatalogRepo, Filter, GITHUB_COM_API, GitHubSource, cache_file};
use plugin_sdk::{ModuleContext, Peek, Secret};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{R, WorkspacesModule, data_dir, fail, params, query, record, slug, str_field};

#[derive(Deserialize)]
struct SourceAdd {
    id: String,
    #[serde(default)]
    api_base: Option<String>,
    #[serde(default)]
    token: Option<String>,
}

#[derive(Deserialize)]
struct Source {
    #[serde(default)]
    source: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListParams {
    #[serde(flatten)]
    filter: Filter,
    source: Option<String>,
    pinned: Option<bool>,
    tag: Option<String>,
    offset: usize,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct Mark {
    repo: String,
    #[serde(default)]
    tag: Option<String>,
}

async fn sources(ctx: &ModuleContext) -> R<Vec<(String, String)>> {
    Ok(query(
        ctx,
        "SELECT id, api_base FROM catalog_sources ORDER BY id",
        vec![],
    )
    .await?
    .iter()
    .filter_map(|r| {
        Some((
            str_field(r, "id")?.to_owned(),
            str_field(r, "api_base")?.to_owned(),
        ))
    })
    .collect())
}

fn host_of(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', '?']).next().unwrap_or(rest)
}

pub(crate) async fn source_add(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: SourceAdd = params(p)?;
    let id = slug(&p.id, 32);
    if id.is_empty() {
        return Err(fail("source id is empty"));
    }
    let api_base = p.api_base.unwrap_or_else(|| GITHUB_COM_API.to_owned());
    if !(api_base.starts_with("https://")
        || api_base.starts_with("http://127.0.0.1")
        || api_base.starts_with("http://localhost"))
    {
        return Err(fail("api_base must use https"));
    }
    if let Some(token) = p.token.filter(|t| !t.is_empty()) {
        ctx.set_secret(&format!("catalog/{id}"), Secret::new(token))?;
    }
    record(
        ctx,
        "catalog.source.added",
        None,
        json!({ "id": id, "api_base": api_base }),
    )
    .await?;
    Ok(json!({ "id": id, "api_base": api_base }))
}

/// Forgets a source with its token; clones made from it stay.
pub(crate) async fn source_remove(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: SourceAdd = params(p)?;
    if !sources(ctx).await?.iter().any(|(id, _)| *id == p.id) {
        return Err(fail(format!("no source `{}`", p.id)));
    }
    ctx.delete_secret(&format!("catalog/{}", p.id))?;
    m.catalog
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&p.id);
    record(ctx, "catalog.source.removed", None, json!({ "id": p.id })).await?;
    Ok(json!({ "removed": p.id }))
}

/// Where the token of a source lies; `None` when its keychain is locked. The
/// access module knows, and renews an App's key, which lasts an hour, first.
async fn token_of(ctx: &ModuleContext, id: &str) -> R<Option<String>> {
    match ctx.invoke("access.for", json!({ "key": id })).await {
        Ok(a) if a["tried"][0]["why"] == "locked" => Ok(None),
        Ok(a) => Ok(Some(
            str_field(&a, "secret").map_or_else(|| format!("catalog/{id}"), str::to_owned),
        )),
        Err(plugin_sdk::PluginError::UnknownCommand(_)) => Ok(Some(format!("catalog/{id}"))),
        Err(e) => Err(e),
    }
}

/// The configured sources, and whether the GitHub CLI could provide a sign-in.
pub(crate) async fn source_list(m: &WorkspacesModule, ctx: &ModuleContext) -> R<Value> {
    let mut out = Vec::new();
    for (id, base) in sources(ctx).await? {
        let repos = m.catalog_of(ctx, &id, &base).map_or(0, |c| c.len());
        let signed_in = match token_of(ctx, &id).await? {
            Some(at) => ctx.peek_secret(&at)? != Peek::Absent,
            None => true,
        };
        out.push(json!({ "id": id, "api_base": base, "signed_in": signed_in, "repos": repos }));
    }
    Ok(json!({ "sources": out, "cli": crate::local::gh().is_some() }))
}

impl WorkspacesModule {
    /// Catalog repositories of a source: memory, then the disk cache.
    pub(crate) fn catalog_of(
        &self,
        ctx: &ModuleContext,
        id: &str,
        api_base: &str,
    ) -> R<Arc<Vec<CatalogRepo>>> {
        if let Some(c) = self
            .catalog
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
        {
            return Ok(Arc::clone(c));
        }
        let cached = Arc::new(
            GitHubSource::new(api_base, cache_file(&data_dir(ctx, "cache")?, id)).cached(),
        );
        self.catalog
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned(), Arc::clone(&cached));
        Ok(cached)
    }

    /// Finds a repository by `owner/name` in any source.
    pub(crate) async fn find_repo(
        &self,
        ctx: &ModuleContext,
        full_name: &str,
    ) -> R<Option<(String, CatalogRepo)>> {
        for (id, base) in sources(ctx).await? {
            if let Some(r) = self
                .catalog_of(ctx, &id, &base)?
                .iter()
                .find(|r| r.full_name.eq_ignore_ascii_case(full_name))
            {
                return Ok(Some((id, r.clone())));
            }
        }
        Ok(None)
    }
}

pub(crate) async fn sync(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Source = params(p)?;
    let all = sources(ctx).await?;
    let targets: Vec<_> = all
        .into_iter()
        .filter(|(id, _)| p.source.as_ref().is_none_or(|s| s == id))
        .collect();
    if targets.is_empty() {
        return Err(fail(
            "no catalog source configured; add one with catalog.source.add",
        ));
    }
    let mut reports = Vec::new();
    for (id, base) in targets {
        ctx.check_network(host_of(&base))?;
        let found = match token_of(ctx, &id).await? {
            Some(at) => ctx.peek_secret(&at)?,
            None => Peek::Locked,
        };
        let token = match found {
            Peek::Here(t) => t,
            Peek::Absent => return Err(fail(format!("no token stored for source `{id}`"))),
            Peek::Locked => {
                return Err(fail(format!(
                    "the keychain keeps `{id}` locked; unlock it in Settings, Accounts"
                )));
            }
        };
        let source = GitHubSource::new(&base, cache_file(&data_dir(ctx, "cache")?, &id));
        let (repos, report) = tokio::task::spawn_blocking(move || source.sync(&token))
            .await
            .map_err(|e| fail(e.to_string()))?
            .map_err(|e| fail(e.to_string()))?;
        m.catalog
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), Arc::new(repos));
        record(
            ctx,
            "catalog.synced",
            None,
            json!({ "source": id, "repos": report.repos, "pages": report.pages, "not_modified": report.not_modified }),
        )
        .await?;
        reports.push(json!({ "source": id, "report": report }));
    }
    Ok(Value::Array(reports))
}

pub(crate) async fn list(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ListParams = params(p)?;
    let pins: HashSet<String> = query(ctx, "SELECT repo FROM catalog_pins", vec![])
        .await?
        .iter()
        .filter_map(|r| str_field(r, "repo").map(str::to_owned))
        .collect();
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    for r in query(
        ctx,
        "SELECT repo, tag FROM catalog_tags ORDER BY tag",
        vec![],
    )
    .await?
    {
        if let (Some(repo), Some(tag)) = (str_field(&r, "repo"), str_field(&r, "tag")) {
            tags.entry(repo.to_owned())
                .or_default()
                .push(tag.to_owned());
        }
    }
    let cloned: HashSet<String> = query(ctx, "SELECT repo FROM workspace_stores", vec![])
        .await?
        .iter()
        .filter_map(|r| str_field(r, "repo").map(str::to_owned))
        .collect();

    let mut hits: Vec<(bool, &CatalogRepo, &str)> = Vec::new();
    let catalogs: Vec<(String, Arc<Vec<CatalogRepo>>)> = sources(ctx)
        .await?
        .into_iter()
        .filter(|(id, _)| p.source.as_ref().is_none_or(|s| s == id))
        .map(|(id, base)| m.catalog_of(ctx, &id, &base).map(|c| (id, c)))
        .collect::<R<_>>()?;
    for (id, repos) in &catalogs {
        for r in repos.iter() {
            let pinned = pins.contains(&r.full_name);
            if !p.filter.matches(r)
                || p.pinned.is_some_and(|want| want != pinned)
                || p.tag
                    .as_ref()
                    .is_some_and(|t| !tags.get(&r.full_name).is_some_and(|ts| ts.contains(t)))
            {
                continue;
            }
            hits.push((pinned, r, id));
        }
    }
    hits.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.full_name.cmp(&b.1.full_name))
    });
    let total = hits.len();
    let limit = p.limit.unwrap_or(500).min(5000);
    let repos: Vec<Value> = hits
        .into_iter()
        .skip(p.offset)
        .take(limit)
        .map(|(pinned, r, source)| {
            let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
            v["pinned"] = json!(pinned);
            v["tags"] = json!(tags.get(&r.full_name).cloned().unwrap_or_default());
            v["source"] = json!(source);
            v["cloned"] = json!(cloned.contains(&r.full_name));
            v
        })
        .collect();
    Ok(json!({ "total": total, "repos": repos }))
}

pub(crate) async fn mark(ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
    let p: Mark = params(p)?;
    let (event, data) = match command {
        "catalog.pin" => ("catalog.repo.pinned", json!({ "repo": p.repo })),
        "catalog.unpin" => ("catalog.repo.unpinned", json!({ "repo": p.repo })),
        _ => {
            let tag = p
                .tag
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| fail("tag is required"))?;
            let event = if command == "catalog.tag" {
                "catalog.repo.tagged"
            } else {
                "catalog.repo.untagged"
            };
            (event, json!({ "repo": p.repo, "tag": tag.trim() }))
        }
    };
    record(ctx, event, None, data).await?;
    Ok(json!({ "ok": true }))
}
