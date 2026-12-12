//! The local API gateway (northstar §5.3, §17.2): JSON-RPC 2.0 over
//! WebSocket, bound to 127.0.0.1 only, on a random port by default, with a
//! per-session token. The same API serves the desktop shell, browser mode,
//! a CLI and out-of-process plugins.
//!
//! Authentication, either:
//! * `Authorization: Bearer <token>` on the upgrade request (native clients), or
//! * a first message `{"method":"session.authenticate","params":{"token":..}}`
//!   (browsers cannot set headers; the token never appears in a URL).
//!
//! Browser origins must be allow-listed. Subscribed clients receive bus
//! events as `event` notifications.

mod rpc;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use core_events::{EventBus, RecvError};
use core_secrets::Secret;
use futures_util::{SinkExt, StreamExt};
pub use rpc::{HandlerFuture, Router, RpcError, error_response, params};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

/// Gateway configuration.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    /// Port on 127.0.0.1; 0 picks a free one.
    pub port: u16,
    /// Allowed `Origin` values for browser clients. Requests without an
    /// `Origin` header (native clients) are allowed.
    pub allowed_origins: Vec<String>,
    /// Time an unauthenticated connection may stay open.
    pub auth_timeout: Duration,
    /// Largest accepted message.
    pub max_message_bytes: usize,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            port: 0,
            allowed_origins: Vec::new(),
            auth_timeout: Duration::from_secs(5),
            max_message_bytes: 4 * 1024 * 1024,
        }
    }
}

/// Errors starting the gateway.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// Could not bind the port.
    #[error("cannot bind local API on 127.0.0.1:{port}: {source}")]
    Bind {
        /// Port.
        port: u16,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// No secure random source for the token.
    #[error("cannot generate session token: {0}")]
    Token(String),
}

/// A running gateway.
#[derive(Debug)]
pub struct ApiServer {
    addr: SocketAddr,
    token: Secret,
    shutdown: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl ApiServer {
    /// Bound address (always loopback).
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// WebSocket URL.
    #[must_use]
    pub fn url(&self) -> String {
        format!("ws://{}", self.addr)
    }

    /// The session token clients must present.
    #[must_use]
    pub fn token(&self) -> &Secret {
        &self.token
    }

    /// Stops accepting and closes open connections.
    pub async fn stop(self) {
        let _ = self.shutdown.send(true);
        let _ = self.task.await;
    }
}

fn new_token() -> Result<Secret, ApiError> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| ApiError::Token(e.to_string()))?;
    Ok(Secret::new(
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>(),
    ))
}

fn tokens_match(expected: &Secret, given: &str) -> bool {
    let a = expected.expose().as_bytes();
    let b = given.as_bytes();
    // Constant-time for equal lengths; length itself is not secret.
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Binds 127.0.0.1 and serves `router`.
///
/// # Errors
/// Bind or token generation failure.
pub async fn serve(
    router: Arc<Router>,
    bus: EventBus,
    config: ApiConfig,
) -> Result<ApiServer, ApiError> {
    let listener = TcpListener::bind(("127.0.0.1", config.port))
        .await
        .map_err(|source| ApiError::Bind {
            port: config.port,
            source,
        })?;
    let addr = listener.local_addr().map_err(|source| ApiError::Bind {
        port: config.port,
        source,
    })?;
    let token = new_token()?;
    let (shutdown, mut shutdown_rx) = watch::channel(false);
    let shared = Arc::new(Shared {
        router,
        bus,
        config,
        token: token.clone(),
        shutdown: shutdown.subscribe(),
    });
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                accepted = listener.accept() => match accepted {
                    Ok((stream, peer)) => {
                        let shared = Arc::clone(&shared);
                        tokio::spawn(async move {
                            if let Err(e) = connection(stream, shared).await {
                                tracing::debug!(%peer, error = %e, "api connection closed");
                            }
                        });
                    }
                    Err(e) => tracing::warn!(error = %e, "api accept failed"),
                }
            }
        }
    });
    tracing::info!(%addr, "local API listening");
    Ok(ApiServer {
        addr,
        token,
        shutdown,
        task,
    })
}

struct Shared {
    router: Arc<Router>,
    bus: EventBus,
    config: ApiConfig,
    token: Secret,
    shutdown: watch::Receiver<bool>,
}

