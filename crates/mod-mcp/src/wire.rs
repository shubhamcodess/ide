//! Messages to a server and back, over the pipes of a process or over HTTP:
//! the Streamable one of today, and the older one with a stream of events.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};

use crate::lock;

/// An answer larger than this is refused.
const MOST: u64 = 32 * 1024 * 1024;
/// How long a stream of the older kind is read before it is opened anew.
const STREAM: Duration = Duration::from_secs(6 * 60 * 60);

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// The server refuses in its own words.
    Says {
        code: i64,
        message: String,
    },
    /// One has to sign in. With what the server says about where.
    SignIn(String),
    /// An HTTP status that is no answer of MCP.
    Status {
        status: u16,
        text: String,
    },
    /// The session is not known there any more.
    Lost,
    Gone(String),
    Slow(u64),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Says { message, .. } => f.write_str(message),
            Self::SignIn(_) => f.write_str("it wants you to sign in"),
            Self::Status { status, text } if text.is_empty() => {
                write!(f, "it answered with HTTP {status}")
            }
            Self::Status { status, text } => write!(f, "it answered with HTTP {status}: {text}"),
            Self::Lost => f.write_str("it does not know this connection any more"),
            Self::Gone(why) => f.write_str(why),
            Self::Slow(s) => write!(f, "it did not answer within {s} s"),
        }
    }
}

/// The answer in a message, whoever carried it.
fn answer(mut m: Value) -> Result<Value, Trouble> {
    if m.get("error").is_some_and(|e| !e.is_null()) {
        return Err(Trouble::Says {
            code: m["error"]["code"].as_i64().unwrap_or(0),
            message: m["error"]["message"]
                .as_str()
                .unwrap_or("it refused without saying why")
                .to_owned(),
        });
    }
    Ok(m["result"].take())
}

type Waiting = Mutex<HashMap<i64, oneshot::Sender<Result<Value, Trouble>>>>;

struct Shared {
    waiting: Waiting,
    out: mpsc::UnboundedSender<Value>,
    gone: watch::Sender<bool>,
}

impl Shared {
    /// Something came from the server.
    fn came(&self, m: Value) {
        let id = m["id"].as_i64();
        if m.get("method").is_some() {
            // It asks us. We told it that we can do nothing for it.
            if let Some(id) = m.get("id") {
                let back = if m["method"] == "ping" {
                    json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                } else {
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not offered by this client" } })
                };
                let _ = self.out.send(back);
            }
            return;
        }
        if let Some(reply) = id.and_then(|id| lock(&self.waiting).remove(&id)) {
            let _ = reply.send(answer(m));
        }
    }

    fn close(&self) {
        let _ = self.gone.send_replace(true);
        lock(&self.waiting).clear();
    }
}

/// A connection on which both sides speak when they like: the pipes of a
/// process, or the older HTTP way.
pub(crate) struct Line {
    shared: Arc<Shared>,
    next: AtomicI64,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Line").finish_non_exhaustive()
    }
}

/// Tells the server that nobody waits any more, unless it has answered.
struct Wait<'a> {
    line: &'a Line,
    id: i64,
}

impl Drop for Wait<'_> {
    fn drop(&mut self) {
        if lock(&self.line.shared.waiting).remove(&self.id).is_some() {
            self.line.tell(
                "notifications/cancelled",
                json!({ "requestId": self.id, "reason": "nobody waits for it any more" }),
            );
        }
    }
}

impl Line {
    fn new() -> (Self, mpsc::UnboundedReceiver<Value>) {
        let (out, to_send) = mpsc::unbounded_channel();
        let (gone, _) = watch::channel(false);
        let shared = Arc::new(Shared {
            waiting: Mutex::default(),
            out,
            gone,
        });
        (
            Self {
                shared,
                next: AtomicI64::new(1),
            },
            to_send,
        )
    }

