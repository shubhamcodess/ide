//! Which key a repository uses, what it may do there, and what to do when the
//! server says no.

use core_git::{RemoteParts, remote_parts, token_origin};
use host_github::{HostError, may_refresh, now};
use plugin_sdk::{ModuleContext, Peek};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::explain::{self, Scene, Why};
use crate::{
    AccessModule, Key, R, Rights, all_keys, blocking, fail, held, keys, look, one_key, params, ssh,
};

/// Rights are asked again after this many seconds.
const RIGHTS_FOR: u64 = 600;

#[derive(Deserialize)]
struct Bind {
    /// `repo`, `group`, `owner` or `server`.
    scope: String,
    server: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    key: Option<String>,
    /// For taking a rule back: `https` or `ssh`.
    #[serde(default)]
    way: Option<String>,
}

impl Bind {
    fn checked(mut self) -> R<Self> {
        self.value = self.value.trim().to_ascii_lowercase();
        self.server = self.server.trim().to_ascii_lowercase();
        let fits = match self.scope.as_str() {
            "repo" => self.value.contains('/'),
            "group" | "owner" => !self.value.is_empty(),
            "server" => self.value.is_empty(),
            _ => false,
        };
        if fits {
            Ok(self)
        } else {
            Err(fail(
                "a rule is for a repository, a group, an owner or a server",
            ))
        }
    }
}

pub(crate) async fn bind(ctx: &ModuleContext, p: Value) -> R<Value> {
    let b: Bind = params::<Bind>(p)?.checked()?;
    let k = one_key(ctx, b.key.as_deref().unwrap_or_default()).await?;
    if k.server != b.server {
        return Err(fail(format!(
            "{} is a key of {}, not of {}",
            k.name, k.server, b.server
        )));
    }
    record(ctx, &b.scope, &b.value, &k, "you").await?;
    Ok(json!({ "bound": k.id }))
}

fn way(ssh: bool) -> &'static str {
    if ssh { "ssh" } else { "https" }
}

async fn record(ctx: &ModuleContext, scope: &str, value: &str, k: &Key, by: &str) -> R<()> {
    ctx.record(
        "access.bound",
        None,
        json!({ "scope": scope, "server": k.server, "value": value.to_ascii_lowercase(),
                "way": way(k.ssh()), "key": k.id, "by": by }),
    )
    .await
    .map(|_| ())
}

