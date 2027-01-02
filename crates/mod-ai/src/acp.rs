//! Chat agents over the Agent Client Protocol (ACP v1: JSON-RPC 2.0, one
//! message per line on the agent's stdin/stdout).
//!
//! We are the client. The agent runs as a supervised service; we create
//! sessions (`session/new`), send turns (`session/prompt`), collect what it
//! streams (`session/update`), answer its permission questions only when the
//! user does (`session/request_permission` waits until `ai.chat.answer`),
//! and serve its file reads and writes, confined to the session's folder.
//! Every write and every finished tool call is recorded in the ledger as
//! `agent:<id>`, with the chat as correlation id. Terminals: `terms.rs`.
//!
//! GitHub Copilot chat is the official Copilot CLI in ACP mode
//! (`copilot --acp --stdio`); other agents are added in `ai.agents`.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_lsp::{Framing, Handler, LspError, Responder, ResponseError};
use plugin_sdk::calls::{self, Frame};
use plugin_sdk::{Attribution, ModuleContext, PluginError};
use serde_json::{Value, json};

use crate::files;
use crate::hooks::{self, Deed, Does, On};
use crate::kinds::Vendor;
use crate::own_agent::{Ears, Own};
use crate::peer::{Command, Peer, fail, lock, millis};
use crate::reach;
use crate::relay::Turn;
use crate::serve;
use crate::session::{Finished, INSIDE, PAST, Piece, RULES, Say, Spot, Store, WHERE};
use crate::terms::{TERMINALS, Terms};

/// The ACP version spoken.
pub const PROTOCOL_VERSION: u64 = 1;
/// Setting: kinds of steps allowed without a question, for once each time.
pub const ALLOW: &str = "ai.allow";
/// How an error begins when the person has to sign in first.
pub(crate) const SIGN_IN: &str = "Not signed in";
const INIT_TIMEOUT: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// A turn may run tools for a long time.
const TURN_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);
/// Interactive sign-in through the agent.
const AUTH_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Largest file the agent may read or write through us.
const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;
/// What was said before, given to an agent that forgot it.
const CARRY: usize = 40_000;
/// Updates kept for a session whose answer is still on its way.
const EARLY: usize = 200;
/// Silent for so long, one looks whether the server can be reached, and again.
const SILENT: Duration = Duration::from_secs(8);
const AGAIN: Duration = Duration::from_secs(15);
/// Pictures one can send at once.
const PICTURES: usize = 8;
/// Words into a turn under way, as the agents of Claude and Codex take them.
const STEER: &str = "_session/steering";
const STEER_TIMEOUT: Duration = Duration::from_secs(20);
/// A summary of a long session takes its time.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(600);
/// ACP "authentication required".
const AUTH_REQUIRED: i64 = -32000;

/// Whether the person has to sign in first, or to accept the licence, which
/// Bob asks for in the same place.
fn to_sign_in(code: i64, message: &str) -> bool {
    let m = message.to_lowercase();
    code == AUTH_REQUIRED || m.contains("license") && m.contains("accept")
}

/// A permission question waiting for the user.
struct Question {
    chat: String,
    tool_call: Value,
    options: Vec<Value>,
    reply: Reply,
}

/// Who gets the answer of a question.
pub(crate) enum Reply {
    Agent(Responder),
    /// We asked ourselves: the option that was picked, or none.
    Ours(tokio::sync::oneshot::Sender<Option<String>>),
}

impl Reply {
    fn send(self, answer: Result<Value, ResponseError>) -> Result<(), String> {
        match self {
            Self::Agent(r) => r.send(answer).map_err(|e| e.to_string()),
            Self::Ours(r) => {
                let picked = answer.ok().and_then(|v| {
                    let id = v.pointer("/outcome/optionId").and_then(Value::as_str);
                    id.map(str::to_owned)
                });
                r.send(picked).map_err(|_| "nobody waits".to_owned())
            }
        }
    }
}

/// State shared between commands and the connection's handler.
pub(crate) struct Shared {
    pub(crate) agent: String,
    pub(crate) vendor: Vendor,
    pub(crate) ctx: ModuleContext,
    pub(crate) store: Arc<Store>,
    /// Commands it runs in terminals of the app.
    pub(crate) terms: Terms,
    /// agent session id → our chat id.
    by_session: Mutex<HashMap<String, String>>,
    /// Told of sessions that we do not know yet.
    early: Mutex<Vec<Value>>,
    questions: Mutex<HashMap<String, Question>>,
    /// Chats whose files will be looked at in a moment.
    looking: Mutex<HashSet<String>>,
    /// Steps under way in which a helper works.
    helpers: Mutex<HashSet<String>>,
    /// Sessions that the IDE gave a command, such as to make a summary.
    compacts: Mutex<HashSet<String>>,
    /// Sessions are opened side by side, but not while one is put to rest.
    opening: tokio::sync::RwLock<()>,
    look: tokio::sync::Mutex<()>,
    /// Over a connection of one's own, not all that it says is to be heard.
    ears: Option<Ears>,
}

/// The option of one kind.
fn option_of(options: &[Value], kind: &str) -> Option<(String, String)> {
    options.iter().find_map(|o| {
        let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
        (text("kind")? == kind)
            .then(|| Some((text("optionId")?, text("name").unwrap_or_default())))
            .flatten()
    })
}

/// The name of a kind of step in [`ALLOW`].
fn allow_name(tool: &str) -> &str {
    match tool {
        "read" | "search" => "read",
        "delete" | "move" => "delete",
        t => t,
    }
}

impl Shared {
    pub(crate) fn chat_of(&self, params: &Value) -> Option<String> {
        let session = params.get("sessionId").and_then(Value::as_str)?;
        lock(&self.by_session).get(session).cloned()
    }

    pub(crate) fn roots_of(&self, chat: &str) -> Option<Vec<PathBuf>> {
        self.store.see(chat, |c| c.about.roots())
    }

    pub(crate) fn read_only(&self, chat: &str) -> bool {
        self.store.see(chat, |c| c.read_only).unwrap_or(true)
    }

