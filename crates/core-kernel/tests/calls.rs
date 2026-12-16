#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Module-to-module calls (plugin API 1.5): permission, attribution of
//! what the called command records, and the depth limit.

use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use plugin_sdk::{Attribution, Manifest, Module, ModuleContext, PluginError, async_trait};
use serde_json::{Value, json};

/// Records `notes.added` and can call itself again (for the depth test).
struct Notes;

#[async_trait]
impl Module for Notes {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(
            r#"
            [plugin]
            id = "test.notes"
            version = "0.1.0"
            api = "^1.5"
            kind = "builtin"
            [contributes]
            commands = ["notes.add", "notes.recurse"]
            ledger_events = ["notes.*"]
            "#,
        )
        .unwrap()
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "notes.add" => {
                let seq = ctx.record("notes.added", None, p).await?;
                Ok(json!({ "seq": seq }))
            }
            "notes.recurse" => ctx.invoke("notes.recurse", Value::Null).await,
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

/// Calls `notes.*` for its clients, as itself or for an agent.
struct Caller {
    allowed: &'static str,
}

#[async_trait]
impl Module for Caller {
    fn manifest(&self) -> Manifest {
        Manifest::from_toml(&format!(
            r#"
            [plugin]
            id = "test.caller"
            version = "0.1.0"
            api = "^1.5"
            kind = "builtin"
            [permissions]
            commands = ["{}"]
            [contributes]
            commands = ["caller.plain", "caller.agent", "caller.nested"]
            "#,
            self.allowed
        ))
        .unwrap()
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "caller.plain" => ctx.invoke("notes.add", p).await,
            "caller.agent" => {
                let a = Attribution::new("helper", Some("plan-7"));
                ctx.invoke_as(&a, "notes.add", p).await
            }
            // Runs its own command for an agent; that one calls notes.add
            // with no attribution of its own and inherits the agent.
            "caller.nested" => {
                let a = Attribution::new("outer", None);
                ctx.invoke_as(&a, "caller.plain", p).await
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

async fn kernel(root: &std::path::Path, allowed: &'static str) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![Arc::new(Notes), Arc::new(Caller { allowed })];
    Kernel::start(c).await.unwrap()
}

async fn event(k: &Kernel, seq: i64) -> (String, Option<String>) {
    k.query(move |s| {
        Ok(s.conn().query_row(
            "SELECT actor, corr FROM core_events WHERE seq = ?1",
            [seq],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_are_permitted_attributed_and_bounded() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path(), "notes.add").await;
    let handle = k.handle();
    let plugins = handle.plugins();

    // As the module itself.
    let r = plugins
        .invoke("caller.plain", json!({ "n": 1 }))
        .await
        .unwrap();
    let seq = r["seq"].as_i64().unwrap();
    assert_eq!(event(&k, seq).await, ("plugin:test.notes".to_owned(), None));

    // For an agent, with a correlation id.
    let r = plugins
        .invoke("caller.agent", json!({ "n": 2 }))
        .await
        .unwrap();
    let seq = r["seq"].as_i64().unwrap();
    assert_eq!(
        event(&k, seq).await,
        ("agent:helper".to_owned(), Some("plan-7".to_owned()))
    );

    // The agent carries through a nested call that names none.
    let r = plugins
        .invoke("caller.nested", json!({ "n": 3 }))
        .await
        .unwrap();
    let seq = r["seq"].as_i64().unwrap();
    assert_eq!(event(&k, seq).await.0, "agent:outer");

    // A client call afterwards is the user's again.
    let r = plugins
        .invoke("notes.add", json!({ "n": 4 }))
        .await
        .unwrap();
    let seq = r["seq"].as_i64().unwrap();
    assert_eq!(event(&k, seq).await.0, "plugin:test.notes");

    // A module calling itself in a loop is cut off.
    let e = plugins
        .invoke("notes.recurse", Value::Null)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("modules deep"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn undeclared_commands_are_refused() {
    let t = tempfile::tempdir().unwrap();
    let k = kernel(t.path(), "other.*").await;
    let e = k
        .handle()
        .plugins()
        .invoke("caller.plain", json!({}))
        .await
        .unwrap_err();
    assert!(matches!(e, PluginError::PermissionDenied { .. }), "{e}");
    assert!(e.to_string().contains("notes.add"), "{e}");
}
