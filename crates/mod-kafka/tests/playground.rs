#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! No test: a cluster of librdkafka's mock with made-up shop data, kept open
//! so that the Kafka window can be tried by hand without a broker.
//!
//! ```sh
//! PLAYGROUND=/some/folder cargo test -p mod-kafka --test playground -- --ignored
//! ```
//! writes `/some/folder/bootstrap` and runs until that file is deleted.

use std::time::Duration;

use rdkafka::config::ClientConfig;
use rdkafka::consumer::{BaseConsumer, CommitMode, Consumer};
use rdkafka::message::{Header, OwnedHeaders};
use rdkafka::mocking::MockCluster;
use rdkafka::producer::{BaseProducer, BaseRecord, Producer};

#[test]
#[ignore = "kept open for trying the window by hand"]
fn playground() {
    let dir = std::path::PathBuf::from(std::env::var("PLAYGROUND").unwrap());
    let mock = MockCluster::new(3).unwrap();
    for (t, n) in [
        ("orders", 3),
        ("payments", 2),
        ("mail-outbox", 1),
        ("empty", 1),
    ] {
        mock.create_topic(t, n, 3).unwrap();
    }
    for i in 0..40 {
        mock.create_topic(&format!("audit-{i:02}"), 1, 1).unwrap();
    }
    let bs = mock.bootstrap_servers();
    let p: BaseProducer = ClientConfig::new()
        .set("bootstrap.servers", &bs)
        .create()
        .unwrap();
    let send = |topic: &str, i: u64| {
        let value = format!(
            "{{\"id\": {}, \"customer\": {{\"id\": {}, \"tier\": \"{}\"}}, \"lines\": [{{\"sku\": \"TEA-{}\", \"count\": {}}}], \"total\": {}.50}}",
            9_007_199_254_740_993_000 + i,
            i % 17,
            if i.is_multiple_of(3) { "gold" } else { "plain" },
            i % 5,
            i % 4 + 1,
            i % 90
        );
        let key = format!("order-{i}");
        let trace = format!("t-{i}");
        p.send(
            BaseRecord::to(topic).key(&key).payload(&value).headers(
                OwnedHeaders::new()
                    .insert(Header {
                        key: "trace-id",
                        value: Some(&trace),
                    })
                    .insert(Header {
                        key: "source",
                        value: Some("playground"),
                    }),
            ),
        )
        .map_err(|(e, _)| e)
        .unwrap();
        p.poll(Duration::ZERO);
    };
    for i in 1..=6_000 {
        send("orders", i);
    }
    for i in 1..=30 {
        send("payments", i);
    }
    p.flush(Duration::from_secs(20)).unwrap();
    // One group that works, and one that has stopped and is behind.
    let group = |name: &str| -> BaseConsumer {
        let c: BaseConsumer = ClientConfig::new()
            .set("bootstrap.servers", &bs)
            .set("group.id", name)
            .set("client.id", format!("{name}-1"))
            .set("auto.offset.reset", "earliest")
            .set("enable.auto.commit", "false")
            .create()
            .unwrap();
        c.subscribe(&["orders"]).unwrap();
        for _ in 0..400 {
            if let Some(Ok(m)) = c.poll(Duration::from_millis(50)) {
                c.commit_message(&m, CommitMode::Sync).unwrap();
            }
        }
        c
    };
    drop(group("mailer"));
    let live = group("billing");
    let flag = dir.join("bootstrap");
    std::fs::write(&flag, &bs).unwrap();
    let mut i = 6_000;
    while flag.exists() {
        i += 1;
        send("payments", i);
        let _ = live.poll(Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(1800));
    }
}
