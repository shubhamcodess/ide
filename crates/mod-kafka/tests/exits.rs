#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The Phase 7 exit checks that can run on one machine without a real
//! broker: TLS with a corporate CA (the Kafka handshake and the Schema
//! Registry), the topology of a running Streams-style app, topic-to-code
//! links, and the local broker's supervision (a stand-in distribution built
//! with `javac`, nothing downloaded).

mod common;

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use common::{PAYMENT, call, err, set, start};
use rdkafka::mocking::MockCluster;
use serde_json::{Value, json};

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
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A corporate CA, a server certificate it signed for localhost, and an
/// unrelated CA.
fn pki(dir: &Path) {
    std::fs::write(
        dir.join("san.ext"),
        "subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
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
    sh(
        dir,
        &[
            "openssl",
            "req",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            "server.key",
            "-out",
            "server.csr",
            "-subj",
            "/CN=localhost",
        ],
    );
    sh(
        dir,
        &[
            "openssl",
            "x509",
            "-req",
            "-in",
            "server.csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca.key",
            "-CAcreateserial",
            "-out",
            "server.pem",
            "-days",
            "2",
            "-extfile",
            "san.ext",
        ],
    );
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `openssl s_server` on `port`, either answering anything with a status
/// page (`-www`) or serving files from `dir` (`-WWW`).
fn tls_server(pki: &Path, dir: &Path, port: u16, files: bool) -> Server {
    let child = Command::new("openssl")
        .args(["s_server", "-quiet", "-accept"])
        .arg(port.to_string())
        .arg("-cert")
        .arg(pki.join("server.pem"))
        .arg("-key")
        .arg(pki.join("server.key"))
        .arg(if files { "-WWW" } else { "-www" })
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let server = Server(child);
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return server;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("s_server did not start on {port}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tls_with_a_corporate_ca() {
    let tmp = tempfile::tempdir().unwrap();
    let pki_dir = tmp.path().join("pki");
    std::fs::create_dir_all(&pki_dir).unwrap();
    pki(&pki_dir);
    let ca = pki_dir.join("ca.pem").to_string_lossy().into_owned();
    let other = pki_dir.join("other.pem").to_string_lossy().into_owned();
    let k = start(tmp.path()).await;

    // The Kafka side: the handshake fails against a CA that did not sign
    // the broker's certificate, and gets past TLS with the corporate one.
    let port = free_port();
    let _tls = tls_server(&pki_dir, &pki_dir, port, false);
    let cluster = |name: &str, ca: &str| json!({"cluster": {"name": name, "bootstrap": [format!("localhost:{port}")], "security": "ssl", "tls": {"ca": ca}}});
    call(&k, "kafka.cluster.save", cluster("wrong-ca", &other)).await;
    let e = err(
        &k,
        "kafka.cluster.test",
        json!({"cluster": "wrong-ca", "timeout_ms": 4000}),
    )
    .await;
    assert!(e.contains("certificate verify failed"), "{e}");
    call(&k, "kafka.cluster.save", cluster("corp", &ca)).await;
    let e = err(
        &k,
        "kafka.cluster.test",
        json!({"cluster": "corp", "timeout_ms": 4000}),
    )
    .await;
    assert!(
        !e.contains("certificate") && !e.contains("SSL handshake failed"),
        "the corporate CA is trusted, so only the Kafka protocol fails (a TLS test server is not a broker): {e}"
    );

    // The registry side: a registry behind the corporate CA serves the
    // writer's schema, and Avro from the cluster decodes with it.
    let www = tmp.path().join("www");
    std::fs::create_dir_all(www.join("schemas/ids")).unwrap();
    std::fs::create_dir_all(www.join("subjects/payments-value/versions")).unwrap();
    std::fs::write(
        www.join("schemas/ids/7"),
        json!({"schema": PAYMENT}).to_string(),
    )
    .unwrap();
    std::fs::write(
        www.join("subjects/payments-value/versions/latest"),
        json!({"subject": "payments-value", "version": 1, "id": 7, "schema": PAYMENT}).to_string(),
    )
    .unwrap();
    let rport = free_port();
    let _reg = tls_server(&pki_dir, &www, rport, true);
    let mock = MockCluster::new(1).unwrap();
    mock.create_topic("payments", 1, 1).unwrap();
    let with_registry = |name: &str, ca: &str| {
        json!({"cluster": {"name": name, "bootstrap": [mock.bootstrap_servers()],
            "registry": {"url": format!("https://localhost:{rport}"), "ca": ca}}})
    };
    call(&k, "kafka.cluster.save", with_registry("untrusted", &other)).await;
    let e = err(&k, "kafka.schema", json!({"cluster": "untrusted", "id": 7})).await;
    assert!(
        e.to_lowercase().contains("certificate") || e.contains("UnknownIssuer"),
        "{e}"
    );
    call(&k, "kafka.cluster.save", with_registry("dev", &ca)).await;
    let s = call(&k, "kafka.schema", json!({"cluster": "dev", "id": 7})).await;
    assert_eq!(s["schema"]["name"], "Payment", "{s}");
    call(&k, "kafka.produce", json!({"cluster": "dev", "topic": "payments", "value_format": "avro",
        "value": {"id": "{{uuid}}", "amount": "12.50", "currency": "EUR", "at": 1_765_000_000_000_i64, "customer": {"id": 9}, "seq": 1}})).await;
    let got = call(
        &k,
        "kafka.consume",
        json!({"cluster": "dev", "topic": "payments", "from": "beginning"}),
    )
    .await;
    let m = &got["messages"][0];
    assert_eq!(m["value_format"], "avro", "{got}");
    assert_eq!(m["value"]["amount"], "12.50");
    assert_eq!(m["value"]["at"], "2025-12-06T05:46:40Z");
    k.shutdown().await.unwrap();
    drop(mock);
}

const STREAMS: &str = r#"package demo;
public class Streams {
    public static void main(String[] a) throws Exception {
        System.out.println("12:00:00.101 [main] INFO  o.a.k.s.KafkaStreams - stream-client [orders-app] Kafka Streams version: 3.9.1");
        System.out.println("12:00:00.250 [orders-app-StreamThread-1] INFO  o.a.k.s.p.i.StreamThread - stream-thread [orders-app-StreamThread-1] Topologies:");
        String[] t = {
            "   Sub-topology: 0",
            "    Source: KSTREAM-SOURCE-0000000000 (topics: [orders])",
            "      --> KSTREAM-FILTER-0000000001",
            "    Processor: KSTREAM-FILTER-0000000001 (stores: [])",
            "      --> KSTREAM-KEY-SELECT-0000000002",
            "      <-- KSTREAM-SOURCE-0000000000",
            "    Processor: KSTREAM-KEY-SELECT-0000000002 (stores: [])",
            "      --> totals-repartition-sink",
            "      <-- KSTREAM-FILTER-0000000001",
            "    Sink: totals-repartition-sink (topic: totals-repartition)",
            "      <-- KSTREAM-KEY-SELECT-0000000002",
            "",
            "  Sub-topology: 1",
            "    Source: totals-repartition-source (topics: [totals-repartition])",
            "      --> KSTREAM-AGGREGATE-0000000003",
            "    Processor: KSTREAM-AGGREGATE-0000000003 (stores: [totals-store])",
            "      --> KTABLE-TOSTREAM-0000000004",
            "      <-- totals-repartition-source",
            "    Processor: KTABLE-TOSTREAM-0000000004 (stores: [])",
            "      --> KSTREAM-SINK-0000000005",
            "      <-- KSTREAM-AGGREGATE-0000000003",
            "    Sink: KSTREAM-SINK-0000000005 (topic: customer-totals)",
            "      <-- KTABLE-TOSTREAM-0000000004",
            "",
        };
        for (String l : t) System.out.println(l);
        System.out.println("12:00:00.400 [orders-app-StreamThread-1] INFO  o.a.k.s.KafkaStreams - stream-client [orders-app] State transition from REBALANCING to RUNNING");
        System.out.flush();
        Thread.sleep(600_000);
    }
}
"#;

const STORAGE_TOOL: &str = r#"package kafka.tools;
import java.nio.file.*;
import java.util.Properties;
public class StorageTool {
    public static void main(String[] a) throws Exception {
        String conf = null;
        for (int i = 0; i + 1 < a.length; i++) if (a[i].equals("-c")) conf = a[i + 1];
        Properties p = new Properties();
        try (var r = new java.io.FileReader(conf)) { p.load(r); }
        Path d = Path.of(p.getProperty("log.dirs"));
        Files.createDirectories(d);
        Files.writeString(d.resolve("meta.properties"), "node.id=1\n");
        System.out.println("Formatting metadata directory " + d);
    }
}
"#;

const BROKER: &str = r#"package kafka;
import java.net.*;
import java.util.Properties;
public class Kafka {
    public static void main(String[] a) throws Exception {
        Properties p = new Properties();
        try (var r = new java.io.FileReader(a[0])) { p.load(r); }
        String l = p.getProperty("listeners").split(",")[0];
        int port = Integer.parseInt(l.substring(l.lastIndexOf(':') + 1));
        if (!new java.io.File(p.getProperty("log.dirs"), "meta.properties").exists()) {
            System.out.println("No meta.properties: format the storage first");
            System.exit(1);
        }
        ServerSocket s = new ServerSocket(port, 50, InetAddress.getByName("127.0.0.1"));
        System.out.println("[KafkaRaftServer nodeId=1] Kafka Server started");
        System.out.flush();
        while (true) s.accept().close();
    }
}
"#;

/// Compiles `sources` (name → text) into `dir/out`.
fn javac(dir: &Path, sources: &[(&str, &str)]) {
    let mut files = Vec::new();
    for (name, text) in sources {
        let p = dir.join("src").join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        files.push(p.to_string_lossy().into_owned());
    }
    let mut args = vec!["javac", "-d", "out"];
    args.extend(files.iter().map(String::as_str));
    sh(dir, &args);
}

async fn wait_log(k: &core_kernel::Kernel, run: &str, text: &str) {
    for _ in 0..150 {
        let v = call(k, "run.logs", json!({"run": run, "query": text})).await;
        if v["lines"].as_array().is_some_and(|a| !a.is_empty()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no `{text}` in {run}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn topology_of_a_running_app() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("orders-app");
    std::fs::create_dir_all(&app).unwrap();
    javac(&app, &[("demo/Streams.java", STREAMS)]);
    let k = start(tmp.path()).await;
    call(
        &k,
        "run.profile.save",
        json!({"profile": {
            "name": "orders-app", "root": app.to_string_lossy(), "main": "demo.Streams",
            "classpath": ["out"], "compile": false
        }}),
    )
    .await;
    let e = err(&k, "kafka.topology", json!({"run": "orders-app"})).await;
    assert!(!e.is_empty());
    call(&k, "run.start", json!({"run": "orders-app"})).await;
    wait_log(&k, "orders-app", "RUNNING").await;

    let t = call(&k, "kafka.topology", json!({"run": "orders-app"})).await;
    assert_eq!(t["source"], "run");
    let topo = &t["topology"];
    assert_eq!(topo["subtopologies"].as_array().unwrap().len(), 2, "{t}");
    assert_eq!(topo["sources"], json!(["orders", "totals-repartition"]));
    assert_eq!(
        topo["sinks"],
        json!(["customer-totals", "totals-repartition"])
    );
    assert_eq!(topo["stores"], json!(["totals-store"]));
    assert_eq!(topo["edges"].as_array().unwrap().len(), 6);
    let mermaid = t["mermaid"].as_str().unwrap();
    assert!(mermaid.starts_with("flowchart"), "{mermaid}");
    assert!(mermaid.contains("totals-store"));
    assert!(
        !mermaid.contains("State transition"),
        "the block ends where the log moves on"
    );

    // The same description served by the app itself, wrapped in JSON.
    let srv = core_fetch::test_server::TestServer::start().unwrap();
    let text: Vec<&str> = STREAMS
        .lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix('"')
                .and_then(|l| l.strip_suffix("\","))
        })
        .collect();
    srv.route(
        "/actuator/topology",
        core_fetch::test_server::Route::ok(
            json!({"orders-app": format!("Topologies:\n{}", text.join("\n"))}).to_string(),
        ),
    );
    let u = call(
        &k,
        "kafka.topology",
        json!({"url": format!("{}/actuator/topology", srv.base())}),
    )
    .await;
    assert_eq!(u["topology"]["edges"], topo["edges"]);
    let e = err(
        &k,
        "kafka.topology",
        json!({"url": "http://example.com/topology"}),
    )
    .await;
    assert!(e.contains("this machine only"), "{e}");
    call(&k, "run.stop", json!({"run": "orders-app"})).await;
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn topics_link_to_code() {
    let tmp = tempfile::tempdir().unwrap();
    let svc = tmp.path().join("billing");
    let src = svc.join("src/main/kotlin/acme/billing");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(svc.join("src/main/resources")).unwrap();
    std::fs::write(
        svc.join("src/main/resources/application.yml"),
        "app:\n  topics:\n    payments: payments-${ENV:dev}\n    invoices: invoices\n",
    )
    .unwrap();
    std::fs::write(
        src.join("Billing.kt"),
        r#"package acme.billing
const val REFUNDS = "refunds"
class Billing(private val template: KafkaTemplate<String, String>) {
    @KafkaListener(topics = ["${app.topics.payments}"], groupId = "billing")
    fun onPayment(p: String) {
        template.send("${app.topics.invoices}", p)
        template.send(REFUNDS, p)
    }
}
"#,
    )
    .unwrap();
    std::fs::create_dir_all(svc.join("build/generated")).unwrap();
    std::fs::write(
        svc.join("build/generated/X.kt"),
        r#"template.send("ignored", x)"#,
    )
    .unwrap();
    let k = start(tmp.path()).await;
    let r = call(&k, "kafka.links", json!({"roots": [svc]})).await;
    let topics: Vec<&str> = r["topics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["topic"].as_str().unwrap())
        .collect();
    assert_eq!(topics, ["invoices", "payments-dev", "refunds"], "{r}");
    let one = call(
        &k,
        "kafka.links",
        json!({"roots": [svc], "topic": "payments-dev"}),
    )
    .await;
    let c = &one["topics"][0]["consumers"][0];
    assert!(c["file"].as_str().unwrap().ends_with("Billing.kt"), "{one}");
    assert_eq!(c["line"], 4);
    k.shutdown().await.unwrap();
}

fn fake_distribution(dir: &Path) -> PathBuf {
    javac(
        dir,
        &[
            ("kafka/Kafka.java", BROKER),
            ("kafka/tools/StorageTool.java", STORAGE_TOOL),
        ],
    );
    let home = dir.join("kafka_2.13-0.0.0-test");
    std::fs::create_dir_all(home.join("libs")).unwrap();
    sh(
        dir,
        &[
            "jar",
            "cf",
            &home.join("libs/kafka-test.jar").to_string_lossy(),
            "-C",
            "out",
            ".",
        ],
    );
    home
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_local_broker_is_supervised() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let e = err(&k, "kafka.broker.start", json!({})).await;
    assert!(e.contains("kafka.broker.home"), "{e}");
    set(&k, "kafka.broker.home", json!(tmp.path().to_string_lossy()));
    let e = err(&k, "kafka.broker.start", json!({})).await;
    assert!(e.contains("not a Kafka distribution"), "{e}");
    set(
        &k,
        "kafka.broker.download",
        json!({"version": "3.9.1", "url": "http://x/kafka.tgz", "sha256": "0"}),
    );
    let e = err(&k, "kafka.broker.install", json!({})).await;
    assert!(e.contains("https://"), "{e}");

    let home = fake_distribution(tmp.path());
    set(&k, "kafka.broker.home", json!(home.to_string_lossy()));
    let s = call(&k, "kafka.broker.start", json!({"heap_mb": 256})).await;
    assert_eq!(s["started"], true, "{s}");
    let bootstrap = s["bootstrap"].as_str().unwrap().to_owned();
    assert!(TcpStream::connect(&bootstrap).is_ok());
    assert!(
        Path::new(s["data"].as_str().unwrap())
            .join("meta.properties")
            .exists()
    );
    let again = call(&k, "kafka.broker.start", json!({})).await;
    assert_eq!(again["started"], false);
    let local = call(&k, "kafka.cluster.get", json!({"cluster": "local"})).await;
    assert_eq!(local["bootstrap"], json!([bootstrap]));
    assert_eq!(local["local"], true);
    let st = call(&k, "kafka.broker.status", json!({})).await;
    assert_eq!(st["running"], true);
    let log = st["output"].to_string();
    assert!(log.contains("Kafka Server started"), "{st}");

    let stop = call(&k, "kafka.broker.stop", json!({})).await;
    assert_eq!(stop["stopped"], true);
    assert!(TcpStream::connect(&bootstrap).is_err());
    let st: Value = call(&k, "kafka.broker.status", json!({})).await;
    assert_eq!(st["running"], false);

    // A second start keeps the data unless asked for a fresh one.
    let s = call(&k, "kafka.broker.start", json!({"fresh": true})).await;
    assert_eq!(s["started"], true);
    call(&k, "kafka.broker.stop", json!({})).await;
    k.shutdown().await.unwrap();
}
