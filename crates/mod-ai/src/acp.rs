//! Chat agents over the Agent Client Protocol (ACP v1: JSON-RPC 2.0, one
//! message per line on the agent's stdin/stdout).
//!
//! We are the client. The agent runs as a supervised service; we create
//! sessions (`session/new`), send turns (`session/prompt`), collect what it
//! streams (`session/update`), answer its permission questions only when the
//! user does (`session/request_permission` waits until `ai.chat.answer`),
//! and serve its file reads and writes, confined to the session's folder.
//! Every write and every finished tool call is recorded in the ledger as
//! `agent:<id>`, with the chat as correlation id. Terminals are not offered.
//!
//! GitHub Copilot chat is the official Copilot CLI in ACP mode
//! (`copilot --acp --stdio`); other agents are added in `ai.agents`.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_lsp::{Framing, Handler, LspError, Responder, ResponseError};
use plugin_sdk::calls::{self, Frame};
use plugin_sdk::{Attribution, ModuleContext, PluginError};
use serde_json::{Value, json};

use crate::peer::{Command, Peer, fail, lock, millis};
use crate::providers::Provider;

/// The ACP version spoken.
pub const PROTOCOL_VERSION: u64 = 1;
const INIT_TIMEOUT: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// A turn may run tools for a long time.
const TURN_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);
/// Interactive sign-in through the agent.
const AUTH_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Updates kept per chat; older ones are dropped and counted.
const UPDATES_KEPT: usize = 5_000;
/// Largest file the agent may read or write through us.
const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;
/// ACP "authentication required".
const AUTH_REQUIRED: i64 = -32000;

/// A chat as we track it.
#[derive(Debug)]
pub(crate) struct Chat {
    agent: String,
    /// The agent's own session id.
    session: String,
    root: PathBuf,
    instructions: String,
    instructions_sent: bool,
    updates: Vec<Value>,
    dropped: usize,
    running: bool,
    turns: u64,
    /// No writes and no tool permissions (a one-off question, such as a
    /// commit summary): questions are declined at once.
    read_only: bool,
}

/// A permission question waiting for the user.
struct Question {
    chat: String,
    tool_call: Value,
    options: Vec<Value>,
    reply: Responder,
}

/// State shared between commands and the connection's handler.
struct Shared {
    agent: String,
    ctx: ModuleContext,
    chats: Arc<Mutex<HashMap<String, Chat>>>,
    /// agent session id → our chat id.
    by_session: Mutex<HashMap<String, String>>,
    questions: Mutex<HashMap<String, Question>>,
    next: AtomicU64,
}

impl Shared {
    fn chat_of(&self, params: &Value) -> Option<String> {
        let session = params.get("sessionId").and_then(Value::as_str)?;
        lock(&self.by_session).get(session).cloned()
    }

    fn root_of(&self, chat: &str) -> Option<PathBuf> {
        lock(&self.chats).get(chat).map(|c| c.root.clone())
    }

    /// Records an event as this agent, for this chat.
    fn record(&self, chat: &str, event: &'static str, data: Value) {
        let ctx = self.ctx.clone();
        let frame = Frame {
            attribution: Some(Attribution::new(&self.agent, Some(chat))),
            depth: 0,
        };
        tokio::spawn(calls::scope(frame, async move {
            if let Err(e) = ctx.record(event, None, data).await {
                tracing::warn!(error = %e, event, "could not record an agent action");
            }
        }));
    }

    fn update(&self, params: &Value) {
        let Some(chat) = self.chat_of(params) else {
            return;
        };
        let update = params.get("update").cloned().unwrap_or(Value::Null);
        let finished_tool = update.get("sessionUpdate").and_then(Value::as_str)
            == Some("tool_call_update")
            && matches!(
                update.get("status").and_then(Value::as_str),
                Some("completed" | "failed")
            );
        {
            let mut chats = lock(&self.chats);
            let Some(c) = chats.get_mut(&chat) else {
                return;
            };
            c.updates.push(update.clone());
            if c.updates.len() > UPDATES_KEPT {
                let extra = c.updates.len() - UPDATES_KEPT;
                c.updates.drain(..extra);
                c.dropped += extra;
            }
        }
        if finished_tool {
            self.record(
                &chat,
                "ai.agent.tool",
                json!({
                    "chat": chat,
                    "tool_call": update.get("toolCallId"),
                    "title": update.get("title"),
                    "kind": update.get("kind"),
                    "status": update.get("status"),
                }),
            );
        }
    }

