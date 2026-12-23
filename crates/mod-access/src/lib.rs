//! Organisations, their keys, and which key a repository uses (northstar
//! §9.6, ADR-0044).
//!
//! A key is a token, the GitHub CLI's sign-in, a GitHub App or an SSH key. It
//! belongs to an organisation the person names. Which one a repository uses is
//! found by itself the first time an operation needs it, and kept; a rule for
//! the repository, its service group, its owner or the whole server says so
//! beforehand. No command ever answers with a key: git's module and the
//! catalog read it from the secret store by the name given here.

pub mod explain;
mod keys;
mod projection;
pub mod ssh;
mod using;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use host_github::HostError;
use plugin_sdk::{Manifest, Module, ModuleContext, Peek, PluginError, Secret, async_trait};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use projection::AccessProjector;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "access.list",
    "access.found",
    "access.org.save",
    "access.org.remove",
    "access.key.add",
    "access.key.edit",
    "access.key.check",
    "access.key.remove",
    "access.bind",
    "access.unbind",
    "access.for",
    "access.api",
    "access.here",
    "access.repo",
    "access.explain",
    "access.lend",
    "access.ssh.upload",
    "access.gist",
];

pub(crate) type R<T> = Result<T, PluginError>;

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

pub(crate) fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

/// Runs waiting work (the network, a process) off the async threads.
pub(crate) async fn blocking<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))
}

/// Looks for a secret beside the other work, and never stops to ask the person.
pub(crate) async fn look(ctx: &ModuleContext, key: String) -> R<Peek> {
    let ctx = ctx.clone();
    blocking(move || ctx.peek_secret(&key)).await?
}

/// Reads a secret after a click: the keychain may ask the person first. It is
/// open for the rest of the run then.
pub(crate) async fn unlock(ctx: &ModuleContext, key: String) -> R<Option<Secret>> {
    let ctx = ctx.clone();
    blocking(move || ctx.secret(&key)).await?
}

/// What is known of a key; never the key.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Key {
    pub id: String,
    pub org: String,
    pub name: String,
    /// `token`, `gh`, `app` or `ssh`.
    pub kind: String,
    pub server: String,
    /// API address; empty for SSH.
    pub api: String,
    pub login: Option<String>,
    /// Rights of a classic token; `None` when GitHub does not list them.
    pub scopes: Option<Vec<String>>,
    pub expires: Option<String>,
    /// SSH: the private key's file.
    pub path: Option<String>,
    pub app_id: Option<String>,
    pub installation: Option<u64>,
}

impl Key {
    pub fn ssh(&self) -> bool {
        self.kind == "ssh"
    }

    /// Where its token lies in the secret store. That of the GitHub CLI stays
    /// with it and is asked for when it is needed.
    pub fn secret(&self) -> String {
        match &self.login {
            Some(l) if self.kind == "gh" => host_github::borrow::name(&self.server, l),
            _ => self.copy(),
        }
    }

    /// Where a token given to this program lies.
    pub fn copy(&self) -> String {
        format!("catalog/{}", self.id)
    }

    /// Where the private key of an App lies.
    pub fn pem(&self) -> String {
        format!("access/{}", self.id)
    }
}

/// What a key may do in a repository, and when that was asked.
#[derive(Debug, Clone)]
pub(crate) struct Rights {
    pub at: u64,
    pub answer: Value,
}

/// The access module.
#[derive(Debug, Default)]
pub struct AccessModule {
    /// When the hourly token of an App's key ends (Unix time).
    hours: Mutex<HashMap<String, u64>>,
    /// Rights by key and repository.
    rights: Mutex<HashMap<(String, String), Rights>>,
    /// Refusals of a moment ago, for the overview of a workspace.
    misses: Mutex<HashMap<(String, String), (u64, Value)>>,
    /// What a server last said to a key: whether it takes it.
    takes: Mutex<HashMap<String, bool>>,
    /// Keys that the keychain would not give without asking the person.
    locked: Mutex<HashSet<String>>,
    /// One question at a time decides on a repository's key.
    deciding: tokio::sync::Mutex<()>,
}

pub(crate) fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// All keys, by id.
pub(crate) async fn all_keys(ctx: &ModuleContext) -> R<Vec<Key>> {
    Ok(ctx
        .query("SELECT data FROM access_keys ORDER BY id", Vec::new())
        .await?
        .iter()
        .filter_map(|r| serde_json::from_str(r.get("data")?.as_str()?).ok())
        .collect())
}

pub(crate) async fn one_key(ctx: &ModuleContext, id: &str) -> R<Key> {
    all_keys(ctx)
        .await?
        .into_iter()
        .find(|k| k.id == id)
        .ok_or_else(|| fail(format!("no key `{id}`")))
}

