#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Kernel end-to-end: the ledger is the source of truth. Delete derived
//! state and caches, restart, and everything comes back.

use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig, KernelError};
use core_ledger::{Actor, EventDraft, LedgerEvent};
use core_secrets::MemoryStore;
use core_settings::Paths;
use core_state::rusqlite::{Transaction, params};
use core_state::{Projector, RebuildSource, StateError, StateStore};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

struct KvProjector;

impl Projector for KvProjector {
    fn namespace(&self) -> &str {
        "kv"
    }
    fn version(&self) -> u32 {
        1
    }
    fn migrations(&self) -> &[&str] {
        &["CREATE TABLE kv_items (k TEXT PRIMARY KEY, v TEXT NOT NULL);"]
    }
    fn apply(&self, tx: &Transaction<'_>, e: &LedgerEvent) -> Result<(), StateError> {
        if e.event_type == "kv.set" {
            let k = e.data["k"].as_str().unwrap_or_default();
            tx.execute(
                "INSERT INTO kv_items (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![k, e.data["v"].to_string()],
            )?;
        }
        Ok(())
    }
}

fn config(root: &std::path::Path, api: bool) -> KernelConfig {
    let mut c = KernelConfig::new(Paths::under(root));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = api;
    c.snapshot_every = 0;
    c.projectors = vec![Box::new(KvProjector)];
    c
}

type Dump = (Vec<(String, String)>, Vec<(i64, String, String)>);

fn dump(s: &StateStore) -> Result<Dump, StateError> {
    let kv = s
        .conn()
        .prepare("SELECT k, v FROM kv_items ORDER BY k")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let ev = s
        .conn()
        .prepare("SELECT seq, module, type FROM core_events ORDER BY seq")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((kv, ev))
}