    /// Over the pipes of a process: a message a line.
    pub(crate) fn pipes(
        stdin: plugin_sdk::ServiceWriter,
        stdout: plugin_sdk::ServiceReader,
    ) -> Self {
        use tokio::io::AsyncWriteExt as _;
        let (line, mut to_send) = Self::new();
        let shared = Arc::clone(&line.shared);
        let mut closed = shared.gone.subscribe();
        tokio::spawn(async move {
            let mut stdin = stdin;
            loop {
                let m = tokio::select! {
                    m = to_send.recv() => m,
                    _ = closed.wait_for(|c| *c) => None,
                };
                let Some(m) = m else { break };
                if stdin.write_all(&core_lsp::frame_line(&m)).await.is_err()
                    || stdin.flush().await.is_err()
                {
                    break;
                }
            }
            // Closing its stdin is how one says goodbye.
            let _ = stdin.shutdown().await;
        });
        tokio::spawn(async move {
            let mut out = tokio::io::BufReader::new(stdout);
            loop {
                match core_lsp::read_line_message(&mut out).await {
                    Ok(Some(m)) => shared.came(m),
                    Ok(None) | Err(core_lsp::LspError::Io(_)) => break,
                    // Some print a greeting among their messages.
                    Err(e) => tracing::debug!(error = %e, "a line of an MCP server is no message"),
                }
            }
            shared.close();
        });
        line
    }

    pub(crate) async fn ask(
        &self,
        method: &str,
        params: Value,
        most: Duration,
    ) -> Result<Value, Trouble> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, back) = oneshot::channel();
        lock(&self.shared.waiting).insert(id, reply);
        let _wait = Wait { line: self, id };
        let gone = || Trouble::Gone("the connection to it ended".to_owned());
        if *self.shared.gone.borrow() {
            lock(&self.shared.waiting).remove(&id);
            return Err(gone());
        }
        let m = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.shared.out.send(m).map_err(|_| gone())?;
        match tokio::time::timeout(most, back).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(gone()),
            Err(_) => Err(Trouble::Slow(most.as_secs())),
        }
    }

    pub(crate) fn tell(&self, method: &str, params: Value) {
        let _ = self
            .shared
            .out
            .send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub(crate) fn is_gone(&self) -> bool {
        *self.shared.gone.borrow()
    }

    pub(crate) fn close(&self) {
        self.shared.close();
    }

    /// The older way over HTTP: a stream that is open all the time, and an
    /// address, told on it, that takes what we say.
    pub(crate) async fn events(http: Arc<Http>) -> Result<Self, Trouble> {
        let (line, mut to_send) = Self::new();
        let (told, place) = oneshot::channel::<Result<String, Trouble>>();
        let shared = Arc::clone(&line.shared);
        let reader = Arc::clone(&http);
        // A thread of its own: the end of the daemon does not wait for it.
        std::thread::spawn(move || {
            let mut told = Some(told);
            let got = reader.get();
            let r = got.and_then(|body| {
                events(body, |kind, data| {
                    if *shared.gone.borrow() {
                        return false;
                    }
                    if kind == "endpoint" {
                        if let Some(t) = told.take() {
                            let _ = t.send(reader.beside(data));
                        }
                    } else if let Ok(m) = serde_json::from_str(data) {
                        shared.came(m);
                    }
                    true
                })
            });
            if let Some(t) = told.take() {
                let _ = t.send(Err(r.err().unwrap_or_else(|| {
                    Trouble::Gone("it did not say where to write to".to_owned())
                })));
            }
            shared.close();
        });
        let place = tokio::time::timeout(Duration::from_secs(30), place)
            .await
            .map_err(|_| Trouble::Slow(30))?
            .map_err(|_| Trouble::Gone("the connection to it ended".to_owned()))??;
        let shared = Arc::clone(&line.shared);
        tokio::spawn(async move {
            while let Some(m) = to_send.recv().await {
                if *shared.gone.borrow() {
                    break;
                }
                let (http, place, body) = (Arc::clone(&http), place.clone(), m.to_string());
                let r = tokio::task::spawn_blocking(move || http.put(&place, &body)).await;
                // One that cannot be sent has no answer to wait for.
                if let Ok(Err(e)) = r
                    && let Some(reply) = m["id"]
                        .as_i64()
                        .and_then(|id| lock(&shared.waiting).remove(&id))
                {
                    let _ = reply.send(Err(e));
                }
            }
        });
        Ok(line)
    }
}

