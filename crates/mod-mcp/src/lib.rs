//! Built-in module: MCP servers of others, for every agent (ADR-0104).
//!
//! A server is written down once, and each agent gets it, whichever way it is
//! reached and whether or not the agent knows that way. There is one
//! connection for all of them; what an organisation allows, secrets,
//! sign-in and what was called are in one place.
//!
//! Only the public plugin contract is used (rule M2).

mod client;
mod found;
mod hub;
mod line;
mod projection;
mod server;
mod signin;
mod wire;

use std::path::PathBuf;
use std::sync::Arc;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use hub::{Hub, Who};
pub use projection::McpProjector;
use server::{Given, Known, Server, Values};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "mcp.list",
    "mcp.read",
    "mcp.save",
    "mcp.try",
    "mcp.set",
    "mcp.remove",
    "mcp.open",
    "mcp.close",
    "mcp.tools",
    "mcp.log",
    "mcp.history",
    "mcp.found",
    "mcp.take",
    "mcp.sign_in",
    "mcp.sign_in.stop",
    "mcp.sign_out",
    "mcp.handed",
    "mcp.forward",
    "mcp.left",
];

pub(crate) type R<T> = Result<T, PluginError>;

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

pub(crate) fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The MCP module.
#[derive(Debug, Default)]
pub struct McpModule {
    hub: Arc<Hub>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Default, Deserialize)]