fn reject(status: StatusCode, why: &str) -> ErrorResponse {
    let mut resp = ErrorResponse::new(Some(why.to_owned()));
    *resp.status_mut() = status;
    resp
}

async fn connection(stream: TcpStream, shared: Arc<Shared>) -> Result<(), String> {
    let mut header_auth = false;
    let callback = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        if let Some(origin) = req.headers().get("origin") {
            let origin = origin.to_str().unwrap_or_default();
            if !shared.config.allowed_origins.iter().any(|o| o == origin) {
                return Err(reject(StatusCode::FORBIDDEN, "origin not allowed"));
            }
        }
        if let Some(auth) = req.headers().get("authorization") {
            let given = auth
                .to_str()
                .unwrap_or_default()
                .strip_prefix("Bearer ")
                .unwrap_or_default();
            if !tokens_match(&shared.token, given) {
                return Err(reject(StatusCode::UNAUTHORIZED, "bad token"));
            }
            header_auth = true;
        }
        Ok(resp)
    };
    let ws_config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(shared.config.max_message_bytes));
    let ws = tokio_tungstenite::accept_hdr_async_with_config(stream, callback, Some(ws_config))
        .await
        .map_err(|e| e.to_string())?;
    let (mut sink, mut source) = ws.split();

    // Single writer: responses and event notifications share one queue.
    let (out_tx, mut out_rx) = mpsc::channel::<String>(256);
    let writer = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if sink.send(Message::text(text)).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    let mut authenticated = header_auth;
    let deadline = tokio::time::sleep(shared.config.auth_timeout);
    tokio::pin!(deadline);
    let mut shutdown = shared.shutdown.clone();
    let mut forwarders: Vec<tokio::task::JoinHandle<()>> = Vec::new();

    loop {
        let msg = tokio::select! {
            _ = &mut deadline, if !authenticated => {
                let _ = out_tx.send(error_response(Value::Null, RpcError::new(RpcError::UNAUTHORIZED, "authentication timed out"))).await;
                break;
            }
            _ = shutdown.changed() => break,
            msg = source.next() => msg,
        };
        let Some(Ok(msg)) = msg else { break };
        let text = match msg {
            Message::Text(t) => t.to_string(),
            Message::Close(_) => break,
            _ => continue,
        };
        let request: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let id = request.get("id").cloned().unwrap_or(Value::Null);

        if !authenticated {
            let given = request
                .pointer("/params/token")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if method == "session.authenticate" && tokens_match(&shared.token, given) {
                authenticated = true;
                let _ = out_tx
                    .send(
                        json!({"jsonrpc": "2.0", "id": id, "result": {"authenticated": true}})
                            .to_string(),
                    )
                    .await;
                continue;
            }
            let _ = out_tx
                .send(error_response(
                    id,
                    RpcError::new(RpcError::UNAUTHORIZED, "authenticate first"),
                ))
                .await;
            break;
        }

        if method == "events.subscribe" {
            let prefixes: Vec<String> = request
                .pointer("/params/prefixes")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let refs: Vec<&str> = prefixes.iter().map(String::as_str).collect();
            let mut sub = shared.bus.subscribe_to(&refs);
            let tx = out_tx.clone();
            forwarders.push(tokio::spawn(async move {
                loop {
                    let note = match sub.recv().await {
                        Ok(ev) => json!({"jsonrpc": "2.0", "method": "event", "params": &*ev}),
                        Err(RecvError::Lagged(n)) => json!({"jsonrpc": "2.0", "method": "event.lagged", "params": {"missed": n}}),
                        Err(RecvError::Closed) => break,
                    };
                    if tx.send(note.to_string()).await.is_err() {
                        break;
                    }
                }
            }));
            let _ = out_tx
                .send(
                    json!({"jsonrpc": "2.0", "id": id, "result": {"subscribed": prefixes}})
                        .to_string(),
                )
                .await;
            continue;
        }

        let router = Arc::clone(&shared.router);
        let tx = out_tx.clone();
        tokio::spawn(async move {
            if let Some(resp) = router.handle_text(&text).await {
                let _ = tx.send(resp).await;
            }
        });
    }

    for f in forwarders {
        f.abort();
    }
    drop(out_tx);
    let _ = writer.await;
    Ok(())
}
