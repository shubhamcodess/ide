//! Built-in module for git (northstar §9.1, §9.2, Phase 4).
//!
//! It uses only the public plugin contract (rule M2). Every operation that
//! moves a ref, the stash or files is recorded as a `git.*` ledger event
//! with the SHAs before and after and what undo needs; index-only changes
//! (stage, unstage) are not recorded. Git runs on blocking threads, one
//! operation per worktree at a time.
//!
//! Safety rules: there is no plain `--force` anywhere (push uses
//! `--force-with-lease` against the SHA last seen); destructive operations
//! answer with what would be lost and run only with `confirm: true`; a
//! commit, merge, rebase, cherry-pick, revert or push made as the wrong
//! identity is blocked with a one-command fix.
//!
//! Commit messages follow the commit rules (org setting, repository file)
//! when any are set: `git.commit` checks the message first and an enforced
//! rule blocks it with a fix that drafts a compliant message.
//!
//! Commands take a `root` (any directory inside the worktree) and an
//! optional `ws`. A blocked operation answers `{ "blocked": ..., "fix":
//! { "command", "params" } }` instead of failing, so a client can offer the
//! fix as one action.

mod commit_rules;
mod diff;
mod history_ops;
mod identity;
mod ops;
mod projection;
mod read;
mod replay;
mod repo;
mod review;
mod shelf;
mod travel;
mod undo;
mod who;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use core_git::Git;
use mod_toolchains::trust;
use plugin_sdk::{Manifest, Module, ModuleContext, Peek, PluginError, Secret, async_trait};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub use projection::GitProjector;

use identity::{Identity, Rule};
use repo::Repo;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "git.status",
    "git.diff",
    "git.log",
    "git.show",
    "git.file",
    "git.blame",
    "git.history",
    "git.timeline",
    "git.web",
    "git.branches",
    "git.tags",
    "git.stashes",
    "git.submodules",
    "git.conflicts",
    "git.state",
    "git.ops",
    "git.stage",
    "git.unstage",
    "git.discard",
    "git.commit",
    "git.commit_rules",
    "git.commit_validate",
    "git.commit_template",
    "git.branch.create",
    "git.branch.switch",
    "git.reset",
    "git.checkout",
    "git.move_commits",
    "git.reflog",
    "git.patch",
    "git.containing",
    "git.worktrees",
    "git.worktree.add",
    "git.worktree.remove",
    "git.branch.rename",
    "git.branch.delete",
    "git.clone",
    "git.fetch",
    "git.fetch.pull",
    "git.remote.set",
    "git.review.open",
    "git.review.get",
    "git.review.viewed",
    "git.review.looked",
    "git.review.update",
    "git.review.settings",
    "git.review.copy",
    "git.review.remove",
    "git.pull",
    "git.push",
    "git.stash.push",
    "git.stash.apply",
    "git.stash.pop",
    "git.stash.drop",
    "git.kept",
    "git.shelve",
    "git.unshelve",
    "git.shelf.rename",
    "git.shelf.remove",
    "git.shelf.restore",
    "git.cherry_pick",
    "git.revert",
    "git.merge",
    "git.rebase",
    "git.continue",
    "git.abort",
    "git.skip",
    "git.resolve",
    "git.reopen",
    "git.rebase.preview",
    "git.rebase.split",
    "git.bisect.start",
    "git.bisect.mark",
    "git.bisect.stop",
    "git.tag.create",
    "git.tag.delete",
    "git.submodule.update",
    "git.undo",
    "git.identity.save",
    "git.identity.remove",
    "git.identity.list",
    "git.rule.save",
    "git.rule.remove",
    "git.rule.list",
    "git.identity.resolve",
    "git.identity.apply",
    "git.identity.check",
    "git.identity.rewrite",
];

/// The branch rules (northstar §9.5); only the protected names matter here.
const BRANCH_RULES: &str = "git.branch_rules";

