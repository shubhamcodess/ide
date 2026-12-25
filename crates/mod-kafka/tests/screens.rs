#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What the Kafka window needs beyond the commands themselves (U6): a read
//! that stops when asked, reading on and following, text exactly as it was
//! sent, profiles that change their name, and links that say where a file is.

mod common;

use std::time::{Duration, Instant};

use common::{call, err, set, start};
use rdkafka::mocking::MockCluster;
use serde_json::{Value, json};

fn keys(v: &Value) -> Vec<String> {
    v["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["key"].as_str().unwrap_or("").to_owned())
        .collect()
}

/// Where the next read goes on, by partition.
fn next(v: &Value) -> Value {
    Value::Object(
        v["partitions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["partition"].to_string(), p["next"].clone()))
            .collect(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_stops_goes_on_and_follows() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mock = MockCluster::new(1).unwrap();
    mock.create_topic("orders", 1, 1).unwrap();
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": {"name": "dev", "bootstrap": [mock.bootstrap_servers()]}}),
    )
    .await;
    let send = |key: &str, count: u64| json!({"cluster": "dev", "topic": "orders", "key": key, "value": "{\"id\": 9007199254740993123, \"n\": {{seq}}}", "count": count});
    call(&k, "kafka.produce", send("a-{{seq}}", 5)).await;

    // The first few, then on from there: nothing twice, nothing left out.
    let one = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "orders", "from": "beginning", "limit": 2, "text": true}),
    )
    .await;
    assert_eq!(keys(&one), ["a-1", "a-2"]);
    assert_eq!(
        one["messages"][0]["value"], "{\"id\": 9007199254740993123, \"n\": 1}",
        "every digit is there"
    );
    let two = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "orders", "from": "next", "next": next(&one)}),
    )
    .await;
    assert_eq!(keys(&two), ["a-3", "a-4", "a-5"]);
    assert_eq!(two["reached_end"], true);

    // Following gives what arrives without waiting for the time to pass.
    let p = json!({"cluster": "dev", "topic": "orders", "from": "next", "next": next(&two),
                   "follow": true, "wait_ms": 60_000, "read": "f1"});
    let t0 = Instant::now();
    let (got, ()) = tokio::join!(call(&k, "kafka.consume", p), async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        call(&k, "kafka.produce", send("late", 1)).await;
    });
    assert_eq!(keys(&got), ["late"]);
    assert!(t0.elapsed() < Duration::from_secs(20), "{:?}", t0.elapsed());

    // Nothing comes any more: it waits until it is told to stop.
    let p = json!({"cluster": "dev", "topic": "orders", "from": "end", "wait_ms": 60_000, "read": "f2"});
    let t0 = Instant::now();
    let (got, ()) = tokio::join!(call(&k, "kafka.consume", p), async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let s = call(&k, "kafka.consume.stop", json!({"read": "f2"})).await;
        assert_eq!(s["stopped"], true);
    });
    assert_eq!(got["stopped"], true, "{got}");
    assert!(t0.elapsed() < Duration::from_secs(10), "{:?}", t0.elapsed());
    let s = call(&k, "kafka.consume.stop", json!({"read": "f2"})).await;
    assert_eq!(s["stopped"], false, "it is over");

    // What was exported can be found again.
    call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "orders", "from": "beginning", "export": true}),
    )
    .await;
    let e = call(&k, "kafka.exports", json!({})).await;
    assert_eq!(e["exports"].as_array().unwrap().len(), 1);
    assert!(e["exports"][0]["bytes"].as_u64().unwrap() > 100);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_is_tried_renamed_and_removed_with_its_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let mock = MockCluster::new(1).unwrap();
    mock.create_topic("orders", 1, 1).unwrap();
    let bs = mock.bootstrap_servers();

    // As it is being written: nothing is kept by trying.
    let t = call(
        &k,
        "kafka.cluster.test",
        json!({"profile": {"name": "new", "bootstrap": [bs]}}),
    )
    .await;
    assert_eq!(t["ok"], true, "{t}");
    let list = call(&k, "kafka.cluster.list", json!({})).await;
    assert_eq!(list["clusters"], json!([]));
    assert_eq!(
        list["remote_writes"],
        json!({"allowed": true, "locked": false})
    );
    let e = err(
        &k,
        "kafka.cluster.test",
        json!({"profile": {"name": "new", "bootstrap": ["nowhere"]}}),
    )
    .await;
    assert!(e.contains("host:port"), "{e}");
    let sasl = |name: &str| {
        json!({"name": name, "bootstrap": [bs], "security": "sasl_plaintext",
               "sasl": {"mechanism": "PLAIN", "username": "svc"}})
    };
    let e = err(&k, "kafka.cluster.test", json!({"profile": sasl("s")})).await;
    assert!(e.contains("SASL password"), "{e}");
    let typed = json!({"profile": sasl("s"), "secrets": {"sasl": "made-up"}, "timeout_ms": 1000});
    let e = err(&k, "kafka.cluster.test", typed).await;
    assert!(
        !e.contains("SASL password") && !e.contains("made-up"),
        "{e}"
    );

    let set_of = |v: &Value, name: &str| {
        v["clusters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .map(|c| c["secrets_set"]["sasl"].clone())
    };
    let ws = "/pretend/shop";
    call(
        &k,
        "kafka.cluster.save",
        json!({"ws": ws, "cluster": sasl("Old-EU")}),
    )
    .await;
    call(
        &k,
        "kafka.secret.set",
        json!({"ws": ws, "cluster": "Old-EU", "kind": "sasl", "value": "made-up"}),
    )
    .await;
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": sasl("new"), "was": {"name": "Old-EU", "ws": ws}}),
    )
    .await;
    let list = call(&k, "kafka.cluster.list", json!({"ws": ws})).await;
    assert_eq!(set_of(&list, "Old-EU"), None);
    assert_eq!(
        set_of(&list, "new"),
        Some(json!(true)),
        "the password went along"
    );

    // Taken away and made again, it knows no password.
    call(&k, "kafka.cluster.remove", json!({"cluster": "new"})).await;
    call(&k, "kafka.cluster.save", json!({"cluster": sasl("new")})).await;
    let list = call(&k, "kafka.cluster.list", json!({})).await;
    assert_eq!(set_of(&list, "new"), Some(json!(false)));

    set(&k, "kafka.remote_writes", json!(false));
    let list = call(&k, "kafka.cluster.list", json!({})).await;
    assert_eq!(list["remote_writes"]["allowed"], false);
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn links_say_where_the_file_is_and_the_broker_what_it_needs() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let (a, b) = (tmp.path().join("shop"), tmp.path().join("mail"));
    std::fs::create_dir_all(a.join("src")).unwrap();
    std::fs::create_dir_all(b.join("src")).unwrap();
    std::fs::write(
        a.join("src/Orders.java"),
        "class Orders {\n  static final String TOPIC = \"orders\";\n  void go() { template.send(TOPIC, key, value); }\n}\n",
    )
    .unwrap();
    std::fs::write(
        b.join("src/Mail.kt"),
        "class Mail {\n  @KafkaListener(topics = [\"orders\"])\n  fun on(e: String) {}\n}\n",
    )
    .unwrap();
    let l = call(
        &k,
        "kafka.links",
        json!({"roots": [a, b], "topic": "orders"}),
    )
    .await;
    let t = &l["topics"][0];
    assert_eq!(t["producers"][0]["root"], a.to_string_lossy().as_ref());
    assert_eq!(t["producers"][0]["path"], "src/Orders.java");
    assert_eq!(t["producers"][0]["line"], 3);
    assert_eq!(t["consumers"][0]["root"], b.to_string_lossy().as_ref());
    assert_eq!(t["consumers"][0]["path"], "src/Mail.kt");
    assert_eq!(t["consumers"][0]["line"], 2);

    let s = call(&k, "kafka.broker.status", json!({})).await;
    assert_eq!(
        (&s["running"], &s["usable"]),
        (&json!(false), &json!(false))
    );
    let libs = tmp.path().join("kafka/libs");
    std::fs::create_dir_all(&libs).unwrap();
    std::fs::write(libs.join("kafka.jar"), "").unwrap();
    set(&k, "kafka.broker.home", json!(tmp.path().join("kafka")));
    let s = call(&k, "kafka.broker.status", json!({})).await;
    assert_eq!(s["usable"], true, "{s}");
    k.shutdown().await.unwrap();
}
