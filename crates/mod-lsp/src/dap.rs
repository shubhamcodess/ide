//! A Debug Adapter Protocol client (ADR-0025): the same `Content-Length`
//! framing as LSP over a TCP connection to the Java debug server that runs
//! inside JDT LS. Responses are matched to requests by sequence number;
//! events are kept, numbered, in a bounded buffer that callers read after a
//! point and can wait on.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, oneshot};

/// Events kept per session.
pub const MAX_EVENTS: usize = 5_000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One buffered event.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Position in the session's event stream, from 1.
    pub n: u64,
    /// `stopped`, `output`, `thread`, `terminated`, ...
    pub event: String,
    pub body: Value,
}

#[derive(Default)]
struct Events {
    next: u64,
    items: VecDeque<Event>,
}

struct Shared {
    pending: Mutex<HashMap<i64, oneshot::Sender<Value>>>,
    events: Mutex<Events>,
    notify: Notify,
    closed: AtomicBool,
    /// The program is gone; some adapters stay after it.
    over: AtomicBool,
}

type Writer = Box<dyn AsyncWrite + Send + Unpin>;

/// A connected debug adapter.
pub struct Dap {
    writer: tokio::sync::Mutex<Writer>,
    seq: AtomicI64,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Dap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dap")
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

impl Dap {
    /// Connects to an adapter listening on a local port.
    ///
    /// # Errors
    /// The connection failed.
    pub async fn connect(port: u16) -> Result<Self, String> {
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| format!("cannot reach the debug adapter on port {port}: {e}"))?;
        let (r, w) = stream.into_split();
        Ok(Self::start(r, w))
    }

    /// A client over any pipe pair (tests).
    pub fn start<R, W>(reader: R, writer: W) -> Self
    where
        R: tokio::io::AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            events: Mutex::new(Events::default()),
            notify: Notify::new(),
            closed: AtomicBool::new(false),
            over: AtomicBool::new(false),
        });
        let dap = Self {
            writer: tokio::sync::Mutex::new(Box::new(writer)),
            seq: AtomicI64::new(1),
            shared: Arc::clone(&shared),
        };
        tokio::spawn(read_loop(BufReader::new(reader), shared));
        dap
    }

    /// Whether the adapter went away.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// Whether the program is gone, or the adapter.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.is_closed() || self.shared.over.load(Ordering::SeqCst)
    }

    async fn send(&self, msg: &Value) -> Result<(), String> {
        let bytes = core_lsp::frame(msg);
        let mut w = self.writer.lock().await;
        w.write_all(&bytes).await.map_err(|e| e.to_string())?;
        w.flush().await.map_err(|e| e.to_string())
    }

    /// Sends a request and returns the response body.
    ///
    /// # Errors
    /// The adapter refused it (with its message), went away, or did not
    /// answer in time.
    pub async fn request(
        &self,
        command: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        if self.is_closed() {
            return Err("the debug session has ended".to_owned());
        }
        let seq = self.seq.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        lock(&self.shared.pending).insert(seq, tx);
        let msg =
            json!({ "seq": seq, "type": "request", "command": command, "arguments": arguments });
        if let Err(e) = self.send(&msg).await {
            lock(&self.shared.pending).remove(&seq);
            return Err(e);
        }
        let resp = match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(v)) => v,
            Ok(Err(_)) => return Err("the debug session has ended".to_owned()),
            Err(_) => {
                lock(&self.shared.pending).remove(&seq);
                return Err(format!("the debugger did not answer `{command}` in time"));
            }
        };
        if resp.get("success").and_then(Value::as_bool) == Some(true) {
            Ok(resp.get("body").cloned().unwrap_or(Value::Null))
        } else {
            let msg = resp
                .pointer("/body/error/format")
                .or_else(|| resp.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("request failed");
            Err(format!("{command}: {msg}"))
        }
    }

    /// Events after `after`, at most `limit`.
    #[must_use]
    pub fn events(&self, after: u64, limit: usize) -> Vec<Event> {
        lock(&self.shared.events)
            .items
            .iter()
            .filter(|e| e.n > after)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Number of the newest event.
    #[must_use]
    pub fn last_event(&self) -> u64 {
        lock(&self.shared.events).next
    }

    /// Waits until an event after `after` matches, or the time runs out.
    pub async fn wait_for(&self, after: u64, wanted: &[&str], wait: Duration) -> Option<Event> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let notified = self.shared.notify.notified();
            if let Some(e) = lock(&self.shared.events)
                .items
                .iter()
                .find(|e| e.n > after && (wanted.is_empty() || wanted.contains(&e.event.as_str())))
            {
                return Some(e.clone());
            }
            if self.is_closed() {
                return None;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return None;
            }
        }
    }
}