/// Committing or pushing on a protected branch asks first.
async fn protected(ctx: &ModuleContext, p: &Value) -> R<Option<Value>> {
    if p.get("protected_ok") == Some(&Value::Bool(true)) {
        return Ok(None);
    }
    let rules = ctx.setting(BRANCH_RULES);
    let names: Vec<String> = rules
        .as_ref()
        .and_then(|r| r.get("protected"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    let named = p.get("branch").and_then(Value::as_str).map(str::to_owned);
    let repo = open(root_of(p)?).await?;
    let Some(branch) =
        blocking(move || named.map_or_else(|| repo.branch(), |b| Ok(Some(b)))).await?
    else {
        return Ok(None);
    };
    Ok(is_protected(&names, &branch)
        .then(|| json!({ "confirm_required": true, "protected": branch })))
}

fn is_protected(names: &[String], branch: &str) -> bool {
    names.iter().any(|n| match n.strip_suffix('*') {
        Some(start) => branch.starts_with(start),
        None => n == branch,
    })
}

pub(crate) type R<T> = Result<T, PluginError>;

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

pub(crate) fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

pub(crate) async fn blocking<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: FnOnce() -> R<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
}

/// What an operation did: the answer, and the events to record (each with
/// `before`, `after`, `summary` and, where possible, `undo`).
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub(crate) reply: Value,
    pub(crate) events: Vec<(&'static str, Value)>,
}

impl Outcome {
    pub(crate) fn reply(reply: Value) -> Self {
        Self {
            reply,
            events: Vec::new(),
        }
    }

    pub(crate) fn with(reply: Value, event: &'static str, data: Value) -> Self {
        Self {
            reply,
            events: vec![(event, data)],
        }
    }
}

/// Which identity check an operation needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Check {
    /// Reads, index changes, stash: no identity involved.
    None,
    /// Creates commits authored here.
    Commit,
    /// Sends commits to a remote.
    Push,
}

/// Where a worktree sits: its workspace, repository name and groups.
#[derive(Debug, Clone, Default)]
pub(crate) struct Place {
    pub(crate) ws: Option<String>,
    pub(crate) facts: identity::Facts,
    pub(crate) source: Option<String>,
}

/// The git module.
#[derive(Debug, Default)]
pub struct GitModule {
    locks: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
}

impl GitModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(GitProjector)])
    }

    fn lock(&self, root: &std::path::Path) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(map.entry(root.to_path_buf()).or_default())
    }
}

fn root_of(p: &Value) -> R<String> {
    p.get("root")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| fail("`root` is required"))
}

fn ws_of(p: &Value) -> Option<String> {
    p.get("ws").and_then(Value::as_str).map(str::to_owned)
}

pub(crate) async fn open(root: String) -> R<Repo> {
    blocking(move || Repo::open(&root, Git::new())).await
}

/// Workspace, repository name, service groups and catalog source of a
/// worktree. Reads the workspaces module's tables when they exist.
pub(crate) async fn place(ctx: &ModuleContext, repo: &Repo, ws: Option<String>) -> R<Place> {
    let r = repo.clone();
    let mut facts = blocking(move || identity::remote_facts(&r)).await?;
    let root = repo.root.to_string_lossy().into_owned();
    let mut place = Place {
        ws,
        ..Place::default()
    };
    if let Ok(rows) = ctx
        .query(
            "SELECT ws, repo FROM workspace_worktrees WHERE path = ?1 ORDER BY seq DESC LIMIT 1",
            vec![json!(root)],
        )
        .await
        && let Some(row) = rows.first()
    {
        if place.ws.is_none() {
            place.ws = row.get("ws").and_then(Value::as_str).map(str::to_owned);
        }
        if let Some(name) = row.get("repo").and_then(Value::as_str) {
            facts.repo = Some(name.to_owned());
            if facts.owner.is_none() {
                facts.owner = name.split_once('/').map(|(o, _)| o.to_owned());
            }
        }
    }
    if let Some(name) = facts.repo.clone() {
        if let Ok(rows) = ctx
            .query("SELECT name, repos FROM workspace_groups", Vec::new())
            .await
        {
            for row in rows {
                let repos: Value = row
                    .get("repos")
                    .and_then(Value::as_str)
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or(Value::Null);
                let member = repos.as_array().is_some_and(|a| {
                    a.iter().any(|i| {
                        i.get("repo")
                            .and_then(Value::as_str)
                            .is_some_and(|r| r.eq_ignore_ascii_case(&name))
                    })
                });
                if member && let Some(g) = row.get("name").and_then(Value::as_str) {
                    facts.groups.push(g.to_owned());
                }
            }
        }
        if let Ok(rows) = ctx
            .query(
                "SELECT source FROM workspace_stores WHERE repo = ?1",
                vec![json!(name)],
            )
            .await
        {
            place.source = rows
                .first()
                .and_then(|r| r.get("source"))
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
    }
    place.facts = facts;
    Ok(place)
}

pub(crate) async fn identities(ctx: &ModuleContext) -> R<Vec<Identity>> {
    let rows = ctx
        .query(
            "SELECT id, label, name, email, signing_format, signing_key, credential FROM git_identities ORDER BY id",
            Vec::new(),
        )
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| serde_json::from_value(r).ok())
        .collect())
}

