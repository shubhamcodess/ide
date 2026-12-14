//! A small, dependency-light Language Server Protocol client.
//!
//! * `Content-Length` framing over any async reader/writer pair (a
//!   supervised process's stdout/stdin in practice).
//! * Requests are correlated by id and time out; a timed-out request is
//!   cancelled with `$/cancelRequest`.
//! * Notifications and server-to-client requests go to a [`Handler`]. The
//!   default handler answers the requests servers send during start-up
//!   (`workspace/configuration`, `client/registerCapability`,
//!   `window/workDoneProgress/create`) so a server never stalls on us.
//!
//! Messages are plain [`serde_json::Value`]s: the editor layer maps the few
//! shapes it needs, which keeps this crate small and version-agnostic.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::sync::{mpsc, oneshot, watch};

/// Largest message accepted from a server.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

/// JSON-RPC "method not found".
pub const METHOD_NOT_FOUND: i64 = -32601;

/// Errors raised by the client.
#[derive(Debug, thiserror::Error)]
pub enum LspError {
    /// The connection is gone (the server exited or closed its pipes).
    #[error("language server connection closed")]
    Closed,
    /// No answer in time.
    #[error("`{method}` got no answer within {ms} ms")]
    Timeout {
        /// Request method.
        method: String,
        /// Timeout used.
        ms: u64,
    },
    /// The server answered with an error.
    #[error("language server error {code}: {message}")]
    Server {
        /// JSON-RPC error code.
        code: i64,
        /// Message.
        message: String,
    },
    /// Malformed framing or JSON.
    #[error("language server protocol error: {0}")]
    Protocol(String),
    /// Pipe failure.
    #[error("language server I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// An error answer to a server-to-client request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseError {
    /// JSON-RPC error code.
    pub code: i64,
    /// Message.
    pub message: String,
}

/// Receives what the server sends on its own. Called on the reader task:
/// keep it quick and never block.
pub trait Handler: Send + Sync + 'static {
    /// A notification (`textDocument/publishDiagnostics`, `window/logMessage`, ...).
    fn notification(&self, _method: &str, _params: Value) {}

    /// A request from the server. The default answers the common start-up
    /// requests and refuses everything else.
    ///
    /// # Errors
    /// An error answer for the server.
    fn request(&self, method: &str, params: &Value) -> Result<Value, ResponseError> {
        default_request(method, params, |_| Value::Null)
    }
}

/// The default answers to server requests. `config` returns the value for
/// one `workspace/configuration` section.
///
/// # Errors
/// Method not found for requests the client does not implement.
pub fn default_request(
    method: &str,
    params: &Value,
    config: impl Fn(Option<&str>) -> Value,
) -> Result<Value, ResponseError> {
    match method {
        "workspace/configuration" => {
            let items = params
                .get("items")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            Ok(Value::Array(
                items
                    .iter()
                    .map(|i| config(i.get("section").and_then(Value::as_str)))
                    .collect(),
            ))
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create"
        | "workspace/semanticTokens/refresh"
        | "workspace/inlayHint/refresh"
        | "workspace/codeLens/refresh"
        | "workspace/diagnostic/refresh" => Ok(Value::Null),
        "workspace/workspaceFolders" => Ok(Value::Null),
        "workspace/applyEdit" => {
            Ok(json!({ "applied": false, "failureReason": "not supported yet" }))
        }
        "window/showMessageRequest" => Ok(Value::Null),
        _ => Err(ResponseError {
            code: METHOD_NOT_FOUND,
            message: format!("`{method}` is not supported by this client"),
        }),
    }
}

/// A handler that ignores notifications and gives default answers.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopHandler;
impl Handler for NoopHandler {}

type Pending = HashMap<i64, oneshot::Sender<Result<Value, LspError>>>;

struct Shared {
    out: mpsc::UnboundedSender<Vec<u8>>,
    pending: Mutex<Pending>,
    next_id: AtomicI64,
    closed: watch::Sender<bool>,
}

impl Shared {
    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        self.closed.send_replace(true);
        for (_, tx) in self.pending().drain() {
            let _ = tx.send(Err(LspError::Closed));
        }
    }

    fn send(&self, msg: &Value) -> Result<(), LspError> {
        if *self.closed.borrow() {
            return Err(LspError::Closed);
        }
        self.out.send(frame(msg)).map_err(|_| LspError::Closed)
    }
}