    fn ask(&self, params: Value, reply: Responder) {
        let Some(chat) = self.chat_of(&params) else {
            let _ = reply.send(Err(ResponseError {
                code: -32602,
                message: "unknown session".into(),
            }));
            return;
        };
        let options = params
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if lock(&self.chats).get(&chat).is_some_and(|c| c.read_only) {
            let reject = options.iter().find_map(|o| {
                (o.get("kind").and_then(Value::as_str) == Some("reject_once"))
                    .then(|| o.get("optionId").cloned())
                    .flatten()
            });
            let outcome = match reject {
                Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
                None => json!({ "outcome": { "outcome": "cancelled" } }),
            };
            let _ = reply.send(Ok(outcome));
            return;
        }
        let id = format!("q{}", self.next.fetch_add(1, Ordering::Relaxed));
        lock(&self.questions).insert(
            id,
            Question {
                chat,
                tool_call: params.get("toolCall").cloned().unwrap_or(Value::Null),
                options,
                reply,
            },
        );
    }

    fn read(&self, params: &Value) -> Result<Value, ResponseError> {
        let chat = self.chat_of(params).ok_or_else(|| bad("unknown session"))?;
        let root = self.root_of(&chat).ok_or_else(|| bad("unknown session"))?;
        let path = params
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("`path` is required"))?;
        let path = inside(&root, Path::new(path), true).map_err(|m| bad(&m))?;
        let meta = std::fs::metadata(&path).map_err(|e| bad(&e.to_string()))?;
        if meta.len() > MAX_FILE_BYTES as u64 {
            return Err(bad("the file is too large"));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| bad(&e.to_string()))?;
        let start = params.get("line").and_then(Value::as_u64).map_or(0, |l| {
            usize::try_from(l.saturating_sub(1)).unwrap_or(usize::MAX)
        });
        let limit = params
            .get("limit")
            .and_then(Value::as_u64)
            .map(|l| usize::try_from(l).unwrap_or(usize::MAX));
        let content = if start == 0 && limit.is_none() {
            text
        } else {
            let lines = text.split_inclusive('\n').skip(start);
            match limit {
                Some(n) => lines.take(n).collect(),
                None => lines.collect(),
            }
        };
        Ok(json!({ "content": content }))
    }

    fn write(&self, params: Value, reply: Responder) {
        let chat = self.chat_of(&params);
        let root = chat.as_deref().and_then(|c| self.root_of(c));
        let (Some(chat), Some(root)) = (chat, root) else {
            let _ = reply.send(Err(bad("unknown session")));
            return;
        };
        if lock(&self.chats).get(&chat).is_some_and(|c| c.read_only) {
            let _ = reply.send(Err(bad("this chat may not write files")));
            return;
        }
        let checked = (|| {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or("`path` is required")?;
            let content = params
                .get("content")
                .and_then(Value::as_str)
                .ok_or("`content` is required")?;
            if content.len() > MAX_FILE_BYTES {
                return Err("the content is too large".to_owned());
            }
            let path = inside(&root, Path::new(path), false)?;
            Ok::<_, String>((path, content.to_owned()))
        })();
        let (path, content) = match checked {
            Ok(v) => v,
            Err(m) => {
                let _ = reply.send(Err(bad(&m)));
                return;
            }
        };
        let created = !path.exists();
        let answer = write_atomic(&path, &content).map_err(|e| bad(&e));
        if answer.is_ok() {
            self.record(
                &chat,
                "ai.agent.wrote",
                json!({
                    "chat": chat,
                    "path": path,
                    "bytes": content.len(),
                    "created": created,
                }),
            );
        }
        let _ = reply.send(answer.map(|()| Value::Null));
    }
}

