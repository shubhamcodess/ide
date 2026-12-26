#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Requests through the kernel, against a small server that says what it got.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

async fn start(root: &Path, secrets: &Arc<MemoryStore>) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root.join("home")));
    c.secrets = secrets.clone();
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (m, projectors) = mod_requests::RequestsModule::bundle();
    c.modules = vec![m];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}
async fn ask(k: &Kernel, cmd: &str, p: Value) -> Result<Value, String> {
    let r = k.handle().plugins().invoke(cmd, p).await;
    r.map_err(|e| e.to_string())
}
async fn call(k: &Kernel, cmd: &str, p: Value) -> Value {
    ask(k, cmd, p)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// Answers with the request as it came; `/on` sends on to `/end`.
fn echo() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut got = Vec::new();
            let mut buf = [0; 4096];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    if n == 0 { break } else { continue }
                };
                let long = head
                    .lines()
                    .find_map(|l| {
                        l.to_lowercase()
                            .strip_prefix("content-length:")?
                            .trim()
                            .parse()
                            .ok()
                    })
                    .unwrap_or(0_usize);
                if body.len() < long && n > 0 {
                    continue;
                }
                let on = if text.starts_with("GET /on ") {
                    "302 Found\r\nLocation: /end"
                } else {
                    "200 OK\r\nContent-Type: text/plain"
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {on}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
                break;
            }
        }
    });
    base
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_brings_variables_and_a_description_its_requests() {
    let t = tempfile::tempdir().unwrap();
    let k = start(t.path(), &Arc::default()).await;
    let base = echo();
    let file = t.path().join("order.json");
    std::fs::write(&file, r#"{"n": 1}"#).unwrap();
    let env = call(
        &k,
        "requests.env.save",
        json!({"env": {"id": "", "name": "Dev", "place": "/w",
            "vars": [{"name": "host", "value": base, "secret": false}]}}),
    )
    .await;
    let r = json!({"url": "{{root}}/a/{{n}}", "method": "POST", "place": "/w",
        "headers": [{"name": "X-Token", "value": "{{token}}", "on": true}],
        "body": {"kind": "file", "text": file}});
    let vars = json!([
        ["root", "{{host}}/api"],
        ["n", "7"],
        ["token", "s3cret-of-file"]
    ]);
    let ask_it = json!({"request": r, "env": env["env"]["id"], "vars": vars});
    let got = call(&k, "requests.send", ask_it).await;
    let body = got["body"].as_str().unwrap();
    assert!(body.starts_with("POST /api/a/7 "), "{body}");
    assert!(
        body.to_lowercase()
            .contains("content-type: application/json")
    );
    assert!(body.contains("s3cret-of-file") && body.ends_with(r#"{"n": 1}"#));
    // What was sent names the variables only.
    let list = call(&k, "requests.list", json!({"place": "/w"})).await;
    assert!(!list["sent"].to_string().contains("s3cret-of-file"));

    let api = t.path().join("api.yaml");
    let yaml = "openapi: 3.0.0\ninfo: {title: Shop}\npaths:\n  /o:\n    get: {summary: All}\n";
    std::fs::write(&api, yaml).unwrap();
    let d = call(&k, "requests.openapi", json!({ "path": api })).await;
    assert_eq!(d["title"], "Shop");
    assert_eq!(d["operations"][0]["request"]["url"], "/o");
    // The text of an open file wins over the disk.
    let e = ask(&k, "requests.openapi", json!({"path": api, "text": "a: 1"})).await;
    assert!(e.unwrap_err().contains("no OpenAPI"));
    let e = ask(&k, "requests.openapi", json!({ "base": base })).await;
    assert!(e.unwrap_err().contains("springdoc"));
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_is_sent_kept_and_never_shows_its_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemoryStore::default());
    let k = start(tmp.path(), &secrets).await;
    let base = echo();
    let env = call(
        &k,
        "requests.env.save",
        json!({ "env": { "name": "Local", "place": "/acme", "vars": [
            { "name": "who", "value": "ann" },
            { "name": "pw", "value": "h1dden", "secret": true } ] } }),
    )
    .await;
    assert!(!env.to_string().contains("h1dden"));
    let env_id = env["env"]["id"].clone();
    let request = json!({
        "place": "/acme", "method": "post", "url": "/pay/{id}?who={{who}}",
        "path": { "id": "7 a" },
        "headers": [{ "name": "X-One", "value": "1" }, { "name": "X-Two", "value": "2", "on": false }],
        "auth": { "kind": "bearer", "secret": "t0ken-value" },
        "body": { "kind": "json", "text": "{\"p\":\"{{pw}}\"}" },
    });
    let a = call(
        &k,
        "requests.send",
        json!({ "request": request, "base": base, "env": env_id }),
    )
    .await;
    let said = a["body"].as_str().unwrap().to_owned();
    assert_eq!(a["status"], 200);
    for part in [
        "POST /pay/7%20a?who=ann HTTP/1.1",
        "Bearer t0ken-value",
        "{\"p\":\"h1dden\"}",
        "application/json",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
    assert!(said.to_lowercase().contains("x-one: 1") && !said.to_lowercase().contains("x-two"));

    // Sent again from the list, it still knows its token; so does the kept one.
    let list = call(&k, "requests.list", json!({ "place": "/acme" })).await;
    let before = list["sent"][0].clone();
    assert_eq!(before["request"]["auth"]["secret"], "(kept)");
    assert_eq!(before["status"], 200);
    let mut again = before["request"].clone();
    again["name"] = json!("Pay");
    again["group"] = json!("Orders");
    let kept = call(
        &k,
        "requests.save",
        json!({ "request": again, "from": before["id"] }),
    )
    .await;
    let id = kept["request"]["id"].as_str().unwrap().to_owned();
    assert_eq!(kept["request"]["auth"]["secret"], "(kept)");

    k.shutdown().await.unwrap();
    for f in walk(tmp.path()) {
        let bytes = std::fs::read(&f).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("t0ken-value") && !text.contains("h1dden"),
            "{}",
            f.display()
        );
    }

    // After a start the kept one works; the list of sent ones has no secrets any more.
    let k = start(tmp.path(), &secrets).await;
    let list = call(&k, "requests.list", json!({ "place": "/acme" })).await;
    assert_eq!(list["kept"][0]["group"], "Orders");
    assert_eq!(list["envs"][0]["vars"][1]["value"], "(kept)");
    let sent = |from: &str| json!({ "request": list["kept"][0], "from": from, "base": base, "env": env_id });
    let a = call(&k, "requests.send", sent(&id)).await;
    assert!(a["body"].as_str().unwrap().contains("Bearer t0ken-value"));
    let e = ask(&k, "requests.send", sent(before["id"].as_str().unwrap()))
        .await
        .unwrap_err();
    assert!(e.contains("the authorization again"), "{e}");
    assert!(
        call(&k, "requests.list", json!({ "place": "/other" })).await["kept"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Removed and brought back, with its token.
    call(&k, "requests.remove", json!({ "ids": [id] })).await;
    assert_eq!(
        call(&k, "requests.list", json!({ "place": "/acme" })).await["kept"],
        json!([])
    );
    call(&k, "requests.restore", json!({ "ids": [id] })).await;
    let a = call(&k, "requests.send", sent(&id)).await;
    assert!(a["body"].as_str().unwrap().contains("Bearer t0ken-value"));
    call(&k, "requests.forget", json!({ "place": "/acme" })).await;
    assert_eq!(
        call(&k, "requests.list", json!({ "place": "/acme" })).await["sent"],
        json!([])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forms_files_ways_on_and_what_goes_wrong() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path(), &Arc::new(MemoryStore::default())).await;
    let base = echo();
    let send = |r: Value| ask(&k, "requests.send", json!({ "request": r, "base": base }));
    let form = json!({ "kind": "form", "fields": [{ "name": "a b", "value": "1&2" }] });
    let said = send(json!({ "method": "POST", "url": "/f", "body": form }))
        .await
        .unwrap();
    assert!(
        said["body"].as_str().unwrap().ends_with("a+b=1%262"),
        "{said}"
    );

    let file = tmp.path().join("note.txt");
    std::fs::write(&file, "hello file").unwrap();
    let files = json!({ "kind": "files", "fields": [
        { "name": "n", "value": "v" }, { "name": "f", "value": file, "file": true }] });
    let said = send(json!({ "method": "POST", "url": "/f", "body": files }))
        .await
        .unwrap();
    let said = said["body"].as_str().unwrap();
    assert!(
        said.contains("filename=\"note.txt\"") && said.contains("hello file"),
        "{said}"
    );

    let basic = json!({ "kind": "basic", "user": "me", "secret": "s3c" });
    let said = send(json!({ "url": "/b", "auth": basic })).await.unwrap();
    assert!(said["body"].as_str().unwrap().contains("Basic bWU6czNj"));

    let on = send(json!({ "url": "/on" })).await.unwrap();
    assert_eq!(
        (on["status"].as_u64(), on["went"].as_str()),
        (Some(200), Some(&*format!("{base}/end")))
    );
    let stay = send(json!({ "url": "/on", "follow": false }))
        .await
        .unwrap();
    assert_eq!(
        (stay["status"].as_u64(), stay["went"].is_null()),
        (Some(302), true)
    );

    let none = send(json!({ "url": "http://127.0.0.1:9/x" }))
        .await
        .unwrap_err();
    assert!(none.contains("Nothing answers at 127.0.0.1:9"), "{none}");
    let bad = send(json!({ "url": "/x", "headers": [{ "name": "a b", "value": "" }] })).await;
    assert!(bad.unwrap_err().contains("name of a header"));
    // One that failed is in the list too, without a status.
    let list = call(&k, "requests.list", json!({ "place": "" })).await;
    assert!(list["sent"][0]["status"].is_null());
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p))
        } else {
            out.push(p)
        }
    }
    out
}