pub(crate) async fn rules(ctx: &ModuleContext) -> R<Vec<Rule>> {
    let rows = ctx
        .query(
            "SELECT scope, value, identity FROM git_rules ORDER BY scope, value",
            Vec::new(),
        )
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| serde_json::from_value(r).ok())
        .collect())
}

/// The identity this worktree should use and why: an identity applied to
/// the worktree by hand wins, then the rules.
pub(crate) async fn expected(
    ctx: &ModuleContext,
    repo: &Repo,
    place: &Place,
) -> R<Option<(Identity, Rule)>> {
    let ids = identities(ctx).await?;
    let root = repo.root.to_string_lossy().into_owned();
    let applied = ctx
        .query(
            "SELECT identity FROM git_applied WHERE root = ?1",
            vec![json!(root)],
        )
        .await?;
    if let Some(id) = applied
        .first()
        .and_then(|r| r.get("identity"))
        .and_then(Value::as_str)
        && let Some(found) = ids.iter().find(|i| i.id == id)
    {
        return Ok(Some((
            found.clone(),
            Rule {
                scope: "worktree".into(),
                value: root,
                identity: id.to_owned(),
            },
        )));
    }
    let rules = rules(ctx).await?;
    let Some(rule) = identity::resolve(&rules, &place.facts) else {
        return Ok(None);
    };
    let found = ids
        .into_iter()
        .find(|i| i.id == rule.identity)
        .ok_or_else(|| {
            fail(format!(
                "rule {} `{}` names a missing identity",
                rule.scope, rule.value
            ))
        })?;
    Ok(Some((found, rule.clone())))
}

/// Checks the identity; `Err(answer)` when the operation must not run.
async fn guard(
    ctx: &ModuleContext,
    repo: &Repo,
    place: &Place,
) -> R<Result<Option<Identity>, Value>> {
    let want = expected(ctx, repo, place).await?;
    let r = repo.clone();
    let eff = blocking(move || identity::effective(&r)).await?;
    Ok(match want {
        Some((id, _)) if identity::matches(&eff, &id) => Ok(Some(id)),
        Some((id, rule)) => Err(identity::mismatch(&repo.root, &id, &rule, &eff)),
        None if eff.email.is_none() => Err(identity::missing(&repo.root)),
        None => Ok(None),
    })
}

/// Whether a stored credential belongs to the server of `url`. Those of the
/// catalog know their server; one the person tied to an identity by hand
/// (`git/…`) is theirs to place.
async fn fits(ctx: &ModuleContext, credential: &str, url: &str) -> bool {
    let Some(id) = credential.strip_prefix("catalog/") else {
        return true;
    };
    let rows = ctx
        .query(
            "SELECT api_base FROM catalog_sources WHERE id = ?1",
            vec![json!(id)],
        )
        .await
        .unwrap_or_default();
    let api = rows
        .first()
        .and_then(|r| r.get("api_base"))
        .and_then(Value::as_str)
        .and_then(|a| core_git::remote_parts(a).host);
    let api = api.map(|h| {
        if h == "api.github.com" {
            "github.com".to_owned()
        } else {
            h
        }
    });
    api.is_none() || api == core_git::remote_parts(url).host
}

/// A token, when the keychain gives it without asking: git's own ways are
/// used otherwise.
fn token_at(ctx: &ModuleContext, at: &str) -> R<Option<Secret>> {
    Ok(match ctx.peek_secret(at)? {
        Peek::Here(s) => Some(s),
        _ => None,
    })
}

/// Where the credential of an identity lies: the access module knows that of
/// a key it keeps.
async fn placed(ctx: &ModuleContext, credential: &str) -> String {
    let Some(id) = credential.strip_prefix("catalog/") else {
        return credential.to_owned();
    };
    ctx.invoke("access.for", json!({ "key": id }))
        .await
        .ok()
        .and_then(|a| a["secret"].as_str().map(str::to_owned))
        .unwrap_or_else(|| credential.to_owned())
}

