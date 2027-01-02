//! The relay between an agent and a model of one's own (ADR-0148).
//!
//! The agent's program and every command it runs could read a key that is
//! given to it. So it gets none: it gets the address of this relay on
//! `127.0.0.1` and a word made up for its session. The relay knows the word,
//! adds the key from the keychain and passes the answer on as it comes.
//!
//! - It listens only while a word counts; a word counts as long as its
//!   [`Ticket`] lives, and for its own session.
//! - It asks the server of the connection and nobody else, only where models
//!   are asked, and follows no redirect.
//! - The settings are read for each request: a changed key, and a rule of the
//!   organisation, count at once.
//! - It keeps and logs no words, no headers and no keys.

use std::collections::HashMap;
use std::io::Read;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use core_secrets::Secret;
use plugin_sdk::{ModuleContext, PluginError};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc, watch};

use crate::own::{self, Api, Connection, Model, Wire};
use crate::own_use::{Meter, Spent, Uses};
use crate::own_words::{self, Trouble};
use crate::peer::{fail, lock};
use crate::session::Store;

/// The head of a request.
const HEAD: usize = 64 * 1024;
const HEAD_WITHIN: Duration = Duration::from_secs(15);
/// A question, with all that was said before and its pictures.
const BODY: usize = 64 * 1024 * 1024;
const BODY_WITHIN: Duration = Duration::from_secs(120);
/// An answer; Copilot's own limit is the same.
const ANSWER: u64 = 128 * 1024 * 1024;
/// What of an error is read.
const ERROR: u64 = 64 * 1024;
/// Requests at once; more wait.
const AT_ONCE: usize = 32;
const REACHED_WITHIN: Duration = Duration::from_secs(30);
/// A large model on this computer is loaded first, and reads for a while.
const BEGINS_WITHIN: Duration = Duration::from_secs(20 * 60);
const ENDS_WITHIN: Duration = Duration::from_secs(2 * 60 * 60);

/// Whom a word is for.
pub(crate) struct Pass {
    pub(crate) connection: String,
    /// The session; none for the small questions of the app.
    pub(crate) chat: Option<String>,
    /// Its work has to stay on this computer.
    pub(crate) stay: bool,
    /// Turns under way: the limit of a day does not stop one in the middle.
    turns: AtomicUsize,
    /// Why the last question was not answered.
    trouble: Mutex<Option<Trouble>>,
    gone: watch::Sender<bool>,
}

impl std::fmt::Debug for Pass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pass")
            .field("connection", &self.connection)
            .field("chat", &self.chat)
            .finish_non_exhaustive()
    }
}

/// A turn under way.
#[derive(Debug)]
pub(crate) struct Turn(Arc<Pass>);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.turns.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Pass {
    /// A turn begins; what was wrong before counts no more.
    pub(crate) fn turn(self: &Arc<Self>) -> Turn {
        *lock(&self.trouble) = None;
        self.turns.fetch_add(1, Ordering::Relaxed);
        Turn(Arc::clone(self))
    }

    /// Why the last question of the turn was not answered.
    pub(crate) fn trouble(&self) -> Option<Trouble> {
        lock(&self.trouble).clone()
    }
}

/// What the relay needs of the module.
struct State {
    ctx: ModuleContext,
    uses: Arc<Uses>,
    store: Arc<Store>,
    /// By the sum of the word, so that the words themselves are nowhere.
    passes: Mutex<HashMap<String, Arc<Pass>>>,
    /// The port, and what listens there.
    server: Mutex<Option<(u16, tokio::task::AbortHandle)>>,
    room: Semaphore,
}

/// The relay of this program.
pub(crate) struct Relay {
    state: Mutex<Option<Arc<State>>>,
    starting: tokio::sync::Mutex<()>,
    pub(crate) uses: Arc<Uses>,
}

impl Default for Relay {
    fn default() -> Self {
        Self {
            state: Mutex::new(None),
            starting: tokio::sync::Mutex::new(()),
            uses: Arc::default(),
        }
    }
}