pub(crate) async fn unbind(ctx: &ModuleContext, p: Value) -> R<Value> {
    let b: Bind = params::<Bind>(p)?.checked()?;
    let way = b.way.as_deref().unwrap_or("https");
    ctx.record(
        "access.unbound",
        None,
        json!({ "scope": b.scope, "server": b.server, "value": b.value, "way": way }),
    )
    .await?;
    Ok(json!({ "unbound": true }))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Where {
    /// Remote address.
    url: String,
    /// A folder of the repository, in place of the address.
    root: Option<String>,
    /// `owner/name`, when the address does not say it.
    repo: Option<String>,
    /// A key to look with, instead of the one that is set.
    key: Option<String>,
    /// Asked by the program itself, not by a click.
    quiet: bool,
    /// Ask GitHub again even if the last answer is fresh.
    again: bool,
    /// What git said.
    text: String,
    /// It was typed in a terminal, where git has its own sign-in unless keys
    /// are lent to it.
    typed: bool,
}

impl Where {
    /// Reads the parameters; a folder is looked up for its `origin`.
    async fn of(ctx: &ModuleContext, p: Value) -> R<Self> {
        let mut w: Self = params(p)?;
        if w.url.is_empty()
            && let Some(root) = w.root.clone()
        {
            ctx.check_process()?;
            w.url = blocking(move || {
                core_git::Git::new()
                    .run(
                        Some(std::path::Path::new(&root)),
                        ["config", "--get", "remote.origin.url"],
                    )
                    .unwrap_or_default()
            })
            .await?
            .trim()
            .to_owned();
        }
        Ok(w)
    }
}

/// The chosen key and why.
struct Choice {
    key: Option<Key>,
    by: &'static str,
    fitting: Vec<Key>,
    /// Set just now, so it is said once.
    fresh: bool,
    /// Keys that were asked and turned down, with the reason.
    tried: Vec<Value>,
    /// The organisation that the repository's owner belongs to.
    org: Option<String>,
    /// The keys to look with, the likeliest first.
    order: Vec<Key>,
}

/// Why a server turned a key down, for the screen.
fn miss(k: &Key, e: &HostError) -> Value {
    let (why, url) = match e {
        HostError::Offline { .. } | HostError::Decode { .. } => ("offline", None),
        HostError::Wait { .. } => ("wait", None),
        HostError::Locked { .. } => ("locked", None),
        HostError::Refused { status: 401, .. } => ("expired", None),
        HostError::Refused { sso: Some(u), .. } => ("sso", Some(u.clone())),
        HostError::Refused { message, .. } if message.to_ascii_lowercase().contains("saml") => {
            ("sso", None)
        }
        HostError::Refused { status: 404, .. } => ("unseen", None),
        HostError::Refused { .. } => ("right", None),
    };
    json!({ "key": brief(k), "why": why, "url": url, "said": e.to_string() })
}

async fn groups_of(ctx: &ModuleContext, repo: &str) -> Vec<String> {
    ctx.query(
        "SELECT name, repos FROM workspace_groups ORDER BY name",
        Vec::new(),
    )
    .await
    .unwrap_or_default()
    .iter()
    .filter(|r| {
        r["repos"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| v.as_array().cloned())
            .is_some_and(|a| {
                a.iter().any(|i| {
                    i["repo"]
                        .as_str()
                        .is_some_and(|x| x.eq_ignore_ascii_case(repo))
                })
            })
    })
    .filter_map(|r| Some(r["name"].as_str()?.to_ascii_lowercase()))
    .collect()
}

async fn choose(
    m: &AccessModule,
    ctx: &ModuleContext,
    w: &Where,
    at: &RemoteParts,
    look: bool,
) -> R<Choice> {
    let ssh = token_origin(&w.url).is_none();
    let server = at.host.clone().unwrap_or_default();
    let fitting: Vec<Key> = all_keys(ctx)
        .await?
        .into_iter()
        .filter(|k| k.server == server && k.ssh() == ssh)
        .collect();
    let mut out = Choice {
        key: None,
        by: "none",
        fitting,
        fresh: false,
        tried: Vec::new(),
        org: None,
        order: Vec::new(),
    };
    // Plain HTTP to another computer gets no key at all.
    if out.fitting.is_empty() || w.url.starts_with("http://") && ssh {
        out.fitting.clear();
        return Ok(out);
    }
    let repo = at
        .full()
        .or_else(|| w.repo.clone())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let owner = repo.split('/').next().unwrap_or_default().to_owned();
    let groups = groups_of(ctx, w.repo.as_deref().unwrap_or(&repo)).await;
    let binds = ctx
        .query(
            "SELECT scope, value, key, by FROM access_bindings WHERE server = ?1 AND way = ?2",
            vec![json!(server), json!(way(ssh))],
        )
        .await?;
    // An organisation's repositories are opened with its own accounts, when it
    // has one for that server.
    let place = format!("{server}/{owner}");
    out.org = keys::orgs(ctx).await?.iter().find_map(|o| {
        let has = o["owners"].as_array()?.iter().any(|x| *x == *place);
        has.then(|| o["id"].as_str().map(str::to_owned))?
    });
    out.order.clone_from(&out.fitting);
    if out.fitting.iter().any(|k| out.org.as_ref() == Some(&k.org)) {
        out.order.retain(|k| out.org.as_ref() == Some(&k.org));
    }
    let own = out.order.len() < out.fitting.len();
    let ruled = |scope: &str, value: &str| {
        let b = binds
            .iter()
            .find(|b| b["scope"] == scope && b["value"] == value)?;
        // What was found by looking gives way to what the person says.
        let among = if b["by"] == "found" {
            &out.order
        } else {
            &out.fitting
        };
        among.iter().find(|k| b["key"] == k.id).cloned()
    };
    let rule = ruled("repo", &repo)
        .map(|k| (k, "repo"))
        .or_else(|| {
            groups
                .iter()
                .find_map(|g| ruled("group", g))
                .map(|k| (k, "group"))
        })
        .or_else(|| ruled("owner", &owner).map(|k| (k, "owner")))
        .or_else(|| match &out.order[..] {
            [k] if out.org.as_ref() == Some(&k.org) => Some((k.clone(), "org")),
            _ => None,
        })
        .or_else(|| ruled("server", "").filter(|_| !own).map(|k| (k, "server")));
    if let Some((k, by)) = rule {
        out.key = Some(k);
        out.by = by;
        return Ok(out);
    }
    // The key it was cloned with.
    let source = ctx
        .query(
            "SELECT source FROM workspace_stores WHERE repo = ?1 COLLATE NOCASE",
            vec![json!(w.repo.as_deref().unwrap_or(&repo))],
        )
        .await
        .unwrap_or_default();
    if let Some(k) = source
        .first()
        .and_then(|r| out.order.iter().find(|k| r["source"] == k.id))
    {
        out.key = Some(k.clone());
        out.by = "clone";
        return Ok(out);
    }
    // The likeliest first: the account that owns it.
    out.order.sort_by_key(|k| {
        !k.login
            .as_deref()
            .is_some_and(|l| l.eq_ignore_ascii_case(&owner))
    });
    // ssh finds its key by itself, and asking a server with each is slow.
    if ssh || !look || repo.is_empty() {
        return Ok(out);
    }
    for k in out.order.clone() {
        match rights(m, ctx, &k, &repo, false).await? {
            Ok(_) => {
                record(ctx, "repo", &repo, &k, "found").await?;
                out.key = Some(k);
                out.by = "found";
                out.fresh = true;
                return Ok(out);
            }
            Err(e) => out.tried.push(miss(&k, &e)),
        }
    }
    Ok(out)
}

/// What a key may do in a repository: `{push, admin, …, archived}`.
async fn rights(
    m: &AccessModule,
    ctx: &ModuleContext,
    k: &Key,
    repo: &str,
    again: bool,
) -> R<Result<Value, HostError>> {
    let at = (k.id.clone(), repo.to_owned());
    if !again
        && let Some(r) = held(&m.rights).get(&at)
        && r.at + RIGHTS_FOR > now()
    {
        return Ok(Ok(r.answer.clone()));
    }
    let got = match m.client(ctx, k).await? {
        Ok(c) => {
            let path = format!("repos/{repo}");
            blocking(move || c.get(&path)).await?
        }
        Err(e) => Err(e),
    };
    m.heard(k, &got);
    let seen = now();
    match &got {
        Ok(_) => held(&m.misses).remove(&at),
        Err(e) => held(&m.misses).insert(at.clone(), (seen, miss(k, e))),
    };
    Ok(got.map(|a| {
        let answer =
            json!({ "permissions": a.body["permissions"], "archived": a.body["archived"] });
        held(&m.rights).insert(
            at,
            Rights {
                at: now(),
                answer: answer.clone(),
            },
        );
        answer
    }))
}

fn brief(k: &Key) -> Value {
    json!({ "id": k.id, "name": k.name, "kind": k.kind, "server": k.server, "login": k.login })
}

/// The key for a server's API: also a repository that uses SSH needs a token
/// for it. `refused` says that this key was just turned down; one that can
/// renew itself does so, and `renewed` says whether it did.
pub(crate) async fn api(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let refused = p.get("refused").and_then(Value::as_str).map(str::to_owned);
    let mut w = Where::of(ctx, p).await?;
    let at = remote_parts(&w.url);
    if token_origin(&w.url).is_none()
        && let (Some(h), Some(r)) = (&at.host, at.full())
    {
        w.url = format!("https://{h}/{r}");
    }
    let renewed = match &refused {
        Some(id) => renewed(m, ctx, &one_key(ctx, id).await?).await?,
        None => false,
    };
    let mut a = which(m, ctx, json!({ "url": w.url, "repo": w.repo })).await?;
    if let Some(id) = a["key"]["id"].as_str().map(str::to_owned) {
        a["api"] = json!(one_key(ctx, &id).await?.api);
    }
    a["renewed"] = json!(renewed);
    Ok(a)
}

/// The key for an operation on a remote: `secret` names its token in the
/// store, `ssh_path` its file. Both absent: git's own ways are used.
pub(crate) async fn which(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Where = params(p)?;
    keys::adopt(ctx).await?;
    let at = remote_parts(&w.url);
    let _one = m.deciding.lock().await;
    let c = match &w.key {
        // The catalog asks for a key of its own; one not kept here is left alone.
        Some(id) => Choice {
            key: all_keys(ctx).await?.into_iter().find(|k| k.id == *id),
            by: "asked",
            fitting: Vec::new(),
            fresh: false,
            tried: Vec::new(),
            org: None,
            order: Vec::new(),
        },
        None => choose(m, ctx, &w, &at, true).await?,
    };
    let Some(k) = &c.key else {
        return Ok(json!({ "key": null, "by": c.by, "tried": c.tried }));
    };
    let secret = if k.ssh() {
        None
    } else {
        // An App's hourly token is renewed here; a refusal is told by the operation.
        match m.token(ctx, k).await? {
            Err(e @ HostError::Locked { .. }) => {
                m.heard::<()>(k, &Err(e));
                let e = HostError::Locked {
                    name: k.name.clone(),
                };
                return Ok(json!({ "key": null, "by": c.by, "tried": [miss(k, &e)] }));
            }
            Err(e) if k.kind == "app" => return Err(fail(format!("{}: {e}", k.name))),
            _ => {}
        }
        Some(k.secret())
    };
    Ok(
        json!({ "key": brief(k), "secret": secret, "ssh_path": k.path, "by": c.by, "fresh": c.fresh }),
    )
}

/// The key of a repository and what it may do there, for the screen.
pub(crate) async fn repo(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w = Where::of(ctx, p).await?;
    keys::adopt(ctx).await?;
    let at = remote_parts(&w.url);
    let name = at.full().or_else(|| w.repo.clone());
    let c = choose(m, ctx, &w, &at, false).await?;
    let mut out = json!({
        "url": w.url, "server": at.host, "repo": name, "owner": at.owner, "way": way(token_origin(&w.url).is_none()),
        "key": c.key.as_ref().map(brief), "by": c.by,
        "others": c.fitting.iter().filter(|k| c.key.as_ref().is_none_or(|x| x.id != k.id)).map(brief).collect::<Vec<_>>(),
        "push": null, "why": null,
    });
    let (Some(k), Some(name)) = (&c.key, &name) else {
        return Ok(out);
    };
    if k.ssh() || w.quiet && !may_refresh(&k.id) {
        return Ok(out);
    }
    match rights(m, ctx, k, &name.to_ascii_lowercase(), w.again).await? {
        Ok(r) => {
            let push = r["permissions"]["push"].as_bool();
            let archived = r["archived"] == true;
            out["permissions"] = r["permissions"].clone();
            out["push"] = json!(if archived { Some(false) } else { push });
            if archived {
                out["why"] = json!(format!("{name} is archived: nobody can push to it"));
            } else if push == Some(false) {
                out["why"] = json!(format!("{} may read {name}, not push to it", k.name));
            }
        }
        // The operation itself will say it, with its repair.
        Err(e) => out["problem"] = json!(e.to_string()),
    }
    out["limit"] = json!(host_github::limit_of(&k.id).filter(|l| l.limit > 0));
    Ok(out)
}

#[derive(Deserialize)]
struct Here {
    /// Folders of the workspace's repositories.
    roots: Vec<String>,
    /// Ask again, also what was turned down a moment ago.
    #[serde(default)]
    again: bool,
}

/// A refusal is asked about again after this many seconds.
const MISS_FOR: u64 = 120;

/// Who the workspace's repositories belong to, and which key opens them: one
/// line for each owner and key, or for each owner that no key can see.
pub(crate) async fn here(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let q: Here = params(p)?;
    keys::adopt(ctx).await?;
    keys::name_them(m, ctx).await?;
    if q.again {
        held(&m.misses).clear();
        held(&m.rights).clear();
    }
    let mut lines: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for root in q.roots {
        let mut w = Where::of(ctx, json!({ "root": root })).await?;
        let at = remote_parts(&w.url);
        let (Some(server), Some(repo)) = (at.host.clone(), at.full()) else {
            continue;
        };
        if !seen.insert(format!("{server}/{repo}").to_ascii_lowercase()) {
            continue;
        }
        // Git may go over SSH; the rest of GitHub needs a key all the same.
        let ssh = token_origin(&w.url).is_none();
        if ssh {
            w.url = format!("https://{server}/{repo}");
        }
        let (c, tried) = opened(m, ctx, &w, &repo.to_ascii_lowercase()).await?;
        let key = c.key.as_ref().map_or(Value::Null, brief);
        let owner = repo.split('/').next().unwrap_or_default();
        let whys: Vec<&str> = tried.iter().filter_map(|t| t["why"].as_str()).collect();
        let id = format!(
            "{server}/{}/{}/{}",
            owner.to_ascii_lowercase(),
            key["id"].as_str().unwrap_or_default(),
            whys.join(",")
        );
        let line = lines.entry(id).or_insert_with(|| {
            json!({ "server": server, "owner": owner, "key": key, "by": c.by, "org": c.org, "tried": tried, "ssh": false, "repos": [] })
        });
        if ssh {
            line["ssh"] = json!(true);
        }
        if let Some(all) = line["repos"].as_array_mut() {
            all.push(json!({ "root": root, "repo": repo }));
        }
    }
    Ok(json!({ "owners": lines.into_values().collect::<Vec<_>>() }))
}

/// The key that opens a repository, or what each one was told.
async fn opened(
    m: &AccessModule,
    ctx: &ModuleContext,
    w: &Where,
    repo: &str,
) -> R<(Choice, Vec<Value>)> {
    let _one = m.deciding.lock().await;
    let at = remote_parts(&w.url);
    let c = choose(m, ctx, w, &at, false).await?;
    let known = |k: &Key| {
        held(&m.misses)
            .get(&(k.id.clone(), repo.to_owned()))
            .filter(|(at, _)| at + MISS_FOR > now())
            .map(|(_, v)| v.clone())
    };
    let Some(k) = c.key.clone() else {
        let told: Option<Vec<Value>> = c.order.iter().map(known).collect();
        if let Some(tried) = told {
            return Ok((c, tried));
        }
        let mut c = choose(m, ctx, w, &at, true).await?;
        let tried = std::mem::take(&mut c.tried);
        // One that was turned down is no matter once another opens it.
        let tried = if c.key.is_some() { Vec::new() } else { tried };
        return Ok((c, tried));
    };
    // A key somebody set, or that worked once, may be turned down by now.
    if let Some(told) = known(&k) {
        return Ok((c, vec![told]));
    }
    let tried = match rights(m, ctx, &k, repo, false).await? {
        Ok(_) => Vec::new(),
        Err(e) => vec![miss(&k, &e)],
    };
    Ok((c, tried))
}

/// Reads what git said and answers with the repair, or `{blocked: null}` when
/// it was not about access.
pub(crate) async fn explain(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let mut w = Where::of(ctx, p).await?;
    if w.url.is_empty() {
        w.url = explain::address(&w.text).unwrap_or_default();
    }
    let at = remote_parts(&w.url);
    let c = choose(m, ctx, &w, &at, false).await?;
    let own = w.typed && ctx.setting("terminal.lend_keys") != Some(json!(true));
    let key = match &w.key {
        Some(id) => one_key(ctx, id).await.ok(),
        None => c.key.clone().filter(|_| !own),
    };
    let Some(why) = explain::read(&w.text, key.is_some()) else {
        return Ok(json!({ "blocked": null }));
    };
    // What was known about its rights is no longer true.
    if let (Some(k), Some(r)) = (&key, at.full()) {
        held(&m.rights).remove(&(k.id.clone(), r.to_ascii_lowercase()));
    }
    if why == Why::Expired
        && let Some(k) = &key
        && renewed(m, ctx, k).await?
    {
        return Ok(
            json!({ "blocked": "access", "reason": "renewed", "repairs": [],
                          "message": format!("{} was renewed. Try again.", k.name) }),
        );
    }
    let s = Scene {
        server: at.host.clone().unwrap_or_default(),
        repo: at.full().or_else(|| w.repo.clone()),
        others: c
            .fitting
            .iter()
            .any(|k| key.as_ref().is_none_or(|x| x.id != k.id)),
        key: key.as_ref().map(|k| k.name.clone()),
        key_id: key.as_ref().map(|k| k.id.clone()),
        kind: key.as_ref().map(|k| k.kind.clone()),
        ssh: token_origin(&w.url).is_none(),
        accepted: None,
        sso: None,
    };
    let mut said = explain::answer(why, &s, &w.text);
    let mut said_own = None;
    // The app has a key for this repository; git in the terminal does not use it.
    if own
        && !s.ssh
        && let Some(k) = &c.key
        && let Some(r) = said["repairs"].as_array_mut()
    {
        r.retain(|x| x["id"] != "choose" && x["id"] != "sign_in");
        said_own = Some(format!(
            "Git in this terminal is not signed in for {}. There is a key for it: {}.",
            s.repo.as_deref().unwrap_or("this repository"),
            k.name
        ));
        r.insert(
            0,
            json!({ "id": "lend", "label": format!("Use {} in terminals", k.name) }),
        );
    }
    if let Some(t) = said_own {
        said["message"] = json!(t);
    }
    said["url"] = json!(w.url);
    Ok(said)
}

/// A refused key that can renew itself: an App's, or the GitHub CLI's when
/// `gh` holds another token by now.
async fn renewed(m: &AccessModule, ctx: &ModuleContext, k: &Key) -> R<bool> {
    match k.kind.as_str() {
        "app" => {
            // Once: a token made a moment ago that is refused is no matter of age.
            let ends = held(&m.hours).remove(&k.id).unwrap_or(0);
            Ok(ends < now() + 2940 && matches!(m.token(ctx, k).await, Ok(Ok(_))))
        }
        "gh" => {
            ctx.check_process()?;
            let old = look(ctx, k.secret()).await?;
            // Given back, so that `gh` is asked again.
            ctx.delete_secret(&k.secret())?;
            let new = look(ctx, k.secret()).await?;
            Ok(matches!(new, Peek::Here(_)) && new != old)
        }
        _ => Ok(false),
    }
}

/// What a terminal in a folder needs so that git there signs in with the
/// folder's key: a helper for that one server which asks this program. Only
/// when the person switched it on.
pub(crate) async fn lend(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let nothing = json!({ "env": {} });
    if ctx.setting("terminal.lend_keys") != Some(json!(true)) {
        return Ok(nothing);
    }
    let w = Where::of(ctx, p).await?;
    let c = choose(m, ctx, &w, &remote_parts(&w.url), false).await?;
    let (Some(k), Some(origin)) = (c.key, token_origin(&w.url)) else {
        return Ok(nothing);
    };
    // A borrowed sign-in is named by where it is, the others by their id.
    let named = if k.kind == "gh" {
        k.secret()
    } else {
        k.id.clone()
    };
    if !named
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
    {
        return Ok(nothing);
    }
    // An App's hour is renewed now; git's own refusal tells when it is over.
    if k.kind == "app" && !matches!(m.token(ctx, &k).await, Ok(Ok(_))) {
        return Ok(nothing);
    }
    let quoted = |p: std::path::PathBuf| {
        format!(
            "'{}'",
            p.to_string_lossy()
                .replace('\\', "/")
                .replace('\'', "'\\''")
        )
    };
    let me = quoted(std::env::current_exe().map_err(|e| fail(e.to_string()))?);
    let Some(settings) = ctx.data_dir("settings").map(quoted) else {
        return Ok(nothing);
    };
    let at = format!("credential.{origin}.helper");
    Ok(json!({ "env": {
        "GIT_CONFIG_COUNT": "2",
        // The empty one puts the computer's own helpers aside, for this server only.
        "GIT_CONFIG_KEY_0": at, "GIT_CONFIG_VALUE_0": "",
        "GIT_CONFIG_KEY_1": at, "GIT_CONFIG_VALUE_1": format!("!{me} credential {named} {settings}"),
    } }))
}

/// Runs a change on GitHub with a key; a refusal comes back with its repair.
async fn change(
    m: &AccessModule,
    ctx: &ModuleContext,
    k: &Key,
    path: &str,
    body: Value,
) -> R<Value> {
    let got = match m.client(ctx, k).await? {
        Ok(c) => {
            let path = path.to_owned();
            blocking(move || c.post(&path, &body)).await?
        }
        Err(e) => Err(e),
    };
    match got {
        Ok(a) => Ok(a.body),
        Err(e) => {
            let s = Scene {
                server: k.server.clone(),
                key: Some(k.name.clone()),
                key_id: Some(k.id.clone()),
                kind: Some(k.kind.clone()),
                ..Scene::default()
            };
            explain::api(&e, s).ok_or_else(|| fail(e.to_string()))
        }
    }
}

/// A key that acts for a person on a server, the wished one first.
async fn person(ctx: &ModuleContext, id: Option<&str>, server: &str, scope: &str) -> R<Key> {
    if let Some(id) = id {
        return one_key(ctx, id).await;
    }
    let all = all_keys(ctx).await?;
    let fits = |k: &&Key| k.server == server && matches!(k.kind.as_str(), "token" | "gh");
    all.iter()
        .filter(fits)
        .find(|k| {
            k.scopes
                .as_ref()
                .is_some_and(|s| s.iter().any(|x| x == scope))
        })
        .or_else(|| all.iter().find(fits))
        .cloned()
        .ok_or_else(|| fail(format!("Sign in to {server} first")))
}

#[derive(Deserialize)]
struct Upload {
    /// The SSH key's id.
    ssh: String,
    /// The key that signs in to add it.
    #[serde(default)]
    key: Option<String>,
}

/// Puts the public half of an SSH key into the person's GitHub account.
pub(crate) async fn ssh_upload(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Upload = params(p)?;
    let s = one_key(ctx, &p.ssh).await?;
    let path = std::path::PathBuf::from(s.path.clone().unwrap_or_default());
    let public = path.with_file_name(ssh::public_name(&path));
    let text = std::fs::read_to_string(&public)
        .map_err(|e| fail(format!("cannot read {}: {e}", public.display())))?;
    let line = text.trim();
    let kind = line.split(' ').next().unwrap_or_default();
    // Never anything but a public key leaves here.
    if line.contains('\n')
        || !(kind.starts_with("ssh-") || kind.starts_with("ecdsa-") || kind.starts_with("sk-"))
    {
        return Err(fail(format!("{} is not a public key", public.display())));
    }
    let k = person(ctx, p.key.as_deref(), &s.server, "admin:public_key").await?;
    let r = change(
        m,
        ctx,
        &k,
        "user/keys",
        json!({ "title": s.name, "key": line }),
    )
    .await?;
    Ok(if r.get("blocked").is_some() {
        r
    } else {
        json!({ "added": true, "account": k.login })
    })
}

#[derive(Deserialize)]
struct Gist {
    name: String,
    text: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    public: bool,
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

pub(crate) async fn gist(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Gist = params(p)?;
    if p.text.trim().is_empty() || p.name.is_empty() || p.name.contains(['/', '\\']) {
        return Err(fail("a gist needs a file name and text"));
    }
    if p.text.len() > 1024 * 1024 {
        return Err(fail("this is too large for a gist (1 MB)"));
    }
    // github.com unless only another server has a key.
    let server = match p.server {
        Some(s) => s,
        None => {
            let known: Vec<String> = all_keys(ctx)
                .await?
                .into_iter()
                .filter(|k| !k.ssh() && k.kind != "app")
                .map(|k| k.server)
                .collect();
            known
                .iter()
                .find(|s| *s == "github.com")
                .or_else(|| known.first())
                .cloned()
                .unwrap_or_else(|| "github.com".to_owned())
        }
    };
    let k = person(ctx, p.key.as_deref(), &server, "gist").await?;
    let mut files = serde_json::Map::new();
    files.insert(p.name, json!({ "content": p.text }));
    let r = change(
        m,
        ctx,
        &k,
        "gists",
        json!({ "description": p.description, "public": p.public, "files": files }),
    )
    .await?;
    if r.get("blocked").is_some() {
        return Ok(r);
    }
    let url = r["html_url"].as_str().unwrap_or_default();
    if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1") {
        return Err(fail("GitHub did not say where the gist is"));
    }
    Ok(json!({ "url": url, "account": k.login }))
}