/// Git with the right access for `url`: the identity's credential, else the
/// key that the access module chooses, else the token of the catalog source
/// the repository came from. The second value is what the access module said.
async fn git_with_access(
    ctx: &ModuleContext,
    id: Option<&Identity>,
    place: &Place,
    url: &str,
) -> R<(Git, Value)> {
    if let Some(c) = id.and_then(|i| i.credential.as_deref())
        && fits(ctx, c, url).await
        && let Some(token) = token_at(ctx, &placed(ctx, c).await)?
    {
        return Ok((Git::new().with_token(Some(token), url), Value::Null));
    }
    match ctx
        .invoke(
            "access.for",
            json!({ "url": url, "repo": place.facts.repo }),
        )
        .await
    {
        Ok(a) => {
            let token = match a.get("secret").and_then(Value::as_str) {
                Some(k) => token_at(ctx, k)?,
                None => None,
            };
            let ssh = a.get("ssh_path").and_then(Value::as_str).map(PathBuf::from);
            Ok((Git::new().with_token(token, url).with_ssh_key(ssh), a))
        }
        Err(PluginError::UnknownCommand(_)) => {
            let token = match &place.source {
                Some(s) => token_at(ctx, &format!("catalog/{s}"))?,
                None => None,
            };
            Ok((Git::new().with_token(token, url), Value::Null))
        }
        Err(e) => Err(e),
    }
}

/// The refusal with its repairs, when a failure was about access.
async fn refusal(
    ctx: &ModuleContext,
    place: &Place,
    url: &str,
    access: &Value,
    text: &str,
) -> Option<Value> {
    let said = ctx
        .invoke(
            "access.explain",
            json!({ "url": url, "repo": place.facts.repo, "text": text,
                    "key": access.pointer("/key/id") }),
        )
        .await
        .ok()?;
    said.get("blocked").is_some_and(|b| !b.is_null()).then(|| {
        let mut said = said;
        said["url"] = json!(url);
        said
    })
}

/// Records one event of an operation, adding the worktree and repository.
pub(crate) async fn record(
    ctx: &ModuleContext,
    repo: &Repo,
    place: &Place,
    event: &str,
    mut data: Value,
) -> R<u64> {
    if let Value::Object(map) = &mut data {
        map.insert("root".into(), json!(repo.root.to_string_lossy()));
        if let Some(r) = &place.facts.repo {
            map.entry("repo").or_insert(json!(r));
        }
    }
    ctx.record(event, place.ws.clone(), data).await
}

/// Opens, locks, checks identity and runs `f`, then records its events.
async fn run<F>(
    m: &GitModule,
    ctx: &ModuleContext,
    p: &Value,
    check: Check,
    network: bool,
    f: F,
) -> R<Value>
where
    F: FnOnce(&Repo, Option<&Identity>) -> R<Outcome> + Send + 'static,
{
    let repo = open(root_of(p)?).await?;
    let place = place(ctx, &repo, ws_of(p)).await?;
    let mut remote_url = String::new();
    if network {
        let r = repo.clone();
        let remote = p
            .get("remote")
            .and_then(Value::as_str)
            .unwrap_or("origin")
            .to_owned();
        let url = blocking(move || r.remote_url(&remote)).await?;
        if let Some(host) = url
            .as_deref()
            .map(core_git::remote_parts)
            .and_then(|x| x.host)
        {
            ctx.check_network(&host)?;
        }
        remote_url = url.unwrap_or_default();
    }
    // The app's own look at the server never makes the person wait: it only
    // writes what is known of the server, which Git guards itself.
    let lock = m.lock(&repo.root);
    let _held = if network && p.get("quiet") == Some(&json!(true)) {
        None
    } else {
        Some(lock.lock().await)
    };
    let id = match check {
        Check::None => expected(ctx, &repo, &place).await?.map(|(i, _)| i),
        Check::Commit | Check::Push => match guard(ctx, &repo, &place).await? {
            Ok(id) => id,
            Err(blocked) => return Ok(blocked),
        },
    };
    let (repo, access) = if network {
        let (git, access) = git_with_access(ctx, id.as_ref(), &place, &remote_url).await?;
        (repo.with_git(git), access)
    } else {
        (repo, Value::Null)
    };
    let r = repo.clone();
    let out = match blocking(move || f(&r, id.as_ref())).await {
        Ok(out) => out,
        Err(e) if network => {
            return match refusal(ctx, &place, &remote_url, &access, &e.to_string()).await {
                Some(said) => Ok(said),
                None => Err(e),
            };
        }
        Err(e) => return Err(e),
    };
    let mut reply = out.reply;
    // A key found by itself is said once.
    if access.get("fresh") == Some(&json!(true))
        && let Value::Object(map) = &mut reply
    {
        map.insert("access".into(), access["key"].clone());
    }
    let mut last = None;
    for (event, data) in out.events {
        last = Some(record(ctx, &repo, &place, event, data).await?);
    }
    if let (Some(seq), Value::Object(map)) = (last, &mut reply) {
        map.insert("seq".into(), json!(seq));
    }
    Ok(reply)
}