fn bad(message: &str) -> ResponseError {
    ResponseError {
        code: -32602,
        message: message.to_owned(),
    }
}

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.agent-write"));
    std::fs::write(&tmp, content).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Resolves `path` and checks that it lies inside `root` (already
/// canonical). Relative paths and `..` are refused; a file that does not
/// exist yet is checked through its nearest existing folder.
///
/// # Errors
/// A message for the agent.
pub fn inside(root: &Path, path: &Path, must_exist: bool) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!("`{}` is not an absolute path", path.display()));
    }
    if path.components().any(|c| c == Component::ParentDir) {
        return Err(format!("`{}` uses `..`", path.display()));
    }
    let outside = || format!("`{}` is outside this chat's folder", path.display());
    let real = if must_exist || path.exists() {
        path.canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?
    } else {
        let mut base = path;
        let mut rest = Vec::new();
        loop {
            let Some(parent) = base.parent() else {
                return Err(outside());
            };
            rest.push(base.file_name().ok_or_else(outside)?.to_owned());
            base = parent;
            if base.exists() {
                break;
            }
        }
        let mut real = base.canonicalize().map_err(|e| e.to_string())?;
        for part in rest.iter().rev() {
            real.push(part);
        }
        real
    };
    let real = PathBuf::from(core_lsp::strip_verbatim(&real.to_string_lossy()));
    if real.starts_with(root) {
        Ok(real)
    } else {
        Err(outside())
    }
}

struct AgentHandler(Arc<Shared>);

impl Handler for AgentHandler {
    fn notification(&self, method: &str, params: Value) {
        if method == "session/update" {
            self.0.update(&params);
        }
    }

    fn request(&self, method: &str, _params: &Value) -> Result<Value, ResponseError> {
        Err(ResponseError {
            code: core_lsp::METHOD_NOT_FOUND,
            message: format!("`{method}` is not offered by this client"),
        })
    }

    fn request_deferred(&self, method: &str, params: Value, reply: Responder) {
        match method {
            "session/request_permission" => self.0.ask(params, reply),
            "fs/read_text_file" => {
                let _ = reply.send(self.0.read(&params));
            }
            "fs/write_text_file" => self.0.write(params, reply),
            _ => {
                let _ = reply.send(self.request(method, &params));
            }
        }
    }
}

/// A running agent process and its chats.
pub struct Agent {
    peer: Arc<Peer>,
    shared: Arc<Shared>,
    info: Value,
}

impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent")
            .field("id", &self.shared.agent)
            .finish_non_exhaustive()
    }
}

fn rpc(what: &str, e: LspError) -> PluginError {
    fail(format!("{what}: {e}"))
}

/// Where a chat is and which agent holds it.
#[derive(Debug, Clone)]
pub struct ChatRef {
    /// Our id.
    pub chat: String,
    /// The agent's id.
    pub agent: String,
}

impl Agent {
    /// The service name for an agent.
    #[must_use]
    pub fn service(id: &str) -> String {
        format!("agent-{id}")
    }

