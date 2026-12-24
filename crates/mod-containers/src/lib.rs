//! Built-in module for containers (northstar §14, Phase 8).
//!
//! Talks only to the Docker Engine API, so any engine that serves it works:
//! Podman (rootless on Linux, a machine on macOS and Windows), Docker
//! Engine (on Linux or inside WSL2), Colima, or a team's remote engine over
//! TLS. Docker Desktop is never assumed. The engine, or the small VM it
//! runs in, is started only when a container is needed and stopped again
//! once no containers run. Containers get memory and CPU caps, ports bound
//! to loopback, and can come from saved profiles, compose files or run
//! groups beside JVM services.
//!
//! Only the public plugin contract is used (rule M2).

pub mod compose;
pub mod engine;
mod look;
mod module;
mod projection;
pub mod spec;
mod stock;

use std::sync::Arc;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use projection::ContainersProjector;
pub use spec::Spec;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "containers.engines",
    "containers.engine.info",
    "containers.engine.setup",
    "containers.engine.start",
    "containers.engine.stop",
    "containers.profile.save",
    "containers.profile.remove",
    "containers.profile.list",
    "containers.profile.get",
    "containers.start",
    "containers.stop",
    "containers.restart",
    "containers.remove",
    "containers.list",
    "containers.inspect",
    "containers.logs",
    "containers.exec",
    "containers.stats",
    "containers.pause",
    "containers.kill",
    "containers.images",
    "containers.image.inspect",
    "containers.pull",
    "containers.stock",
    "containers.image.tag",
    "containers.image.remove",
    "containers.volume.remove",
    "containers.network.remove",
    "containers.cache.clear",
    "containers.registry.login",
    "containers.secret.set",
    "containers.compose.up",
    "containers.compose.services",
    "containers.compose.stop",
    "containers.compose.down",
    "containers.compose.ps",
    "containers.compose.import",
    "containers.group.start",
    "containers.group.stop",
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

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// The containers module.
#[derive(Debug, Default)]
pub struct ContainersModule {
    inner: Arc<module::Inner>,
}

impl ContainersModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(ContainersProjector)])
    }
}

#[async_trait]
impl Module for ContainersModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.containers".to_owned(),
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
                on: strings(&["panel:containers", "command:containers.*"]),
            },
            permissions: plugin_sdk::Permissions {
                // A remote engine is whatever the user configures; it is
                // still checked before it is contacted.
                network: strings(&["*"]),
                secrets: strings(&["containers/*"]),
                fs: strings(&["worktrees:read", "cache:write"]),
                process: true,
                commands: Vec::new(),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["containers.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        module::invoke(&self.inner, ctx, command, p).await
    }

    async fn activate(&self, ctx: &ModuleContext) -> R<()> {
        module::activate(&self.inner, ctx);
        Ok(())
    }

    async fn deactivate(&self) {
        module::deactivate(&self.inner).await;
    }
}