/// A word that counts as long as this lives.
pub(crate) struct Ticket {
    state: Weak<State>,
    sum: String,
    pub(crate) pass: Arc<Pass>,
    pub(crate) port: u16,
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ticket")
            .field("pass", &self.pass)
            .finish_non_exhaustive()
    }
}

impl Ticket {
    /// Why no new question may be asked today.
    pub(crate) fn over(&self, ctx: &ModuleContext) -> Option<String> {
        let state = self.state.upgrade()?;
        match own::usable(ctx, &self.pass.connection) {
            Ok((c, rules)) => over(&state.uses, &c, &rules),
            Err(why) => Some(why),
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        // Answers on their way end with it.
        let _ = self.pass.gone.send_replace(true);
        let Some(state) = self.state.upgrade() else {
            return;
        };
        let mut passes = lock(&state.passes);
        passes.remove(&self.sum);
        if passes.is_empty()
            && let Some((_, h)) = lock(&state.server).take()
        {
            h.abort();
        }
    }
}

pub(crate) fn word() -> Result<String, PluginError> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| fail(format!("no random word: {e}")))?;
    Ok(b.iter().fold(String::with_capacity(64), |mut s, b| {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
        s
    }))
}

impl Relay {
    /// A new word for a session; the relay listens from here on.
    pub(crate) async fn ticket(
        &self,
        ctx: &ModuleContext,
        store: &Arc<Store>,
        connection: &str,
        chat: Option<&str>,
        stay: bool,
    ) -> Result<(Ticket, String), PluginError> {
        let _one = self.starting.lock().await;
        let state = Arc::clone(lock(&self.state).get_or_insert_with(|| {
            Arc::new(State {
                ctx: ctx.clone(),
                uses: Arc::clone(&self.uses),
                store: Arc::clone(store),
                passes: Mutex::default(),
                server: Mutex::default(),
                room: Semaphore::new(AT_ONCE),
            })
        }));
        let word = word()?;
        let sum = core_fetch::sha256_bytes(word.as_bytes());
        let pass = Arc::new(Pass {
            connection: connection.to_owned(),
            chat: chat.map(str::to_owned),
            stay,
            turns: AtomicUsize::new(0),
            trouble: Mutex::new(None),
            gone: watch::channel(false).0,
        });
        // First the word, so that the last one before does not close it.
        lock(&state.passes).insert(sum.clone(), Arc::clone(&pass));
        let mut ticket = Ticket {
            state: Arc::downgrade(&state),
            sum,
            pass,
            port: 0,
        };
        let open = lock(&state.server)
            .as_ref()
            .filter(|(_, h)| !h.is_finished())
            .map(|(p, _)| *p);
        ticket.port = match open {
            Some(p) => p,
            None => {
                let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                    .await
                    .map_err(|e| fail(format!("the relay for your key cannot listen: {e}")))?;
                let port = l
                    .local_addr()
                    .map_err(|e| fail(format!("the relay for your key has no address: {e}")))?
                    .port();
                let task = tokio::spawn(listen(Arc::clone(&state), l, port));
                *lock(&state.server) = Some((port, task.abort_handle()));
                port
            }
        };
        Ok((ticket, word))
    }

    /// Whether anything listens.
    #[cfg(test)]
    fn open(&self) -> bool {
        lock(&self.state)
            .as_ref()
            .is_some_and(|s| lock(&s.server).is_some())
    }
}