struct Roots {
    #[serde(default)]
    roots: Vec<PathBuf>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// One of the person's own, which may be changed here.
async fn own(ctx: &ModuleContext, name: &str) -> R<Known> {
    let k = server::find(ctx, name).await?;
    if k.values.is_some() {
        return Err(fail(format!(
            "`{name}` comes with the settings and is changed there"
        )));
    }
    Ok(k)
}

impl McpModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(McpProjector)])
    }

    async fn keep(&self, ctx: &ModuleContext, given: Given, was: Option<String>) -> R<Value> {
        let before = match &was {
            Some(w) => Some(own(ctx, w).await?),
            None => None,
        };
        let had = match &before {
            Some(k) => k.values(ctx)?,
            None => Values::new(),
        };
        let (mut s, values) = server::take(given, &had, server::plain(ctx))?;
        if let Some(k) = before.as_ref().filter(|_| s.plugin.is_empty()) {
            s.plugin.clone_from(&k.server.plugin);
        }
        server::may(ctx, &s).map_err(|e| fail(format!("`{}` cannot be added: {e}", s.name)))?;
        let same = |n: &str| n.eq_ignore_ascii_case(&s.name);
        if !was.as_deref().is_some_and(same)
            && server::all(ctx).await?.iter().any(|k| same(&k.server.name))
        {
            return Err(fail(format!("there is a server `{}` already", s.name)));
        }
        // The values first: a server without its secrets would be broken.
        server::keep_values(
            ctx,
            &s.name,
            &values,
            !had.is_empty() && was.as_deref().is_some_and(same),
        )?;
        let renamed = was.as_deref().filter(|w| !same(w)).map(str::to_owned);
        ctx.record(
            "mcp.server.saved",
            None,
            json!({ "server": s, "was": renamed }),
        )
        .await?;
        if let Some(k) = &before {
            self.hub.stop(ctx, &k.server.name).await;
            if k.server.mark() != s.mark() || renamed.is_some() {
                self.hub.forget(ctx, &k.server.name);
            }
            // A sign-in belongs to an address.
            if (k.server.url != s.url || renamed.is_some()) && Hub::signed_in(ctx, &k.server) {
                ctx.delete_secret(&Server::token_key(&k.server.name))?;
            }
            if renamed.is_some() && !had.is_empty() {
                ctx.delete_secret(&Server::key(&k.server.name))?;
            }
        }
        let _ = ctx.emit("mcp.state", json!({ "name": s.name }));
        Ok(json!({ "server": s }))
    }

    /// Tries what stands in a form, with the values that are kept already.
    async fn try_out(&self, ctx: &ModuleContext, given: Given, was: Option<String>) -> R<Value> {
        let had = match &was {
            Some(w) => own(ctx, w).await?.values(ctx)?,
            None => Values::new(),
        };
        let (mut s, values) = server::take(given, &had, server::plain(ctx))?;
        server::may(ctx, &s).map_err(|e| fail(format!("`{}` cannot be used: {e}", s.name)))?;
        // A sign-in stands under the name that it has now.
        s.name = was.unwrap_or(s.name);
        let k = Known {
            server: s,
            values: Some(values),
        };
        Ok(self.hub.try_out(ctx, &k).await)
    }

    async fn list(&self, ctx: &ModuleContext) -> R<Value> {
        let calls = ctx
            .query(
                "SELECT server, COUNT(*) AS n, SUM(failed) AS failed, MAX(at) AS last FROM mcp_calls GROUP BY server",
                Vec::new(),
            )
            .await?;
        let list: Vec<Value> = server::all(ctx)
            .await?
            .iter()
            .map(|k| {
                let s = &k.server;
                let mut v = self.hub.seen(ctx, s);
                v["server"] = json!(s);
                v["settings"] = json!(k.values.is_some());
                v["refused"] = json!(server::may(ctx, s).err());
                v["signed_in"] = json!(Hub::signed_in(ctx, s));
                let of = calls.iter().find(|c| c["server"] == json!(s.name));
                v["calls"] = json!({ "n": of.map_or(json!(0), |c| c["n"].clone()),
                    "failed": of.map_or(json!(0), |c| c["failed"].clone()), "last": of.map(|c| c["last"].clone()) });
                v
            })
            .collect();
        Ok(json!({ "enabled": server::enabled(ctx), "servers": list }))
    }

    async fn tools(&self, ctx: &ModuleContext, name: &str) -> R<Value> {
        let k = server::find(ctx, name).await?;
        let t = self.hub.told_or_open(ctx, &k).await?;
        let about = |v: &Value, key: &str| json!({ "name": v[key], "title": v["title"].as_str().or_else(|| v["annotations"]["title"].as_str()), "about": v["description"] });
        let tools: Vec<Value> = t
            .tools
            .iter()
            .map(|v| {
                let mut out = about(v, "name");
                out["off"] = json!(k.server.without.iter().any(|w| v["name"] == json!(w)));
                // What it says of itself; nobody checks it.
                out["reads"] = json!(v["annotations"]["readOnlyHint"] == true);
                out["destroys"] = json!(v["annotations"]["destructiveHint"] == true);
                out
            })
            .collect();
        let prompts: Vec<Value> = t.prompts.iter().map(|v| about(v, "name")).collect();
        let resources: Vec<Value> = t
            .resources
            .iter()
            .map(|v| about(v, "uri"))
            .chain(t.templates.iter().map(|v| about(v, "uriTemplate")))
            .collect();
        Ok(
            json!({ "tools": tools, "prompts": prompts, "resources": resources, "instructions": t.instructions }),
        )
    }

    async fn history(ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            server: Option<String>,
            #[serde(default)]
            before: Option<i64>,
            #[serde(default)]
            limit: Option<i64>,
        }
        let p: P = params(p)?;
        let rows = ctx
            .query(
                "SELECT seq, at, server, what, agent, chat, ms, failed, why FROM mcp_calls
                 WHERE (?1 IS NULL OR server = ?1 COLLATE NOCASE) AND (?2 IS NULL OR seq < ?2)
                 ORDER BY seq DESC LIMIT ?3",
                vec![
                    json!(p.server),
                    json!(p.before),
                    json!(p.limit.unwrap_or(200).clamp(1, 1000)),
                ],
            )
            .await?;
        Ok(json!({ "calls": rows }))
    }

    /// The names of the servers that a session gets.
    async fn handed(ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            agent: String,
            /// What kind of agent the account is of.
            #[serde(default)]
            kind: String,
            #[serde(default)]
            roots: Vec<PathBuf>,
        }
        let p: P = params(p)?;
        if !server::enabled(ctx) {
            return Ok(json!({ "servers": [] }));
        }
        let all: Vec<Server> = server::all(ctx)
            .await?
            .into_iter()
            .map(|k| k.server)
            .filter(|s| s.fits(&p.agent, &p.kind, &p.roots) && server::may(ctx, s).is_ok())
            .collect();
        let of: serde_json::Map<String, Value> = all
            .iter()
            .filter(|s| !s.plugin.is_empty())
            .map(|s| (s.name.clone(), json!(s.plugin)))
            .collect();
        let names: Vec<&String> = all.iter().map(|s| &s.name).collect();
        Ok(json!({ "servers": names, "of": of }))
    }

    async fn found(ctx: &ModuleContext, p: Value) -> R<Value> {
        let p: Roots = params(p)?;
        let list = tokio::task::spawn_blocking(move || found::all(home().as_deref(), &p.roots))
            .await
            .map_err(|e| fail(e.to_string()))?;
        let known = server::all(ctx).await?;
        let list: Vec<Value> = list
            .iter()
            .map(|f| {
                let mut v = found::shown(f);
                if let Ok(s) = serde_json::from_value::<Server>(v["server"].clone()) {
                    v["refused"] = json!(server::may(ctx, &s).err());
                    // The same way to the same thing, whatever its name.
                    v["known"] = json!(known.iter().any(|k| {
                        (&k.server.command, &k.server.args, &k.server.url)
                            == (&s.command, &s.args, &s.url)
                    }));
                }
                v
            })
            .collect();
        Ok(json!({ "found": list }))
    }

    async fn take(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            file: PathBuf,
            name: String,
            #[serde(default)]
            project: Option<PathBuf>,
            /// Another name here, when that one is taken.
            #[serde(default, rename = "as")]
            as_name: Option<String>,
            #[serde(flatten)]
            of: Roots,
        }
        let p: P = params(p)?;
        let list = tokio::task::spawn_blocking(move || found::all(home().as_deref(), &p.of.roots))
            .await
            .map_err(|e| fail(e.to_string()))?;
        let one = list
            .into_iter()
            .find(|f| f.file == p.file && f.name == p.name && f.project == p.project)
            .ok_or_else(|| fail(format!("`{}` is not there any more", p.name)))?;
        let mut given = one.given;
        if let Some(n) = p.as_name {
            given["name"] = json!(n);
        }
        if let Some(project) = one.project {
            given["projects"] = json!([project]);
        }
        self.keep(ctx, params(given)?, None).await
    }

    async fn set(&self, ctx: &ModuleContext, p: Value) -> R<Value> {
        #[derive(Deserialize)]
        struct P {
            name: String,
            #[serde(default)]
            off: Option<bool>,
            #[serde(default)]
            without: Option<Vec<String>>,
        }
        let p: P = params(p)?;
        let mut s = own(ctx, &p.name).await?.server;
        if let Some(off) = p.off {
            s.off = off;
        }
        if let Some(w) = p.without {
            s.without = w;
        }
        ctx.record("mcp.server.saved", None, json!({ "server": s }))
            .await?;
        if s.off {
            self.hub.stop(ctx, &s.name).await;
        }
        let _ = ctx.emit("mcp.state", json!({ "name": s.name }));
        Ok(json!({ "server": s }))
    }

    async fn remove(&self, ctx: &ModuleContext, name: &str) -> R<Value> {
        let k = own(ctx, name).await?;
        let name = &k.server.name;
        self.hub.stop_signing(name);
        self.hub.stop(ctx, name).await;
        self.hub.forget(ctx, name);
        ctx.record("mcp.server.removed", None, json!({ "name": name }))
            .await?;
        ctx.delete_secret(&Server::key(name))?;
        ctx.delete_secret(&Server::token_key(name))?;
        let _ = ctx.emit("mcp.state", json!({ "name": name }));
        Ok(json!({}))
    }
}