impl AccessModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(AccessProjector)])
    }

    /// Keeps what an answer says about the key itself. Only 401 is about it:
    /// "not found" and "forbidden" are said to a key the server knows.
    pub(crate) fn heard<T>(&self, k: &Key, got: &Result<T, HostError>) {
        if matches!(got, Err(HostError::Locked { .. })) {
            held(&self.locked).insert(k.id.clone());
            return;
        }
        held(&self.locked).remove(&k.id);
        let takes = match got {
            Ok(_) => true,
            Err(HostError::Refused { status, .. }) => *status != 401,
            Err(_) => return,
        };
        held(&self.takes).insert(k.id.clone(), takes);
    }

    /// What was known of a key is no longer true.
    pub(crate) fn forget(&self, id: &str) {
        held(&self.rights).retain(|(k, _), _| k != id);
        held(&self.misses).retain(|(k, _), _| k != id);
        held(&self.takes).remove(id);
        held(&self.locked).remove(id);
    }

    /// The token of a key, ready to use: an App's is fetched again when its
    /// hour is nearly over.
    pub(crate) async fn token(&self, ctx: &ModuleContext, k: &Key) -> R<Result<Secret, HostError>> {
        if k.kind == "app" {
            let ends = held(&self.hours).get(&k.id).copied().unwrap_or(0);
            if ends < host_github::now() + 300 {
                let pem = match look(ctx, k.pem()).await? {
                    Peek::Here(s) => s,
                    Peek::Locked => {
                        return Ok(Err(HostError::Locked {
                            name: k.name.clone(),
                        }));
                    }
                    Peek::Absent => {
                        return Err(fail(format!(
                            "the private key of {} is gone; add it again",
                            k.name
                        )));
                    }
                };
                ctx.check_network(&k.server)?;
                let (api, app, inst) = (
                    k.api.clone(),
                    k.app_id.clone().unwrap_or_default(),
                    k.installation.unwrap_or(0),
                );
                let minted =
                    match blocking(move || host_github::app::mint(&api, &app, inst, &pem)).await? {
                        Ok(m) => m,
                        Err(e) => return Ok(Err(e)),
                    };
                ctx.set_secret(&k.secret(), minted.token.clone())?;
                // GitHub gives an hour; count fifty minutes from now.
                held(&self.hours).insert(k.id.clone(), host_github::now() + 3000);
                return Ok(Ok(minted.token));
            }
        }
        // Gone from the keychain is the same to the person as ended: renew it.
        Ok(match look(ctx, k.secret()).await? {
            Peek::Here(s) => Ok(s),
            Peek::Locked => Err(HostError::Locked {
                name: k.name.clone(),
            }),
            Peek::Absent => Err(HostError::Refused {
                status: 401,
                message: if k.kind == "gh" {
                    format!("the GitHub CLI is no longer signed in as {}", k.name)
                } else {
                    format!("the key {} is no longer in the keychain", k.name)
                },
                sso: None,
                accepted: None,
            }),
        })
    }

    /// A client of the key's server.
    pub(crate) async fn client(
        &self,
        ctx: &ModuleContext,
        k: &Key,
    ) -> R<Result<host_github::Client, HostError>> {
        ctx.check_network(&k.server)?;
        Ok(match self.token(ctx, k).await? {
            Ok(t) => host_github::Client::new(&k.api, &k.id, t),
            Err(e) => Err(e),
        })
    }
}

#[async_trait]
impl Module for AccessModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.access".to_owned(),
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
                on: strings(&["command:access.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(&["*"]),
                secrets: strings(&["catalog/*", "access/*", "gh/*"]),
                fs: Vec::new(),
                process: true,
                commands: strings(&["catalog.source.add", "catalog.source.remove"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["access.*"]),
            },
        }
    }

    async fn activate(&self, ctx: &ModuleContext) -> R<()> {
        keys::adopt(ctx).await
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "access.list" => keys::list(self, ctx).await,
            "access.found" => keys::found(ctx).await,
            "access.org.save" => keys::org_save(ctx, p).await,
            "access.org.remove" => keys::org_remove(ctx, p).await,
            "access.key.add" => keys::add(self, ctx, p).await,
            "access.key.edit" => keys::edit(ctx, p).await,
            "access.key.check" => keys::check(self, ctx, p).await,
            "access.key.remove" => keys::remove(ctx, p).await,
            "access.bind" => using::bind(ctx, p).await,
            "access.unbind" => using::unbind(ctx, p).await,
            "access.for" => using::which(self, ctx, p).await,
            "access.repo" => using::repo(self, ctx, p).await,
            "access.api" => using::api(self, ctx, p).await,
            "access.here" => using::here(self, ctx, p).await,
            "access.explain" => using::explain(self, ctx, p).await,
            "access.lend" => using::lend(self, ctx, p).await,
            "access.ssh.upload" => using::ssh_upload(self, ctx, p).await,
            "access.gist" => using::gist(self, ctx, p).await,
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}
