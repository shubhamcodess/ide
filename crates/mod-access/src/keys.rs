//! Organisations and keys: added, renewed, checked, removed.

use std::path::{Path, PathBuf};

use host_github::{Client, HostError, api_base, cli, server_of};
use plugin_sdk::{ModuleContext, PluginError, Secret};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::explain::{self, Scene};
use crate::{AccessModule, Key, R, all_keys, blocking, fail, held, one_key, params, ssh, unlock};

/// The organisation keys go to when none is named.
const FIRST: &str = "default";

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars().take(48) {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn free(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = if wanted.is_empty() { "key" } else { wanted };
    let mut id = base.to_owned();
    let mut n = 2;
    while taken(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

pub(crate) async fn orgs(ctx: &ModuleContext) -> R<Vec<Value>> {
    let mut all = ctx
        .query(
            "SELECT id, name, owners FROM access_orgs ORDER BY id <> 'default', name",
            Vec::new(),
        )
        .await?;
    for o in &mut all {
        o["owners"] = o["owners"]
            .as_str()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_else(|| json!([]));
    }
    Ok(all)
}

/// The organisation to use; the first one is made when it is needed.
async fn org_for(ctx: &ModuleContext, id: Option<String>) -> R<String> {
    let all = orgs(ctx).await?;
    match id {
        Some(id) if all.iter().any(|o| o["id"] == id) => Ok(id),
        Some(id) if id != FIRST => Err(fail(format!("no organisation `{id}`"))),
        _ => {
            if !all.iter().any(|o| o["id"] == FIRST) {
                ctx.record(
                    "access.org.saved",
                    None,
                    json!({ "id": FIRST, "name": "My accounts" }),
                )
                .await?;
            }
            Ok(FIRST.to_owned())
        }
    }
}

pub(crate) async fn save(ctx: &ModuleContext, k: &Key) -> R<()> {
    let data = serde_json::to_value(k).map_err(|e| fail(e.to_string()))?;
    ctx.record("access.key.saved", None, data).await.map(|_| ())
}

/// Sign-ins made before organisations existed become keys of the first one,
/// so nobody signs in again.
pub(crate) async fn adopt(ctx: &ModuleContext) -> R<()> {
    // Without the catalog there is nothing to take over.
    let Ok(rows) = ctx
        .query("SELECT id, api_base FROM catalog_sources", Vec::new())
        .await
    else {
        return Ok(());
    };
    let have = all_keys(ctx).await?;
    for r in rows {
        let (Some(id), Some(api)) = (r["id"].as_str(), r["api_base"].as_str()) else {
            continue;
        };
        if have.iter().any(|k| k.id == id) {
            continue;
        }
        let server = server_of(api);
        let k = Key {
            id: id.to_owned(),
            org: org_for(ctx, None).await?,
            name: server.clone(),
            kind: "token".to_owned(),
            server,
            api: api.to_owned(),
            ..Key::default()
        };
        save(ctx, &k).await?;
    }
    Ok(())
}

pub(crate) async fn list(m: &AccessModule, ctx: &ModuleContext) -> R<Value> {
    adopt(ctx).await?;
    let binds = ctx
        .query(
            "SELECT scope, server, value, way, key, by FROM access_bindings ORDER BY scope, value",
            Vec::new(),
        )
        .await?;
    let cloned = cloned(ctx).await;
    let mut out = Vec::new();
    for k in all_keys(ctx).await? {
        let there = match &k.path {
            Some(p) => Path::new(p).is_file(),
            // Not looked up: the keychain may stop to ask the person, and a list
            // must never wait for that. A key that is gone says so when used.
            None => true,
        };
        let used = uses(&k, &binds, &cloned);
        let mut v = serde_json::to_value(&k).map_err(|e| fail(e.to_string()))?;
        v["there"] = json!(there);
        // `null`: nobody asked the server with it since the start.
        v["takes"] = json!(held(&m.takes).get(&k.id));
        v["locked"] = json!(held(&m.locked).contains(&k.id));
        v["limit"] = json!(host_github::limit_of(&k.id).filter(|l| l.limit > 0));
        v["used_by"] = json!(used);
        out.push(v);
    }
    Ok(json!({ "orgs": orgs(ctx).await?, "keys": out, "bindings": binds }))
}

/// `(repository, source)` of the clones this program made.
async fn cloned(ctx: &ModuleContext) -> Vec<(String, String)> {
    ctx.query(
        "SELECT repo, source FROM workspace_stores WHERE source IS NOT NULL ORDER BY repo",
        Vec::new(),
    )
    .await
    .unwrap_or_default()
    .iter()
    .filter_map(|r| {
        Some((
            r["repo"].as_str()?.to_owned(),
            r["source"].as_str()?.to_owned(),
        ))
    })
    .collect()
}

/// Where a key is used, in words the person knows.
fn uses(k: &Key, binds: &[Value], cloned: &[(String, String)]) -> Vec<Value> {
    let mut out: Vec<Value> = binds
        .iter()
        .filter(|b| b["key"] == k.id)
        .map(|b| json!({ "scope": b["scope"], "value": b["value"], "way": b["way"] }))
        .collect();
    for (repo, source) in cloned {
        let bound = binds.iter().any(|b| {
            b["scope"] == "repo" && b["way"] == "https" && b["value"] == repo.to_ascii_lowercase()
        });
        if *source == k.id && !bound {
            out.push(json!({ "scope": "repo", "value": repo, "way": "https" }));
        }
    }
    out
}

/// What this computer already has: accounts of the GitHub CLI and SSH keys.
pub(crate) async fn found(ctx: &ModuleContext) -> R<Value> {
    ctx.check_process()?;
    let keys = all_keys(ctx).await?;
    let (cli_there, accounts, ssh) = blocking(|| {
        (
            cli::find().is_some(),
            cli::accounts(),
            ssh::home().map(|h| ssh::found(&h)).unwrap_or_default(),
        )
    })
    .await?;
    let changed = accounts.changed;
    let accounts: Vec<_> = accounts
        .list
        .into_iter()
        .map(|a| {
            let added = keys
                .iter()
                .any(|k| !k.ssh() && k.server == a.server && k.login.as_deref() == Some(&a.login));
            json!({ "server": a.server, "login": a.login, "active": a.active, "added": added })
        })
        .collect();
    let ssh: Vec<_> = ssh
        .into_iter()
        .map(|f| {
            let added = keys.iter().any(|k| k.path.as_deref() == Some(&f.path));
            json!({ "path": f.path, "hosts": f.hosts, "public": f.public, "added": added })
        })
        .collect();
    Ok(
        json!({ "cli": cli_there, "accounts": accounts, "changed": changed, "ssh": ssh, "home": ssh::home() }),
    )
}

#[derive(Deserialize)]
struct Org {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    /// Whose repositories belong to it, as `server/owner`. Absent: as before.
    #[serde(default)]
    owners: Option<Vec<String>>,
    /// The ids of its keys. Absent: as before.
    #[serde(default)]
    keys: Option<Vec<String>>,
}

/// Saves an organisation with what belongs to it. A key and an owner belong
/// to one organisation: they leave the one they were in.
pub(crate) async fn org_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Org = params(p)?;
    let name = p.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(fail("an organisation needs a name"));
    }
    let all = orgs(ctx).await?;
    if all.iter().any(|o| {
        Some(o["id"].as_str().unwrap_or_default()) != p.id.as_deref()
            && o["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
    }) {
        return Err(fail(format!("there already is an organisation `{name}`")));
    }
    let id = match p.id {
        Some(id) if all.iter().any(|o| o["id"] == id) => id,
        Some(id) => return Err(fail(format!("no organisation `{id}`"))),
        None => free(&slug(name), |i| {
            i == FIRST || all.iter().any(|o| o["id"] == i)
        }),
    };
    let listed = |o: &Value| -> Vec<String> {
        serde_json::from_value(o["owners"].clone()).unwrap_or_default()
    };
    let owners = match p.owners {
        Some(list) => {
            let mut list: Vec<String> =
                list.iter().map(|o| o.trim().to_ascii_lowercase()).collect();
            if let Some(bad) = list
                .iter()
                .find(|o| o.split('/').count() != 2 || o.split('/').any(str::is_empty))
            {
                return Err(fail(format!("`{bad}` is not `server/owner`")));
            }
            list.sort();
            list.dedup();
            for o in all.iter().filter(|o| o["id"] != id.as_str()) {
                let had = listed(o);
                let left: Vec<_> = had.iter().filter(|x| !list.contains(x)).collect();
                if left.len() < had.len() {
                    ctx.record(
                        "access.org.saved",
                        None,
                        json!({ "id": o["id"], "name": o["name"], "owners": left }),
                    )
                    .await?;
                }
            }
            list
        }
        None => all
            .iter()
            .find(|o| o["id"] == id.as_str())
            .map(listed)
            .unwrap_or_default(),
    };
    let data = json!({ "id": id, "name": name, "owners": owners });
    ctx.record("access.org.saved", None, data.clone()).await?;
    if let Some(want) = p.keys {
        for mut k in all_keys(ctx).await? {
            let org = match (want.contains(&k.id), k.org == id) {
                (true, false) => id.clone(),
                (false, true) if id != FIRST => org_for(ctx, None).await?,
                _ => continue,
            };
            k.org = org;
            save(ctx, &k).await?;
        }
    }
    Ok(data)
}

pub(crate) async fn org_remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Org = params(p)?;
    let id = p.id.unwrap_or_default();
    if id == FIRST {
        return Err(fail(
            "the first one stays: accounts of no organisation are in it",
        ));
    }
    // Its accounts stay signed in.
    for mut k in all_keys(ctx).await? {
        if k.org == id {
            k.org = org_for(ctx, None).await?;
            save(ctx, &k).await?;
        }
    }
    ctx.record("access.org.removed", None, json!({ "id": id }))
        .await?;
    Ok(json!({ "removed": id }))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Add {
    /// Renews this key: everything that uses it goes on with the new one.
    id: Option<String>,
    org: Option<String>,
    name: Option<String>,
    kind: String,
    server: Option<String>,
    api: Option<String>,
    token: Option<String>,
    login: Option<String>,
    path: Option<String>,
    app_id: Option<String>,
    pem: Option<String>,
    /// A file with the App's private key, read once.
    pem_file: Option<PathBuf>,
    installation: Option<u64>,
}

fn refused(e: &HostError, k: &Key) -> Result<Value, PluginError> {
    explain::api(
        e,
        Scene {
            server: k.server.clone(),
            key: Some(k.name.clone()).filter(|n| !n.is_empty()),
            kind: Some(k.kind.clone()),
            ..Scene::default()
        },
    )
    .ok_or_else(|| fail(e.to_string()))
}

/// Who the token is, its rights and its end.
fn learn(k: &mut Key, a: &host_github::Answer) {
    k.login = a.body["login"].as_str().map(str::to_owned);
    k.scopes.clone_from(&a.scopes);
    k.expires.clone_from(&a.expires);
}

/// A key that only had its server's name gets its account's.
async fn call_it(ctx: &ModuleContext, k: &mut Key) -> R<()> {
    let Some(login) = k.login.clone().filter(|_| k.name == k.server) else {
        return Ok(());
    };
    let twin = all_keys(ctx)
        .await?
        .iter()
        .any(|o| o.id != k.id && o.name == login);
    k.name = if twin {
        format!("{login}, access token")
    } else {
        login
    };
    Ok(())
}

/// Finds out whose a token is that was kept before anybody asked. What the
/// server says is kept, so this happens once.
pub(crate) async fn name_them(m: &AccessModule, ctx: &ModuleContext) -> R<()> {
    for mut k in all_keys(ctx).await? {
        if k.kind != "token"
            || k.login.is_some()
            || held(&m.takes).contains_key(&k.id)
            || held(&m.locked).contains(&k.id)
        {
            continue;
        }
        let got = match m.client(ctx, &k).await? {
            Ok(c) => blocking(move || c.get("user")).await?,
            Err(e) => Err(e),
        };
        m.heard(&k, &got);
        if let Ok(a) = got {
            learn(&mut k, &a);
            call_it(ctx, &mut k).await?;
            save(ctx, &k).await?;
        }
    }
    Ok(())
}

pub(crate) async fn add(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Add = params(p)?;
    let keys = all_keys(ctx).await?;
    let old = match &p.id {
        Some(id) => Some(one_key(ctx, id).await?),
        None => None,
    };
    let server = p
        .server
        .clone()
        .or_else(|| old.as_ref().map(|k| k.server.clone()))
        .unwrap_or_else(|| "github.com".to_owned())
        .trim()
        .to_ascii_lowercase();
    if !cli::is_server(&server) {
        return Err(fail(format!("`{server}` is not a server name")));
    }
    let api = p
        .api
        .clone()
        .or_else(|| {
            old.as_ref()
                .map(|k| k.api.clone())
                .filter(|a| !a.is_empty())
        })
        .unwrap_or_else(|| api_base(&server));
    let mut k = Key {
        org: match &old {
            Some(o) => o.org.clone(),
            None => org_for(ctx, p.org.clone()).await?,
        },
        kind: p.kind.clone(),
        server: server.split(':').next().unwrap_or(&server).to_owned(),
        api,
        ..Key::default()
    };
    if old
        .as_ref()
        .is_some_and(|o| o.server != k.server || o.ssh() != k.ssh())
    {
        return Err(fail("a key is renewed with one of the same server and way"));
    }
    ctx.check_network(&k.server)?;
    // Checked first: nothing is kept that does not work.
    let mut token = None;
    let mut limit = None;
    let mut pem = None;
    match k.kind.as_str() {
        "ssh" => {
            k.api = String::new();
            let path = p.path.clone().ok_or_else(|| fail("`path` is required"))?;
            if !Path::new(&path).is_absolute() || !Path::new(&path).is_file() {
                return Err(fail(format!("there is no key file {path}")));
            }
            if Path::new(&path).extension().is_some_and(|x| x == "pub") {
                return Err(fail(
                    "this is the public half; choose the file without .pub",
                ));
            }
            k.path = Some(path);
        }
        "app" => {
            let app = p.app_id.clone().unwrap_or_default().trim().to_owned();
            if app.is_empty() {
                return Err(fail("`app_id` is required"));
            }
            let secret = match (p.pem.clone(), p.pem_file.clone()) {
                (Some(s), _) => Secret::new(s),
                (None, Some(f)) => {
                    let text = std::fs::metadata(&f)
                        .and_then(|m| {
                            if m.len() > 64 * 1024 {
                                Err(std::io::Error::other("too large for a key"))
                            } else {
                                std::fs::read_to_string(&f)
                            }
                        })
                        .map_err(|e| fail(format!("cannot read {}: {e}", f.display())))?;
                    Secret::new(text)
                }
                (None, None) => return Err(fail("the App's private key is required")),
            };
            host_github::app::read_key(secret.expose()).map_err(fail)?;
            let (api, a, s, want) = (k.api.clone(), app.clone(), secret.clone(), p.installation);
            let got = blocking(move || {
                let all = host_github::app::installations(&api, &a, &s)?;
                let one = match want {
                    Some(id) => all.iter().find(|(i, _)| *i == id).cloned(),
                    None if all.len() == 1 => all.first().cloned(),
                    None => None,
                };
                let minted = match &one {
                    Some((id, _)) => Some(host_github::app::mint(&api, &a, *id, &s)?),
                    None => None,
                };
                Ok::<_, HostError>((all, one, minted))
            })
            .await?;
            let (all, one, minted) = match got {
                Ok(x) => x,
                Err(e) => return refused(&e, &k),
            };
            let (Some((id, account)), Some(minted)) = (one, minted) else {
                if all.is_empty() {
                    return Err(fail(
                        "this App is not installed anywhere yet; install it on GitHub first",
                    ));
                }
                let choose: Vec<_> = all
                    .iter()
                    .map(|(i, n)| json!({ "id": i, "account": n }))
                    .collect();
                return Ok(json!({ "choose_installation": choose }));
            };
            k.app_id = Some(app);
            k.installation = Some(id);
            k.login = Some(account);
            token = Some(minted.token);
            pem = Some(secret);
        }
        "token" | "gh" => {
            let secret = if k.kind == "gh" {
                ctx.check_process()?;
                let (s, l) = (
                    server.clone(),
                    p.login
                        .clone()
                        .or_else(|| old.as_ref().and_then(|o| o.login.clone())),
                );
                blocking(move || cli::token(&s, l.as_deref()))
                    .await?
                    .map_err(fail)?
            } else {
                p.token
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(Secret::new)
                    .ok_or_else(|| fail("`token` is required"))?
            };
            let (api, s) = (k.api.clone(), secret.clone());
            match blocking(move || Client::new(&api, "", s)?.get("user")).await? {
                Ok(a) => {
                    learn(&mut k, &a);
                    limit = a.limit;
                }
                Err(e) => return refused(&e, &k),
            }
            token = Some(secret);
        }
        other => return Err(fail(format!("unknown kind of key `{other}`"))),
    }
    // The same account again is a renewal, not a second key.
    let old = old.or_else(|| {
        keys.iter()
            .find(|o| {
                o.server == k.server
                    && o.ssh() == k.ssh()
                    && (o.kind == "app") == (k.kind == "app")
                    && o.path == k.path
                    && (k.ssh() || o.login == k.login && o.login.is_some())
                    && o.app_id == k.app_id
            })
            .cloned()
    });
    let given = p
        .name
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty());
    if let Some(o) = &old {
        k.id.clone_from(&o.id);
        k.org.clone_from(&o.org);
        k.name = given.unwrap_or_else(|| o.name.clone());
    } else {
        k.name = given.unwrap_or_else(|| match (&k.path, &k.login) {
            (Some(p), _) => Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            (None, Some(l)) if k.server == "github.com" => l.clone(),
            (None, Some(l)) => format!("{l} on {}", k.server),
            _ => k.server.clone(),
        });
        let taken = |i: &str| keys.iter().any(|x| x.id == i);
        let base = if k.ssh() {
            format!("ssh-{}", slug(&k.name))
        } else {
            slug(&k.server)
        };
        // The second account of a server carries its login.
        k.id = if taken(&base) && !k.ssh() {
            free(
                &format!("{base}-{}", slug(k.login.as_deref().unwrap_or_default())),
                taken,
            )
        } else {
            free(&base, taken)
        };
    }
    if let Some(pem) = pem {
        ctx.set_secret(&k.pem(), pem)?;
        held(&m.hours).insert(k.id.clone(), host_github::now() + 3000);
    }
    if let Some(t) = token {
        if k.kind == "gh" {
            // Stays with the GitHub CLI; one given before has no more use.
            ctx.delete_secret(&k.copy())?;
            ctx.delete_secret(&k.secret())?;
        } else {
            ctx.set_secret(&k.copy(), t)?;
        }
        host_github::remember(&k.id, limit);
    }
    m.forget(&k.id);
    save(ctx, &k).await?;
    if !k.ssh() {
        catalog(
            ctx,
            "catalog.source.add",
            json!({ "id": k.id, "api_base": k.api }),
        )
        .await?;
    }
    serde_json::to_value(&k)
        .map(|key| json!({ "key": key, "renewed": old.is_some() }))
        .map_err(|e| fail(e.to_string()))
}

/// Tells the catalog, where there is one.
async fn catalog(ctx: &ModuleContext, command: &str, p: Value) -> R<()> {
    match ctx.invoke(command, p).await {
        Ok(_) | Err(PluginError::UnknownCommand(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

#[derive(Deserialize)]
struct Edit {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    org: Option<String>,
}

pub(crate) async fn edit(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Edit = params(p)?;
    let mut k = one_key(ctx, &p.id).await?;
    if let Some(n) = p
        .name
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
    {
        k.name = n;
    }
    if p.org.is_some() {
        k.org = org_for(ctx, p.org).await?;
    }
    save(ctx, &k).await?;
    Ok(json!({ "saved": k.id }))
}

#[derive(Deserialize)]
struct One {
    id: String,
    /// The key its repositories use from now on.
    #[serde(default)]
    other: Option<String>,
    #[serde(default)]
    sure: bool,
}

/// Asks the server whether the key still works.
pub(crate) async fn check(m: &AccessModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: One = params(p)?;
    let mut k = one_key(ctx, &p.id).await?;
    if k.ssh() {
        ctx.check_process()?;
        ctx.check_network(&k.server)?;
        let (path, server) = (k.path.clone().unwrap_or_default(), k.server.clone());
        return match blocking(move || ssh::greet(&path, &server)).await? {
            Ok(login) => {
                k.login = Some(login);
                save(ctx, &k).await?;
                Ok(json!({ "key": k }))
            }
            Err(said) => {
                let s = Scene {
                    server: k.server.clone(),
                    key: Some(k.name.clone()),
                    key_id: Some(k.id.clone()),
                    kind: Some("ssh".to_owned()),
                    ssh: true,
                    ..Scene::default()
                };
                explain::read(&said, true)
                    .map(|w| explain::answer(w, &s, &said))
                    .ok_or_else(|| fail(said))
            }
        };
    }
    let app = k.kind == "app";
    // Somebody clicked: now the keychain may ask.
    unlock(ctx, if app { k.pem() } else { k.secret() }).await?;
    let got = match m.client(ctx, &k).await? {
        Ok(c) => {
            blocking(move || {
                c.get(if app {
                    "installation/repositories?per_page=1"
                } else {
                    "user"
                })
            })
            .await?
        }
        Err(e) => Err(e),
    };
    m.forget(&k.id);
    m.heard(&k, &got);
    match got {
        Ok(a) => {
            if !app {
                learn(&mut k, &a);
                call_it(ctx, &mut k).await?;
                save(ctx, &k).await?;
            }
            Ok(json!({ "key": k, "limit": host_github::limit_of(&k.id) }))
        }
        Err(e) => refused(&e, &k).map(|mut v| {
            v["key"] = json!(k.id);
            v
        }),
    }
}

pub(crate) async fn remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: One = params(p)?;
    let k = one_key(ctx, &p.id).await?;
    let binds = ctx
        .query(
            "SELECT scope, server, value, way, key FROM access_bindings",
            Vec::new(),
        )
        .await?;
    let used = uses(&k, &binds, &cloned(ctx).await);
    if !used.is_empty() && !p.sure {
        let others: Vec<_> = all_keys(ctx)
            .await?
            .into_iter()
            .filter(|o| o.id != k.id && o.server == k.server && o.ssh() == k.ssh())
            .map(|o| json!({ "id": o.id, "name": o.name, "kind": o.kind }))
            .collect();
        return Ok(json!({ "confirm_required": true, "used_by": used, "others": others }));
    }
    if let Some(other) = &p.other {
        let o = one_key(ctx, other).await?;
        if o.id == k.id || o.server != k.server || o.ssh() != k.ssh() {
            return Err(fail("that key does not fit these repositories"));
        }
        for u in &used {
            ctx.record(
                "access.bound",
                None,
                json!({ "scope": u["scope"], "server": k.server, "way": u["way"], "key": o.id, "by": "you",
                        "value": u["value"].as_str().unwrap_or_default().to_ascii_lowercase() }),
            )
            .await?;
        }
    }
    if !k.ssh() {
        ctx.delete_secret(&k.secret())?;
        ctx.delete_secret(&k.copy())?;
        ctx.delete_secret(&k.pem())?;
        catalog(ctx, "catalog.source.remove", json!({ "id": k.id })).await?;
    }
    ctx.record("access.key.removed", None, json!({ "id": k.id }))
        .await?;
    Ok(json!({ "removed": k.id }))
}
