//! Built-in module for Kubernetes (ADR-0088).
//!
//! Everything goes through the person's own `kubectl`, so each way of
//! signing in that works in their terminal works here. Nothing here changes
//! a cluster: it lists, describes, follows logs and forwards ports; for
//! the rest there is a terminal that is set to the same cluster. Connections
//! are kept under a name. One process watches while a window asks, and ends
//! soon after nobody does.
//!
//! Only the public plugin contract is used (rule M2).

mod around;
pub mod config;
mod forward;
mod logs;
mod module;
mod projection;
pub mod shrink;
mod tool;
pub mod usage;
mod watch;

use std::sync::Arc;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use projection::KubeProjector;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "kube.tool",
    "kube.look",
    "kube.save",
    "kube.remove",
    "kube.list",
    "kube.again",
    "kube.test",
    "kube.namespaces",
    "kube.overview",
    "kube.things",
    "kube.usage",
    "kube.around",
    "kube.text",
    "kube.data",
    "kube.log.open",
    "kube.log.read",
    "kube.log.close",
    "kube.forward",
    "kube.forward.stop",
    "kube.forwards",
    "kube.shell",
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

pub(crate) fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The Kubernetes module.
#[derive(Debug, Default)]
pub struct KubeModule {
    inner: Arc<module::Inner>,
}

impl KubeModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(KubeProjector)])
    }
}

#[async_trait]
impl Module for KubeModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.kube".to_owned(),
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
                on: strings(&["panel:kube", "command:kube.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(usage::HOSTS),
                secrets: Vec::new(),
                fs: strings(&["clusters:write"]),
                process: true,
                commands: Vec::new(),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["kube.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        module::invoke(&self.inner, ctx, command, p).await
    }

    async fn deactivate(&self) {
        self.inner.close().await;
    }
}