async fn listen(state: Arc<State>, listener: TcpListener, port: u16) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let state = Arc::clone(&state);
                tokio::spawn(async move {
                    if let Err(e) = serve(&state, stream, port).await {
                        // An agent that went away; never what was sent.
                        tracing::debug!(kind = ?e.kind(), "a request at the relay broke off");
                    }
                });
            }
            Err(e) => {
                tracing::warn!(kind = ?e.kind(), "the relay cannot take a request");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

/// The head of a request, as far as it matters.
#[derive(Debug, Default, PartialEq, Eq)]
struct Head {
    method: String,
    /// Without what stands behind `?`.
    path: String,
    query: String,
    headers: Vec<(String, String)>,
}

impl Head {
    fn read(bytes: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target, version) = (first.next()?, first.next()?, first.next()?);
        if !version.starts_with("HTTP/1.") || first.next().is_some() || !target.starts_with('/') {
            return None;
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let mut headers = Vec::new();
        for l in lines.filter(|l| !l.is_empty()) {
            let (k, v) = l.split_once(':')?;
            if k.is_empty() || k.ends_with(' ') {
                return None;
            }
            headers.push((k.to_ascii_lowercase(), v.trim().to_owned()));
        }
        Some(Self {
            method: method.to_owned(),
            path: path.to_owned(),
            query: query.to_owned(),
            headers,
        })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The word, in any of the places where makers want a key.
    fn word(&self) -> Option<&str> {
        self.get("authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .or_else(|| self.get("x-api-key"))
            .or_else(|| self.get("api-key"))
    }
}

/// What the relay answers by itself.
struct No {
    status: u16,
    what: &'static str,
    text: String,
}

fn no(status: u16, what: &'static str, text: impl Into<String>) -> No {
    No {
        status,
        what,
        text: text.into(),
    }
}

/// An error in the form that every maker's clients read.
fn error(what: &str, text: &str, code: Option<&str>) -> Vec<u8> {
    json!({
        "type": "error",
        "error": { "message": text, "type": what, "code": code.unwrap_or(what), "param": null },
    })
    .to_string()
    .into_bytes()
}

async fn answer(s: &mut TcpStream, status: u16, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    s.write_all(head.as_bytes()).await?;
    s.write_all(body).await?;
    s.shutdown().await
}

fn reason(status: u16) -> &'static str {
    ureq::http::StatusCode::from_u16(status)
        .ok()
        .and_then(|s| s.canonical_reason())
        .unwrap_or("Answer")
}

/// A request with its word, before anybody else is asked.
struct Question {
    pass: Arc<Pass>,
    connection: Connection,
    model: Model,
    url: String,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    key: Option<Secret>,
    /// The answer comes in pieces.
    stream: bool,
}

async fn serve(state: &Arc<State>, mut s: TcpStream, port: u16) -> std::io::Result<()> {
    let _ = s.set_nodelay(true);
    let head = tokio::time::timeout(HEAD_WITHIN, head_of(&mut s)).await;
    let Ok(Some((head, rest))) = head.unwrap_or(Ok(None)) else {
        return answer(&mut s, 400, &error("bad", "This is no request.", None)).await;
    };
    let pass = match known(state, &head, port) {
        Ok(p) => p,
        Err(n) => return answer(&mut s, n.status, &error(n.what, &n.text, None)).await,
    };
    // Only who has a word may send much.
    let body = match tokio::time::timeout(BODY_WITHIN, body_of(&mut s, &head, rest)).await {
        Ok(Ok(b)) => b,
        Ok(Err(n)) => return answer(&mut s, n.status, &error(n.what, &n.text, None)).await,
        Err(_) => {
            return answer(
                &mut s,
                408,
                &error("bad", "The question did not come.", None),
            )
            .await;
        }
    };
    let Ok(_room) = state.room.acquire().await else {
        return Ok(());
    };
    match question(state, &pass, &head, &body).await {
        Ok(q) => pass_on(state, s, q).await,
        Err(n) => {
            *lock(&pass.trouble) = Some(Trouble::last(n.what, n.text.clone()));
            answer(&mut s, n.status, &error(n.what, &n.text, None)).await
        }
    }
}

/// The head, and what came of the body with it.
async fn head_of(s: &mut TcpStream) -> std::io::Result<Option<(Head, Vec<u8>)>> {
    let mut got = Vec::with_capacity(4096);
    let mut from = 0;
    loop {
        if let Some(at) = got[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from + at;
            if end > HEAD {
                return Ok(None);
            }
            let rest = got.split_off(end + 4);
            return Ok(Head::read(&got[..end]).map(|h| (h, rest)));
        }
        from = got.len().saturating_sub(3);
        if got.len() > HEAD || s.read_buf(&mut got).await? == 0 {
            return Ok(None);
        }
    }
}

/// Whose word it is. Says nothing to one who has none.
fn known(state: &State, head: &Head, port: u16) -> Result<Arc<Pass>, No> {
    // A page in a browser can reach this address, but not as this host, and
    // it says where it comes from.
    let here = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !head
        .get("host")
        .is_some_and(|h| here.iter().any(|x| x == h))
        || head.get("origin").is_some()
    {
        return Err(no(403, "refused", "This is not for you."));
    }
    head.word()
        .and_then(|w| {
            let sum = core_fetch::sha256_bytes(w.as_bytes());
            lock(&state.passes).get(&sum).cloned()
        })
        .ok_or_else(|| no(401, "refused", "This word does not count, or not any more."))
}

async fn body_of(s: &mut TcpStream, head: &Head, mut body: Vec<u8>) -> Result<Vec<u8>, No> {
    let broke = |_| no(400, "bad", "The question broke off.");
    if head.method != "POST" {
        return Err(no(
            405,
            "refused",
            "Only questions to a model go through here.",
        ));
    }
    let size: usize = head
        .get("content-length")
        .and_then(|l| l.parse().ok())
        .filter(|_| head.get("transfer-encoding").is_none())
        .ok_or_else(|| no(411, "bad", "The question does not say how long it is."))?;
    if size > BODY {
        return Err(no(413, "long", "The question is larger than 64 MB."));
    }
    if head
        .get("expect")
        .is_some_and(|e| e.eq_ignore_ascii_case("100-continue"))
    {
        s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
            .await
            .map_err(broke)?;
    }
    if body.len() > size {
        return Err(no(400, "bad", "There is more than one question."));
    }
    body.reserve_exact(size - body.len());
    while body.len() < size {
        let left = u64::try_from(size - body.len()).unwrap_or(0);
        if (&mut *s)
            .take(left)
            .read_buf(&mut body)
            .await
            .map_err(broke)?
            == 0
        {
            return Err(no(400, "bad", "The question broke off."));
        }
    }
    Ok(body)
}

/// Where a path of the agent leads at the provider; none for anything that is
/// no question to a model.
fn way(c: &Connection, path: &str, query: &str, model: &str) -> Option<String> {
    let to = |tail: &str| Some(format!("{}{tail}", c.address));
    match c.kind.wire() {
        Wire::Openai => match (path, c.api) {
            ("/v1/chat/completions", Api::Completions) => to("/chat/completions"),
            ("/v1/responses", Api::Responses) => to("/responses"),
            _ => None,
        },
        Wire::Anthropic => match path {
            "/v1/messages" | "/v1/messages/count_tokens" => to(path),
            _ => None,
        },
        Wire::Azure => match (&c.version, c.api) {
            (None, Api::Completions) if path == "/openai/v1/chat/completions" => to(path),
            (None, Api::Responses) if path == "/openai/v1/responses" => to(path),
            (Some(v), _) => {
                let own = format!("/openai/deployments/{model}/chat/completions");
                (query == format!("api-version={v}")
                    && path == own
                    && !model.contains(['/', '?', '#', '%']))
                .then(|| format!("{}{path}?{query}", c.address))
            }
            _ => None,
        },
    }
}

/// Headers of a question that mean something to a model. What Copilot tells
/// GitHub about the session is not among them.
const GO_ALONG: [&str; 4] = [
    "anthropic-version",
    "anthropic-beta",
    "openai-beta",
    "accept",
];

async fn question(
    state: &Arc<State>,
    pass: &Arc<Pass>,
    head: &Head,
    body: &[u8],
) -> Result<Question, No> {
    let (connection, rules) =
        own::usable(&state.ctx, &pass.connection).map_err(|why| no(402, "refused", why))?;
    if pass.stay && !connection.here() {
        return Err(no(
            402,
            "refused",
            format!(
                "The work in this project stays on this computer, and {} is elsewhere.",
                connection.host()
            ),
        ));
    }
    let mut asked: Value = serde_json::from_slice(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| no(400, "bad", "The question is no JSON."))?;
    let name = asked["model"].as_str().unwrap_or_default().to_owned();
    let model = own::models(&connection, &rules, pass.stay)
        .into_iter()
        .find(|m| m.id == name)
        .cloned()
        .ok_or_else(|| {
            let shown = own_words::plain(&name, None);
            no(
                402,
                "model",
                if connection.model(&name).is_some() {
                    format!("{shown} may not be asked here: your organisation or this project does not allow it. Choose another model.")
                } else {
                    format!("{shown} is not among the models of {}. Choose another one, or add it in Settings, Agents.", connection.name)
                },
            )
        })?;
    let url = way(&connection, &head.path, &head.query, &name)
        .ok_or_else(|| no(404, "refused", "Only questions to a model go through here."))?;
    if pass.turns.load(Ordering::Relaxed) == 0
        && let Some(why) = over(&state.uses, &connection, &rules)
    {
        return Err(no(402, "limit", why));
    }
    let stream = asked["stream"] == true;
    // A model that knows no tools refuses a question that brings some.
    let body = if model.tools == Some(false) && asked.get("tools").is_some() {
        if let Some(o) = asked.as_object_mut() {
            for k in ["tools", "tool_choice", "parallel_tool_calls"] {
                o.remove(k);
            }
        }
        asked.to_string().into_bytes()
    } else {
        body.to_vec()
    };
    let key = key_of(&state.ctx, &connection)
        .await
        .map_err(|why| no(402, "key", why))?;
    let mut headers = vec![("content-type", "application/json".to_owned())];
    for k in GO_ALONG {
        if let Some(v) = head.get(k) {
            headers.push((k, v.to_owned()));
        }
    }
    Ok(Question {
        pass: Arc::clone(pass),
        connection,
        model,
        url,
        headers,
        body,
        key,
        stream,
    })
}

/// Why no new question may be asked today.
pub(crate) fn over(uses: &Uses, c: &Connection, rules: &own::Rules) -> Option<String> {
    let says = |whose: String, used: u64, most: u64| {
        format!(
            "Today's limit {whose} is reached: {} of {} tokens are used. It counts anew tomorrow; the limit is in Settings, Agents.",
            own_words::thousands(used),
            own_words::thousands(most)
        )
    };
    let used = uses.today(&c.id).all();
    if let Some(most) = c.a_day.filter(|m| used >= *m) {
        return Some(says(format!("of {}", c.name), used, most));
    }
    let most = rules.a_day().filter(|_| !c.stays())?;
    let used = rules.today(uses);
    (used >= most).then(|| says("for all own keys together".to_owned(), used, most))
}

/// A key as it is kept: with the server it was given for.
pub(crate) fn kept_key(c: &Connection, key: &str) -> Secret {
    Secret::new(json!({ "for": server_of(c), "key": key }).to_string())
}

/// The key and its server.
pub(crate) fn key_in(kept: &Secret) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(kept.expose()).ok()?;
    Some((v["key"].as_str()?.to_owned(), v["for"].as_str()?.to_owned()))
}

fn server_of(c: &Connection) -> String {
    own::host_of(&c.address).map_or_else(String::new, |(h, p)| format!("{h}:{p}"))
}

/// The key from the keychain, which may ask the person. It goes only to the
/// server it was given for: an address is a line in a file, which a command of
/// an agent could change.
pub(crate) async fn key_of(ctx: &ModuleContext, c: &Connection) -> Result<Option<Secret>, String> {
    let (to, name) = (ctx.clone(), own::key_name(&c.id));
    let key = tokio::task::spawn_blocking(move || to.secret(&name))
        .await
        .map_err(|_| "The keychain did not answer.".to_owned())?
        .map_err(|e| {
            format!(
                "The key of {} cannot be read from the keychain: {e}",
                c.name
            )
        })?;
    let key = match key.as_ref().map(key_in) {
        None => None,
        Some(Some((key, server))) if server == server_of(c) => Some(Secret::new(key)),
        Some(_) => {
            return Err(format!(
                "The address of {} was changed since its key was put in, and the key does not go to another server. Put the key in again in Settings, Agents.",
                c.name
            ));
        }
    };
    if key.is_none() && c.kind.needs_key() {
        return Err(format!(
            "{} has no key yet. Put it in in Settings, Agents.",
            c.name
        ));
    }
    Ok(key)
}

/// The header that carries the key at this provider.
pub(crate) fn key_header(c: &Connection, key: &Secret) -> (&'static str, String) {
    match c.kind.wire() {
        Wire::Openai => ("authorization", format!("Bearer {}", key.expose())),
        Wire::Anthropic => ("x-api-key", key.expose().to_owned()),
        Wire::Azure => ("api-key", key.expose().to_owned()),
    }
}

/// What speaks to providers: by the system's certificates and proxy, never on
/// to another address.
pub(crate) fn client(here: bool, begins: Duration, ends: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(if here {
            None
        } else {
            ureq::Proxy::try_from_env()
        })
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_resolve(Some(REACHED_WITHIN))
        .timeout_connect(Some(REACHED_WITHIN))
        .timeout_recv_response(Some(begins))
        .timeout_recv_body(Some(ends))
        .user_agent(mod_toolchains::user_agent())
        .build()
        .new_agent()
}

enum Part {
    Head {
        kind: String,
        again: Option<String>,
    },
    Bytes(Vec<u8>),
    /// It is no answer: the status, and the body in the maker's words.
    Refused {
        status: u16,
        body: String,
        again: Option<String>,
    },
    Silent(Trouble),
    Broke,
    End,
}

/// Asks the provider. Blocks, and ends when nobody listens any more.
fn ask(q: &Question, out: &mpsc::Sender<Part>) {
    let say = |p: Part| out.blocking_send(p).is_ok();
    let mut b = ureq::http::Request::builder()
        .method("POST")
        .uri(&q.url)
        // Packed, nobody could count what goes by.
        .header("accept-encoding", "identity");
    for (k, v) in &q.headers {
        b = b.header(*k, v);
    }
    if let Some(key) = &q.key {
        let (k, v) = key_header(&q.connection, key);
        let Ok(mut v) = ureq::http::HeaderValue::from_str(&v) else {
            say(Part::Silent(Trouble::last(
                "key",
                "The key has characters that no key has. Put it in again in Settings, Agents.",
            )));
            return;
        };
        v.set_sensitive(true);
        b = b.header(k, v);
    }
    let Ok(request) = b.body(q.body.as_slice()) else {
        say(Part::Silent(Trouble::last(
            "address",
            "The address of this connection cannot be asked. Look at it in Settings, Agents.",
        )));
        return;
    };
    let agent = client(q.connection.here(), BEGINS_WITHIN, ENDS_WITHIN);
    let got = match agent.run(request) {
        Ok(a) => a,
        Err(e) => {
            say(Part::Silent(own_words::of_silence(&q.connection, &e)));
            return;
        }
    };
    let status = got.status().as_u16();
    let text = |k: &str| {
        got.headers().get(k).and_then(|v| v.to_str().ok()).map(|v| {
            v.chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect::<String>()
        })
    };
    let again = text("retry-after").filter(|v| {
        v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" ,:.".contains(&b))
    });
    let kind = text("content-type").unwrap_or_default();
    let most = if (200..300).contains(&status) {
        ANSWER
    } else {
        ERROR
    };
    let mut body = got.into_body().into_reader().take(most + 1);
    if !(200..300).contains(&status) {
        let mut bytes = Vec::new();
        let _ = body.read_to_end(&mut bytes);
        say(Part::Refused {
            status,
            body: String::from_utf8_lossy(&bytes).into_owned(),
            again,
        });
        return;
    }
    if !say(Part::Head { kind, again }) {
        return;
    }
    let mut buf = vec![0u8; 16 * 1024];
    let mut all: u64 = 0;
    loop {
        match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                all += n as u64;
                if all > ANSWER {
                    say(Part::Broke);
                    return;
                }
                if !say(Part::Bytes(buf[..n].to_vec())) {
                    return;
                }
            }
            Err(_) => {
                say(Part::Broke);
                return;
            }
        }
    }
    say(Part::End);
}