#[tokio::test(flavor = "multi_thread")]
async fn state_is_rebuilt_from_ledger_after_deleting_state_and_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let kernel = Kernel::start(config(root, false)).await.unwrap();
    for i in 0..50 {
        kernel
            .record(EventDraft::new(
                Actor::user(),
                "kv",
                "kv.set",
                json!({ "k": format!("key{}", i % 7), "v": i }),
            ))
            .await
            .unwrap();
    }
    #[cfg(unix)]
    {
        let spec =
            core_supervisor::ProcessSpec::new("echo-1", "tool", "/bin/sh").args(["-c", "echo hi"]);
        kernel.supervisor().start(spec).await.unwrap();
        kernel
            .supervisor()
            .wait_exit("echo-1", std::time::Duration::from_secs(10))
            .await
            .unwrap();
    }
    let before = kernel.query(dump).await.unwrap();
    assert_eq!(before.0.len(), 7);
    kernel.shutdown().await.unwrap();

    // Delete derived state and cache: restored from the shutdown snapshot.
    let paths = Paths::under(root);
    std::fs::remove_file(&paths.state_db).unwrap();
    let _ = std::fs::remove_dir_all(&paths.cache);
    let kernel = Kernel::start(config(root, false)).await.unwrap();
    assert!(matches!(
        kernel.report().state.source,
        RebuildSource::Snapshot(_)
    ));
    let after = kernel.query(dump).await.unwrap();
    assert_eq!(after.0, before.0);
    // Same history, plus kernel.stopped / kernel.started from the restarts.
    assert_eq!(&after.1[..before.1.len()], &before.1[..]);
    kernel.shutdown().await.unwrap();

    // Delete state, cache and every snapshot: full replay from segments.
    std::fs::remove_file(&paths.state_db).unwrap();
    let _ = std::fs::remove_dir_all(&paths.cache);
    std::fs::remove_dir_all(paths.ledger.join("snapshots")).unwrap();
    let kernel = Kernel::start(config(root, false)).await.unwrap();
    assert_eq!(kernel.report().state.source, RebuildSource::FullReplay);
    let replayed = kernel.query(dump).await.unwrap();
    assert_eq!(replayed.0, before.0);
    assert_eq!(&replayed.1[..before.1.len()], &before.1[..]);
    assert!(
        replayed
            .1
            .iter()
            .any(|(_, m, t)| m == "process" && t == "process.state_changed")
            || cfg!(not(unix))
    );
    kernel.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn second_instance_on_same_root_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let first = Kernel::start(config(tmp.path(), false)).await.unwrap();
    let second = Kernel::start(config(tmp.path(), false)).await;
    assert!(matches!(second, Err(KernelError::AlreadyRunning(_))));
    first.shutdown().await.unwrap();
    let again = Kernel::start(config(tmp.path(), false)).await.unwrap();
    again.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn api_requires_token_and_records_through_ledger() {
    let tmp = tempfile::tempdir().unwrap();
    let kernel = Kernel::start(config(tmp.path(), true)).await.unwrap();
    let endpoint: core_kernel::Endpoint =
        serde_json::from_slice(&std::fs::read(kernel.endpoint_path()).unwrap()).unwrap();

    let (mut ws, _) = tokio_tungstenite::connect_async(&endpoint.url)
        .await
        .unwrap();
    let call = |id: u64, method: &str, params: Value| {
        Message::text(
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        )
    };
    async fn next(
        ws: &mut (impl StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin),
    ) -> Value {
        loop {
            if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
                return serde_json::from_str(&t).unwrap();
            }
        }
    }

    // Wrong token: refused.
    ws.send(call(1, "session.authenticate", json!({"token": "nope"})))
        .await
        .unwrap();
    let r = next(&mut ws).await;
    assert!(r.get("error").is_some(), "{r}");

    let (mut ws, _) = tokio_tungstenite::connect_async(&endpoint.url)
        .await
        .unwrap();
    ws.send(call(
        1,
        "session.authenticate",
        json!({"token": endpoint.token}),
    ))
    .await
    .unwrap();
    assert!(next(&mut ws).await.get("result").is_some());

    // It starts no program for a client, and does not let one say who may come.
    for (method, params) in [
        ("process.start", json!({"id": "x", "program": "true"})),
        (
            "settings.set",
            json!({"key": "api.allowed_origins", "value": ["https://example.com"]}),
        ),
        ("settings.set", json!({"key": "api", "value": {}})),
        ("settings.reset", json!({"key": "api.port"})),
    ] {
        ws.send(call(9, method, params)).await.unwrap();
        let r = next(&mut ws).await;
        assert!(r.get("error").is_some(), "{method}: {r}");
    }

    ws.send(call(2, "kernel.info", json!({}))).await.unwrap();
    let info = next(&mut ws).await;
    assert_eq!(info["result"]["version"], core_product::VERSION);

    ws.send(call(
        3,
        "ledger.record",
        json!({"module": "kernel", "type": "kernel.fake", "data": {}}),
    ))
    .await
    .unwrap();
    assert_eq!(next(&mut ws).await["error"]["code"], -32003);

    ws.send(call(
        4,
        "ledger.record",
        json!({"module": "kv", "type": "kv.set", "data": {"k": "a", "v": 1}}),
    ))
    .await
    .unwrap();
    let seq = next(&mut ws).await["result"]["seq"].as_u64().unwrap();
    assert!(seq > 0);

    ws.send(call(5, "ledger.query", json!({"module": "kv"})))
        .await
        .unwrap();
    let rows = next(&mut ws).await;
    assert_eq!(rows["result"].as_array().unwrap().len(), 1);

    ws.send(call(6, "ledger.verify", json!({}))).await.unwrap();
    assert_eq!(next(&mut ws).await["result"]["ok"], true);

    ws.send(call(
        7,
        "settings.set",
        json!({"key": "editor.keymap", "value": "vscode"}),
    ))
    .await
    .unwrap();
    assert!(next(&mut ws).await.get("result").is_some());
    ws.send(call(8, "settings.get", json!({"key": "editor.keymap"})))
        .await
        .unwrap();
    assert_eq!(next(&mut ws).await["result"]["value"], "vscode");
    ws.send(call(9, "settings.reset", json!({"key": "editor.keymap"})))
        .await
        .unwrap();
    assert!(next(&mut ws).await.get("result").is_some());
    ws.send(call(10, "settings.get", json!({"key": "editor.keymap"})))
        .await
        .unwrap();
    assert_ne!(next(&mut ws).await["result"]["value"], "vscode");

    // A client may ask for the end; whoever runs the kernel then ends it.
    ws.send(call(11, "kernel.stop", json!({}))).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), kernel.stop_asked())
        .await
        .unwrap();

    drop(ws);
    let path = kernel.endpoint_path();
    kernel.shutdown().await.unwrap();
    assert!(!path.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_api_comes_back_at_its_port_when_that_is_free() {
    let tmp = tempfile::tempdir().unwrap();
    let url = |k: &Kernel| {
        let e: core_kernel::Endpoint =
            serde_json::from_slice(&std::fs::read(k.endpoint_path()).unwrap()).unwrap();
        (e.url, e.token)
    };
    let k = Kernel::start(config(tmp.path(), true)).await.unwrap();
    let first = url(&k);
    k.shutdown().await.unwrap();
    let k = Kernel::start(config(tmp.path(), true)).await.unwrap();
    let again = url(&k);
    k.shutdown().await.unwrap();
    assert_eq!(first.0, again.0);
    assert_ne!(first.1, again.1, "each start has a token of its own");

    // Another program took it meanwhile: any other will do.
    let _taken = std::net::TcpListener::bind(first.0.trim_start_matches("ws://")).unwrap();
    let k = Kernel::start(config(tmp.path(), true)).await.unwrap();
    assert_ne!(url(&k).0, first.0);
    k.shutdown().await.unwrap();
}
