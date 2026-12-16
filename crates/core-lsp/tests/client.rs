#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_lsp::{Client, Handler, LspError, frame, path_to_uri, read_message, uri_to_path};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};

#[derive(Default)]
struct Seen(Mutex<Vec<(String, Value)>>);

impl Handler for Seen {
    fn notification(&self, method: &str, params: Value) {
        self.0.lock().unwrap().push((method.to_owned(), params));
    }
}

/// A fake server: answers `echo`, errors on `fail`, ignores `slow`, asks the
/// client for configuration once, and records every message it receives.
fn fake_server(
    stream: tokio::io::DuplexStream,
) -> (
    tokio::task::JoinHandle<Vec<Value>>,
    tokio::sync::mpsc::UnboundedSender<()>,
) {
    let (quit_tx, mut quit_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let handle = tokio::spawn(async move {
        let (r, mut w) = tokio::io::split(stream);
        let mut r = BufReader::new(r);
        let mut got = Vec::new();
        loop {
            let msg = tokio::select! {
                m = read_message(&mut r) => m,
                _ = quit_rx.recv() => break,
            };
            let Ok(Some(msg)) = msg else { break };
            got.push(msg.clone());
            let id = msg.get("id").cloned();
            match msg.get("method").and_then(Value::as_str) {
                Some("echo") => {
                    w.write_all(&frame(
                        &json!({"jsonrpc":"2.0","id":id,"result":msg["params"]}),
                    ))
                    .await
                    .unwrap();
                    w.write_all(&frame(
                        &json!({"jsonrpc":"2.0","method":"note","params":{"n":1}}),
                    ))
                    .await
                    .unwrap();
                    w.write_all(&frame(&json!({"jsonrpc":"2.0","id":"s1","method":"workspace/configuration","params":{"items":[{"section":"java"},{}]}})))
                        .await
                        .unwrap();
                }
                Some("fail") => {
                    w.write_all(&frame(
                        &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"nope"}}),
                    ))
                    .await
                    .unwrap();
                }
                Some("bye") => break,
                _ => {}
            }
        }
        got
    });
    (handle, quit_tx)
}