async fn chunk(w: &mut (impl AsyncWriteExt + Unpin), bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(format!("{:x}\r\n", bytes.len()).as_bytes())
        .await?;
    w.write_all(bytes).await?;
    w.write_all(b"\r\n").await
}

/// Passes a question on and the answer back as it comes.
async fn pass_on(state: &Arc<State>, s: TcpStream, q: Question) -> std::io::Result<()> {
    let (pass, connection, model, sent) = (
        Arc::clone(&q.pass),
        q.connection.clone(),
        q.model.clone(),
        q.body.len(),
    );
    let key = q.key.clone();
    let mut meter = Meter::new(q.stream);
    let (tx, mut parts) = mpsc::channel(16);
    tokio::task::spawn_blocking(move || ask(&q, &tx));
    let (mut from, mut to) = s.into_split();
    let mut gone = pass.gone.subscribe();
    let trouble = |t: Option<Trouble>| *lock(&pass.trouble) = t;
    let mut begun = false;
    let mut whole = false;
    let mut nothing = [0u8; 1];
    let done: std::io::Result<()> = async {
        loop {
            let part = tokio::select! {
                p = parts.recv() => p,
                // The agent was stopped, or its session is over.
                _ = from.read(&mut nothing) => return Err(std::io::ErrorKind::ConnectionAborted.into()),
                _ = gone.wait_for(|g| *g) => return Err(std::io::ErrorKind::ConnectionAborted.into()),
            };
            match part {
                Some(Part::Head { kind, again }) => {
                    begun = true;
                    trouble(None);
                    let kind = if kind.is_empty() { "application/json" } else { &kind };
                    let again = again.map_or_else(String::new, |a| format!("retry-after: {a}\r\n"));
                    to.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\n{again}transfer-encoding: chunked\r\nconnection: close\r\n\r\n").as_bytes()).await?;
                }
                Some(Part::Bytes(b)) => {
                    meter.feed(&b);
                    chunk(&mut to, &b).await?;
                }
                Some(Part::End) => {
                    whole = true;
                    to.write_all(b"0\r\n\r\n").await?;
                    return to.shutdown().await;
                }
                Some(Part::Refused { status, body, again }) => {
                    let key = key.as_ref().map(Secret::expose);
                    let t = own_words::of_answer(&connection, Some(&model), status, &body, key);
                    let said: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    let (words, kind, code) = own_words::of_error(&said);
                    // One that asking again does not change is told so that no
                    // client asks again; the others keep what clients go by.
                    let (status, body) = if t.last {
                        (402, error(t.what, &t.text, None))
                    } else {
                        let code = Some(code.as_str()).filter(|c| !c.is_empty());
                        let words = if words.is_empty() { t.text.clone() } else { own_words::plain(&words, key) };
                        (status, error(if kind.is_empty() { t.what } else { &kind }, &words, code))
                    };
                    trouble(Some(t));
                    let again = again.map_or_else(String::new, |a| format!("retry-after: {a}\r\n"));
                    to.write_all(format!("HTTP/1.1 {status} {}\r\ncontent-type: application/json\r\n{again}content-length: {}\r\nconnection: close\r\n\r\n", reason(status), body.len()).as_bytes()).await?;
                    to.write_all(&body).await?;
                    return to.shutdown().await;
                }
                Some(Part::Silent(t)) => {
                    let (status, body) = (if t.last { 402 } else { 502 }, error(t.what, &t.text, None));
                    trouble(Some(t));
                    to.write_all(format!("HTTP/1.1 {status} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", reason(status), body.len()).as_bytes()).await?;
                    to.write_all(&body).await?;
                    return to.shutdown().await;
                }
                // Without its last piece the client sees that it is not whole.
                Some(Part::Broke) | None => {
                    trouble(Some(Trouble { text: format!("The answer of {} broke off. Say it again.", connection.host()), last: false, what: "server" }));
                    return Ok(());
                }
            }
        }
    }
    .await;
    if begun {
        let (spent, wrong) = meter.done(sent, whole);
        if let Some(e) = wrong {
            let (words, _, _) = own_words::of_error(&json!({ "error": e }));
            let key = key.as_ref().map(Secret::expose);
            trouble(Some(Trouble {
                text: format!(
                    "{} broke off its answer. It says: {}",
                    connection.host(),
                    own_words::plain(&words, key)
                ),
                last: false,
                what: "server",
            }));
        }
        book(state, &pass, spent);
    }
    done
}

