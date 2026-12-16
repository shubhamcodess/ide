#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Clusters, the write guard, Avro through the Schema Registry, consuming,
//! producing, replay, lag and offset resets, against librdkafka's
//! in-process mock cluster (no broker to install).

mod common;

use common::{call, err, registry, set, start};
use rdkafka::mocking::MockCluster;
use serde_json::{Value, json};

fn messages(v: &Value) -> &Vec<Value> {
    v["messages"].as_array().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn profiles_and_the_write_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mock = MockCluster::new(1).unwrap();
    mock.create_topic("orders", 1, 1).unwrap();
    let bs = mock.bootstrap_servers();

    // A cluster elsewhere is read-only and never contacted for a write.
    call(&k, "kafka.cluster.save", json!({"cluster": {
        "name": "stage", "bootstrap": ["kafka.stage.example:9093"], "security": "sasl_ssl",
        "sasl": {"mechanism": "SCRAM-SHA-512", "username": "svc"}, "tls": {"ca": "/etc/corp-ca.pem"}
    }})).await;
    let e = err(
        &k,
        "kafka.produce",
        json!({"cluster": "stage", "topic": "orders", "value": "x", "confirm": true}),
    )
    .await;
    assert!(e.contains("read-only"), "{e}");
    let e = err(&k, "kafka.group.reset", json!({"cluster": "stage", "group": "g", "topic": "orders", "to": "earliest", "apply": true, "confirm": true})).await;
    assert!(e.contains("read-only"), "{e}");
    // Reading needs the password, which is only in the keychain.
    let e = err(&k, "kafka.topics", json!({"cluster": "stage"})).await;
    assert!(e.contains("SASL password"), "{e}");
    call(
        &k,
        "kafka.secret.set",
        json!({"cluster": "stage", "kind": "sasl", "value": "s3cret"}),
    )
    .await;
    let listed = call(&k, "kafka.cluster.list", json!({})).await;
    let stage = listed["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "stage")
        .unwrap()
        .clone();
    assert_eq!(stage["read_only"], true);
    assert_eq!(stage["secrets_set"]["sasl"], true);
    assert!(
        !stage.to_string().contains("s3cret"),
        "secrets never come back"
    );

    // A production cluster, even on a local address, needs the opt-in and
    // its name typed.
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": {"name": "prod-eu", "bootstrap": [bs], "production": true}}),
    )
    .await;
    let e = err(
        &k,
        "kafka.produce",
        json!({"cluster": "prod-eu", "topic": "orders", "value": "x", "confirm": "prod-eu"}),
    )
    .await;
    assert!(
        e.contains("read-only"),
        "production blocks produce without opt-in: {e}"
    );
    let got = call(&k, "kafka.cluster.get", json!({"cluster": "prod-eu"})).await;
    assert_eq!(
        got["color"], "#d93025",
        "production is marked red by default"
    );
    call(&k, "kafka.cluster.save", json!({"cluster": {"name": "prod-eu", "bootstrap": [bs], "production": true, "writes": true}})).await;
    let e = err(
        &k,
        "kafka.produce",
        json!({"cluster": "prod-eu", "topic": "orders", "value": "x", "confirm": true}),
    )
    .await;
    assert!(e.contains("its name"), "{e}");
    let r = call(
        &k,
        "kafka.produce",
        json!({"cluster": "prod-eu", "topic": "orders", "value": "x", "confirm": "prod-eu"}),
    )
    .await;
    assert_eq!(r["sent"], 1);
    let e = err(
        &k,
        "kafka.topic.delete",
        json!({"cluster": "prod-eu", "topic": "orders", "confirm": "orders"}),
    )
    .await;
    assert!(e.contains("not done from here"), "{e}");

    // An organization can turn remote writes off altogether.
    set(&k, "kafka.remote_writes", json!(false));
    let e = err(
        &k,
        "kafka.produce",
        json!({"cluster": "prod-eu", "topic": "orders", "value": "x", "confirm": "prod-eu"}),
    )
    .await;
    assert!(e.contains("turned off"), "{e}");

    // A local cluster writes freely, and the history only records remote
    // writes.
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": {"name": "dev", "bootstrap": [mock.bootstrap_servers()]}}),
    )
    .await;
    let r = call(
        &k,
        "kafka.produce",
        json!({"cluster": "dev", "topic": "orders", "value": "y"}),
    )
    .await;
    assert_eq!(r["sent"], 1);
    let e = err(
        &k,
        "kafka.produce",
        json!({"cluster": "dev", "topic": "nope", "value": "y"}),
    )
    .await;
    assert!(e.contains("no topic `nope`"), "{e}");
    let audit: Vec<String> = k
        .handle()
        .query(|st| {
            let mut q = st
                .conn()
                .prepare("SELECT type FROM core_events WHERE type = 'kafka.produced'")?;
            let rows = q
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await
        .unwrap();
    assert_eq!(audit.len(), 1, "one remote produce recorded: {audit:?}");

    // Profiles are checked when saved.
    let e = err(&k, "kafka.cluster.save", json!({"cluster": {"name": "x", "bootstrap": ["h:1"], "props": {"sasl.kerberos.kinit.cmd": "sh"}}})).await;
    assert!(e.contains("cannot be set"), "{e}");
    k.shutdown().await.unwrap();
    drop(mock);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn avro_through_the_schema_registry_and_back() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mock = MockCluster::new(1).unwrap();
    mock.create_topic("payments", 3, 1).unwrap();
    mock.create_topic("payments-copy", 3, 1).unwrap();
    let sr = registry();
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": {
            "name": "dev", "bootstrap": [mock.bootstrap_servers()],
            "registry": {"url": sr.base(), "auth": "basic", "username": "sr-user"}
        }}),
    )
    .await;
    let t = call(&k, "kafka.cluster.test", json!({"cluster": "dev"})).await;
    assert!(
        t["registry"]["error"]
            .as_str()
            .unwrap()
            .contains("registry password"),
        "{t}"
    );
    call(
        &k,
        "kafka.secret.set",
        json!({"cluster": "dev", "kind": "registry", "value": "pw"}),
    )
    .await;
    let t = call(&k, "kafka.cluster.test", json!({"cluster": "dev"})).await;
    assert_eq!(t["registry"]["subjects"], 1, "{t}");
    assert!(t["topics"].as_u64().unwrap() >= 2);

    // Produce Avro from JSON, with placeholders and headers.
    let sent = call(
        &k,
        "kafka.produce",
        json!({
            "cluster": "dev", "topic": "payments", "count": 12,
            "key": "pay-{{seq}}", "value_format": "avro",
            "value": {"id": "{{uuid}}", "amount": "19.99", "currency": "INR", "at": "{{now}}",
                      "customer": {"id": "{{seq}}", "tier": "gold"}, "seq": "{{seq}}"},
            "headers": {"trace-id": "t-{{seq}}", "source": "ide"}
        }),
    )
    .await;
    assert_eq!(sent["sent"], 12, "{sent}");
    assert_eq!(
        sr.hits("/subjects/payments-value/versions/latest"),
        1,
        "the subject is cached"
    );

    // Read it all back, decoded with the writer's schema.
    let got = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "from": "beginning", "limit": 100}),
    )
    .await;
    let ms = messages(&got);
    assert_eq!(ms.len(), 12, "{got}");
    assert_eq!(got["reached_end"], true);
    let m = ms.iter().find(|m| m["key"] == "pay-3").unwrap();
    assert_eq!(m["value_format"], "avro");
    assert_eq!(m["schema_id"], 7);
    assert_eq!(m["value"]["amount"], "19.99");
    assert_eq!(m["value"]["currency"], "INR");
    assert_eq!(m["value"]["customer"], json!({"id": 3, "tier": "gold"}));
    assert_eq!(m["value"]["seq"], 3);
    assert_eq!(m["value"]["id"].as_str().unwrap().len(), 36);
    assert!(m["value"]["at"].as_str().unwrap().ends_with('Z'));
    assert!(
        m["headers"]
            .as_array()
            .unwrap()
            .contains(&json!({"key": "trace-id", "value": "t-3"}))
    );
    assert!(m["time"].as_str().is_some());

    // Filters: a JSON path, a header, a key pattern.
    let f = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "from": "beginning",
        "filter": {"path": "customer.id", "equals": 5}}),
    )
    .await;
    assert_eq!(messages(&f).len(), 1);
    assert_eq!(messages(&f)[0]["key"], "pay-5");
    assert_eq!(f["scanned"], 12);
    let f = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "from": "beginning",
        "filter": {"key": r"^pay-1\d$", "regex": true}}),
    )
    .await;
    assert_eq!(messages(&f).len(), 3, "pay-10, pay-11, pay-12");
    let f = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "from": "beginning",
        "filter": {"header": "trace-id=t-7"}}),
    )
    .await;
    assert_eq!(messages(&f).len(), 1);

    // The newest few overall, and a single partition from an offset.
    let latest = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "limit": 4}),
    )
    .await;
    assert_eq!(messages(&latest).len(), 4);
    assert!(latest["matched"].as_u64().unwrap() >= 4);
    let desc = call(
        &k,
        "kafka.topic.describe",
        json!({"cluster": "dev", "topic": "payments"}),
    )
    .await;
    assert_eq!(desc["messages"], 12);
    let p0 = desc["partitions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["messages"].as_i64().unwrap() > 1)
        .unwrap();
    let part = p0["partition"].as_i64().unwrap();
    let from1 = call(&k, "kafka.consume", json!({"cluster": "dev", "topic": "payments", "from": "offset", "offset": 1, "partitions": [part]})).await;
    assert_eq!(
        messages(&from1).len() as i64,
        p0["messages"].as_i64().unwrap() - 1
    );
    assert!(
        messages(&from1)
            .iter()
            .all(|m| m["partition"] == part && m["offset"].as_i64().unwrap() >= 1)
    );
    let names = call(
        &k,
        "kafka.topics",
        json!({"cluster": "dev", "counts": true, "query": "pay"}),
    )
    .await;
    let names: Vec<_> = names["topics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].clone(), t["messages"].clone()))
        .collect();
    assert!(names.contains(&(json!("payments"), json!(12))), "{names:?}");

    // Waiting for new messages: none arrive, so the read ends empty.
    let new = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "from": "end", "wait_ms": 300}),
    )
    .await;
    assert!(messages(&new).is_empty());

    // Export with raw bytes, then replay into another topic byte for byte.
    let ex = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "from": "beginning", "export": true}),
    )
    .await;
    let file = ex["export"].as_str().unwrap().to_owned();
    assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 12);
    let r = call(
        &k,
        "kafka.replay",
        json!({"cluster": "dev", "topic": "payments-copy", "file": file, "keep_partitions": true}),
    )
    .await;
    assert_eq!(r["sent"], 12);
    let copy = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments-copy", "from": "beginning"}),
    )
    .await;
    let mut a: Vec<String> = messages(&ex)
        .iter()
        .map(|m| format!("{}|{}|{}", m["key"], m["value"], m["partition"]))
        .collect();
    let mut b: Vec<String> = messages(&copy)
        .iter()
        .map(|m| format!("{}|{}|{}", m["key"], m["value"], m["partition"]))
        .collect();
    a.sort();
    b.sort();
    assert_eq!(a, b);

    // A saved message, sent twice with fresh placeholders.
    call(&k, "kafka.collection.save", json!({"collection": {
        "name": "refund", "topic": "payments", "cluster": "dev", "key": "refund-{{seq}}", "value_format": "avro",
        "value": {"id": "{{uuid}}", "amount": "-5.00", "currency": "EUR", "at": "{{now}}", "customer": {"id": 1}, "seq": 0}
    }})).await;
    let list = call(&k, "kafka.collection.list", json!({})).await;
    assert_eq!(list["collections"][0]["name"], "refund");
    let r = call(
        &k,
        "kafka.collection.send",
        json!({"name": "refund", "count": 2}),
    )
    .await;
    assert_eq!(r["sent"], 2);
    let e = err(&k, "kafka.produce", json!({"cluster": "dev", "topic": "payments", "value_format": "avro", "value": {"id": "x"}})).await;
    assert!(e.contains("`amount` is missing"), "{e}");

    // Schemas can be looked at directly; Protobuf is shown raw with a note.
    let s = call(
        &k,
        "kafka.schema",
        json!({"cluster": "dev", "topic": "payments"}),
    )
    .await;
    assert_eq!(s["id"], 7);
    assert_eq!(s["schema"]["name"], "Payment");
    mock.create_topic("proto", 1, 1).unwrap();
    call(&k, "kafka.produce", json!({"cluster": "dev", "topic": "proto", "value": "AAAAAAkKAWE=", "value_format": "bytes"})).await;
    let p = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "proto", "from": "beginning"}),
    )
    .await;
    assert_eq!(messages(&p)[0]["value_format"], "protobuf");
    assert!(
        messages(&p)[0]["note"]
            .as_str()
            .unwrap()
            .contains("Protobuf")
    );

    k.shutdown().await.unwrap();
    drop(mock);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn consumer_lag_and_offset_resets() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mock = MockCluster::new(1).unwrap();
    mock.create_topic("orders", 2, 1).unwrap();
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": {"name": "dev", "bootstrap": [mock.bootstrap_servers()]}}),
    )
    .await;
    call(&k, "kafka.produce", json!({"cluster": "dev", "topic": "orders", "value": "{\"n\": {{seq}}}", "partition": 0, "count": 10})).await;
    call(
        &k,
        "kafka.produce",
        json!({"cluster": "dev", "topic": "orders", "value": "x", "partition": 1, "count": 4}),
    )
    .await;

    // No offsets yet: nothing to report for the group.
    let lag = call(
        &k,
        "kafka.group.lag",
        json!({"cluster": "dev", "group": "billing"}),
    )
    .await;
    assert_eq!(lag["total_lag"], 0);

    // A dry run changes nothing; applying commits.
    let plan = call(&k, "kafka.group.reset", json!({"cluster": "dev", "group": "billing", "topic": "orders", "to": "offset", "value": 4})).await;
    assert_eq!(plan["applied"], false);
    let lag = call(
        &k,
        "kafka.group.lag",
        json!({"cluster": "dev", "group": "billing"}),
    )
    .await;
    assert_eq!(lag["total_lag"], 0, "dry run moved nothing: {lag}");
    call(&k, "kafka.group.reset", json!({"cluster": "dev", "group": "billing", "topic": "orders", "to": "offset", "value": 4, "apply": true})).await;
    let lag = call(
        &k,
        "kafka.group.lag",
        json!({"cluster": "dev", "group": "billing"}),
    )
    .await;
    assert_eq!(
        lag["total_lag"], 6,
        "10-4 on partition 0, 4-4 on partition 1: {lag}"
    );
    let parts = lag["topics"][0]["partitions"].as_array().unwrap();
    let p0 = parts.iter().find(|p| p["partition"] == 0).unwrap();
    assert_eq!(
        (
            p0["committed"].as_i64(),
            p0["high"].as_i64(),
            p0["lag"].as_i64()
        ),
        (Some(4), Some(10), Some(6))
    );

    // Replay two messages on partition 0 only; offsets are clamped.
    let plan = call(
        &k,
        "kafka.group.reset",
        json!({"cluster": "dev", "group": "billing", "topic": "orders",
        "to": "shift", "value": -2, "partitions": [0], "apply": true}),
    )
    .await;
    assert_eq!(plan["partitions"][0]["to"], 2);
    let plan = call(&k, "kafka.group.reset", json!({"cluster": "dev", "group": "billing", "topic": "orders", "to": "offset", "value": 999})).await;
    assert!(
        plan["partitions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["to"] == p["high"])
    );
    let lag = call(
        &k,
        "kafka.group.lag",
        json!({"cluster": "dev", "group": "billing", "topics": ["orders"]}),
    )
    .await;
    assert_eq!(lag["total_lag"], 8);
    let e = err(
        &k,
        "kafka.group.lag",
        json!({"cluster": "dev", "group": "billing", "topics": ["nope"]}),
    )
    .await;
    assert!(e.contains("no topic"), "{e}");

    // Admin calls the mock cluster does not support fail cleanly and fast.
    let t0 = std::time::Instant::now();
    let e = err(
        &k,
        "kafka.topic.create",
        json!({"cluster": "dev", "topic": "new-topic", "timeout_ms": 1000}),
    )
    .await;
    assert!(t0.elapsed().as_secs() < 10, "{e}");
    let e2 = err(
        &k,
        "kafka.topic.delete",
        json!({"cluster": "dev", "topic": "orders"}),
    )
    .await;
    assert!(e2.contains("topic's name"), "{e2}");

    k.shutdown().await.unwrap();
    drop(mock);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unreachable_cluster_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": {"name": "gone", "bootstrap": [format!("127.0.0.1:{port}")]}}),
    )
    .await;
    let t0 = std::time::Instant::now();
    let e = err(
        &k,
        "kafka.cluster.test",
        json!({"cluster": "gone", "timeout_ms": 1500}),
    )
    .await;
    assert!(e.contains("reading the cluster on `gone` failed"), "{e}");
    assert!(t0.elapsed().as_secs() < 10);
    let e = err(&k, "kafka.topics", json!({"cluster": "missing"})).await;
    assert!(e.contains("no Kafka cluster named `missing`"), "{e}");
    k.shutdown().await.unwrap();
}