async fn read_loop<R: tokio::io::AsyncRead + Unpin>(mut reader: BufReader<R>, shared: Arc<Shared>) {
    while let Ok(Some(msg)) = core_lsp::read_message(&mut reader).await {
        match msg.get("type").and_then(Value::as_str) {
            Some("response") => {
                let id = msg.get("request_seq").and_then(Value::as_i64).unwrap_or(-1);
                if let Some(tx) = lock(&shared.pending).remove(&id) {
                    let _ = tx.send(msg);
                }
            }
            Some("event") => {
                if matches!(msg["event"].as_str(), Some("terminated" | "exited")) {
                    shared.over.store(true, Ordering::SeqCst);
                }
                {
                    let mut ev = lock(&shared.events);
                    ev.next += 1;
                    let n = ev.next;
                    if ev.items.len() >= MAX_EVENTS {
                        ev.items.pop_front();
                    }
                    ev.items.push_back(Event {
                        n,
                        event: msg
                            .get("event")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        body: msg.get("body").cloned().unwrap_or(Value::Null),
                    });
                }
                shared.notify.notify_waiters();
            }
            // Reverse requests (run in terminal, start debugging) are not
            // supported; the adapter is told so by the absent answer's
            // timeout on its side.
            _ => {}
        }
    }
    shared.closed.store(true, Ordering::SeqCst);
    lock(&shared.pending).clear();
    shared.notify.notify_waiters();
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn requests_responses_and_events() {
        let (client_side, mut adapter) = tokio::io::duplex(64 * 1024);
        let (r, w) = tokio::io::split(client_side);
        let dap = Arc::new(Dap::start(r, w));
        let d2 = Arc::clone(&dap);
        let call = tokio::spawn(async move {
            d2.request("threads", json!({}), Duration::from_secs(5))
                .await
        });
        // Read the request the client sent.
        let mut buf = vec![0_u8; 4096];
        let n = adapter.read(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
        assert!(text.starts_with("Content-Length:") && text.contains("\"command\":\"threads\""));
        let event = json!({ "seq": 1, "type": "event", "event": "stopped", "body": { "threadId": 7, "reason": "breakpoint" } });
        let resp = json!({ "seq": 2, "type": "response", "request_seq": 1, "success": true, "command": "threads", "body": { "threads": [{ "id": 7, "name": "main" }] } });
        let mut out = core_lsp::frame(&event);
        out.extend(core_lsp::frame(&resp));
        adapter.write_all(&out).await.unwrap();
        let body = call.await.unwrap().unwrap();
        assert_eq!(body["threads"][0]["id"], 7);
        let e = dap
            .wait_for(0, &["stopped"], Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!((e.n, e.body["reason"].as_str()), (1, Some("breakpoint")));
        assert!(
            dap.wait_for(1, &["stopped"], Duration::from_millis(50))
                .await
                .is_none()
        );

        // A refused request carries the adapter's message.
        let d3 = Arc::clone(&dap);
        let call = tokio::spawn(async move {
            d3.request(
                "evaluate",
                json!({ "expression": "x" }),
                Duration::from_secs(5),
            )
            .await
        });
        let _ = adapter.read(&mut buf).await.unwrap();
        let bad = json!({ "seq": 3, "type": "response", "request_seq": 2, "success": false, "command": "evaluate", "message": "x cannot be resolved" });
        adapter.write_all(&core_lsp::frame(&bad)).await.unwrap();
        assert!(
            call.await
                .unwrap()
                .unwrap_err()
                .contains("x cannot be resolved")
        );

        // The program ends; the adapter stays.
        assert!(!dap.is_over());
        let gone = json!({ "seq": 4, "type": "event", "event": "terminated" });
        adapter.write_all(&core_lsp::frame(&gone)).await.unwrap();
        dap.wait_for(1, &["terminated"], Duration::from_secs(5))
            .await
            .unwrap();
        assert!(dap.is_over() && !dap.is_closed());

        drop(adapter);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(dap.is_closed());
        assert!(
            dap.request("threads", json!({}), Duration::from_secs(1))
                .await
                .is_err()
        );
    }
}