#[derive(Debug, serde::Deserialize)]
struct CloneParams {
    url: String,
    /// A folder that is not there yet.
    dest: PathBuf,
    #[serde(default)]
    branch: Option<String>,
    /// Only the newest commit.
    #[serde(default)]
    shallow: bool,
    /// Just this one, by its whole number, in place of a branch.
    #[serde(default)]
    commit: Option<String>,
}

/// Copies a repository from a server, with the access the person has to it.
async fn clone(ctx: &ModuleContext, q: CloneParams) -> R<Value> {
    let url = q.url.trim().to_owned();
    let branch = q.branch.filter(|b| !b.is_empty());
    let odd = |s: &str| s.starts_with('-') || s.contains(char::is_whitespace);
    // `ext::` and the like run programs.
    if url.is_empty() || odd(&url) || url.contains("::") || branch.as_deref().is_some_and(odd) {
        return Err(fail("this is not the address of a Git repository"));
    }
    let commit = q.commit.filter(|c| !c.is_empty());
    let whole = |c: &str| c.len() == 40 && c.chars().all(|c| c.is_ascii_hexdigit());
    if commit.as_deref().is_some_and(|c| !whole(c)) {
        return Err(fail("this is not the number of a commit"));
    }
    if q.dest.exists() {
        return Err(fail(format!("{} is there already", q.dest.display())));
    }
    if let Some(host) = core_git::remote_parts(&url).host {
        ctx.check_network(&host)?;
    }
    let (git, _) = git_with_access(ctx, None, &Place::default(), &url).await?;
    let dest = q.dest.clone();
    blocking(move || {
        let mut args = vec!["clone".to_owned(), "--no-tags".to_owned()];
        if q.shallow {
            args.extend(["--depth".to_owned(), "1".to_owned()]);
        }
        if commit.is_some() {
            args.push("--no-checkout".to_owned());
        } else if let Some(b) = branch {
            args.extend(["--branch".to_owned(), b]);
        }
        args.extend(["--".to_owned(), url, dest.to_string_lossy().into_owned()]);
        git.run(None, args).map_err(|e| fail(e.to_string()))?;
        if let Some(c) = commit {
            let run = |a: &[&str]| git.run(Some(&dest), a.iter().copied());
            let there = format!("{c}^{{commit}}");
            // Some servers give a commit by its number only with all the rest.
            if run(&["cat-file", "-e", &there]).is_err()
                && run(&["fetch", "--no-tags", "--depth", "1", "origin", &c]).is_err()
            {
                run(&["fetch", "--no-tags", "--unshallow", "origin"])
                    .map_err(|e| fail(e.to_string()))?;
            }
            run(&["checkout", "--quiet", "--detach", &c]).map_err(|e| fail(e.to_string()))?;
        }
        Ok(())
    })
    .await?;
    Ok(json!({ "root": q.dest }))
}

/// Runs a read-only view.
async fn view<F>(p: &Value, f: F) -> R<Value>
where
    F: FnOnce(&Repo) -> R<Value> + Send + 'static,
{
    let repo = open(root_of(p)?).await?;
    blocking(move || f(&repo)).await
}

