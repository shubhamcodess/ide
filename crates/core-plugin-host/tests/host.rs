#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use core_events::{BusSink, EventBus};
use core_plugin_host::{ModuleState, PluginHost};
use plugin_sdk::{HostServices, Manifest, Module, ModuleContext, PluginError, Secret, async_trait};
use serde_json::{Value, json};

#[derive(Debug)]
struct Services;
#[async_trait]
impl HostServices for Services {
    fn secret(&self, key: &str) -> Result<Option<Secret>, String> {
        Ok(Some(Secret::new(format!("value-of-{key}"))))
    }
    fn emit(&self, _: &str, _: &str, _: Value) {}
    fn setting(&self, _: &str) -> Option<Value> {
        None
    }
}

struct Hello {
    activations: Arc<AtomicU32>,
}

#[async_trait]
impl Module for Hello {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(
            r#"
            [plugin]
            id = "dev.sample.hello"
            version = "0.1.0"
            api = "^1"
            kind = "builtin"
            [activation]
            on = ["panel:hello", "file:*.hello"]
            [permissions]
            secrets = ["hello/*"]
            [contributes]
            commands = ["hello.greet", "hello.read-secret", "hello.boom"]
            ledger_events = ["hello.*"]
            "#,
        )
        .unwrap()
    }

    async fn activate(&self, _: &ModuleContext) -> Result<(), PluginError> {
        self.activations.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        params: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "hello.greet" => Ok(json!(format!(
                "hello, {}",
                params["name"].as_str().unwrap_or("world")
            ))),
            "hello.read-secret" => {
                let key = params["key"].as_str().unwrap_or_default();
                Ok(json!(ctx.secret(key)?.map(|s| s.expose().len())))
            }
            "hello.boom" => panic!("module bug"),
            _ => Err(PluginError::UnknownCommand(command.to_owned())),
        }
    }
}

fn host() -> (PluginHost, Arc<AtomicU32>) {
    let host = PluginHost::new(Arc::new(Services), Arc::new(BusSink(EventBus::new(16))));
    let activations = Arc::new(AtomicU32::new(0));
    host.register(Arc::new(Hello {
        activations: activations.clone(),
    }))
    .unwrap();
    (host, activations)
}

#[tokio::test]
async fn activation_is_lazy_and_happens_once() {
    let (host, activations) = host();
    assert_eq!(
        activations.load(Ordering::SeqCst),
        0,
        "registering runs no module code"
    );
    assert_eq!(host.list().await[0].state, ModuleState::Registered);
    assert_eq!(
        host.invoke("hello.greet", json!({"name": "dev"}))
            .await
            .unwrap(),
        json!("hello, dev")
    );
    host.invoke("hello.greet", json!({})).await.unwrap();
    assert_eq!(activations.load(Ordering::SeqCst), 1);
    assert_eq!(host.list().await[0].state, ModuleState::Active);
}

#[tokio::test]
async fn triggers_activate_matching_modules() {
    let (host, activations) = host();
    assert!(host.fire("panel:other").await.is_empty());
    assert_eq!(host.fire("file:src/x.hello").await, ["dev.sample.hello"]);
    assert_eq!(activations.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn undeclared_capabilities_are_denied() {
    let (host, _) = host();
    assert_eq!(
        host.invoke("hello.read-secret", json!({"key": "hello/token"}))
            .await
            .unwrap(),
        json!(20)
    );
    let denied = host
        .invoke("hello.read-secret", json!({"key": "github/work"}))
        .await
        .unwrap_err();
    assert!(
        matches!(denied, PluginError::PermissionDenied { .. }),
        "{denied}"
    );
}

#[tokio::test]
async fn a_panicking_module_is_disabled_and_the_host_survives() {
    let (host, _) = host();
    let err = host.invoke("hello.boom", json!({})).await.unwrap_err();
    assert!(matches!(err, PluginError::Disabled { .. }));
    assert!(matches!(
        host.invoke("hello.greet", json!({})).await,
        Err(PluginError::Disabled { .. })
    ));
    assert!(matches!(
        host.list().await[0].state,
        ModuleState::Disabled(_)
    ));
    assert!(matches!(
        host.invoke("nobody.home", json!({})).await,
        Err(PluginError::UnknownCommand(_))
    ));
}

#[tokio::test]
async fn duplicates_are_rejected() {
    let (host, a) = host();
    assert!(host.register(Arc::new(Hello { activations: a })).is_err());
}