#[tokio::test]
async fn requests_notifications_and_server_requests() {
    let (client_end, server_end) = tokio::io::duplex(64 * 1024);
    let (server, _quit) = fake_server(server_end);
    let (r, w) = tokio::io::split(client_end);
    let seen = Arc::new(Seen::default());
    let client = Client::start(r, w, seen.clone());

    let answer = client
        .request("echo", json!({"x": 1}), Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(answer, json!({"x": 1}));

    match client
        .request("fail", json!({}), Duration::from_secs(5))
        .await
    {
        Err(LspError::Server { code, message }) => {
            assert_eq!(code, -32000);
            assert_eq!(message, "nope");
        }
        other => panic!("{other:?}"),
    }

    match client
        .request("slow", json!({}), Duration::from_millis(100))
        .await
    {
        Err(LspError::Timeout { method, .. }) => assert_eq!(method, "slow"),
        other => panic!("{other:?}"),
    }
    assert_eq!(client.in_flight(), 0);

    client.notify("bye", json!({})).unwrap();
    tokio::time::timeout(Duration::from_secs(5), client.closed())
        .await
        .unwrap();
    assert!(client.is_closed());
    assert!(matches!(
        client
            .request("echo", json!({}), Duration::from_secs(1))
            .await,
        Err(LspError::Closed)
    ));

    let got = server.await.unwrap();
    // The server got our cancel for the slow request and our answer to its
    // configuration request (one entry per item).
    assert!(got.iter().any(|m| m["method"] == "$/cancelRequest"));
    let reply = got.iter().find(|m| m["id"] == "s1").unwrap();
    assert_eq!(reply["result"], json!([null, null]));
    assert_eq!(seen.0.lock().unwrap()[0].0, "note");
}

#[tokio::test]
async fn pending_requests_fail_when_the_server_goes_away() {
    let (client_end, server_end) = tokio::io::duplex(1024);
    let (r, w) = tokio::io::split(client_end);
    let client = Client::start(r, w, Arc::new(core_lsp::NoopHandler));
    let c2 = client.clone();
    let req = tokio::spawn(async move {
        c2.request("never", json!({}), Duration::from_secs(30))
            .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(server_end);
    let res = tokio::time::timeout(Duration::from_secs(5), req)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(res, Err(LspError::Closed)));
}

#[tokio::test]
async fn framing_rejects_garbage() {
    let mut r = BufReader::new(&b"Content-Length: x\r\n\r\n{}"[..]);
    assert!(read_message(&mut r).await.is_err());
    let mut r = BufReader::new(&b"Content-Type: a\r\n\r\n{}"[..]);
    assert!(read_message(&mut r).await.is_err());
    let mut r = BufReader::new(&b""[..]);
    assert!(read_message(&mut r).await.unwrap().is_none());
    let mut ok = frame(&json!({"a": "é"}));
    ok.extend(frame(&json!(2)));
    let mut r = BufReader::new(&ok[..]);
    assert_eq!(read_message(&mut r).await.unwrap(), Some(json!({"a": "é"})));
    assert_eq!(read_message(&mut r).await.unwrap(), Some(json!(2)));
}

#[test]
fn uris_round_trip() {
    let p = std::path::Path::new("/tmp/a b/Ünï.java");
    let uri = path_to_uri(p);
    assert_eq!(uri, "file:///tmp/a%20b/%C3%9Cn%C3%AF.java");
    assert_eq!(uri_to_path(&uri).unwrap(), p);
    assert_eq!(
        uri_to_path("file:///C:/src/A.java").unwrap(),
        std::path::PathBuf::from("C:/src/A.java")
    );
    assert_eq!(
        path_to_uri(std::path::Path::new("C:\\src\\A.java")),
        "file:///C:/src/A.java"
    );
    assert_eq!(
        path_to_uri(std::path::Path::new(r"\\?\C:\src\A.java")),
        "file:///C:/src/A.java"
    );
}

/// Answers `ask` requests later, from another task, as a user would.
struct Later(tokio::sync::mpsc::UnboundedSender<(Value, core_lsp::Responder)>);

impl Handler for Later {
    fn notification(&self, _method: &str, _params: Value) {}

    fn request_deferred(&self, method: &str, params: Value, reply: core_lsp::Responder) {
        if method == "ask" {
            let _ = self.0.send((params, reply));
        } else {
            let _ = reply.send(self.request(method, &params));
        }
    }
}

#[tokio::test]
async fn line_framing_and_deferred_answers() {
    use core_lsp::{Framing, frame_line, read_line_message};
    let (client_end, server_end) = tokio::io::duplex(64 * 1024);
    let (r, w) = tokio::io::split(client_end);
    let (asks_tx, mut asks) = tokio::sync::mpsc::unbounded_channel();
    let client = Client::start_framed(r, w, Arc::new(Later(asks_tx)), Framing::NewlineDelimited);

    let server = tokio::spawn(async move {
        let (sr, mut sw) = tokio::io::split(server_end);
        let mut sr = BufReader::new(sr);
        // Two server requests: one answered later, one dropped unanswered.
        sw.write_all(&frame_line(
            &json!({"jsonrpc":"2.0","id":7,"method":"ask","params":{"q":"ok?"}}),
        ))
        .await
        .unwrap();
        sw.write_all(b"\n").await.unwrap();
        sw.write_all(&frame_line(
            &json!({"jsonrpc":"2.0","id":8,"method":"ask","params":{"q":"drop"}}),
        ))
        .await
        .unwrap();
        let mut answers = Vec::new();
        while answers.len() < 3 {
            let msg = read_line_message(&mut sr).await.unwrap().unwrap();
            if msg.get("method").and_then(Value::as_str) == Some("ping") {
                sw.write_all(&frame_line(
                    &json!({"jsonrpc":"2.0","id":msg["id"],"result":"pong"}),
                ))
                .await
                .unwrap();
            }
            answers.push(msg);
        }
        answers
    });

    let (first, reply) = asks.recv().await.unwrap();
    assert_eq!(first["q"], "ok?");
    let (second, dropped) = asks.recv().await.unwrap();
    assert_eq!(second["q"], "drop");
    drop(dropped);
    reply.send(Ok(json!({"answer": "yes"}))).unwrap();
    let pong = client
        .request("ping", json!({}), Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(pong, "pong");

    let got = server.await.unwrap();
    let by_id = |id: i64| got.iter().find(|m| m["id"] == id).cloned().unwrap();
    assert_eq!(by_id(8)["error"]["code"], core_lsp::INTERNAL_ERROR);
    assert_eq!(by_id(7)["result"]["answer"], "yes");
}

#[tokio::test]
async fn dropping_a_request_cancels_it() {
    let (client_end, server_end) = tokio::io::duplex(64 * 1024);
    let (server, quit) = fake_server(server_end);
    let (r, w) = tokio::io::split(client_end);
    let client = Client::start(r, w, Arc::new(Seen::default()));

    let slow = client.request("slow", json!({}), Duration::from_secs(30));
    // Poll it once so it is sent, then give up on it.
    let _ = tokio::time::timeout(Duration::from_millis(50), slow).await;
    assert_eq!(client.in_flight(), 0);
    client
        .request("echo", json!({"after": true}), Duration::from_secs(5))
        .await
        .unwrap();
    quit.send(()).unwrap();
    let got = server.await.unwrap();
    let methods: Vec<&str> = got.iter().filter_map(|m| m["method"].as_str()).collect();
    let slow_at = methods.iter().position(|m| *m == "slow").unwrap();
    let cancel_at = methods
        .iter()
        .position(|m| *m == "$/cancelRequest")
        .unwrap();
    assert!(cancel_at > slow_at, "{methods:?}");
}