/// A connection to one language server. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Starts the reader and writer tasks on the current tokio runtime.
    pub fn start<R, W>(reader: R, writer: W, handler: Arc<dyn Handler>) -> Self
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let (out, out_rx) = mpsc::unbounded_channel();
        let (closed, _) = watch::channel(false);
        let shared = Arc::new(Shared {
            out,
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            closed,
        });
        tokio::spawn(write_loop(writer, out_rx, Arc::clone(&shared)));
        tokio::spawn(read_loop(
            BufReader::new(reader),
            handler,
            Arc::clone(&shared),
        ));
        Self { shared }
    }

    /// Sends a request and waits for its answer.
    ///
    /// # Errors
    /// Closed connection, timeout (the request is then cancelled) or an
    /// error answer.
    pub async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, LspError> {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.shared.pending().insert(id, tx);
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(e) = self.shared.send(&msg) {
            self.shared.pending().remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(LspError::Closed),
            Err(_) => {
                self.shared.pending().remove(&id);
                let _ = self.notify("$/cancelRequest", json!({ "id": id }));
                Err(LspError::Timeout {
                    method: method.to_owned(),
                    ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
                })
            }
        }
    }

    /// Sends a notification.
    ///
    /// # Errors
    /// Closed connection.
    pub fn notify(&self, method: &str, params: Value) -> Result<(), LspError> {
        self.shared
            .send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    /// Whether the connection is gone.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        *self.shared.closed.borrow()
    }

    /// Resolves once the connection is gone.
    pub async fn closed(&self) {
        let mut rx = self.shared.closed.subscribe();
        let _ = rx.wait_for(|c| *c).await;
    }

    /// Requests in flight.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.shared.pending().len()
    }
}

/// Frames one message.
#[must_use]
pub fn frame(msg: &Value) -> Vec<u8> {
    let body = msg.to_string();
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}

/// Reads one framed message; `Ok(None)` at a clean end of stream.
///
/// # Errors
/// Bad headers, oversized or malformed body, or I/O failure.
pub async fn read_message<R: AsyncBufRead + Unpin>(
    reader: &mut R,
) -> Result<Option<Value>, LspError> {
    let mut length: Option<usize> = None;
    let mut line = String::new();
    let mut seen_header = false;
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            return if seen_header {
                Err(LspError::Protocol("stream ended inside headers".to_owned()))
            } else {
                Ok(None)
            };
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if seen_header {
                break;
            }
            continue;
        }
        seen_header = true;
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse().map_err(|_| {
                LspError::Protocol(format!("bad Content-Length `{}`", value.trim()))
            })?);
        }
    }
    let length = length.ok_or_else(|| LspError::Protocol("missing Content-Length".to_owned()))?;
    if length > MAX_MESSAGE_BYTES {
        return Err(LspError::Protocol(format!(
            "message of {length} bytes is too large"
        )));
    }
    let mut body = vec![0_u8; length];
    reader.read_exact(&mut body).await?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| LspError::Protocol(format!("bad JSON: {e}")))
}

async fn write_loop<W: AsyncWrite + Unpin>(
    mut writer: W,
    mut rx: mpsc::UnboundedReceiver<Vec<u8>>,
    shared: Arc<Shared>,
) {
    let mut closed = shared.closed.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => {
                let Some(bytes) = msg else { break };
                let ok = writer.write_all(&bytes).await.is_ok() && writer.flush().await.is_ok();
                if !ok {
                    tracing::debug!("language server stdin closed");
                    shared.close();
                    break;
                }
            }
            changed = closed.changed() => {
                if changed.is_err() || *closed.borrow() {
                    break;
                }
            }
        }
    }
    let _ = writer.shutdown().await;
}

async fn read_loop<R: AsyncBufRead + Unpin>(
    mut reader: R,
    handler: Arc<dyn Handler>,
    shared: Arc<Shared>,
) {
    loop {
        let msg = match read_message(&mut reader).await {
            Ok(Some(m)) => m,
            Ok(None) => break,
            Err(e) => {
                tracing::warn!(error = %e, "language server sent a bad message; closing");
                break;
            }
        };
        let method = msg.get("method").and_then(Value::as_str);
        let id = msg.get("id");
        match (method, id) {
            (Some(method), Some(id)) => {
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                let reply = match handler.request(method, &params) {
                    Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": e.code, "message": e.message },
                    }),
                };
                let _ = shared.send(&reply);
            }
            (Some(method), None) => {
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                handler.notification(method, params);
            }
            (None, Some(id)) => {
                let Some(id) = id.as_i64() else { continue };
                let Some(tx) = shared.pending().remove(&id) else {
                    continue;
                };
                let answer = match msg.get("error") {
                    Some(err) => Err(LspError::Server {
                        code: err.get("code").and_then(Value::as_i64).unwrap_or(0),
                        message: err
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    }),
                    None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = tx.send(answer);
            }
            (None, None) => {}
        }
    }
    shared.close();
}

/// A `file://` URI for an absolute path (percent-encoding what LSP servers
/// expect encoded).
#[must_use]
pub fn path_to_uri(path: &std::path::Path) -> String {
    let s = strip_verbatim(&path.to_string_lossy()).replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        // Windows drive path: file:///C:/...
        out.push('/');
    }
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(char::from(b));
            }
            _ => {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push('%');
                out.push(char::from(HEX[usize::from(b >> 4)]));
                out.push(char::from(HEX[usize::from(b & 0xF)]));
            }
        }
    }
    out
}

/// Drops the Windows extended-length prefix (`\\?\`) that
/// `canonicalize` adds, which language servers do not understand.
#[must_use]
pub fn strip_verbatim(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

/// The path of a `file://` URI, if it is one.
#[must_use]
pub fn uri_to_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let mut s = String::from_utf8(out).ok()?;
    // file:///C:/x -> C:/x
    if s.len() >= 3 && s.as_bytes()[0] == b'/' && s.as_bytes()[2] == b':' {
        s.remove(0);
    }
    Some(std::path::PathBuf::from(s))
}