/// Takes what comes and never answers; says when the other side is gone.
fn silent() -> (String, std::sync::mpsc::Receiver<()>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let (gone, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let (mut s, gone) = (s.unwrap(), gone.clone());
            std::thread::spawn(move || {
                let mut buf = [0; 4096];
                while s.read(&mut buf).unwrap_or(0) > 0 {}
                let _ = gone.send(());
            });
        }
    });
    (base, told)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_has_its_time_and_all_of_it_while_debugging() {
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let k = Arc::new(start(dir.path(), &Arc::new(MemoryStore::default())).await);
    let (base, gone) = silent();
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("requests.timeout_seconds", json!(1))
        .unwrap();
    let send = |ticket: &str, unhurried: bool| {
        let (k, p) = (
            k.clone(),
            json!({ "request": { "method": "GET", "url": "/slow" }, "base": base,
                    "ticket": ticket, "unhurried": unhurried }),
        );
        tokio::spawn(async move { ask(&k, "requests.send", p).await })
    };
    let ended = || gone.recv_timeout(Duration::from_secs(5)).unwrap();

    // In time, or told; and the connection is not left behind.
    let e = send("a", false).await.unwrap().unwrap_err();
    assert!(e.contains("did not answer within 1 s"), "{e}");
    ended();

    // Debugged from the start, or from then on: past the limit it still waits.
    let (b, c) = (send("b", true), send("c", false));
    tokio::time::sleep(Duration::from_millis(400)).await;
    let r = call(&k, "requests.wait", json!({ "id": "c" })).await;
    assert_eq!(r["waits"], true);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(!b.is_finished() && !c.is_finished());

    // Stopped by the person it ends at once, for the server too.
    for (id, t) in [("b", b), ("c", c)] {
        let r = call(&k, "requests.stop", json!({ "id": id })).await;
        assert_eq!(r["stopped"], true);
        let r = tokio::time::timeout(Duration::from_secs(5), t).await;
        assert!(r.unwrap().unwrap().is_err());
        ended();
    }
    let r = call(&k, "requests.stop", json!({ "id": "b" })).await;
    assert_eq!(r["stopped"], false);
}
