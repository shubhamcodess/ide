#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Checks against a real Kafka broker, run only when `KAFKA_TEST_HOME`
//! points at a Kafka distribution (a folder with `libs/*.jar`): the local
//! broker runner, topic admin, groups, and a second broker with TLS from our
//! own CA, mTLS, and SASL PLAIN and SCRAM over TLS. Both brokers listen on
//! loopback only.

mod common;

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{call, err, set, start};
use serde_json::{Value, json};

fn home() -> Option<PathBuf> {
    let h = PathBuf::from(std::env::var_os("KAFKA_TEST_HOME")?);
    h.join("libs").is_dir().then_some(h)
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn sh(dir: &Path, args: &[&str]) {
    let out = Command::new(args[0])
        .args(&args[1..])
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("{}: {e}", args[0]));
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Broker(Child);

impl Drop for Broker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const PASS: &str = "test-pass";

/// Our own CA, a broker certificate for localhost, a client certificate,
/// and the PKCS#12 stores the broker reads.
fn pki(dir: &Path) {
    std::fs::write(
        dir.join("server.ext"),
        "subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth,clientAuth\n",
    )
    .unwrap();
    std::fs::write(dir.join("client.ext"), "extendedKeyUsage=clientAuth\n").unwrap();
    for (key, cert, cn) in [
        ("ca.key", "ca.pem", "Acme Corp Root CA"),
        ("other.key", "other.pem", "Someone Else CA"),
    ] {
        sh(
            dir,
            &[
                "openssl",
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                key,
                "-out",
                cert,
                "-days",
                "2",
                "-subj",
                &format!("/CN={cn}"),
            ],
        );
    }
    for (name, cn) in [("server", "localhost"), ("client", "alice")] {
        sh(
            dir,
            &[
                "openssl",
                "req",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                &format!("{name}.key"),
                "-out",
                &format!("{name}.csr"),
                "-subj",
                &format!("/CN={cn}"),
            ],
        );
        sh(
            dir,
            &[
                "openssl",
                "x509",
                "-req",
                "-in",
                &format!("{name}.csr"),
                "-CA",
                "ca.pem",
                "-CAkey",
                "ca.key",
                "-CAcreateserial",
                "-out",
                &format!("{name}.pem"),
                "-days",
                "2",
                "-extfile",
                &format!("{name}.ext"),
            ],
        );
    }
    sh(
        dir,
        &[
            "openssl",
            "pkcs12",
            "-export",
            "-in",
            "server.pem",
            "-inkey",
            "server.key",
            "-certfile",
            "ca.pem",
            "-name",
            "broker",
            "-out",
            "server.p12",
            "-passout",
            &format!("pass:{PASS}"),
        ],
    );
    sh(
        dir,
        &[
            "keytool",
            "-importcert",
            "-noprompt",
            "-alias",
            "ca",
            "-file",
            "ca.pem",
            "-keystore",
            "trust.p12",
            "-storetype",
            "PKCS12",
            "-storepass",
            PASS,
        ],
    );
}

/// A broker with SASL over TLS (PLAIN and SCRAM) and mTLS listeners.
fn secure_broker(home: &Path, dir: &Path) -> (Broker, u16, u16) {
    let (sasl, mtls, internal, controller) = (free_port(), free_port(), free_port(), free_port());
    let data = dir.join("data");
    let d = |p: &str| dir.join(p).to_string_lossy().replace('\\', "/");
    let props = format!(
        "process.roles=broker,controller
node.id=1
controller.quorum.voters=1@127.0.0.1:{controller}
listeners=SASL_SSL://localhost:{sasl},SSL://localhost:{mtls},INTERNAL://127.0.0.1:{internal},CONTROLLER://127.0.0.1:{controller}
advertised.listeners=SASL_SSL://localhost:{sasl},SSL://localhost:{mtls},INTERNAL://127.0.0.1:{internal}
controller.listener.names=CONTROLLER
listener.security.protocol.map=CONTROLLER:PLAINTEXT,INTERNAL:PLAINTEXT,SASL_SSL:SASL_SSL,SSL:SSL
inter.broker.listener.name=INTERNAL
log.dirs={data}
num.partitions=1
offsets.topic.replication.factor=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
group.initial.rebalance.delay.ms=0
ssl.keystore.type=PKCS12
ssl.keystore.location={ks}
ssl.keystore.password={PASS}
ssl.key.password={PASS}
ssl.truststore.type=PKCS12
ssl.truststore.location={ts}
ssl.truststore.password={PASS}
listener.name.ssl.ssl.client.auth=required
sasl.enabled.mechanisms=PLAIN,SCRAM-SHA-256,SCRAM-SHA-512
listener.name.sasl_ssl.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_alice=\"alice-secret\";
listener.name.sasl_ssl.scram-sha-256.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
listener.name.sasl_ssl.scram-sha-512.sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required;
",
        data = data.to_string_lossy().replace('\\', "/"),
        ks = d("server.p12"),
        ts = d("trust.p12"),
    );
    std::fs::write(dir.join("server.properties"), props).unwrap();
    let cp = format!("{}/libs/*", home.display());
    let log4j = format!(
        "-Dlog4j.configuration=file:{}/config/log4j.properties",
        home.display()
    );
    sh(
        dir,
        &[
            "java",
            &log4j,
            "-cp",
            &cp,
            "kafka.tools.StorageTool",
            "format",
            "-t",
            "MkU3OEVBNTcwNTJENDM2Qg",
            "-c",
            "server.properties",
            "--add-scram",
            "SCRAM-SHA-256=[name=alice,password=alice-secret]",
            "--add-scram",
            "SCRAM-SHA-512=[name=alice,password=alice-secret]",
        ],
    );
    let log = std::fs::File::create(dir.join("broker.log")).unwrap();
    let child = Command::new("java")
        .args([
            "-Xmx512m",
            "-XX:+UseSerialGC",
            &log4j,
            "-cp",
            &cp,
            "kafka.Kafka",
            "server.properties",
        ])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .spawn()
        .unwrap();
    let b = Broker(child);
    let t0 = Instant::now();
    while TcpStream::connect(("127.0.0.1", sasl)).is_err() {
        assert!(
            t0.elapsed() < Duration::from_secs(90),
            "secure broker did not start:\n{}",
            std::fs::read_to_string(dir.join("broker.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    (b, sasl, mtls)
}

async fn admin_and_groups(k: &core_kernel::Kernel, cluster: &str, topic: &str) {
    let c = |extra: Value| {
        let mut v = json!({"cluster": cluster, "topic": topic, "timeout_ms": 20_000});
        for (key, val) in extra.as_object().unwrap() {
            v[key] = val.clone();
        }
        v
    };
    let made = call(
        k,
        "kafka.topic.create",
        c(json!({"partitions": 3, "configs": {"retention.ms": "3600000"}})),
    )
    .await;
    assert_eq!(made["created"], topic, "{made}");
    let mut parts = 0;
    for _ in 0..50 {
        let d = call(k, "kafka.topic.describe", c(json!({}))).await;
        parts = d["partitions"].as_array().map_or(0, Vec::len);
        if parts == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(parts, 3);
    let conf = call(k, "kafka.topic.configs", c(json!({}))).await;
    let retention = conf["configs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "retention.ms")
        .unwrap()
        .clone();
    assert_eq!(retention["value"], "3600000", "{retention}");
    let sent = call(k, "kafka.produce", c(json!({"key": "k-{{seq}}", "value": {"n": "{{seq}}"}, "count": 30, "headers": {"h": "v"}}))).await;
    assert_eq!(sent["sent"], 30, "{sent}");
    let got = call(
        k,
        "kafka.consume",
        c(json!({"from": "beginning", "limit": 100})),
    )
    .await;
    assert_eq!(got["messages"].as_array().unwrap().len(), 30, "{got}");
    let f = call(
        k,
        "kafka.consume",
        c(json!({"from": "beginning", "filter": {"path": "n", "equals": 7}})),
    )
    .await;
    assert_eq!(f["messages"][0]["key"], "k-7");

    let plan = call(
        k,
        "kafka.group.reset",
        c(json!({"group": "billing", "to": "earliest", "apply": true})),
    )
    .await;
    assert_eq!(plan["applied"], true, "{plan}");
    let lag = call(k, "kafka.group.lag", c(json!({"group": "billing"}))).await;
    assert_eq!(lag["total_lag"], 30, "{lag}");
    let groups = call(
        k,
        "kafka.groups",
        json!({"cluster": cluster, "timeout_ms": 20_000}),
    )
    .await;
    assert!(groups.to_string().contains("billing"), "{groups}");
    let e = err(k, "kafka.topic.delete", c(json!({"confirm": "wrong"}))).await;
    assert!(e.contains("topic's name"), "{e}");
    let gone = call(k, "kafka.topic.delete", c(json!({"confirm": topic}))).await;
    assert_eq!(gone["deleted"], topic, "{gone}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn against_a_real_broker() {
    let Some(home) = home() else {
        eprintln!("KAFKA_TEST_HOME is not set; skipping the real broker checks");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;

    // The local broker the module runs, with topic admin and groups.
    set(&k, "kafka.broker.home", json!(home.to_string_lossy()));
    let t0 = Instant::now();
    let s = call(&k, "kafka.broker.start", json!({})).await;
    eprintln!("local broker ready in {:?}", t0.elapsed());
    assert_eq!(s["cluster"], "local", "{s}");
    let t = call(
        &k,
        "kafka.cluster.test",
        json!({"cluster": "local", "timeout_ms": 20_000}),
    )
    .await;
    assert_eq!(t["ok"], true, "{t}");
    admin_and_groups(&k, "local", "orders").await;
    call(&k, "kafka.broker.stop", json!({})).await;

    // A secured broker: TLS from our own CA, mTLS, SASL PLAIN and SCRAM.
    let dir = tmp.path().join("secure");
    std::fs::create_dir_all(&dir).unwrap();
    pki(&dir);
    let (_broker, sasl, mtls) = secure_broker(&home, &dir);
    let p = |f: &str| dir.join(f).to_string_lossy().into_owned();
    for mech in ["PLAIN", "SCRAM-SHA-256", "SCRAM-SHA-512"] {
        let name = mech.to_lowercase();
        call(&k, "kafka.cluster.save", json!({"cluster": {"name": name, "bootstrap": [format!("localhost:{sasl}")],
            "security": "sasl_ssl", "sasl": {"mechanism": mech, "username": "alice"}, "tls": {"ca": p("ca.pem")}}})).await;
        call(
            &k,
            "kafka.secret.set",
            json!({"cluster": name, "kind": "sasl", "value": "wrong"}),
        )
        .await;
        let e = err(
            &k,
            "kafka.topics",
            json!({"cluster": name, "timeout_ms": 8000}),
        )
        .await;
        assert!(
            e.to_lowercase().contains("auth"),
            "{mech} with a wrong password: {e}"
        );
        call(
            &k,
            "kafka.secret.set",
            json!({"cluster": name, "kind": "sasl", "value": "alice-secret"}),
        )
        .await;
        let t = call(
            &k,
            "kafka.cluster.test",
            json!({"cluster": name, "timeout_ms": 20_000}),
        )
        .await;
        assert_eq!(t["ok"], true, "{mech}: {t}");
    }
    admin_and_groups(&k, "scram-sha-512", "payments").await;

    call(&k, "kafka.cluster.save", json!({"cluster": {"name": "wrong-ca", "bootstrap": [format!("localhost:{sasl}")],
        "security": "sasl_ssl", "sasl": {"mechanism": "PLAIN", "username": "alice"}, "tls": {"ca": p("other.pem")}}})).await;
    call(
        &k,
        "kafka.secret.set",
        json!({"cluster": "wrong-ca", "kind": "sasl", "value": "alice-secret"}),
    )
    .await;
    let e = err(
        &k,
        "kafka.topics",
        json!({"cluster": "wrong-ca", "timeout_ms": 8000}),
    )
    .await;
    assert!(e.contains("certificate verify failed"), "{e}");

    call(&k, "kafka.cluster.save", json!({"cluster": {"name": "mtls", "bootstrap": [format!("localhost:{mtls}")],
        "security": "ssl", "tls": {"ca": p("ca.pem"), "cert": p("client.pem"), "key": p("client.key")}}})).await;
    let t = call(
        &k,
        "kafka.cluster.test",
        json!({"cluster": "mtls", "timeout_ms": 20_000}),
    )
    .await;
    assert_eq!(t["ok"], true, "{t}");
    let e = err(&k, "kafka.produce", json!({"cluster": "mtls", "topic": "payments-mtls", "value": "hello", "timeout_ms": 20_000})).await;
    assert!(
        e.contains("no topic"),
        "a typo does not create a topic: {e}"
    );
    call(
        &k,
        "kafka.topic.create",
        json!({"cluster": "mtls", "topic": "payments-mtls", "timeout_ms": 20_000}),
    )
    .await;
    let mut r = Value::Null;
    for _ in 0..25 {
        if let Ok(v) = k.handle().plugins().invoke("kafka.produce", json!({"cluster": "mtls", "topic": "payments-mtls", "value": "hello", "timeout_ms": 20_000})).await {
            r = v;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(r["sent"], 1, "{r}");
    call(
        &k,
        "kafka.cluster.save",
        json!({"cluster": {"name": "no-cert", "bootstrap": [format!("localhost:{mtls}")],
        "security": "ssl", "tls": {"ca": p("ca.pem")}}}),
    )
    .await;
    let e = err(
        &k,
        "kafka.topics",
        json!({"cluster": "no-cert", "timeout_ms": 8000}),
    )
    .await;
    assert!(e.contains("certificate required"), "{e}");
    k.shutdown().await.unwrap();
}
