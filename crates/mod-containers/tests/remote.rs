#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A remote engine over mutual TLS with a corporate CA (the fallback on a
//! VDI or locked-down machine), played by `openssl s_server` serving the
//! Docker Engine API's `/version` answer as files.

mod common;

use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use common::{call, set, start};
use serde_json::json;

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

/// A corporate CA and an unrelated one; a server certificate for localhost
/// and client certificates signed by each.
fn pki(dir: &Path) {
    std::fs::write(
        dir.join("server.ext"),
        "subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n",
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
    for (name, ca, ext, cn) in [
        ("server", "ca", "server.ext", "localhost"),
        ("client", "ca", "client.ext", "dev"),
        ("stranger", "other", "client.ext", "stranger"),
    ] {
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
                &format!("{ca}.pem"),
                "-CAkey",
                &format!("{ca}.key"),
                "-CAcreateserial",
                "-out",
                &format!("{name}.pem"),
                "-days",
                "2",
                "-extfile",
                ext,
            ],
        );
    }
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remote_engine_over_mutual_tls() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    pki(dir);
    // The engine's answers, at the paths a client may ask for.
    let version = json!({
        "Version": "27.3.1", "ApiVersion": "1.47", "MinAPIVersion": "1.24", "Os": "linux",
        "Arch": "amd64", "Components": [{"Name": "Engine", "Version": "27.3.1"}],
    })
    .to_string();
    let www = dir.join("www");
    for sub in ["", "v1.47", "v1.57"] {
        std::fs::create_dir_all(www.join(sub)).unwrap();
        std::fs::write(www.join(sub).join("version"), &version).unwrap();
    }
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new("openssl")
        .args(["s_server", "-quiet", "-WWW", "-accept"])
        .arg(port.to_string())
        .args([
            "-cert",
            "../server.pem",
            "-key",
            "../server.key",
            "-CAfile",
            "../ca.pem",
            "-Verify",
            "1",
            "-verify_return_error",
        ])
        .current_dir(&www)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _server = Server(child);
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let k = start(dir).await;
    let host = format!("tcp://localhost:{port}");
    let tls = |ca: &str, client: &str| {
        json!({
            "host": host,
            "tls": {"ca": dir.join(ca), "cert": dir.join(format!("{client}.pem")), "key": dir.join(format!("{client}.key"))},
        })
    };

    // Trusted both ways: found. (It is on localhost here; a team engine on
    // another host reads `local: false`, see the engine unit tests.)
    set(&k, "containers.engine", tls("ca.pem", "client"));
    let e = call(&k, "containers.engines", json!({})).await;
    let c = &e["candidates"][0];
    assert_eq!(c["status"]["answers"], true, "{e}");
    assert_eq!(c["status"]["engine"]["kind"], "docker");
    assert_eq!(c["status"]["engine"]["version"], "27.3.1");
    assert_eq!(c["status"]["engine"]["local"], true);

    // The engine's certificate is not trusted with another CA.
    set(&k, "containers.engine", tls("other.pem", "client"));
    let e = call(&k, "containers.engines", json!({})).await;
    let c = &e["candidates"][0];
    assert_eq!(c["status"]["answers"], false, "{e}");
    let why = c["status"]["error"].as_str().unwrap().to_lowercase();
    assert!(
        why.contains("certificate") || why.contains("unknownissuer"),
        "{why}"
    );

    // The engine refuses a client certificate it does not trust.
    set(&k, "containers.engine", tls("ca.pem", "stranger"));
    let e = call(&k, "containers.engines", json!({})).await;
    assert_eq!(e["candidates"][0]["status"]["answers"], false, "{e}");

    // Missing files are named.
    set(&k, "containers.engine", tls("missing.pem", "client"));
    let e = call(&k, "containers.engines", json!({})).await;
    let why = e["candidates"][0]["status"]["error"].as_str().unwrap();
    assert!(why.contains("missing.pem"), "{why}");

    // https without certificates is refused before connecting.
    set(
        &k,
        "containers.engine",
        json!(format!("https://localhost:{port}")),
    );
    let e = call(&k, "containers.engines", json!({})).await;
    let why = e["candidates"][0]["status"]["error"].as_str().unwrap();
    assert!(why.contains("needs tls"), "{why}");
}
