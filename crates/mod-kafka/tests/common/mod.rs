#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
//! Shared helpers: a kernel with the Kafka (and run) modules, librdkafka's
//! in-process mock cluster, and a fake Schema Registry.

use std::path::Path;
use std::sync::Arc;

use core_fetch::test_server::{Route, TestServer};
use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

pub async fn start(home: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(home.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (kafka, mut projectors) = mod_kafka::KafkaModule::bundle();
    let (run, run_proj) = mod_run::RunModule::bundle();
    projectors.extend(run_proj);
    c.modules = vec![kafka, run];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}

pub fn set(k: &Kernel, key: &str, v: Value) {
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user(key, v)
        .unwrap();
}

pub async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

pub async fn err(k: &Kernel, cmd: &str, params: Value) -> String {
    match k.handle().plugins().invoke(cmd, params).await {
        Ok(v) => panic!("{cmd} should fail, got {v}"),
        Err(e) => e.to_string(),
    }
}

/// A payments schema with logical types and a nested record.
pub const PAYMENT: &str = r#"{"type":"record","name":"Payment","namespace":"com.acme.pay","fields":[
  {"name":"id","type":{"type":"string","logicalType":"uuid"}},
  {"name":"amount","type":{"type":"bytes","logicalType":"decimal","precision":10,"scale":2}},
  {"name":"currency","type":{"type":"enum","name":"Currency","symbols":["EUR","USD","INR"]}},
  {"name":"at","type":{"type":"long","logicalType":"timestamp-millis"}},
  {"name":"customer","type":{"type":"record","name":"Customer","fields":[{"name":"id","type":"long"},{"name":"tier","type":["null","string"],"default":null}]}},
  {"name":"seq","type":"long"}
]}"#;

/// A Schema Registry with `payments-value` (id 7) and a Protobuf schema
/// (id 9).
pub fn registry() -> TestServer {
    let s = TestServer::start().unwrap();
    let schema = json!({"subject": "payments-value", "version": 1, "id": 7, "schema": PAYMENT});
    s.route(
        "/subjects/payments-value/versions/latest",
        Route::ok(schema.to_string()),
    );
    s.route(
        "/schemas/ids/7",
        Route::ok(json!({"schema": PAYMENT}).to_string()),
    );
    s.route(
        "/schemas/ids/9",
        Route::ok(json!({"schema": "syntax = \"proto3\"; message M { string a = 1; }", "schemaType": "PROTOBUF"}).to_string()),
    );
    s.route("/subjects", Route::ok(r#"["payments-value"]"#));
    s
}