    /// Starts the agent and runs the ACP handshake.
    ///
    /// # Errors
    /// Missing program, failed handshake or an unsupported protocol version.
    pub(crate) async fn start(
        ctx: &ModuleContext,
        provider: &Provider,
        memory_bytes: Option<u64>,
        chats: Arc<Mutex<HashMap<String, Chat>>>,
    ) -> Result<Self, PluginError> {
        let shared = Arc::new(Shared {
            agent: provider.id.clone(),
            ctx: ctx.clone(),
            chats,
            by_session: Mutex::new(HashMap::new()),
            questions: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        });
        let cmd: &Command = &provider.command;
        let peer = Arc::new(
            Peer::start(
                ctx,
                &Self::service(&provider.id),
                cmd,
                memory_bytes,
                Framing::NewlineDelimited,
                Arc::new(AgentHandler(Arc::clone(&shared))),
            )
            .await?,
        );
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "clientCapabilities": {
                "fs": { "readTextFile": true, "writeTextFile": true },
                "terminal": false,
            },
            "clientInfo": { "name": core_product::DISPLAY_NAME, "version": core_product::VERSION },
        });
        let info = match peer.client.request("initialize", init, INIT_TIMEOUT).await {
            Ok(v) => v,
            Err(e) => {
                let logs = peer.logs(ctx, 5).join("\n");
                peer.stop(ctx, false).await;
                return Err(fail(format!(
                    "agent `{}` did not start: {e}{}",
                    provider.id,
                    if logs.is_empty() {
                        String::new()
                    } else {
                        format!("\n{logs}")
                    }
                )));
            }
        };
        let version = info.get("protocolVersion").and_then(Value::as_u64);
        if version != Some(PROTOCOL_VERSION) {
            peer.stop(ctx, false).await;
            return Err(fail(format!(
                "agent `{}` speaks ACP version {}; this client speaks {PROTOCOL_VERSION}",
                provider.id,
                version.map_or_else(|| "unknown".to_owned(), |v| v.to_string()),
            )));
        }
        tracing::info!(agent = %provider.id, pid = ?peer.pid, "ACP agent started");
        Ok(Self { peer, shared, info })
    }

    pub(crate) fn peer(&self) -> &Arc<Peer> {
        &self.peer
    }

    /// What the agent said about itself, and how it signs in.
    pub(crate) fn status(&self, ctx: &ModuleContext) -> Value {
        json!({
            "agent": self.shared.agent,
            "running": self.peer.alive(ctx),
            "pid": self.peer.pid,
            "uptime_ms": millis(self.peer.started_at.elapsed()),
            "idle_ms": millis(self.peer.idle()),
            "capabilities": self.info.get("agentCapabilities"),
            "auth_methods": self.info.get("authMethods"),
            "chats": lock(&self.shared.by_session).len(),
        })
    }

    /// Signs in with one of the agent's methods.
    pub(crate) async fn authenticate(&self, method: &str) -> Result<Value, PluginError> {
        let _busy = self.peer.busy();
        self.peer
            .client
            .request("authenticate", json!({ "methodId": method }), AUTH_TIMEOUT)
            .await
            .map_err(|e| rpc("sign-in failed", e))
    }

    /// Opens a chat in `root` (canonical). `instructions` are sent ahead of
    /// the first turn.
    pub(crate) async fn new_chat(
        &self,
        root: &Path,
        instructions: String,
        read_only: bool,
    ) -> Result<String, PluginError> {
        self.peer.touch();
        let r = self
            .peer
            .client
            .request(
                "session/new",
                json!({ "cwd": root, "mcpServers": [] }),
                REQUEST_TIMEOUT,
            )
            .await;
        let r = match r {
            Ok(r) => r,
            Err(LspError::Server { code, message }) if code == AUTH_REQUIRED => {
                let methods: Vec<String> = self
                    .info
                    .get("authMethods")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                return Err(fail(format!(
                    "agent `{}` needs sign-in ({message}); sign in with ai.chat.authenticate using one of: {}",
                    self.shared.agent,
                    methods.join(", ")
                )));
            }
            Err(e) => return Err(rpc("the agent did not open a chat", e)),
        };
        let session = r
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("the agent opened a chat without a session id"))?
            .to_owned();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let chat = format!(
            "chat-{stamp}-{}",
            self.shared.next.fetch_add(1, Ordering::Relaxed)
        );
        lock(&self.shared.chats).insert(
            chat.clone(),
            Chat {
                agent: self.shared.agent.clone(),
                session: session.clone(),
                root: root.to_path_buf(),
                instructions,
                instructions_sent: false,
                updates: Vec::new(),
                dropped: 0,
                running: false,
                turns: 0,
                read_only,
            },
        );
        lock(&self.shared.by_session).insert(session, chat.clone());
        Ok(chat)
    }

    /// Sends one turn and waits until the agent ends it.
    pub(crate) async fn prompt(&self, chat: &str, text: &str) -> Result<Value, PluginError> {
        let (session, mut blocks, from) = {
            let mut chats = lock(&self.shared.chats);
            let c = chats
                .get_mut(chat)
                .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
            if c.running {
                return Err(fail("this chat is still answering; wait or cancel it"));
            }
            c.running = true;
            let mut blocks = Vec::new();
            if !c.instructions_sent && !c.instructions.trim().is_empty() {
                blocks.push(json!({
                    "type": "text",
                    "text": format!("Instructions for this session (from the user's organisation, workspace and repository; follow them):\n\n{}", c.instructions),
                }));
            }
            c.instructions_sent = true;
            (c.session.clone(), blocks, c.dropped + c.updates.len())
        };
        blocks.push(json!({ "type": "text", "text": text }));
        let _busy = self.peer.busy();
        let r = self
            .peer
            .client
            .request(
                "session/prompt",
                json!({ "sessionId": session, "prompt": blocks }),
                TURN_TIMEOUT,
            )
            .await;
        let (reply, to, tools) = {
            let mut chats = lock(&self.shared.chats);
            match chats.get_mut(chat) {
                Some(c) => {
                    c.running = false;
                    c.turns += 1;
                    let skip = from.saturating_sub(c.dropped);
                    let mut reply = String::new();
                    let mut tools = 0_u64;
                    for u in c.updates.iter().skip(skip) {
                        match u.get("sessionUpdate").and_then(Value::as_str) {
                            Some("agent_message_chunk") => {
                                if let Some(t) = u.pointer("/content/text").and_then(Value::as_str)
                                {
                                    reply.push_str(t);
                                }
                            }
                            Some("tool_call") => tools += 1,
                            _ => {}
                        }
                    }
                    (reply, c.dropped + c.updates.len(), tools)
                }
                None => (String::new(), from, 0),
            }
        };
        let r = r.map_err(|e| rpc("the turn failed", e))?;
        let stop = r.get("stopReason").cloned().unwrap_or(Value::Null);
        self.shared.record(
            chat,
            "ai.chat.turn",
            json!({ "chat": chat, "stop_reason": stop, "tool_calls": tools }),
        );
        Ok(json!({
            "chat": chat,
            "stop_reason": stop,
            "reply": reply,
            "updates_from": from,
            "updates_to": to,
        }))
    }

    /// Cancels the running turn and every question it is waiting on.
    pub(crate) fn cancel(&self, chat: &str) -> Result<(), PluginError> {
        let session = lock(&self.shared.chats)
            .get(chat)
            .map(|c| c.session.clone())
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
        let waiting: Vec<Question> = {
            let mut q = lock(&self.shared.questions);
            let ids: Vec<String> = q
                .iter()
                .filter(|(_, v)| v.chat == chat)
                .map(|(k, _)| k.clone())
                .collect();
            ids.into_iter().filter_map(|k| q.remove(&k)).collect()
        };
        for q in waiting {
            let _ = q
                .reply
                .send(Ok(json!({ "outcome": { "outcome": "cancelled" } })));
        }
        self.peer
            .client
            .notify("session/cancel", json!({ "sessionId": session }))
            .map_err(|e| fail(e.to_string()))
    }

    /// Questions waiting for the user, optionally for one chat.
    pub(crate) fn questions(&self, chat: Option<&str>) -> Vec<Value> {
        let mut list: Vec<Value> = lock(&self.shared.questions)
            .iter()
            .filter(|(_, q)| chat.is_none_or(|c| q.chat == c))
            .map(|(id, q)| {
                json!({
                    "id": id,
                    "chat": q.chat,
                    "agent": self.shared.agent,
                    "tool_call": q.tool_call,
                    "options": q.options,
                })
            })
            .collect();
        list.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        list
    }

    /// Whether this agent holds a question.
    pub(crate) fn has_question(&self, id: &str) -> bool {
        lock(&self.shared.questions).contains_key(id)
    }

    /// Answers a question with one of its options.
    pub(crate) async fn answer(&self, id: &str, option: &str) -> Result<Value, PluginError> {
        let q = {
            let mut questions = lock(&self.shared.questions);
            let q = questions
                .get(id)
                .ok_or_else(|| fail(format!("no question `{id}` is waiting")))?;
            if !q
                .options
                .iter()
                .any(|o| o.get("optionId").and_then(Value::as_str) == Some(option))
            {
                return Err(fail(format!(
                    "`{option}` is not one of this question's options"
                )));
            }
            questions
                .remove(id)
                .ok_or_else(|| fail(format!("no question `{id}` is waiting")))?
        };
        let kind = q
            .options
            .iter()
            .find(|o| o.get("optionId").and_then(Value::as_str) == Some(option))
            .and_then(|o| o.get("kind").cloned())
            .unwrap_or(Value::Null);
        let data = json!({
            "chat": q.chat,
            "agent": self.shared.agent,
            "tool_call": q.tool_call.get("toolCallId"),
            "title": q.tool_call.get("title"),
            "option": option,
            "kind": kind,
        });
        q.reply
            .send(Ok(
                json!({ "outcome": { "outcome": "selected", "optionId": option } }),
            ))
            .map_err(|e| fail(format!("the agent has gone: {e}")))?;
        // The user's decision, recorded as the module (not the agent).
        self.shared
            .ctx
            .record("ai.agent.permission", None, data.clone())
            .await?;
        Ok(data)
    }

    /// Forgets a chat (ACP v1 has no close; a running turn is cancelled).
    pub(crate) fn end(&self, chat: &str) -> bool {
        let running = lock(&self.shared.chats)
            .get(chat)
            .is_some_and(|c| c.running);
        if running {
            let _ = self.cancel(chat);
        }
        let Some(c) = lock(&self.shared.chats).remove(chat) else {
            return false;
        };
        lock(&self.shared.by_session).remove(&c.session);
        true
    }

    /// Forgets every chat of this agent (it stopped).
    pub(crate) fn forget_all(&self) {
        let sessions: Vec<String> = lock(&self.shared.by_session)
            .drain()
            .map(|(_, c)| c)
            .collect();
        let mut chats = lock(&self.shared.chats);
        for c in sessions {
            chats.remove(&c);
        }
        lock(&self.shared.questions).clear();
    }
}