    /// Records an event as this agent, for this chat.
    pub(crate) fn record(&self, chat: &str, event: &'static str, data: Value) {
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

    fn update(self: &Arc<Self>, mut params: Value) {
        let Some(chat) = self.chat_of(&params) else {
            let mut early = lock(&self.early);
            if early.len() < EARLY {
                early.push(params);
            }
            return;
        };
        if let Some(ears) = &self.ears {
            match params["update"]["sessionUpdate"].as_str() {
                Some("agent_message_chunk") => {
                    let text = params.pointer("/update/content/text");
                    if !text
                        .and_then(Value::as_str)
                        .is_none_or(|t| ears.is_said(&chat, t))
                    {
                        return;
                    }
                }
                Some("config_option_update") => {
                    if let Some(Value::Array(o)) = params.pointer_mut("/update/configOptions") {
                        *o = ears.only(std::mem::take(o));
                    }
                }
                _ => {}
            }
        }
        let update = params.get("update").unwrap_or(&Value::Null);
        let done = self.store.heard(&chat, update);
        self.told_hooks(&chat, update);
        let Some(done) = done else {
            return;
        };
        if self.read_only(&chat) {
            return;
        }
        self.record(
            &chat,
            "ai.agent.tool",
            json!({
                "chat": chat,
                "tool_call": done.call,
                "title": done.title,
                "kind": done.tool,
                "status": done.status,
            }),
        );
        let me = Arc::clone(self);
        let (of, call, status) = (chat.clone(), done.call.clone(), done.status.clone());
        tokio::spawn(async move { me.step_done(&of, &call, &status) });
        self.look_soon(chat, done);
    }

    /// Hooks for a helper that begins, and for a session put into a summary.
    fn told_hooks(self: &Arc<Self>, chat: &str, update: &Value) {
        let tell = |on: On, more: Value| {
            let (me, chat) = (Arc::clone(self), chat.to_owned());
            tokio::spawn(async move { hooks::tell(&me.ctx, &me.store, &chat, on, more) });
        };
        match update["sessionUpdate"].as_str() {
            Some("compaction_update") => match update["status"].as_str() {
                Some("completed") => tell(On::Compacted, json!({})),
                // One that the IDE asked for was told already.
                Some("in_progress") if !self.by_us(chat) => tell(On::Compact, json!({})),
                _ => {}
            },
            Some("tool_call" | "tool_call_update") => {
                let input = &update["rawInput"];
                let kind = ["subagent_type", "agent_type", "agent_name"]
                    .iter()
                    .find_map(|k| input[*k].as_str());
                let (Some(kind), Some(call)) = (kind, update["toolCallId"].as_str()) else {
                    return;
                };
                if self.read_only(chat) || !lock(&self.helpers).insert(call.to_owned()) {
                    return;
                }
                let deed = Deed {
                    tool: kind.to_owned(),
                    ..Deed::default()
                };
                let text = input["prompt"].as_str().unwrap_or_default().to_owned();
                let (me, chat) = (Arc::clone(self), chat.to_owned());
                tokio::spawn(async move {
                    let more = json!({ "text": text });
                    hooks::step(&me.ctx, &me.store, &chat, On::Helper, &deed, more);
                });
            }
            _ => {}
        }
    }

    /// Whether the IDE has it put into a summary at this moment.
    fn by_us(&self, chat: &str) -> bool {
        lock(&self.compacts).contains(chat)
    }

    /// Hooks for a step that is done.
    fn step_done(&self, chat: &str, call: &str, status: &str) {
        let helper = lock(&self.helpers).remove(call);
        let on = if helper { On::Helped } else { On::After };
        if hooks::here(&self.ctx, &self.store, chat, on).is_empty() {
            return;
        }
        let Some((mut deed, output)) = self.store.see(chat, |c| c.did(call)).flatten() else {
            return;
        };
        if let Some(root) = self.roots_of(chat).and_then(|r| r.into_iter().next()) {
            for f in &mut deed.files {
                *f = crate::session::below(&root, Path::new(f.as_str()));
            }
        }
        let more = json!({ "status": status, "output": output });
        hooks::step(&self.ctx, &self.store, chat, on, &deed, more);
    }

    /// Looks at the files after a step that may have written.
    fn look_soon(self: &Arc<Self>, chat: String, done: Finished) {
        if matches!(done.tool.as_str(), "read" | "search" | "fetch" | "think") {
            return;
        }
        files::told(&self.store, &chat, &done.told);
        if !lock(&self.looking).insert(chat.clone()) {
            return;
        }
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let _one = me.look.lock().await;
            lock(&me.looking).remove(&chat);
            files::look(&me.ctx, &me.store, &chat).await;
        });
    }

    /// Joins the agent's session with ours.
    fn join(self: &Arc<Self>, session: &str, chat: &str) {
        lock(&self.by_session).insert(session.to_owned(), chat.to_owned());
        let (mine, others): (Vec<Value>, Vec<Value>) = std::mem::take(&mut *lock(&self.early))
            .into_iter()
            .partition(|p| p.get("sessionId").and_then(Value::as_str) == Some(session));
        lock(&self.early).extend(others);
        for p in mine {
            self.update(p);
        }
    }

    /// Whether a setting answers for the person: only for this kind of step,
    /// and for files only inside the session's folder.
    fn allowed(&self, chat: &str, call: &Value) -> bool {
        let known = call
            .get("toolCallId")
            .and_then(Value::as_str)
            .and_then(|id| self.store.see(chat, |c| c.step(id)).flatten());
        let kind = call.get("kind").and_then(Value::as_str);
        let (tool, paths) = match (kind, known) {
            (Some(k), known) => {
                let mut paths = known.map(|k| k.1).unwrap_or_default();
                paths.extend(
                    call.get("locations")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|l| l.get("path").and_then(Value::as_str))
                        .map(PathBuf::from),
                );
                (k.to_owned(), paths)
            }
            (None, Some(k)) => k,
            (None, None) => return false,
        };
        let name = allow_name(&tool);
        let listed = self
            .ctx
            .setting(ALLOW)
            .and_then(|v| {
                v.as_array()
                    .map(|a| a.iter().any(|x| x.as_str() == Some(name)))
            })
            .unwrap_or(false);
        let Some(roots) = self.roots_of(chat).filter(|_| listed) else {
            return false;
        };
        if matches!(name, "edit" | "delete") && paths.is_empty() {
            return false;
        }
        paths.iter().all(|p| {
            inside_any(&roots, p, false)
                .is_ok_and(|real| name == "read" || !(decides(&roots, p) || decides(&roots, &real)))
        })
    }

    /// What a question is about, for the rules of the person.
    fn deed(&self, chat: &str, call: &Value) -> Deed {
        let id = call["toolCallId"].as_str().unwrap_or_default();
        let told = call.pointer("/rawInput/command").and_then(|c| {
            let words = |l: &Vec<Value>| {
                let l: Vec<&str> = l.iter().filter_map(Value::as_str).collect();
                l.join(" ")
            };
            c.as_str()
                .map(str::to_owned)
                .or_else(|| c.as_array().map(words))
        });
        let known = self.store.see(chat, |c| (c.command(id), c.step(id)));
        let (command, step) = known.unwrap_or_default();
        let (kind, mut paths) = step.unwrap_or_default();
        let more = call["locations"].as_array().into_iter().flatten();
        paths.extend(more.filter_map(|l| l["path"].as_str()).map(PathBuf::from));
        let root = self.roots_of(chat).unwrap_or_default();
        let below = |p: &PathBuf| {
            let in_it = root.iter().find(|r| p.starts_with(r));
            in_it.map_or_else(
                || p.to_string_lossy().into_owned(),
                |r| crate::session::below(r, p),
            )
        };
        let name = call.pointer("/_meta/claudeCode/toolName");
        Deed {
            command: told.or(command),
            files: paths.iter().map(below).collect(),
            tool: name
                .or_else(|| call.get("kind"))
                .and_then(Value::as_str)
                .map_or(kind, str::to_owned),
            pattern: None,
        }
    }

    /// A question of the agent: rules of the person answer first.
    fn ask(self: &Arc<Self>, params: Value, reply: Responder) {
        let chat = self.chat_of(&params).filter(|c| !self.read_only(c));
        let Some(chat) =
            chat.filter(|c| !hooks::here(&self.ctx, &self.store, c, On::Before).is_empty())
        else {
            return self.ask_person(params, Reply::Agent(reply), hooks::Verdict::default());
        };
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let deed = me.deed(&chat, &params["toolCall"]);
            // Claude Code asked the programs already, before its own rules.
            let programs = me.vendor != Vendor::Claude;
            let v = hooks::before(&me.ctx, &me.store, &chat, &deed, programs).await;
            me.ask_person(params, Reply::Agent(reply), v.unchanged());
        });
    }

    /// An allowed command may run in a terminal of ours without a question.
    fn grant(&self, chat: &str, call: &Value, kind: Option<&str>) {
        if !kind.is_some_and(|k| k.starts_with("allow")) {
            return;
        }
        let deed = self.deed(chat, call);
        if let Some(line) = deed.command {
            self.terms.grant(chat, &line);
        } else if deed.tool == "execute"
            && let Some(title) = call["title"].as_str()
        {
            self.terms.grant(chat, title);
        }
    }

    pub(crate) fn ask_person(&self, params: Value, reply: Reply, rule: hooks::Verdict) {
        let Some(chat) = self.chat_of(&params) else {
            let _ = reply.send(Err(bad("unknown session")));
            return;
        };
        let options = params
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let chosen = |id: &str| json!({ "outcome": { "outcome": "selected", "optionId": id } });
        if self.read_only(&chat) {
            let outcome = match option_of(&options, "reject_once") {
                Some((id, _)) => chosen(&id),
                None => json!({ "outcome": { "outcome": "cancelled" } }),
            };
            let _ = reply.send(Ok(outcome));
            return;
        }
        let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let id = self.store.name("ask");
        let by_rule = match rule.says {
            Some(Does::Refuse) => option_of(&options, "reject_once"),
            Some(Does::Allow) => option_of(&options, "allow_once"),
            _ => None,
        };
        let by_setting = || {
            option_of(&options, "allow_once")
                .filter(|_| rule.says != Some(Does::Ask) && self.allowed(&chat, &call))
        };
        let refused = rule.says == Some(Does::Refuse);
        if refused && by_rule.is_none() {
            self.store
                .asked(&chat, &id, &call, &options, Some(("Refused", "rule")));
            let _ = reply.send(Ok(json!({ "outcome": { "outcome": "cancelled" } })));
            return;
        }
        let by = if by_rule.is_some() { "rule" } else { "setting" };
        if let Some((option, name)) = by_rule.or_else(by_setting) {
            self.store
                .asked(&chat, &id, &call, &options, Some((&name, by)));
            self.record(
                &chat,
                "ai.agent.permission",
                json!({
                    "chat": chat,
                    "agent": self.agent,
                    "tool_call": call.get("toolCallId"),
                    "title": call.get("title"),
                    "option": option,
                    "kind": if refused { "reject_once" } else { "allow_once" },
                    "by": by,
                    "rule": rule.hook,
                }),
            );
            // A question of ours is answered with this.
            if !refused && matches!(reply, Reply::Agent(_)) {
                self.grant(&chat, &call, Some("allow_once"));
            }
            let _ = reply.send(Ok(chosen(&option)));
            return;
        }
        // First the question can be answered, then it is seen.
        lock(&self.questions).insert(
            id.clone(),
            Question {
                chat: chat.clone(),
                tool_call: call.clone(),
                options: options.clone(),
                reply,
            },
        );
        self.store.asked(&chat, &id, &call, &options, None);
        let about = json!({ "question": call["title"] });
        hooks::tell(&self.ctx, &self.store, &chat, On::Waits, about);
    }

    fn read(&self, params: &Value) -> Result<Value, ResponseError> {
        let chat = self.chat_of(params).ok_or_else(|| bad("unknown session"))?;
        let roots = self.roots_of(&chat).ok_or_else(|| bad("unknown session"))?;
        let path = params
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("`path` is required"))?;
        let path = inside_any(&roots, Path::new(path), true).map_err(|m| bad(&m))?;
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
        let roots = chat.as_deref().and_then(|c| self.roots_of(c));
        let (Some(chat), Some(roots)) = (chat, roots) else {
            let _ = reply.send(Err(bad("unknown session")));
            return;
        };
        if self.read_only(&chat) {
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
            let path = inside_any(&roots, Path::new(path), false)?;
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
        if !files::odd(&path) {
            let before = files::text_of(&path);
            self.store.mark(&chat, &path, before.as_deref());
            self.store.remember(&chat, &path, before.as_deref(), false);
        }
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

pub(crate) fn bad(message: &str) -> ResponseError {
    ResponseError {
        code: -32602,
        message: message.to_owned(),
    }
}

pub(crate) fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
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

/// [`inside`] of one of the folders of a session.
pub(crate) fn inside_any(
    roots: &[PathBuf],
    path: &Path,
    must_exist: bool,
) -> Result<PathBuf, String> {
    let mut why = String::new();
    for root in roots {
        match inside(root, path, must_exist) {
            Ok(p) => return Ok(p),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// Whether a file decides what runs later without a question: what git, the
/// app and the agents keep in a folder. The person is always asked for those.
fn decides(roots: &[PathBuf], path: &Path) -> bool {
    const PLACES: [&str; 16] = [
        ".git",
        ".ide",
        ".claude",
        ".codex",
        ".copilot",
        ".bob",
        ".agents",
        ".cursor",
        ".vscode",
        ".idea",
        ".husky",
        ".mvn",
        ".mcp.json",
        ".gitmodules",
        ".gitattributes",
        ".envrc",
    ];
    let below = roots
        .iter()
        .filter_map(|r| {
            let real = r.canonicalize().ok();
            path.strip_prefix(r)
                .ok()
                .or_else(|| path.strip_prefix(real.as_deref()?).ok())
                .map(Path::to_path_buf)
        })
        .min_by_key(|p| p.components().count())
        .unwrap_or_else(|| path.to_path_buf());
    let parts: Vec<String> = below
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    parts.iter().any(|p| PLACES.contains(&p.as_str()))
        || parts
            .windows(2)
            .any(|w| w[0] == ".github" && w[1] == "hooks")
}

struct AgentHandler(Arc<Shared>);

impl Handler for AgentHandler {
    fn notification(&self, method: &str, params: Value) {
        if method == "session/update" {
            self.0.update(params);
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
            m if m.starts_with("terminal/") => self.0.terminal(m, params, reply),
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
    vendor: Vendor,
    /// What it was started with, beside our own environment.
    command: Command,
    /// The program that lends it the tools of the IDE.
    bridge: Vec<String>,
    /// It was told that its commands can run in terminals of the app.
    terminals: bool,
    /// What it has of a connection of one's own.
    own: Option<Own>,
}

/// What an agent is started with.
pub(crate) struct Start {
    /// The account.
    pub(crate) id: String,
    /// What its program is called among those that run.
    pub(crate) place: String,
    pub(crate) vendor: Vendor,
    pub(crate) command: Command,
    pub(crate) memory_bytes: Option<u64>,
    pub(crate) bridge: Vec<String>,
    pub(crate) own: Option<Own>,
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

/// The pictures and the words of the person, last in what is sent.
fn words_in(blocks: &mut Vec<Value>, say: &Say) {
    for p in &say.pictures {
        blocks.push(json!({ "type": "image", "mimeType": p.mime, "data": p.data }));
    }
    blocks.push(json!({ "type": "text", "text": say.text }));
}

impl Agent {
    /// Whether agents run commands in terminals of the app.
    fn terminals(ctx: &ModuleContext) -> bool {
        ctx.setting(TERMINALS) != Some(Value::Bool(false))
    }

    /// Whether it was started with what is set now.
    pub(crate) fn up_to_date(&self) -> bool {
        self.terminals == Self::terminals(&self.shared.ctx)
    }

    /// A command that it started still runs.
    pub(crate) fn runs_commands(&self) -> bool {
        self.shared.runs_commands()
    }

    /// The service name for an agent.
    #[must_use]
    pub fn service(id: &str) -> String {
        format!("agent-{}", id.replace('/', "."))
    }

    /// Starts the agent and runs the ACP handshake.
    ///
    /// # Errors
    /// Missing program, failed handshake or an unsupported protocol version.
    pub(crate) async fn start(
        ctx: &ModuleContext,
        store: Arc<Store>,
        start: Start,
    ) -> Result<Self, PluginError> {
        let Start {
            id,
            place,
            vendor,
            command,
            memory_bytes,
            bridge,
            own,
        } = start;
        let terminals = Self::terminals(ctx);
        let shared = Arc::new(Shared {
            terms: Terms::default(),
            agent: id.clone(),
            vendor,
            ctx: ctx.clone(),
            store,
            by_session: Mutex::new(HashMap::new()),
            early: Mutex::new(Vec::new()),
            questions: Mutex::new(HashMap::new()),
            looking: Mutex::new(HashSet::new()),
            helpers: Mutex::new(HashSet::new()),
            compacts: Mutex::new(HashSet::new()),
            opening: tokio::sync::RwLock::new(()),
            look: tokio::sync::Mutex::new(()),
            ears: own.as_ref().map(Own::ears),
        });
        let peer = Arc::new(
            Peer::start(
                ctx,
                &Self::service(&place),
                &command,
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
                "terminal": terminals,
                // Those that run their commands themselves tell what came out.
                "_meta": { "terminal_output": terminals },
                "session": { "configOptions": { "boolean": {} }, "cursors": {}, "compaction": {} },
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
                    id,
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
                id,
                version.map_or_else(|| "unknown".to_owned(), |v| v.to_string()),
            )));
        }
        tracing::info!(agent = %id, pid = ?peer.pid, "ACP agent started");
        Ok(Self {
            peer,
            shared,
            info,
            vendor,
            command,
            bridge,
            terminals,
            own,
        })
    }

    pub(crate) fn command(&self) -> &Command {
        &self.command
    }

    pub(crate) fn own(&self) -> Option<&Own> {
        self.own.as_ref()
    }

    /// What it offers, in an answer of it.
    fn offered(&self, answer: &Value) -> Option<Vec<Value>> {
        let all = offered(answer)?;
        Some(match &self.shared.ears {
            Some(e) => e.only(all),
            None => all,
        })
    }

    /// A choice as its program calls it. A model that is not there is told to
    /// the person: another is not taken in its place.
    fn meant(&self, id: &str, value: &Value) -> Result<Value, PluginError> {
        match (&self.own, value.as_str()) {
            (Some(o), Some(m)) if id == "model" => o.plan.meant(m).map(Value::from).map_err(fail),
            _ => Ok(value.clone()),
        }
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

    fn can(&self, pointer: &str) -> bool {
        self.info
            .pointer("/agentCapabilities")
            .and_then(|c| c.pointer(pointer))
            .is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
    }

    fn sign_in(&self, message: &str) -> PluginError {
        fail(format!("{SIGN_IN} ({}): {message}", self.shared.agent))
    }

    /// Whether this process knows the session.
    pub(crate) fn holds(&self, chat: &str) -> bool {
        lock(&self.shared.by_session).values().any(|c| c == chat)
    }

    /// Whether several folders are part of the protocol for it.
    fn takes_folders(&self) -> bool {
        self.can("/sessionCapabilities/additionalDirectories")
    }

    /// Where a session works, as the protocol says it.
    async fn place(&self, chat: &str) -> Result<Value, PluginError> {
        let (root, also, read_only, bare) = self.shared.store.need(chat, |c| {
            let bare = c.bare.clone();
            (
                c.about.root.clone(),
                c.about.also.clone(),
                c.read_only,
                bare,
            )
        })?;
        let mut place = json!({ "cwd": root, "mcpServers": [] });
        if let Some(words) = bare.filter(|_| self.vendor == Vendor::Claude) {
            place["_meta"] = json!({
                "systemPrompt": words,
                "claudeCode": { "options": {
                    "tools": [], "strictMcpConfig": true, "effort": "low",
                } },
            });
        }
        if !read_only {
            self.lend(chat, &mut place);
            let mut roots = vec![root];
            roots.extend(also.iter().cloned());
            let shared = &self.shared;
            // Servers of others may be anywhere: where all has to stay on this
            // computer, none of them is handed over (ADR-0148).
            let stays = self.own.as_ref().is_some_and(|o| o.plan.stays())
                || crate::module::Inner::must_stay(&shared.ctx, &roots).await;
            let names = if stays {
                Vec::new()
            } else {
                serve::wanted(&shared.ctx, &shared.agent, &roots).await
            };
            if let Some(list) = place["mcpServers"].as_array_mut() {
                list.extend(serve::others(
                    &self.bridge,
                    chat,
                    &shared.agent,
                    &names,
                    serve::in_short(&shared.ctx),
                ));
            }
        }
        if !also.is_empty() && self.takes_folders() {
            place["additionalDirectories"] = json!(also);
        }
        Ok(place)
    }

    /// Hands over the tools of the IDE, and the rules of the person where the
    /// agent takes them.
    fn lend(&self, chat: &str, place: &mut Value) {
        let ctx = &self.shared.ctx;
        let mut options = serde_json::Map::new();
        if serve::lends(ctx) {
            place["mcpServers"] = serve::handed(&self.bridge, chat);
            // Ours ask the person themselves.
            let all = format!("mcp__{}", serve::SERVER);
            options.insert("allowedTools".to_owned(), json!([all]));
        }
        if self.vendor != Vendor::Claude {
            return;
        }
        let asks = !hooks::here(ctx, &self.shared.store, chat, On::Before).is_empty();
        if asks && !self.bridge.is_empty() {
            let line = hooks::line(&self.bridge, &["hook", "--session", chat]);
            let run = json!({ "type": "command", "command": line, "timeout": hooks::MOST_SECONDS });
            options.insert(
                "settings".to_owned(),
                json!({ "hooks": { "PreToolUse": [{ "matcher": "*", "hooks": [run] }] } }),
            );
        }
        // What only Claude Code knows of a plugin: its commands and helpers.
        let roots = self.shared.store.see(chat, |c| c.about.roots());
        let its = crate::plugins::for_claude(ctx, &self.shared.agent, &roots.unwrap_or_default());
        if !its.is_empty() {
            options.insert("plugins".to_owned(), json!(its));
        }
        if !options.is_empty() {
            place["_meta"] = json!({ "claudeCode": { "options": options } });
        }
    }

    /// Its folders are others now: it is opened again before the next turn.
    pub(crate) fn reopen(&self, chat: &str) {
        if self.takes_folders() {
            self.leave(chat);
        }
    }

    /// Its session is not the agent's any more; the next turn opens another.
    pub(crate) fn leave(&self, chat: &str) {
        lock(&self.shared.by_session).retain(|_, c| c != chat);
    }

    /// The choices and commands of a new session in `root`, with `want`
    /// chosen, before there is one: nothing is said in the one it opens.
    pub(crate) async fn offer(
        &self,
        root: &Path,
        want: &std::collections::BTreeMap<String, Value>,
    ) -> Result<(Vec<Value>, Vec<Value>), PluginError> {
        let _busy = self.peer.busy();
        let ask = json!({ "cwd": root, "mcpServers": [] });
        let r = match self
            .peer
            .client
            .request("session/new", ask, REQUEST_TIMEOUT)
            .await
        {
            Ok(r) => r,
            Err(LspError::Server { code, message }) if to_sign_in(code, &message) => {
                return Err(self.sign_in(&message));
            }
            Err(e) => return Err(rpc("the agent did not say what it offers", e)),
        };
        if let Some(o) = &self.own {
            o.opened();
        }
        let id = r["sessionId"].as_str().unwrap_or_default().to_owned();
        let mut options = self.offered(&r).unwrap_or_default();
        for (key, value) in in_order(want) {
            let Ok(value) = self.meant(key, value) else {
                continue;
            };
            match self.put(&id, &options, key, &value).await {
                Ok(Some(o)) => options = o,
                Ok(None) => choose(&mut options, key, &value),
                Err(e) => tracing::info!(error = %e, option = %key, "a choice is not offered"),
            }
        }
        let mut commands = Vec::new();
        // They are told by themselves, a moment later.
        for _ in 0..15 {
            let told = lock(&self.shared.early).iter().rev().find_map(|p| {
                (p["sessionId"] == id
                    && p["update"]["sessionUpdate"] == "available_commands_update")
                    .then(|| p["update"]["availableCommands"].as_array().cloned())
                    .flatten()
            });
            if let Some(l) = told {
                commands = l;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if self.can("/sessionCapabilities/close") {
            let _ = self
                .peer
                .client
                .request("session/close", json!({ "sessionId": id }), REQUEST_TIMEOUT)
                .await;
        }
        lock(&self.shared.early).retain(|p| p["sessionId"] != id);
        Ok((options, commands))
    }

    /// How much of the account's plan is used, as the agent tells it. None
    /// when it does not say. Without a session it has nobody to ask, so one
    /// is opened for the question; nothing is said in it.
    pub(crate) async fn usage(&self) -> Result<Option<Value>, PluginError> {
        if !self.can("/quota") {
            return Ok(None);
        }
        let _busy = self.peer.busy();
        let ask = |method: &'static str, params: Value| async move {
            self.peer
                .client
                .request(method, params, REQUEST_TIMEOUT)
                .await
                .map_err(|e| match e {
                    LspError::Server { code, message } if to_sign_in(code, &message) => {
                        self.sign_in(&message)
                    }
                    e => rpc("the agent did not say what is used", e),
                })
        };
        if !lock(&self.shared.by_session).is_empty() {
            return ask("quota/status", json!({})).await.map(Some);
        }
        let place = self
            .shared
            .ctx
            .data_dir("agents")
            .ok_or_else(|| fail("there is no folder for agents"))?;
        let opened = ask("session/new", json!({ "cwd": place, "mcpServers": [] })).await?;
        let said = ask("quota/status", json!({})).await;
        if let Some(id) = opened.get("sessionId").and_then(Value::as_str) {
            if self.can("/sessionCapabilities/close") {
                let _ = ask("session/close", json!({ "sessionId": id })).await;
            }
            lock(&self.shared.early).retain(|p| p["sessionId"] != id);
        }
        said.map(Some)
    }

    /// Makes the agent know a session of ours: goes on with its own one, or
    /// opens a new one with what was said before.
    pub(crate) async fn open(&self, chat: &str) -> Result<(), PluginError> {
        self.peer.touch();
        let _open = self.shared.opening.read().await;
        let store = &self.shared.store;
        store.with(chat, |c, _| c.touched = Some(std::time::Instant::now()));
        if self.holds(chat) {
            return Ok(());
        }
        let (known, fork) =
            store.need(chat, |c| (c.about.session.clone(), c.about.fork.clone()))?;
        let place = self.place(chat).await?;
        if let Some(from) = fork.filter(|_| self.can("/sessionCapabilities/fork")) {
            let mut ask = place.clone();
            ask["sessionId"] = json!(from.session);
            if let Some(cursor) = from.id {
                ask["cursorId"] = json!(cursor);
            }
            match self
                .peer
                .client
                .request("session/fork", ask, REQUEST_TIMEOUT)
                .await
            {
                Ok(r) if r["sessionId"].is_string() => {
                    let session = r["sessionId"].as_str().unwrap_or_default().to_owned();
                    store.with(chat, |c, _| {
                        c.about.session = Some(session.clone());
                        c.about.fork = None;
                    });
                    self.shared.join(&session, chat);
                    return self.options(chat, &r).await;
                }
                Ok(_) => {}
                Err(LspError::Server { code, message }) if to_sign_in(code, &message) => {
                    return Err(self.sign_in(&message));
                }
                Err(e) => {
                    tracing::info!(error = %e, "an agent cannot go back; it is told what was said");
                }
            }
        }
        if let Some(session) = known {
            let resume = self.can("/sessionCapabilities/resume");
            if resume || self.can("/loadSession") {
                let method = if resume {
                    "session/resume"
                } else {
                    "session/load"
                };
                store.with(chat, |c, _| c.muted = true);
                self.shared.join(&session, chat);
                let mut ask = place.clone();
                ask["sessionId"] = json!(session);
                let r = self.peer.client.request(method, ask, REQUEST_TIMEOUT).await;
                store.with(chat, |c, _| c.muted = false);
                match r {
                    Ok(r) => return self.options(chat, &r).await,
                    Err(e) => {
                        lock(&self.shared.by_session).remove(&session);
                        if let LspError::Server { code, message } = &e
                            && to_sign_in(*code, message)
                        {
                            return Err(self.sign_in(message));
                        }
                        tracing::info!(error = %e, "an agent forgot a session; it begins anew");
                    }
                }
            }
        }
        let r = self
            .peer
            .client
            .request("session/new", place, REQUEST_TIMEOUT)
            .await;
        let r = match r {
            Ok(r) => r,
            Err(LspError::Server { code, message }) if to_sign_in(code, &message) => {
                return Err(self.sign_in(&message));
            }
            Err(e) => return Err(rpc("the agent did not open a chat", e)),
        };
        let session = r
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("the agent opened a chat without a session id"))?
            .to_owned();
        store.with(chat, |c, _| {
            c.about.session = Some(session.clone());
            c.about.fork = None;
            c.about.instructed = false;
            c.about.rules_told = None;
            c.about.team_told = false;
            c.about.skills_told.clear();
            c.about.lasting_told.clear();
            c.about.memory.tell_anew();
            c.about.told.clear();
            c.carry = (c.about.turns > 0).then(|| c.transcript(CARRY));
        });
        self.shared.join(&session, chat);
        self.options(chat, &r).await
    }

    /// Takes the choices an agent offers and sets those the person made.
    async fn options(&self, chat: &str, answer: &Value) -> Result<(), PluginError> {
        if let Some(o) = &self.own {
            o.opened();
        }
        let offered = self.offered(answer);
        let want = self.shared.store.with(chat, |c, _| {
            if let Some(o) = offered {
                c.about.options = o;
            }
            c.about.want.clone()
        });
        for (id, value) in in_order(&want.unwrap_or_default()) {
            // A model that is gone is no reason not to work, unless it is one
            // of the person's own: then they say which one it is to be.
            if let Err(e) = self.set(chat, id, value).await {
                if self.own.is_some() && id == "model" {
                    return Err(e);
                }
                tracing::info!(error = %e, option = %id, "an agent did not take a choice");
            }
        }
        Ok(())
    }

    /// Sets one choice, by the id or the category of its option.
    pub(crate) async fn set(&self, chat: &str, id: &str, value: &Value) -> Result<(), PluginError> {
        let store = &self.shared.store;
        let (session, options) =
            store.need(chat, |c| (c.about.session.clone(), c.about.options.clone()))?;
        let session = session.ok_or_else(|| fail("this session is not open"))?;
        let value = &self.meant(id, value)?;
        let now = self.put(&session, &options, id, value).await?;
        store.with(chat, |c, _| match now {
            Some(o) => c.about.options = o,
            None => choose(&mut c.about.options, id, value),
        });
        Ok(())
    }

    /// Tells the agent of a choice; answers with what it offers now, if it
    /// says so.
    async fn put(
        &self,
        session: &str,
        options: &[Value],
        id: &str,
        value: &Value,
    ) -> Result<Option<Vec<Value>>, PluginError> {
        let option = options
            .iter()
            .find(|o| o["id"] == id)
            .or_else(|| options.iter().find(|o| o["category"] == id))
            .ok_or_else(|| fail(format!("this agent has no choice `{id}`")))?;
        if &option["currentValue"] == value {
            return Ok(None);
        }
        let old = option.get("via").is_some();
        let (method, ask) = if old {
            (
                "session/set_mode",
                json!({ "sessionId": session, "modeId": value }),
            )
        } else {
            let mut ask = json!({ "sessionId": session, "configId": option["id"], "value": value });
            if value.is_boolean() {
                ask["type"] = json!("boolean");
            }
            ("session/set_config_option", ask)
        };
        let r = self
            .peer
            .client
            .request(method, ask, REQUEST_TIMEOUT)
            .await
            .map_err(|e| rpc("the agent did not take the choice", e))?;
        Ok(self.offered(&r).filter(|_| !old))
    }

    /// Looks, while a turn is silent, whether the vendor's server can be
    /// reached, and says so in the session. Ends only with the turn.
    async fn mind_silence(&self, chat: &str) {
        let store = &self.shared.store;
        let mut wait = SILENT;
        loop {
            tokio::time::sleep(wait).await;
            let silent = store
                .see(chat, |c| c.silent().map(|d| (d, c.about.root.clone())))
                .flatten();
            let Some((_, root)) = silent.filter(|(d, _)| *d >= SILENT) else {
                wait = SILENT;
                continue;
            };
            wait = AGAIN;
            let at = match &self.own {
                Some(o) => o.address(),
                None => reach::address(self.vendor, &self.command.env, Some(&root)),
            };
            let Some(at) = at else {
                continue;
            };
            let why = reach::trouble(&at).await;
            let note = why.map(|w| json!({ "host": at.host, "from": at.from, "why": w }));
            if store.see(chat, |c| c.note != note && c.silent().is_some()) == Some(true) {
                store.with(chat, |c, _| c.note = note);
            }
        }
    }

    /// Whether the pictures can go along.
    fn pictures(&self, say: &Say) -> Result<(), PluginError> {
        if say.pictures.is_empty() {
            return Ok(());
        }
        if !self.can("/promptCapabilities/image") {
            return Err(fail("this agent does not take pictures"));
        }
        let known = |m: &str| matches!(m, "image/png" | "image/jpeg" | "image/gif" | "image/webp");
        if say.pictures.len() > PICTURES || !say.pictures.iter().all(|p| known(&p.mime)) {
            return Err(fail(format!(
                "at most {PICTURES} pictures at once: PNG, JPEG, GIF or WebP"
            )));
        }
        Ok(())
    }

    /// Sends one turn and waits until the agent ends it.
    pub(crate) async fn prompt(&self, chat: &str, say: &Say) -> Result<Value, PluginError> {
        let asks = self.asks(chat, say.by_hook)?;
        let stop = self.say(chat, say).await?;
        self.answered(chat, stop, asks)
    }

    /// A question to a model of one's own begins; one that goes on with a turn
    /// does so also where the limit of the day was reached in it.
    fn asks(&self, chat: &str, goes_on: bool) -> Result<Option<Turn>, PluginError> {
        if let Some(e) = &self.shared.ears {
            e.begins(chat);
        }
        match &self.own {
            Some(o) if goes_on => Ok(Some(o.goes_on())),
            Some(o) => o.begin(&self.shared.ctx).map(Some),
            None => Ok(None),
        }
    }

    /// Copilot's program ends a turn well also where its model gave no answer,
    /// and says so in its own words: the person is told ours, which say what to
    /// do.
    fn answered(&self, chat: &str, stop: Value, asks: Option<Turn>) -> Result<Value, PluginError> {
        drop(asks);
        let Some(ears) = &self.shared.ears else {
            return Ok(stop);
        };
        let nothing = self.shared.store.see(chat, |c| match &c.aside {
            Some(a) => a.trim().is_empty(),
            None => c.answer().0.trim().is_empty(),
        });
        match ears.trouble(chat, nothing == Some(true)) {
            Some(why) if stop == "end_turn" => Err(fail(why)),
            _ => Ok(stop),
        }
    }

    async fn say(&self, chat: &str, say: &Say) -> Result<Value, PluginError> {
        self.pictures(say)?;
        let fresh = self
            .shared
            .store
            .need(chat, |c| !c.about.instructed && !c.read_only)?;
        let (of, store) = (&self.shared.ctx, &self.shared.store);
        // First whether it goes out at all.
        let to_words = if say.by_hook || say.text.trim_start().starts_with('/') {
            Vec::new()
        } else {
            hooks::sent(of, store, chat, &say.text).await?
        };
        let memory = if say.by_hook || say.text.trim_start().starts_with('/') {
            Vec::new()
        } else {
            crate::memory::told(of, store, chat, say).await
        };
        let mut from_hooks = if fresh {
            hooks::start(of, store, chat).await
        } else {
            Vec::new()
        };
        from_hooks.extend(to_words);
        // Claude lists its own skills a moment after a session began; those are
        // not told to it again.
        if self.vendor == Vendor::Claude {
            for _ in 0..20 {
                let waits = |c: &crate::session::Chat| {
                    c.about.skills_told.is_empty() && c.about.commands.is_empty() && !c.read_only
                };
                if !self.shared.store.need(chat, waits)? {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let roots = self.shared.store.need(chat, |c| {
            (!c.read_only).then(|| {
                let a = &c.about;
                (a.roots(), a.lasting.clone(), a.commands.clone())
            })
        })?;
        let rules = {
            let (ctx, agent) = (self.shared.ctx.clone(), self.shared.agent.clone());
            let (all, workspace, own) = self.shared.store.need(chat, |c| {
                let a = &c.about;
                (a.roots(), a.workspace.clone(), a.rules.clone())
            })?;
            let ready = crate::ready::said(&ctx, &all).await;
            tokio::task::spawn_blocking(move || {
                crate::rules::merged(&ctx, &agent, &all, workspace.as_deref(), Some(&own), &ready)
                    .text()
            })
            .await
            .map_err(|e| fail(e.to_string()))?
        };
        let hint = roots
            .as_ref()
            .and_then(|_| crate::skills::hint(&self.shared.ctx, &say.text));
        // What only answers a question of the app has no tools to read one.
        let (skills, news, lasting) = match roots {
            Some((r, here, commands)) => {
                crate::skills::told(
                    &self.shared.ctx,
                    &self.shared.agent,
                    self.vendor,
                    r,
                    &here,
                    &commands,
                )
                .await
            }
            None => (String::new(), String::new(), Vec::new()),
        };
        let (session, mut blocks) = self
            .shared
            .store
            .with(chat, |c, _| {
                let mut blocks = Vec::new();
                let mut add = |text: String| blocks.push(json!({ "type": "text", "text": text }));
                if let Some(words) = c.bare.take_if(|_| self.vendor != Vendor::Claude) {
                    add(words);
                }
                let before = c.about.rules_told.replace(rules.clone());
                let before = before.unwrap_or_default();
                if before != rules {
                    add(crate::rules::around(&rules, !before.is_empty()));
                }
                if c.about.team && !std::mem::replace(&mut c.about.team_told, true) {
                    add(format!("{RULES} (from the IDE):\n\n{}", crate::swarm::LEADS));
                }
                if c.about.skills_told != skills {
                    // It may have all of them itself.
                    if skills.is_empty() || !news.is_empty() {
                        add(format!("{RULES} (from the IDE):\n\n{}", crate::skills::words(&news)));
                    }
                    c.about.skills_told.clone_from(&skills);
                }
                for text in crate::skills::lasting_words(&mut c.about.lasting_told, &lasting) {
                    add(format!("{RULES} (from the IDE):\n\n{text}"));
                }
                if let Some(hint) = hint {
                    add(format!("{RULES} (from the IDE):\n\n{hint}"));
                }
                for text in memory {
                    add(text);
                }
                for text in from_hooks {
                    add(format!("{RULES} (from a hook of the user):\n\n{text}"));
                }
                if let Some(past) = c.carry.take() {
                    add(format!("{PAST}, for you to go on from:\n\n{past}"));
                }
                if let (false, Some(at)) = (c.about.instructed, &c.about.at) {
                    let lines = if at.from == at.to {
                        format!("line {}", at.from)
                    } else {
                        format!("lines {} to {}", at.from, at.to)
                    };
                    add(format!(
                        "{INSIDE} `{}`, {lines}, and reads the answer there in a small box: answer briefly. The code:\n\n{}",
                        at.path,
                        fenced(&at.quote)
                    ));
                }
                c.about.instructed = true;
                if c.about.told != c.about.also && !self.takes_folders() {
                    let list: Vec<String> = c
                        .about
                        .roots()
                        .iter()
                        .map(|r| format!("- {}", r.display()))
                        .collect();
                    add(format!(
                        "{WHERE}, not only in the first:\n\n{}",
                        list.join("\n")
                    ));
                    c.about.told = c.about.also.clone();
                }
                for p in &say.pieces {
                    blocks.push(piece(p));
                }
                (c.about.session.clone().unwrap_or_default(), blocks)
            })
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
        words_in(&mut blocks, say);
        self.shared.terms.turn(chat);
        let _busy = self.peer.busy();
        let turn = self.peer.client.request(
            "session/prompt",
            json!({ "sessionId": session, "prompt": blocks }),
            TURN_TIMEOUT,
        );
        tokio::pin!(turn);
        let beside = async {
            tokio::join!(self.mind_silence(chat), crate::memory::along(self, chat));
        };
        let r = tokio::select! {
            r = &mut turn => r,
            // It never ends by itself.
            () = beside => turn.await,
        };
        match r {
            Ok(r) => Ok(r.get("stopReason").cloned().unwrap_or(Value::Null)),
            Err(LspError::Server { code, message }) if to_sign_in(code, &message) => {
                Err(self.sign_in(&message))
            }
            Err(e) => Err(rpc("the turn failed", e)),
        }
    }

    /// Gives it a command of its own (`/compact`), with nothing beside it.
    pub(crate) async fn give(&self, chat: &str, words: &str) -> Result<Value, PluginError> {
        let asks = self.asks(chat, false)?;
        let session = self.shared.store.need(chat, |c| c.about.session.clone())?;
        let _busy = self.peer.busy();
        let q = json!({
            "sessionId": session.unwrap_or_default(),
            "prompt": [{ "type": "text", "text": words }],
        });
        lock(&self.shared.compacts).insert(chat.to_owned());
        let done = self
            .peer
            .client
            .request("session/prompt", q, COMMAND_TIMEOUT)
            .await;
        lock(&self.shared.compacts).remove(chat);
        match done {
            Ok(r) => {
                let stop = r.get("stopReason").cloned().unwrap_or(Value::Null);
                self.answered(chat, stop, asks)
            }
            Err(LspError::Server { code, message }) if to_sign_in(code, &message) => {
                Err(self.sign_in(&message))
            }
            Err(e) => Err(rpc("the command failed", e)),
        }
    }

    pub(crate) fn at_hand(&self) -> (&ModuleContext, &Arc<Store>) {
        (&self.shared.ctx, &self.shared.store)
    }

    /// Whether it takes words into the turn that is under way.
    pub(crate) fn steers(&self) -> bool {
        ["/_meta", "/agentCapabilities/_meta"]
            .iter()
            .any(|at| self.info.pointer(&format!("{at}/steering/supported")) == Some(&json!(true)))
    }

    /// Says something while it works: it hears it with its next step. False
    /// where it cannot, or where the turn was over by then.
    pub(crate) async fn steer(&self, chat: &str, say: &Say) -> Result<bool, PluginError> {
        if !self.steers() || !self.holds(chat) {
            return Ok(false);
        }
        self.pictures(say)?;
        let session = self.shared.store.need(chat, |c| c.about.session.clone())?;
        let Some(session) = session else {
            return Ok(false);
        };
        let mut blocks: Vec<Value> = say.pieces.iter().map(piece).collect();
        words_in(&mut blocks, say);
        let _busy = self.peer.busy();
        // A turn of its own would be one that nobody follows here.
        let q = json!({
            "sessionId": session, "prompt": blocks,
            "_meta": { "steering": { "idleBehavior": "promptRequired" } },
        });
        let r = self.peer.client.request(STEER, q, STEER_TIMEOUT).await;
        match r {
            Ok(r) => Ok(r["outcome"] == "injected"),
            Err(LspError::Server { message, .. }) => {
                tracing::info!(error = %message, "an agent did not take words into its turn");
                Ok(false)
            }
            // It may have heard them: they are not said a second time.
            Err(e) => Err(rpc("it is not known whether the agent heard this", e)),
        }
    }

    /// Records a turn as the agent's.
    pub(crate) fn turn_done(&self, chat: &str, stop: &Value, tools: u64) {
        self.shared.record(
            chat,
            "ai.chat.turn",
            json!({ "chat": chat, "stop_reason": stop, "tool_calls": tools }),
        );
    }

    /// Waits for a look at the files that is under way.
    pub(crate) async fn looked(&self, chat: &str) {
        let _one = self.shared.look.lock().await;
        files::look(&self.shared.ctx, &self.shared.store, chat).await;
    }

    /// Cancels the running turn and every question it is waiting on.
    pub(crate) fn cancel(&self, chat: &str) -> Result<(), PluginError> {
        self.shared.stop_awaited(chat);
        let session = self.shared.store.need(chat, |c| c.about.session.clone())?;
        let waiting: Vec<(String, Question)> = {
            let mut q = lock(&self.shared.questions);
            let ids: Vec<String> = q
                .iter()
                .filter(|(_, v)| v.chat == chat)
                .map(|(k, _)| k.clone())
                .collect();
            ids.into_iter()
                .filter_map(|k| q.remove(&k).map(|v| (k, v)))
                .collect()
        };
        for (id, q) in waiting {
            self.shared.store.answered(chat, &id, None, "cancelled");
            let _ = q
                .reply
                .send(Ok(json!({ "outcome": { "outcome": "cancelled" } })));
        }
        let Some(session) = session.filter(|_| self.holds(chat)) else {
            return Ok(());
        };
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
        let picked = q
            .options
            .iter()
            .find(|o| o.get("optionId").and_then(Value::as_str) == Some(option))
            .cloned()
            .unwrap_or(Value::Null);
        let data = json!({
            "chat": q.chat,
            "agent": self.shared.agent,
            "tool_call": q.tool_call.get("toolCallId"),
            "title": q.tool_call.get("title"),
            "option": option,
            "kind": picked["kind"],
            "by": "person",
        });
        self.shared
            .store
            .answered(&q.chat, id, picked["name"].as_str(), "person");
        if matches!(q.reply, Reply::Agent(_)) {
            self.shared
                .grant(&q.chat, &q.tool_call, picked["kind"].as_str());
        }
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
    pub(crate) fn end(&self, chat: &str) {
        let _ = self.cancel(chat);
        self.shared.drop_terminals(Some(chat));
        let mut mine = Vec::new();
        lock(&self.shared.by_session).retain(|id, c| {
            let of = c == chat;
            if of {
                mine.push(id.clone());
            }
            !of
        });
        // Otherwise it holds the programs of the session until it ends itself.
        if !self.can("/sessionCapabilities/close") {
            mine.clear();
        }
        let peer = Arc::clone(&self.peer);
        let (ctx, chat) = (self.shared.ctx.clone(), chat.to_owned());
        tokio::spawn(async move {
            serve::left(&ctx, json!({ "session": chat })).await;
            for id in mine {
                let ask = json!({ "sessionId": id });
                if let Err(e) = peer
                    .client
                    .request("session/close", ask, REQUEST_TIMEOUT)
                    .await
                {
                    tracing::debug!(error = %e, "a session was not closed");
                }
            }
        });
    }

    /// Whether a command that nobody waits for still runs in one of its sessions.
    pub(crate) fn busy_behind(&self, all: &[(u32, u32, String)]) -> bool {
        let Some(top) = self.peer.pid else {
            return false;
        };
        let held: Vec<String> = lock(&self.shared.by_session).keys().cloned().collect();
        held.iter().any(|s| crate::rest::works(all, top, s))
    }

    /// The sessions that nobody used for so long: ours, and the agent's id.
    pub(crate) fn unused(&self, limit: Duration) -> Vec<(String, String)> {
        // One that cannot be opened again stays.
        if !self.can("/sessionCapabilities/close")
            || !(self.can("/sessionCapabilities/resume") || self.can("/loadSession"))
        {
            return Vec::new();
        }
        let held: Vec<(String, String)> = lock(&self.shared.by_session)
            .iter()
            .map(|(s, c)| (c.clone(), s.clone()))
            .collect();
        held.into_iter()
            .filter(|(chat, _)| self.is_unused(chat, limit))
            .collect()
    }

    fn is_unused(&self, chat: &str, limit: Duration) -> bool {
        let quiet = self.shared.store.see(chat, |c| {
            !c.running
                && !c.read_only
                && c.queue.is_empty()
                && c.touched.is_some_and(|t| t.elapsed() >= limit)
        });
        quiet == Some(true) && !self.shared.terms.runs_for(chat)
    }

    /// Closes a session at the agent. It stays with us as it is, and is
    /// opened again with the next words.
    pub(crate) async fn put_to_rest(&self, chat: &str, session: &str, limit: Duration) -> bool {
        // One that is just being opened comes first.
        let Ok(_alone) = self.shared.opening.try_write() else {
            return false;
        };
        if !self.is_unused(chat, limit) {
            return false;
        }
        lock(&self.shared.by_session).remove(session);
        serve::left(&self.shared.ctx, json!({ "session": chat })).await;
        let ask = json!({ "sessionId": session });
        let wait = Duration::from_secs(10);
        if let Err(e) = self.peer.client.request("session/close", ask, wait).await {
            tracing::debug!(error = %e, "a session was not closed");
        }
        true
    }

    /// The process is gone: nobody waits for an answer. The sessions stay.
    pub(crate) fn gone(&self) {
        lock(&self.shared.by_session).clear();
        lock(&self.shared.questions).clear();
        self.shared.drop_terminals(None);
    }
}

/// Choices in the order to make them: another model may offer other efforts.
fn in_order(
    want: &std::collections::BTreeMap<String, Value>,
) -> impl Iterator<Item = (&String, &Value)> {
    let model = |k: &&String| k.as_str() == "model";
    let first = want.iter().filter(move |(k, _)| model(k));
    first.chain(want.iter().filter(move |(k, _)| !model(k)))
}

/// What goes along, as the protocol has it: a file or a folder by its place,
/// for the agent to read, everything else with its text.
fn piece(p: &Piece) -> Value {
    let at = p.at.as_ref().filter(|a| !a.path.is_empty());
    if let Some(a) = at.filter(|_| p.text.is_empty()) {
        let uri = core_lsp::path_to_uri(Path::new(&a.path));
        return json!({ "type": "resource_link", "uri": uri, "name": p.title });
    }
    if at.is_some_and(|a| a.kind == "skill") {
        let text = format!(
            "The person wants you to work by the skill `{}` now. {}",
            p.title, p.text
        );
        return json!({ "type": "text", "text": text });
    }
    let title = match at {
        Some(Spot {
            path,
            from: Some(from),
            to: Some(to),
            ..
        }) => format!("{} (`{path}`, lines {from} to {to})", p.title),
        Some(a) => format!("{} (`{}`)", p.title, a.path),
        None => p.title.clone(),
    };
    json!({ "type": "text", "text": format!("{title}:\n\n{}", fenced(&p.text)) })
}

/// A block of code that no text inside can end.
fn fenced(text: &str) -> String {
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
        .max(2);
    let fence = "`".repeat(longest + 1);
    format!("{fence}\n{}\n{fence}", text.trim_end_matches('\n'))
}

/// The choices in an agent's answer; the older `modes` in the same shape.
fn offered(answer: &Value) -> Option<Vec<Value>> {
    if let Some(o) = answer.get("configOptions").and_then(Value::as_array) {
        return Some(o.clone());
    }
    let modes = answer.get("modes").filter(|m| !m.is_null())?;
    let list: Vec<Value> = modes
        .get("availableModes")?
        .as_array()?
        .iter()
        .map(|m| json!({ "value": m["id"], "name": m["name"], "description": m["description"] }))
        .collect();
    Some(vec![json!({
        "id": "mode",
        "name": "Mode",
        "category": "mode",
        "type": "select",
        "currentValue": modes["currentModeId"],
        "options": list,
        "via": "mode",
    })])
}

/// Marks a choice as made.
pub(crate) fn choose(options: &mut [Value], id: &str, value: &Value) {
    for o in options {
        if o["id"] == id || o["category"] == id {
            o["currentValue"] = value.clone();
        }
    }
}

/// [`choose`], unless the choice does not have this value.
pub(crate) fn choose_known(options: &mut [Value], id: &str, value: &Value) {
    let there = |o: &Value| -> bool {
        o["options"].as_array().is_none_or(|l| {
            l.iter().any(|v| {
                &v["value"] == value
                    || v["options"]
                        .as_array()
                        .is_some_and(|g| g.iter().any(|x| &x["value"] == value))
            })
        })
    };
    for o in options {
        if (o["id"] == id || o["category"] == id) && there(o) {
            o["currentValue"] = value.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_decides_later_is_always_asked_for() {
        let roots = [PathBuf::from("/work/.git-things/shop")];
        let at = |p: &str| decides(&roots, &roots[0].join(p));
        for p in [
            ".git/config",
            ".GIT/hooks/pre-commit",
            "sub/.git/config",
            ".claude/settings.json",
            ".ide/hooks.json",
            ".github/hooks/a.json",
            ".mcp.json",
            ".mvn/jvm.config",
        ] {
            assert!(at(p), "{p}");
        }
        for p in [
            "src/Main.java",
            ".github/workflows/ci.yml",
            ".gitignore",
            "git/config",
        ] {
            assert!(!at(p), "{p}");
        }
    }

    #[test]
    fn code_cannot_leave_its_block() {
        assert_eq!(fenced("a\n"), "```\na\n```");
        assert!(fenced("x\n````\ny").starts_with("`````\n"));
    }

    #[test]
    fn older_modes_are_choices() {
        let o = offered(&json!({"modes":{"currentModeId":"ask","availableModes":[{"id":"ask","name":"Ask"},{"id":"code","name":"Code"}]}})).unwrap();
        assert_eq!(o[0]["currentValue"], "ask");
        assert_eq!(o[0]["options"][1]["value"], "code");
        assert!(offered(&json!({})).is_none());
    }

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