#[async_trait]
impl Module for GitModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.git".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(7),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["panel:git", "command:git.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(&["*"]),
                secrets: strings(&["catalog/*", "git/*", "gh/*"]),
                fs: strings(&["repos:write", "worktrees:write"]),
                process: true,
                commands: strings(&["access.for", "access.explain"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["git.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        ctx.check_process()?;
        match command {
            "git.status" => view(&p, read::status).await,
            "git.diff" => ops::diff(p).await,
            "git.log" => ops::log(p).await,
            "git.show" => {
                let rev = p
                    .get("rev")
                    .and_then(Value::as_str)
                    .unwrap_or("HEAD")
                    .to_owned();
                let files = p.get("files") != Some(&Value::Bool(false));
                let ctxl = files.then(|| context_lines(&p));
                view(&p, move |r| read::show(r, &rev, ctxl)).await
            }
            "git.file" => {
                let rev = p
                    .get("rev")
                    .and_then(Value::as_str)
                    .unwrap_or("HEAD")
                    .to_owned();
                let path = p
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| fail("`path` is required"))?
                    .to_owned();
                let dir = PathBuf::from(root_of(&p)?);
                view(&p, move |r| read::file_at(r, &dir, &rev, &path)).await
            }
            "git.blame" => {
                let path = p
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| fail("`path` is required"))?
                    .to_owned();
                let rev = p.get("rev").and_then(Value::as_str).map(str::to_owned);
                view(&p, move |r| read::blame(r, &path, rev.as_deref())).await
            }
            "git.history" => {
                let q: who::HistoryQuery = params(p.clone())?;
                view(&p, move |r| who::history(r, &q)).await
            }
            "git.timeline" => {
                let q: who::TimelineQuery = params(p.clone())?;
                view(&p, move |r| who::timeline(r, &q)).await
            }
            "git.web" => view(&p, who::web).await,
            "git.branches" => view(&p, read::branches).await,
            "git.tags" => view(&p, read::tags).await,
            "git.stashes" => view(&p, read::stashes).await,
            "git.kept" => view(&p, shelf::list).await,
            "git.submodules" => view(&p, read::submodules).await,
            "git.conflicts" => view(&p, read::conflicts).await,
            "git.state" => view(&p, read::state).await,
            "git.rebase.preview" => {
                let q = p.clone();
                view(&p, move |r| replay::preview(r, q)).await
            }
            "git.reflog" => view(&p, travel::reflog).await,
            "git.worktrees" => view(&p, travel::worktrees).await,
            "git.containing" => {
                let rev = p
                    .get("rev")
                    .and_then(Value::as_str)
                    .ok_or_else(|| fail("`rev` is required"))?
                    .to_owned();
                view(&p, move |r| read::containing(r, &rev)).await
            }
            "git.patch" => {
                let rev = p
                    .get("rev")
                    .and_then(Value::as_str)
                    .ok_or_else(|| fail("`rev` is required"))?
                    .to_owned();
                view(&p, move |r| travel::patch(r, &rev)).await
            }
            "git.ops" => undo::list(ctx, p).await,
            "git.stage" | "git.unstage" | "git.discard" => {
                let check = Check::None;
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, check, false, move |r, _| {
                    ops::index(r, &cmd, q)
                })
                .await
            }
            "git.commit" => {
                if let Some(ask) = protected(ctx, &p).await? {
                    return Ok(ask);
                }
                let mut warnings = Vec::new();
                if let Some(message) = p.get("message").and_then(Value::as_str) {
                    let (loaded, facts) = rule_facts(ctx, &p).await?;
                    let found = commit_rules::validate(&loaded.rules, message, &facts)?;
                    if commit_rules::blocks(&loaded.rules, &found) {
                        let root = PathBuf::from(root_of(&p)?);
                        return Ok(commit_rules::blocked(&root, &found, None));
                    }
                    warnings = found;
                }
                let q = p.clone();
                let mut reply = run(self, ctx, &p, Check::Commit, false, move |r, _| {
                    ops::commit(r, q)
                })
                .await?;
                if !warnings.is_empty()
                    && let Value::Object(map) = &mut reply
                {
                    map.insert("rule_warnings".into(), json!(warnings));
                }
                Ok(reply)
            }
            "git.commit_rules" => {
                let (loaded, _) = rule_facts(ctx, &p).await?;
                Ok(json!({
                    "rules": loaded.rules,
                    "sources": loaded.sources,
                    "ignored": loaded.ignored,
                    "locked": ctx.setting_locked(commit_rules::SETTING),
                    "tokens": commit_rules::TOKENS,
                }))
            }
            "git.commit_validate" => {
                let message = p
                    .get("message")
                    .and_then(Value::as_str)
                    .ok_or_else(|| fail("`message` is required"))?
                    .to_owned();
                let (loaded, facts) = rule_facts(ctx, &p).await?;
                let found = commit_rules::validate(&loaded.rules, &message, &facts)?;
                Ok(json!({
                    "ok": !commit_rules::blocks(&loaded.rules, &found),
                    "problems": found,
                    "active": loaded.rules.active,
                }))
            }
            "git.commit_template" => {
                let (loaded, facts) = rule_facts(ctx, &p).await?;
                let d = commit_rules::draft(&loaded.rules, &facts)?;
                let found = commit_rules::validate(&loaded.rules, &d.message, &facts)?;
                Ok(json!({
                    "message": d.message,
                    "title": d.title,
                    "body": d.body,
                    "trailers": d.trailers,
                    "problems": found,
                    "staged": facts.changes,
                    "sources": loaded.sources,
                }))
            }
            "git.branch.create" | "git.branch.switch" | "git.branch.rename"
            | "git.branch.delete" => {
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    ops::branch(r, &cmd, q)
                })
                .await
            }
            "git.reset" | "git.checkout" | "git.worktree.add" | "git.worktree.remove" => {
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    match cmd.as_str() {
                        "git.reset" => travel::reset(r, q),
                        "git.checkout" => travel::checkout(r, q),
                        "git.worktree.add" => travel::worktree_add(r, q),
                        _ => travel::worktree_remove(r, q),
                    }
                })
                .await
            }
            "git.review.get" => view(&p, review::get).await,
            "git.review.settings" => {
                let q = p.clone();
                view(&p, move |r| review::settings(r, q)).await
            }
            "git.review.open" | "git.review.viewed" | "git.review.looked" | "git.review.update"
            | "git.review.copy" | "git.review.remove" => {
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    match cmd.as_str() {
                        "git.review.open" => review::open(r, q),
                        "git.review.viewed" => review::viewed(r, q),
                        "git.review.looked" => review::looked(r),
                        "git.review.update" => review::update(r),
                        "git.review.copy" => review::copy(r, q),
                        _ => review::remove(r),
                    }
                })
                .await
            }
            "git.move_commits" => {
                let q = p.clone();
                run(self, ctx, &p, Check::Commit, false, move |r, _| {
                    travel::move_commits(r, q)
                })
                .await
            }
            "git.remote.set" => {
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    ops::remote_set(r, q)
                })
                .await
            }
            "git.clone" => clone(ctx, params(p)?).await,
            "git.fetch" => {
                let q = p.clone();
                if p.get("quiet") == Some(&json!(true)) {
                    let root = root_of(&p)?;
                    let known =
                        trust::trusted(ctx.setting("trust.folders").as_ref(), root.as_ref());
                    let repo = open(root).await?;
                    if !known && blocking(move || ops::names_programs(&repo)).await? {
                        return Err(fail(
                            "the settings of this folder name programs of their own: trust it first",
                        ));
                    }
                }
                run(self, ctx, &p, Check::None, true, move |r, _| {
                    ops::fetch(r, q)
                })
                .await
            }
            "git.fetch.pull" => {
                let q = p.clone();
                run(self, ctx, &p, Check::None, true, move |r, _| {
                    ops::fetch_pull(r, q)
                })
                .await
            }
            "git.pull" => {
                let q = p.clone();
                run(self, ctx, &p, Check::Commit, true, move |r, _| {
                    ops::pull(r, q)
                })
                .await
            }
            "git.push" => {
                if p.get("tag").is_none()
                    && let Some(ask) = protected(ctx, &p).await?
                {
                    return Ok(ask);
                }
                let q = p.clone();
                let ids = identities(ctx).await?;
                run(self, ctx, &p, Check::Push, true, move |r, id| {
                    let own = identity::own_emails(r, &ids)?;
                    ops::push(r, id, &own, q)
                })
                .await
            }
            "git.stash.push" | "git.stash.apply" | "git.stash.pop" | "git.stash.drop" => {
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    ops::stash(r, &cmd, q)
                })
                .await
            }
            "git.shelve" | "git.unshelve" | "git.shelf.rename" | "git.shelf.remove"
            | "git.shelf.restore" => {
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    shelf::run(r, &cmd, q)
                })
                .await
            }
            "git.cherry_pick" | "git.revert" | "git.merge" | "git.rebase" => {
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, Check::Commit, false, move |r, _| {
                    history_ops::start(r, &cmd, q)
                })
                .await
            }
            "git.continue" | "git.skip" => {
                let cmd = command.to_owned();
                run(self, ctx, &p, Check::Commit, false, move |r, _| {
                    history_ops::proceed(r, &cmd)
                })
                .await
            }
            "git.abort" => {
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    history_ops::abort(r, q)
                })
                .await
            }
            "git.resolve" => {
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    history_ops::resolve(r, q)
                })
                .await
            }
            "git.reopen" => {
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    replay::reopen(r, q)
                })
                .await
            }
            "git.rebase.split" => {
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    replay::split(r)
                })
                .await
            }
            "git.bisect.start" | "git.bisect.mark" | "git.bisect.stop" => {
                let cmd = command.to_owned();
                let q = p.clone();
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    replay::bisect(r, &cmd, q)
                })
                .await
            }
            "git.tag.create" | "git.tag.delete" => {
                let cmd = command.to_owned();
                let check = if command == "git.tag.create"
                    && p.get("message").and_then(Value::as_str).is_some()
                {
                    Check::Commit
                } else {
                    Check::None
                };
                let q = p.clone();
                run(self, ctx, &p, check, false, move |r, _| {
                    ops::tag(r, &cmd, q)
                })
                .await
            }
            "git.submodule.update" => {
                let q = p.clone();
                // No token: submodules may live on other hosts.
                run(self, ctx, &p, Check::None, false, move |r, _| {
                    ops::submodule_update(r, q)
                })
                .await
            }
            "git.undo" => undo::undo(self, ctx, p).await,
            "git.identity.save" => ops::identity_save(ctx, p).await,
            "git.identity.remove" => ops::identity_remove(ctx, p).await,
            "git.identity.list" => Ok(json!({ "identities": identities(ctx).await? })),
            "git.rule.save" => ops::rule_save(ctx, p).await,
            "git.rule.remove" => ops::rule_remove(ctx, p).await,
            "git.rule.list" => Ok(json!({ "rules": rules(ctx).await? })),
            "git.identity.resolve" | "git.identity.check" => {
                ops::identity_check(ctx, p, command == "git.identity.check").await
            }
            "git.identity.apply" => ops::identity_apply(self, ctx, p).await,
            "git.identity.rewrite" => {
                let q = p.clone();
                let ids = identities(ctx).await?;
                run(self, ctx, &p, Check::Commit, false, move |r, id| {
                    let own = identity::own_emails(r, &ids)?;
                    ops::rewrite_authors(r, id, &own, q)
                })
                .await
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct RuleParams {
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    ticket_title: Option<String>,
    #[serde(default)]
    bullets: Option<Vec<String>>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    date: Option<String>,
}

/// The rules for a worktree and the facts a template or check needs: the
/// branch, what is staged and the identity commits are made under.
async fn rule_facts(
    ctx: &ModuleContext,
    p: &Value,
) -> R<(commit_rules::Loaded, commit_rules::Facts)> {
    let q: RuleParams = serde_json::from_value(p.clone()).unwrap_or_default();
    let repo = open(root_of(p)?).await?;
    let setting = ctx.setting(commit_rules::SETTING);
    let locked = ctx.setting_locked(commit_rules::SETTING);
    blocking(move || {
        let loaded = commit_rules::load(&repo.root, setting, locked)?;
        let eff = identity::effective(&repo)?;
        let facts = commit_rules::Facts {
            branch: repo.branch()?,
            summary: q.summary,
            ticket_title: q.ticket_title,
            bullets: q.bullets,
            changes: commit_rules::staged(&repo)?,
            author: eff.name,
            email: eff.email,
            date: q.date.unwrap_or_else(today),
            agent: q.agent,
        };
        Ok((loaded, facts))
    })
    .await
}

/// Today's date (UTC), `YYYY-MM-DD`.
fn today() -> String {
    let d = time::OffsetDateTime::now_utc().date();
    format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}

pub(crate) fn context_lines(p: &Value) -> u32 {
    p.get("context")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(3)
        .min(1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = GitModule::new().manifest();
        assert_eq!(m.id, "dev.core.git");
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
    }
}