#[async_trait]
impl Module for McpModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.mcp".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(5),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:mcp.*"]),
            },
            permissions: plugin_sdk::Permissions {
                // Wherever the person's servers are.
                network: strings(&["*"]),
                secrets: strings(&["mcp/*", "mcp-token/*"]),
                fs: strings(&["cache:write"]),
                process: true,
                commands: Vec::new(),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["mcp.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        let hub = &self.hub;
        match command {
            "mcp.list" => self.list(ctx).await,
            "mcp.read" => {
                #[derive(Deserialize)]
                struct P {
                    text: String,
                }
                let p: P = params(p)?;
                Ok(json!({ "servers": line::read(&p.text).map_err(fail)? }))
            }
            "mcp.save" | "mcp.try" => {
                #[derive(Deserialize)]
                struct P {
                    server: Given,
                    #[serde(default)]
                    was: Option<String>,
                }
                let p: P = params(p)?;
                if command == "mcp.try" {
                    self.try_out(ctx, p.server, p.was).await
                } else {
                    self.keep(ctx, p.server, p.was).await
                }
            }
            "mcp.set" => self.set(ctx, p).await,
            "mcp.remove" => self.remove(ctx, &params::<Named>(p)?.name).await,
            "mcp.open" => {
                let k = server::find(ctx, &params::<Named>(p)?.name).await?;
                // Anew: what it offers may have changed.
                hub.stop(ctx, &k.server.name).await;
                hub.open(ctx, &k).await?;
                Ok(hub.seen(ctx, &k.server))
            }
            "mcp.close" => {
                hub.stop(ctx, &params::<Named>(p)?.name).await;
                Ok(json!({}))
            }
            "mcp.tools" => self.tools(ctx, &params::<Named>(p)?.name).await,
            "mcp.log" => {
                let k = server::find(ctx, &params::<Named>(p)?.name).await?;
                Ok(json!({ "lines": hub.log(ctx, &k) }))
            }
            "mcp.history" => Self::history(ctx, p).await,
            "mcp.found" => Self::found(ctx, p).await,
            "mcp.take" => self.take(ctx, p).await,
            "mcp.sign_in" => {
                let k = server::find(ctx, &params::<Named>(p)?.name).await?;
                hub.sign_in(ctx, &k).await
            }
            "mcp.sign_in.stop" => {
                let name = params::<Named>(p)?.name;
                hub.stop_signing(&name);
                let _ = ctx.emit("mcp.state", json!({ "name": name }));
                Ok(json!({}))
            }
            "mcp.sign_out" => {
                hub.sign_out(ctx, &params::<Named>(p)?.name).await?;
                Ok(json!({}))
            }
            "mcp.handed" => Self::handed(ctx, p).await,
            "mcp.forward" => {
                #[derive(Deserialize)]
                struct P {
                    #[serde(flatten)]
                    who: Who,
                    method: String,
                    #[serde(default)]
                    params: Value,
                }
                let p: P = params(p)?;
                hub.forward(ctx, &p.who, &p.method, p.params).await
            }
            "mcp.left" => {
                hub.left(ctx, &params::<Who>(p)?).await;
                Ok(json!({}))
            }
            other => Err(fail(format!("unknown command `{other}`"))),
        }
    }

    async fn deactivate(&self) {
        self.hub.close();
    }
}
