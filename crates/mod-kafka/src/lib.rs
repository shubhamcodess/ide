//! Built-in module for Kafka (northstar §13, Phase 7).
//!
//! Cluster profiles with enterprise sign-in (TLS with corporate CAs,
//! mutual TLS, SASL PLAIN/SCRAM, OAuth bearer tokens), secrets in the
//! keychain, and read-only-by-default safety for any cluster that is not on
//! this machine. Topics, consuming from any point with filters and
//! Avro/JSON Schema decoding through the Schema Registry, producing with
//! templates and saved messages, consumer-group lag and guarded offset
//! resets, Kafka Streams topologies from a running app, a supervised local
//! broker, and links from topics to the code that produces and consumes
//! them.
//!
//! Only the public plugin contract is used (rule M2).

pub mod avro;
pub mod base64;
mod broker;
pub mod client;
pub mod cluster;
pub mod codec;
pub mod links;
mod module;
mod projection;
pub mod registry;
pub mod template;
pub mod topology;

use std::sync::Arc;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub use cluster::Cluster;
pub use projection::KafkaProjector;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "kafka.cluster.save",
    "kafka.cluster.remove",
    "kafka.cluster.list",
    "kafka.cluster.get",
    "kafka.cluster.test",
    "kafka.secret.set",
    "kafka.topics",
    "kafka.topic.describe",
    "kafka.topic.configs",
    "kafka.topic.create",
    "kafka.topic.delete",
    "kafka.consume",
    "kafka.consume.stop",
    "kafka.exports",
    "kafka.produce",
    "kafka.replay",
    "kafka.collection.save",
    "kafka.collection.remove",
    "kafka.collection.list",
    "kafka.collection.send",
    "kafka.schema",
    "kafka.groups",
    "kafka.group.lag",
    "kafka.group.reset",
    "kafka.topology",
    "kafka.links",
    "kafka.broker.install",
    "kafka.broker.start",
    "kafka.broker.stop",
    "kafka.broker.status",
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

/// The Kafka module.
#[derive(Debug, Default)]
pub struct KafkaModule {
    inner: Arc<module::Inner>,
}

impl KafkaModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(KafkaProjector)])
    }
}

#[async_trait]
impl Module for KafkaModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.kafka".to_owned(),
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
                on: strings(&["panel:kafka", "command:kafka.*"]),
            },
            permissions: plugin_sdk::Permissions {
                // Brokers and registries are whatever the user configures;
                // each one is still checked before it is contacted.
                network: strings(&["*"]),
                secrets: strings(&["kafka/*"]),
                fs: strings(&["worktrees:read", "cache:write", "toolchains:write"]),
                process: true,
                commands: strings(&["run.logs"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["kafka.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        module::invoke(&self.inner, ctx, command, p).await
    }

    async fn deactivate(&self) {
        self.inner.close();
    }
}
