//! Built-in module for databases (northstar §20 U6c, ADR-0082).
//!
//! Connections are found where the services have them: in what a run setting
//! starts with, in `application` files, in containers that run. A small JVM
//! with the project's own JDBC driver talks to them, started when the first
//! is opened and ended when none is used. Everything only reads until
//! writing is allowed for the connection; passwords are read when a
//! connection is opened and never shown.
//!
//! Only the public plugin contract is used (rule M2).

pub mod catalog;
pub mod connection;
mod export;
pub mod found;
mod helper;
mod migrations;
mod module;
mod projection;
pub mod sql;
pub mod url;

use std::sync::{Arc, Mutex};

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use projection::DbProjector;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "db.list",
    "db.save",
    "db.remove",
    "db.secret.set",
    "db.test",
    "db.open",
    "db.close",
    "db.tables",
    "db.table",
    "db.objects",
    "db.parts",
    "db.object",
    "db.statement",
    "db.statements",
    "db.query",
    "db.more",
    "db.stop",
    "db.write",
    "db.export",
    "db.exports",
    "db.export.stop",
    "db.migrations",
];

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

/// The databases module.
#[derive(Debug, Default)]
pub struct DbModule {
    inner: Arc<module::Inner>,
    reaper: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl DbModule {
    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::default()), vec![Box::new(DbProjector)])
    }
}

#[async_trait]
impl Module for DbModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.db".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(6),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["panel:db", "command:db.*"]),
            },
            permissions: plugin_sdk::Permissions {
                // The helper connects where the person or the service says.
                network: strings(&["*"]),
                // `run/*`: a service's password is used where the service
                // has it, instead of being kept a second time.
                secrets: strings(&["db/*", "run/*"]),
                fs: strings(&["worktrees:read", "cache:write"]),
                process: true,
                commands: strings(&[
                    "run.list",
                    "run.profile.list",
                    "run.profile.get",
                    "run.env",
                    "run.logs",
                    "build.classpath",
                    "containers.list",
                    "containers.inspect",
                    "containers.exec",
                ]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["db.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        {
            let mut r = helper::lock(&self.reaper);
            if r.as_ref().is_none_or(tokio::task::JoinHandle::is_finished) {
                *r = Some(module::reaper(&self.inner, ctx));
            }
        }
        module::invoke(&self.inner, ctx, command, p).await
    }

    async fn deactivate(&self) {
        if let Some(r) = helper::lock(&self.reaper).take() {
            r.abort();
        }
        self.inner.close().await;
    }
}