/// Reads a stream of events until it ends or `took` has enough.
fn events(body: impl Read, mut took: impl FnMut(&str, &str) -> bool) -> Result<(), Trouble> {
    let mut lines = BufReader::new(body);
    let (mut kind, mut data) = (String::new(), String::new());
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = (&mut lines)
            .take(MOST)
            .read_until(b'\n', &mut line)
            .map_err(|e| Trouble::Gone(format!("the connection to it broke: {e}")))?;
        if n == 0 {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\n', '\r']);
        if text.is_empty() {
            let go_on =
                data.is_empty() || took(if kind.is_empty() { "message" } else { &kind }, &data);
            kind.clear();
            data.clear();
            if !go_on {
                return Ok(());
            }
            continue;
        }
        let (name, value) = text.split_once(':').unwrap_or((text, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match name {
            "event" => value.clone_into(&mut kind),
            "data" => {
                if u64::try_from(data.len() + value.len()).unwrap_or(u64::MAX) > MOST {
                    return Err(Trouble::Gone("its answer is too large".to_owned()));
                }
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(value);
            }
            _ => {}
        }
    }
}

/// A header's value as MCP wants it when it is not plain ASCII.
pub(crate) fn head(value: &str) -> String {
    let odd = !value.bytes().all(|b| (0x20..0x7f).contains(&b))
        || value.trim() != value
        || (value.starts_with("=?") && value.ends_with("?="));
    if odd {
        use base64::Engine as _;
        let b = base64::engine::general_purpose::STANDARD.encode(value);
        format!("=?base64?{b}?=")
    } else {
        value.to_owned()
    }
}

/// One address, and what goes with each message to it.
pub(crate) struct Http {
    url: String,
    headers: Vec<(String, String)>,
    token: Option<String>,
    agent: ureq::Agent,
    session: Mutex<Option<String>>,
    version: Mutex<Option<String>>,
    next: AtomicI64,
    closed: AtomicBool,
}

impl std::fmt::Debug for Http {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Its headers are secret.
        f.debug_struct("Http").finish_non_exhaustive()
    }
}

pub(crate) fn http_agent(url: &str) -> ureq::Agent {
    let local = crate::server::parts(url).is_some_and(|(_, host, _)| {
        let name = if host.starts_with('[') {
            host.split_inclusive(']').next().unwrap_or(host)
        } else {
            host.split(':').next().unwrap_or(host)
        };
        core_fetch::is_loopback(name)
    });
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(if local {
            None
        } else {
            ureq::Proxy::try_from_env()
        })
        .http_status_as_error(false)
        // A token is for this address, not for one that it sends us to.
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(20)))
        .user_agent(format!("mcp-client/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

type Answer = ureq::http::Response<ureq::Body>;

fn broken(e: &ureq::Error, most: Duration) -> Trouble {
    match e {
        ureq::Error::Timeout(_) => Trouble::Slow(most.as_secs()),
        e => Trouble::Gone(format!("it cannot be reached: {e}")),
    }
}

fn text_of(r: Answer) -> String {
    let mut text = Vec::new();
    let _ = r
        .into_body()
        .into_reader()
        .take(64 * 1024)
        .read_to_end(&mut text);
    String::from_utf8_lossy(&text).into_owned()
}

/// Some lines of an answer that is no message, without a page around them.
fn short(text: &str) -> String {
    let t = text.trim();
    if t.starts_with('<') {
        return String::new();
    }
    let v: Value = serde_json::from_str(t).unwrap_or_default();
    let said = ["error_description", "message", "error", "detail"]
        .iter()
        .find_map(|k| v[*k].as_str());
    said.unwrap_or(t).chars().take(300).collect()
}

impl Http {
    pub(crate) fn new(url: String, headers: Vec<(String, String)>, token: Option<String>) -> Self {
        Self {
            agent: http_agent(&url),
            url,
            headers,
            token,
            session: Mutex::default(),
            version: Mutex::default(),
            next: AtomicI64::new(1),
            closed: AtomicBool::new(false),
        }
    }

    pub(crate) fn speak(&self, version: &str) {
        *lock(&self.version) = Some(version.to_owned());
    }

    fn heads(&self) -> Vec<(String, String)> {
        let mut out = self.headers.clone();
        // A header of the person's own goes before a sign-in.
        let own = out
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("authorization"));
        if let Some(t) = self.token.as_ref().filter(|_| !own) {
            out.push(("Authorization".to_owned(), format!("Bearer {t}")));
        }
        if let Some(s) = lock(&self.session).as_ref() {
            out.push(("Mcp-Session-Id".to_owned(), s.clone()));
        }
        out
    }

    /// Refusals that mean the same wherever they come.
    fn refused(r: Answer) -> Trouble {
        let status = r.status().as_u16();
        let header = |k: &str| {
            r.headers()
                .get(k)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        if status == 401
            || (status == 403 && header("www-authenticate").contains("insufficient_scope"))
        {
            return Trouble::SignIn(header("www-authenticate"));
        }
        if (300..400).contains(&status) {
            let to = header("location");
            return Trouble::Status {
                status,
                text: format!(
                    "it has moved to {}",
                    to.split('?').next().unwrap_or_default()
                ),
            };
        }
        let text = text_of(r);
        if let Ok(m) = serde_json::from_str::<Value>(&text)
            && m["error"]["code"].is_i64()
            && let Err(e) = answer(m)
        {
            return e;
        }
        Trouble::Status {
            status,
            text: short(&text),
        }
    }

    fn send(
        &self,
        url: &str,
        body: &str,
        more: &[(String, String)],
        most: Duration,
    ) -> Result<Answer, Trouble> {
        let mut q = self
            .agent
            .post(url)
            .config()
            .timeout_global(Some(most))
            .build()
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        for (k, v) in self.heads().iter().chain(more) {
            q = q.header(k, v);
        }
        if let Some(v) = lock(&self.version).as_ref() {
            q = q.header("MCP-Protocol-Version", v);
        }
        q.send(body).map_err(|e| broken(&e, most))
    }

    /// Sends a message and waits for what answers it. Blocks.
    fn ask_now(
        &self,
        method: &str,
        params: &Value,
        more: &[(String, String)],
        most: Duration,
    ) -> Result<Value, Trouble> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let m = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let had = lock(&self.session).is_some();
        let r = self.send(&self.url, &m.to_string(), more, most)?;
        let status = r.status().as_u16();
        if status == 404 && had {
            *lock(&self.session) = None;
            return Err(Trouble::Lost);
        }
        if !(200..300).contains(&status) {
            return Err(Self::refused(r));
        }
        let header = |k: &str| {
            r.headers()
                .get(k)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        if method == "initialize"
            && let Some(s) = header("mcp-session-id")
        {
            *lock(&self.session) = Some(s);
        }
        let stream = header("content-type")
            .is_some_and(|t| t.to_ascii_lowercase().contains("text/event-stream"));
        let body = r.into_body().into_with_config().limit(u64::MAX).reader();
        let none = || Trouble::Gone("it ended its answer without a result".to_owned());
        if !stream {
            let mut bytes = Vec::new();
            body.take(MOST + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| Trouble::Gone(format!("the connection to it broke: {e}")))?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MOST {
                return Err(Trouble::Gone("its answer is too large".to_owned()));
            }
            let m: Value = serde_json::from_slice(&bytes).map_err(|_| {
                Trouble::Gone("its answer is no MCP: is this the right address?".to_owned())
            })?;
            if m.get("result").is_none() && m.get("error").is_none() {
                return Err(Trouble::Gone(
                    "its answer is no MCP: is this the right address?".to_owned(),
                ));
            }
            return answer(m);
        }
        let mut got = None;
        events(body, |_, data| {
            let Ok(m) = serde_json::from_str::<Value>(data) else {
                return true;
            };
            if m.get("method").is_some() || m["id"] != json!(id) {
                return true;
            }
            got = Some(answer(m));
            false
        })?;
        got.unwrap_or_else(|| Err(none()))
    }

    pub(crate) async fn ask(
        self: &Arc<Self>,
        method: &str,
        params: Value,
        more: Vec<(String, String)>,
        most: Duration,
    ) -> Result<Value, Trouble> {
        let (me, method) = (Arc::clone(self), method.to_owned());
        let (reply, back) = oneshot::channel();
        // A thread of its own: the end of the daemon does not wait for it.
        std::thread::spawn(move || {
            let _ = reply.send(me.ask_now(&method, &params, &more, most));
        });
        back.await
            .map_err(|_| Trouble::Gone("the question to it broke off".to_owned()))?
    }

    pub(crate) async fn tell(self: &Arc<Self>, method: &str) {
        let me = Arc::clone(self);
        let m = json!({ "jsonrpc": "2.0", "method": method }).to_string();
        let _ = tokio::task::spawn_blocking(move || {
            me.send(&me.url, &m, &[], Duration::from_secs(20))
                .map(|_| ())
        })
        .await;
    }

    /// Opens the stream of the older way. Blocks.
    fn get(&self) -> Result<impl Read + use<>, Trouble> {
        let most = STREAM;
        let mut q = self
            .agent
            .get(&self.url)
            .config()
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(most))
            .build()
            .header("Accept", "text/event-stream");
        for (k, v) in self.heads() {
            q = q.header(k, v);
        }
        let r = q.call().map_err(|e| broken(&e, Duration::from_secs(30)))?;
        if r.status().as_u16() != 200 {
            return Err(Self::refused(r));
        }
        Ok(r.into_body().into_with_config().limit(u64::MAX).reader())
    }

    /// An address that a server names: it has to be at the same place.
    fn beside(&self, told: &str) -> Result<String, Trouble> {
        let Some((scheme, host, path)) = crate::server::parts(&self.url) else {
            return Err(Trouble::Gone("its address cannot be read".to_owned()));
        };
        let told = told.trim();
        let full = if told.contains("://") {
            told.to_owned()
        } else if told.starts_with('/') {
            format!("{scheme}://{host}{told}")
        } else {
            let path = path.split(['?', '#']).next().unwrap_or_default();
            let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
            format!("{scheme}://{host}{folder}/{told}")
        };
        match crate::server::parts(&full) {
            Some((s, h, _)) if s == scheme && h.eq_ignore_ascii_case(host) => Ok(full),
            _ => Err(Trouble::Gone(
                "it wants our messages at another place, which is refused".to_owned(),
            )),
        }
    }

    /// A message of the older way; its answer comes on the stream. Blocks.
    fn put(&self, place: &str, body: &str) -> Result<(), Trouble> {
        let r = self.send(place, body, &[], Duration::from_secs(60))?;
        if (200..300).contains(&r.status().as_u16()) {
            Ok(())
        } else {
            Err(Self::refused(r))
        }
    }

    /// Says goodbye where there is a session.
    pub(crate) fn close(self: &Arc<Self>) {
        if self.closed.swap(true, Ordering::Relaxed) || lock(&self.session).is_none() {
            return;
        }
        let me = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let mut q = me
                .agent
                .delete(&me.url)
                .config()
                .timeout_global(Some(Duration::from_secs(5)))
                .build();
            for (k, v) in me.heads() {
                q = q.header(k, v);
            }
            let _ = q.call();
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_stream_is_read_event_by_event() {
        let text = ": hello\r\nevent: endpoint\r\ndata: /m?s=1\r\n\r\ndata: a\ndata: b\n\nid: 4\ndata:c\n\nevent: x\n\ndata: cut";
        let mut got = Vec::new();
        events(text.as_bytes(), |k, d| {
            got.push(format!("{k}={d}"));
            true
        })
        .unwrap();
        assert_eq!(got, ["endpoint=/m?s=1", "message=a\nb", "message=c"]);
    }

    #[test]
    fn a_server_cannot_send_our_messages_elsewhere() {
        let h = Http::new(
            "https://a.example.com/x/sse?k=1".to_owned(),
            Vec::new(),
            None,
        );
        assert_eq!(h.beside("/m?s=1").unwrap(), "https://a.example.com/m?s=1");
        assert_eq!(h.beside("m").unwrap(), "https://a.example.com/x/m");
        assert_eq!(
            h.beside("https://a.example.com/m").unwrap(),
            "https://a.example.com/m"
        );
        assert!(h.beside("https://b.example.com/m").is_err());
        assert!(h.beside("http://a.example.com/m").is_err());
        assert!(
            h.beside("//b.example.com/m")
                .is_ok_and(|u| u.starts_with("https://a.example.com/"))
        );
    }

    #[test]
    fn odd_values_are_wrapped() {
        assert_eq!(head("get_x"), "get_x");
        assert_eq!(head("ü"), "=?base64?w7w=?=");
        assert_eq!(head(" a"), "=?base64?IGE=?=");
    }
}
