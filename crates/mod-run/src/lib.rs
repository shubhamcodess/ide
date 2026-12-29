//! Built-in module for running JVM services (northstar §12, Phase 5).
//!
//! Profiles say how to run one service; they are ledger events (so they
//! rebuild with the workspace) and can be shared as TOML files. A start
//! layers environment and properties (profile → workspace → service group →
//! this run → secrets), picks free ports, applies the dev JVM profile and a
//! shared class-data archive, asks the memory governor, and launches
//! `java -cp <cached classpath> <main>` under the supervisor; the build
//! tool's run task is the fallback. Logs are kept per run with levels, JSON
//! fields and stack frames linked to source. A freeze is a CRaC checkpoint
//! where the runtime supports it, else a stop with a fast restart.
//!
//! Only the public plugin contract is used (rule M2).

mod detect;
mod governor;
mod ides;
mod jvm;
mod logs;
mod network;
mod perf;
mod plain;
mod processes;
mod profile;
mod projection;
mod runner;
mod sys;

use std::sync::Arc;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use governor::{Seat, admit, budget_mb};
pub use logs::{Frame, Line, Log, parse_frame};
pub use profile::{Effective, Kind, Launch, Layer, LayerSpec, PortSpec, Profile, Ready};
pub use projection::RunProjector;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "run.profile.save",
    "run.profile.remove",
    "run.profile.list",
    "run.profile.get",
    "run.profile.export",
    "run.profile.import",
    "run.layer.save",
    "run.layer.remove",
    "run.layer.list",
    "run.secret.set",
    "run.detect",
    "run.source",
    "run.jdks",
    "run.ides",
    "run.adopt",
    "run.env",
    "run.plan",
    "run.start",
    "run.stop",
    "run.restart",
    "run.freeze",
    "run.thaw",
    "run.list",
    "run.logs",
    "run.input",
    "run.hints",
    "run.threads",
    "run.heap",
    "run.heap.dump",
    "run.record.start",
    "run.record.stop",
    "run.record.discard",
    "run.record.open",
    "run.recordings",
    "run.recordings.remove",
    "run.usage",
    "run.request",
    "run.actuator",
    "run.address",
    "run.processes",
    "run.process.debug",
    "run.outside",
    "run.outside.stop",
    "run.group.save",
    "run.group.remove",
    "run.group.list",
    "run.group.start",
    "run.group.stop",
    "run.governor",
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

/// The run module.
#[derive(Debug)]
pub struct RunModule {
    runner: Arc<runner::Runner>,
}

impl Default for RunModule {
    fn default() -> Self {
        Self::new()
    }
}

impl RunModule {
    /// A fresh module that finds JDKs the usual way.
    #[must_use]
    pub fn new() -> Self {
        Self::with_probe(mod_toolchains::Probe::from_env())
    }

    /// A module with its own JDK probe (tests).
    #[must_use]
    pub fn with_probe(probe: mod_toolchains::Probe) -> Self {
        Self {
            runner: Arc::new(runner::Runner::new(probe)),
        }
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(RunProjector)])
    }
}

#[async_trait]
impl Module for RunModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.run".to_owned(),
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
                on: strings(&["panel:run", "command:run.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(&["localhost:*", "127.0.0.1:*"]),
                secrets: strings(&["run/*"]),
                fs: strings(&["repos:read", "worktrees:read", "cache:write"]),
                process: true,
                // Containers that start and stop with run groups.
                commands: strings(&[
                    "containers.profile.list",
                    "containers.compose.*",
                    "containers.list",
                    "containers.start",
                    "containers.stop",
                    // Which lines an application runs.
                    "test.coverage.begin",
                    "test.coverage.end",
                ]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["run.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        runner::invoke(&self.runner, ctx, command, p).await
    }

    async fn activate(&self, ctx: &ModuleContext) -> R<()> {
        self.runner.remember(ctx);
        Ok(())
    }

    async fn deactivate(&self) {
        self.runner.stop_all().await;
    }
}