fn book(state: &State, pass: &Pass, spent: Spent) {
    state.uses.add(&pass.connection, spent);
    if let Some(chat) = &pass.chat {
        state.store.with(chat, |c, _| c.about.spent.add(spent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_are_read_strictly() {
        let h =
            Head::read(b"POST /v1/x?a=b HTTP/1.1\r\nHost: 127.0.0.1:9\r\nX-Api-Key: w ").unwrap();
        assert_eq!(
            (h.path.as_str(), h.query.as_str(), h.word()),
            ("/v1/x", "a=b", Some("w"))
        );
        for bad in [
            &b"GET http://evil.test/ HTTP/1.1"[..],
            b"POST /x HTTP/2",
            b"POST /x y HTTP/1.1",
            b"POST /x HTTP/1.1\r\nContent-Length : 3",
            b"\xff\xfe",
            b"",
        ] {
            assert!(Head::read(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn only_questions_to_models_have_a_way() {
        let c = |v: Value| Connection::read("x", &v).unwrap();
        let o = c(json!({ "kind": "other", "address": "https://a.test/v1" }));
        assert_eq!(
            way(&o, "/v1/chat/completions", "", "m").as_deref(),
            Some("https://a.test/v1/chat/completions")
        );
        for p in [
            "/v1/models",
            "/v1/files",
            "/v1/chat/completions/..",
            "/v1/responses",
            "//evil.test",
        ] {
            assert_eq!(way(&o, p, "", "m"), None, "{p}");
        }
        let r = c(json!({ "kind": "openai" }));
        assert_eq!(
            way(&r, "/v1/responses", "x=1", "m").as_deref(),
            Some("https://api.openai.com/v1/responses")
        );
        let a = c(json!({ "kind": "anthropic" }));
        assert_eq!(
            way(&a, "/v1/messages", "beta=true", "m").as_deref(),
            Some("https://api.anthropic.com/v1/messages")
        );
        assert_eq!(way(&a, "/v1/complete", "", "m"), None);
        let z =
            c(json!({ "kind": "azure", "address": "https://me.test", "version": "2024-10-21" }));
        assert!(
            way(
                &z,
                "/openai/deployments/d/chat/completions",
                "api-version=2024-10-21",
                "d"
            )
            .is_some()
        );
        // Another deployment, another version, more in the query.
        assert_eq!(
            way(
                &z,
                "/openai/deployments/e/chat/completions",
                "api-version=2024-10-21",
                "d"
            ),
            None
        );
        assert_eq!(
            way(
                &z,
                "/openai/deployments/d/chat/completions",
                "api-version=1",
                "d"
            ),
            None
        );
        assert_eq!(
            way(
                &z,
                "/openai/deployments/d/chat/completions",
                "api-version=2024-10-21&x=1",
                "d"
            ),
            None
        );
        let n = c(json!({ "kind": "azure", "address": "https://me.test" }));
        assert!(way(&n, "/openai/v1/responses", "", "d").is_some());
        assert_eq!(way(&n, "/openai/v1/files", "", "d"), None);
    }

    #[test]
    fn words_are_long_and_never_the_same() {
        let (a, b) = (word().unwrap(), word().unwrap());
        assert!(a.len() == 64 && a != b);
        assert!(!Relay::default().open());
    }
}