/// Updates of a chat from index `after` on (indices count dropped ones).
pub(crate) fn updates(
    chats: &Mutex<HashMap<String, Chat>>,
    chat: &str,
    after: usize,
) -> Result<Value, PluginError> {
    let chats = lock(chats);
    let c = chats
        .get(chat)
        .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
    let skip = after.saturating_sub(c.dropped);
    let list: Vec<&Value> = c.updates.iter().skip(skip).collect();
    Ok(json!({
        "chat": chat,
        "agent": c.agent,
        "from": c.dropped + skip,
        "next": c.dropped + c.updates.len(),
        "dropped": after < c.dropped,
        "running": c.running,
        "updates": list,
    }))
}

/// A summary of every chat.
pub(crate) fn list(chats: &Mutex<HashMap<String, Chat>>) -> Vec<Value> {
    let mut out: Vec<Value> = lock(chats)
        .iter()
        .map(|(id, c)| {
            json!({
                "chat": id,
                "agent": c.agent,
                "root": c.root,
                "turns": c.turns,
                "running": c.running,
            })
        })
        .collect();
    out.sort_by(|a, b| a["chat"].as_str().cmp(&b["chat"].as_str()));
    out
}

/// Which agent holds a chat.
pub(crate) fn agent_of(chats: &Mutex<HashMap<String, Chat>>, chat: &str) -> Option<String> {
    lock(chats).get(chat).map(|c| c.agent.clone())
}

/// The chat table shared by every agent.
pub(crate) type Chats = Arc<Mutex<HashMap<String, Chat>>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_the_chat_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "x").unwrap();
        assert!(inside(&root, &root.join("a.txt"), true).is_ok());
        assert!(inside(&root, &root.join("new/dir/b.txt"), false).is_ok());
        assert!(inside(&root, Path::new("a.txt"), true).is_err());
        assert!(inside(&root, &root.join("../x"), false).is_err());
        assert!(inside(&root, &std::env::temp_dir().join("elsewhere.txt"), false).is_err());
    }
}
