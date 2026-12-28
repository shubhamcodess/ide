//! What agents start of ours (ADR-0101, ADR-0102): a small program that
//! speaks MCP on its stdin and stdout, or answers a hook, and passes both to
//! the daemon that runs already.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use core_settings::Paths;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

/// Versions of MCP that are spoken; the last is the newest.
const VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
/// How often one hears that a call goes on.
const SIGN_OF_LIFE: Duration = Duration::from_secs(10);
/// How long the daemon may take to be there.
const CONNECT: Duration = Duration::from_secs(10);
const INSTRUCTIONS: &str = "The tools of the IDE that the user works in. Prefer them to shell commands where both would do: \
search_text, find_symbol and symbol answer from an index and the compiler, problems tells errors of a file without a build, \
run_start, run_logs and test_run use the user's own run settings and show them what happens, and connections to clusters, \
databases and Kafka are used by their name, without passwords. Tools that you do not see are found with tool_find and used with tool_use. Some calls wait for the user's yes.";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How this program was started, if as a bridge.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    hook: bool,
    home: Option<PathBuf>,
    session: Option<String>,
    /// A server of others to speak for, and for which agent.
    server: Option<String>,
    agent: Option<String>,
    /// Long lists of tools are told in short.
    short: bool,
}

fn parse(args: impl Iterator<Item = String>) -> Option<Result<Asked, String>> {
    let mut out = Asked::default();
    let mut what = None;
    let mut args = args;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--home" => out.home = args.next().map(Into::into),
            "--session" if what.is_some() => out.session = args.next(),
            "--server" if what.is_some() => out.server = args.next(),
            "--short" if what.is_some() => out.short = true,
            "--agent" if what.is_some() => out.agent = args.next(),
            "mcp" | "hook" if what.is_none() => what = Some(a),
            _ if what.is_none() => return None,
            other => return Some(Err(format!("unknown argument `{other}`"))),
        }
    }
    out.hook = what? == "hook";
    Some(Ok(out))
}

/// Does what an agent wants of us; none when nobody asks.
pub(crate) fn asked() -> Option<ExitCode> {
    let done = parse(std::env::args().skip(1))?.and_then(|a| {
        let paths = match &a.home {
            Some(h) => Paths::under(h.clone()),
            None => Paths::resolve().map_err(|e| e.to_string())?,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let line = Arc::new(Line::new(paths.run.join("api.json")));
        runtime.block_on(async {
            if a.hook {
                hook(&line, a.session).await
            } else {
                mcp(line, a).await
            }
        })
    });
    Some(match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    })
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// An open connection to the daemon.
struct Open {
    send: mpsc::UnboundedSender<Message>,
    waiting: Waiting,
}

/// The way to the daemon: opened when first needed, and again when the daemon
/// was started anew.
struct Line {
    file: PathBuf,
    open: tokio::sync::Mutex<Option<Arc<Open>>>,
    next: AtomicU64,
}

impl Line {
    fn new(file: PathBuf) -> Self {
        Self {
            file,
            open: tokio::sync::Mutex::new(None),
            next: AtomicU64::new(1),
        }
    }

    async fn connect(&self) -> Result<Arc<Open>, String> {
        let gone = || "the IDE does not run".to_owned();
        let text = tokio::fs::read(&self.file).await.map_err(|_| gone())?;
        let at: Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
        let url = at["url"].as_str().ok_or_else(gone)?;
        let (ws, _) = tokio::time::timeout(CONNECT, tokio_tungstenite::connect_async(url))
            .await
            .map_err(|_| gone())?
            .map_err(|_| gone())?;
        let (mut out, mut back) = ws.split();
        let (send, mut to_send) = mpsc::unbounded_channel::<Message>();
        let waiting: Waiting = Arc::default();
        tokio::spawn(async move {
            while let Some(m) = to_send.recv().await {
                if out.send(m).await.is_err() {
                    break;
                }
            }
        });
        let answers = Arc::clone(&waiting);
        tokio::spawn(async move {
            while let Some(Ok(m)) = back.next().await {
                let Ok(text) = m.to_text() else { continue };
                let Ok(mut v) = serde_json::from_str::<Value>(text) else {
                    continue;
                };
                let Some(id) = v["id"].as_u64() else { continue };
                if let Some(reply) = lock(&answers).remove(&id) {
                    let r = match v["error"]["message"].as_str() {
                        Some(e) => Err(e.to_owned()),
                        None => Ok(v["result"].take()),
                    };
                    let _ = reply.send(r);
                }
            }
            // Those that still wait hear that it is gone.
            lock(&answers).clear();
        });
        let open = Arc::new(Open { send, waiting });
        self.ask(
            &open,
            "session.authenticate",
            json!({ "token": at["token"] }),
        )
        .await?;
        Ok(open)
    }

    async fn ask(&self, open: &Open, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        lock(&open.waiting).insert(id, reply);
        let m = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let gone = "the connection to the IDE was lost";
        open.send
            .send(Message::text(m.to_string()))
            .map_err(|_| gone.to_owned())?;
        answer.await.map_err(|_| gone.to_owned())?
    }

    /// Runs a command of the IDE.
    async fn invoke(&self, command: &str, params: Value) -> Result<Value, String> {
        let open = {
            let mut slot = self.open.lock().await;
            match slot.as_ref().filter(|o| !o.send.is_closed()) {
                Some(o) => Arc::clone(o),
                None => {
                    let o = self.connect().await?;
                    *slot = Some(Arc::clone(&o));
                    o
                }
            }
        };
        let ask = json!({ "command": command, "params": params });
        self.ask(&open, "plugin.invoke", ask).await
    }
}

// ------------------------------------------------------------------------ MCP

/// Writes one message a line.
type Out = mpsc::UnboundedSender<Value>;

async fn mcp(line: Arc<Line>, a: Asked) -> Result<(), String> {
    let folder = std::env::current_dir().ok();
    let mut who = json!({ "session": a.session, "folder": folder });
    let (theirs, short) = (a.server.is_some(), a.short);
    if theirs {
        who["server"] = json!(a.server);
        who["agent"] = json!(a.agent);
    }
    let (out, mut to_write) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(v) = to_write.recv().await {
            let mut text = v.to_string();
            text.push('\n');
            if stdout.write_all(text.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    let mut works: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    let told_to_end = asked_to_end();
    tokio::pin!(told_to_end);
    let mut killed = false;
    loop {
        // Some agents close the line, others end the process.
        let next = tokio::select! {
            l = lines.next_line() => l.map_err(|e| e.to_string())?,
            () = &mut told_to_end => {
                killed = true;
                None
            }
        };
        let Some(text) = next else { break };
        if text.trim().is_empty() {
            continue;
        }
        let Ok(m) = serde_json::from_str::<Value>(&text) else {
            let _ = out.send(refuse(&Value::Null, -32700, "this is not JSON"));
            continue;
        };
        works.retain(|_, w| !w.is_finished());
        let method = m["method"].as_str().unwrap_or_default().to_owned();
        if m.get("id").is_none() {
            if method == "notifications/cancelled"
                && let Some(w) = works.remove(&m["params"]["requestId"].to_string())
            {
                w.abort();
            }
            continue;
        }
        if method.is_empty() {
            continue; // An answer; nothing was asked.
        }
        let id = m["id"].to_string();
        let (line, who, out) = (Arc::clone(&line), who.clone(), out.clone());
        works.insert(
            id,
            tokio::spawn(async move {
                if theirs {
                    if short && method == "tools/call" && m["params"]["name"] == HELP {
                        help(&line, who, &m, &out).await;
                    } else {
                        pass(&line, who, m, &method, &out, short).await;
                    }
                } else {
                    answer(line, who, m, method, out).await;
                }
            }),
        );
    }
    // The agent closed the line: nobody reads any more.
    for w in works.into_values() {
        w.abort();
    }
    drop(out);
    if theirs {
        let gone = line.invoke("mcp.left", who);
        let _ = tokio::time::timeout(Duration::from_secs(2), gone).await;
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
    if killed {
        // Something may still wait for a line to read.
        std::process::exit(0);
    }
    Ok(())
}

/// Ends when somebody wants this process to end.
async fn asked_to_end() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let (Ok(mut term), Ok(mut hang)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
        ) {
            tokio::select! {
                _ = term.recv() => {}
                _ = hang.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Says from time to time that a call goes on, until it is done.
async fn alive<T>(work: impl Future<Output = T>, token: &Value, out: &Out) -> T {
    tokio::pin!(work);
    let mut n = 0_u64;
    loop {
        tokio::select! {
            r = &mut work => return r,
            () = tokio::time::sleep(SIGN_OF_LIFE) => {
                n += 1;
                if !token.is_null() {
                    let _ = out.send(json!({
                        "jsonrpc": "2.0", "method": "notifications/progress",
                        "params": { "progressToken": token, "progress": n, "message": "working, or waiting for the user" },
                    }));
                }
            }
        }
    }
}

/// Passes a message for a server of others on, and its answer back.
async fn pass(line: &Line, mut ask: Value, m: Value, method: &str, out: &Out, short: bool) {
    let id = &m["id"];
    if method == "ping" {
        let _ = out.send(json!({ "jsonrpc": "2.0", "id": id, "result": {} }));
        return;
    }
    let mut params = m["params"].clone();
    let token = params["_meta"]["progressToken"].clone();
    // What the agent tells us is not for them.
    if let Some(p) = params.as_object_mut() {
        p.remove("_meta");
    }
    ask["method"] = json!(method);
    ask["params"] = params;
    let r = alive(line.invoke("mcp.forward", ask), &token, out).await;
    let _ = out.send(match r {
        Ok(mut v) if v["error"].is_object() => {
            json!({ "jsonrpc": "2.0", "id": id, "error": v["error"].take() })
        }
        Ok(mut v) => {
            let mut result = v["result"].take();
            if method == "initialize" {
                let asked = m["params"]["protocolVersion"].as_str();
                result["protocolVersion"] = json!(version(asked.unwrap_or_default()));
            }
            if short && method == "tools/list" {
                in_short(&mut result);
            }
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        }
        Err(e) => refuse(id, -32603, &e),
    });
}

/// Our own tool in a server of others, whose tools are told in short.
const HELP: &str = "tool_help";
/// A list below this many bytes is told as it is.
const LONG: usize = 8_000;
/// How much of what a tool says about itself is told at once.
const FIRST_WORDS: usize = 120;

/// Makes a long list short: every tool keeps its name, so that rules and
/// questions still go by it, its first words and the shape of its arguments.
fn in_short(result: &mut Value) {
    if result.to_string().len() < LONG {
        return;
    }
    let Some(tools) = result["tools"].as_array_mut() else {
        return;
    };
    if tools.iter().any(|t| t["name"] == HELP) {
        return;
    }
    for t in tools.iter_mut() {
        if let Some(about) = t["description"].as_str() {
            let first = about.trim().lines().next().unwrap_or_default();
            let mut words: String = first.chars().take(FIRST_WORDS).collect();
            if words.len() < about.trim().len() {
                words.push('…');
            }
            t["description"] = json!(words);
        }
        if let Some(t) = t.as_object_mut() {
            t.remove("outputSchema");
            if let Some(s) = t.get_mut("inputSchema") {
                shape(s);
            }
        }
    }
    tools.push(json!({
        "name": HELP,
        "description": "The tools of this server are told in short. This gives all of what one says about itself and its arguments; ask before you use one that is not clear.",
        "inputSchema": { "type": "object", "required": ["name"], "properties": { "name": { "type": "string" } } },
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false },
    }));
}

/// Takes the words out of a schema and leaves its shape.
fn shape(s: &mut Value) {
    match s {
        Value::Object(m) => {
            for k in ["description", "title", "examples", "$comment"] {
                if m.get(k).is_some_and(|v| v.is_string() || v.is_array()) {
                    m.remove(k);
                }
            }
            for (k, v) in m.iter_mut() {
                match k.as_str() {
                    // Here the keys are names of arguments.
                    "properties" | "$defs" | "definitions" | "patternProperties" => {
                        for v in v.as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
                            shape(v);
                        }
                    }
                    "enum" | "const" | "default" | "required" => {}
                    _ => shape(v),
                }
            }
        }
        Value::Array(l) => l.iter_mut().for_each(shape),
        _ => {}
    }
}

/// Answers `tool_help` with the tool as its server tells it.
async fn help(line: &Line, mut ask: Value, m: &Value, out: &Out) {
    let name = &m["params"]["arguments"]["name"];
    ask["method"] = json!("tools/list");
    let mut text = "This server has no such tool.".to_owned();
    let mut cursor = Value::Null;
    // Long lists come in pages.
    for _ in 0..20 {
        ask["params"] = if cursor.is_null() {
            json!({})
        } else {
            json!({ "cursor": cursor })
        };
        let r = match alive(line.invoke("mcp.forward", ask.clone()), &Value::Null, out).await {
            Ok(r) => r,
            Err(e) => {
                text = e;
                break;
            }
        };
        let tools = r["result"]["tools"].as_array();
        if let Some(t) = tools.into_iter().flatten().find(|t| t["name"] == *name) {
            text = t.to_string();
            break;
        }
        cursor = r["result"]["nextCursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    let _ = out.send(json!({
        "jsonrpc": "2.0", "id": m["id"],
        "result": { "content": [{ "type": "text", "text": text }], "isError": false },
    }));
}

fn refuse(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The version to speak with a client that asks for one.
fn version(asked: &str) -> &'static str {
    let same = VERSIONS.iter().find(|v| **v == asked);
    same.or(VERSIONS.last()).copied().unwrap_or_default()
}

async fn answer(line: Arc<Line>, who: Value, m: Value, method: String, out: Out) {
    let (id, params) = (&m["id"], &m["params"]);
    let r = match method.as_str() {
        "initialize" => Ok(json!({
            "protocolVersion": version(params["protocolVersion"].as_str().unwrap_or_default()),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "workbench", "title": core_product::DISPLAY_NAME, "version": core_product::VERSION },
            "instructions": INSTRUCTIONS,
        })),
        "ping" => Ok(json!({})),
        "tools/list" => line.invoke("ai.tools.list", who).await,
        "tools/call" => call(&line, who, params, &out).await,
        _ => {
            let _ = out.send(refuse(id, -32601, &format!("`{method}` is not offered")));
            return;
        }
    };
    let _ = out.send(match r {
        Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }),
        Err(e) => refuse(id, -32603, &e),
    });
}

async fn call(line: &Line, mut who: Value, params: &Value, out: &Out) -> Result<Value, String> {
    let told = |text: &str, failed: bool| json!({ "content": [{ "type": "text", "text": text }], "isError": failed });
    who["name"] = params["name"].clone();
    who["arguments"] = params["arguments"].clone();
    // Claude Code says which step of its session this is.
    who["step"] = params["_meta"]["claudecode/toolUseId"].clone();
    let work = line.invoke("ai.tools.call", who);
    let r = alive(work, &params["_meta"]["progressToken"], out).await;
    Ok(match r {
        Ok(v) => told(v["text"].as_str().unwrap_or_default(), v["failed"] == true),
        Err(e) => told(&e, true),
    })
}

// ----------------------------------------------------------------------- hook

/// Which agent asks: each has its own words for the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Maker {
    Claude,
    Copilot,
}

/// What an agent is about to do, in our words; none for what we ask
/// ourselves.
fn deed(told: &Value) -> Option<(Maker, Value)> {
    let maker = if told["toolName"].is_string() {
        Maker::Copilot
    } else {
        Maker::Claude
    };
    let (tool, input) = match maker {
        Maker::Claude => (&told["tool_name"], &told["tool_input"]),
        Maker::Copilot => (&told["toolName"], &told["toolArgs"]),
    };
    let tool = tool.as_str().unwrap_or_default();
    if tool.starts_with("mcp__workbench__") || tool.starts_with("workbench-") {
        return None;
    }
    // Copilot has them as a text, or as they are.
    let read = input.as_str().and_then(|t| serde_json::from_str(t).ok());
    let input: &Value = read.as_ref().unwrap_or(input);
    let files: Vec<&str> = ["file_path", "notebook_path", "path"]
        .iter()
        .filter_map(|k| input[*k].as_str())
        .collect();
    // A search of its own, when it looks at Java or Kotlin, too.
    let kinds = ["glob", "type", "include"].map(|k| input[k].as_str().unwrap_or_default());
    let code = kinds
        .iter()
        .all(|k| k.is_empty() || ["java", "kt", "kotlin"].iter().any(|c| k.contains(c)));
    let searches = matches!(tool, "Grep" | "grep" | "rg") && code;
    let pattern = input["pattern"].as_str().filter(|_| searches);
    let ask = json!({
        "pattern": pattern, "session": told["sessionId"], "command": input["command"].as_str(),
        "files": files, "tool": tool,
    });
    Some((maker, ask))
}

/// The answer in the words of the agent.
fn verdict(maker: Maker, says: &str, why: &str) -> Value {
    let word = if says == "refuse" { "deny" } else { says };
    let why = if says == "refuse" { why } else { "" };
    let mut v = if says.is_empty() {
        json!({})
    } else {
        json!({ "permissionDecision": word, "permissionDecisionReason": why })
    };
    if maker == Maker::Claude {
        v["hookEventName"] = json!("PreToolUse");
        return json!({ "hookSpecificOutput": v });
    }
    v
}

/// Has the agent run another command; all else of the step stays as it was.
fn change(maker: Maker, told: &Value, command: &str, v: &mut Value) {
    let input = match maker {
        Maker::Claude => &told["tool_input"],
        Maker::Copilot => &told["toolArgs"],
    };
    let read = input.as_str().and_then(|t| serde_json::from_str(t).ok());
    let mut input: Value = read.unwrap_or_else(|| input.clone());
    input["command"] = json!(command);
    match maker {
        Maker::Claude => v["hookSpecificOutput"]["updatedInput"] = input,
        Maker::Copilot => v["modifiedArgs"] = input,
    }
}

/// Answers an agent before it does something.
async fn hook(line: &Line, session: Option<String>) -> Result<(), String> {
    let mut text = String::new();
    tokio::io::stdin()
        .read_to_string(&mut text)
        .await
        .map_err(|e| e.to_string())?;
    let told: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let Some((maker, mut ask)) = deed(&told) else {
        return Ok(());
    };
    if let Some(s) = session {
        ask["session"] = json!(s);
    }
    let mut instead = None;
    let (says, why) = match line.invoke("ai.hook", ask).await {
        Ok(v) => {
            instead = v["command"].as_str().map(str::to_owned);
            let says = v["says"].as_str().unwrap_or_default().to_owned();
            if says.is_empty() && instead.is_none() {
                return Ok(());
            }
            (says, v["why"].as_str().unwrap_or_default().to_owned())
        }
        // The rules cannot be asked: then the person is.
        Err(e) => ("ask".to_owned(), e),
    };
    let mut v = verdict(maker, &says, &why);
    if let Some(command) = instead {
        change(maker, &told, &command, &mut v);
    }
    let mut out = tokio::io::stdout();
    out.write_all(v.to_string().as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    out.flush().await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_a_bridge_when_asked() {
        let p = |s: &str| parse(s.split_whitespace().map(str::to_owned));
        assert!(p("").is_none());
        assert!(p("--home /a").is_none());
        assert!(p("--port 1 mcp").is_none());
        let a = p("--home /a mcp --session chat-1").unwrap().unwrap();
        assert_eq!(a.home, Some("/a".into()));
        assert_eq!(a.session.as_deref(), Some("chat-1"));
        assert!(!a.hook);
        assert!(p("hook --session x").unwrap().unwrap().hook);
        assert!(p("mcp --what").unwrap().is_err());
    }

    #[test]
    fn long_lists_are_told_in_short() {
        let long = "What it does.\n".repeat(800);
        let mut r = json!({ "tools": [{ "name": "find", "description": long, "inputSchema": {
            "type": "object", "description": "all", "required": ["description"],
            "properties": { "description": { "type": "string", "description": "words", "enum": ["a"] } },
        } }] });
        in_short(&mut r);
        assert_eq!(r["tools"][0]["description"], "What it does.…");
        assert_eq!(
            r["tools"][0]["inputSchema"],
            json!({ "type": "object", "required": ["description"],
                "properties": { "description": { "type": "string", "enum": ["a"] } } })
        );
        assert_eq!(r["tools"][1]["name"], HELP);
        let mut few = json!({ "tools": [{ "name": "a", "description": "b" }] });
        in_short(&mut few);
        assert_eq!(few["tools"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn known_versions_are_kept() {
        assert_eq!(version("2025-03-26"), "2025-03-26");
        assert_eq!(version("2099-01-01"), "2025-11-25");
    }

    #[test]
    fn our_own_tools_are_not_asked_twice() {
        assert!(deed(&json!({ "tool_name": "mcp__workbench__runs" })).is_none());
        assert!(deed(&json!({ "toolName": "workbench-runs" })).is_none());
        let told = json!({ "tool_name": "Bash", "tool_input": { "command": "ls" } });
        let (maker, d) = deed(&told).unwrap();
        assert_eq!(maker, Maker::Claude);
        assert_eq!(d["command"], "ls");
        assert_eq!(d["tool"], "Bash");
        for (kind, want) in [("*.kt", json!("Order")), ("*.yml", Value::Null)] {
            let input = json!({ "pattern": "Order", "glob": kind });
            let (_, d) = deed(&json!({ "tool_name": "Grep", "tool_input": input })).unwrap();
            assert_eq!(d["pattern"], want);
        }
    }

    #[test]
    fn each_agent_is_answered_in_its_words() {
        for args in [json!({ "path": "/a/b" }), json!("{\"path\":\"/a/b\"}")] {
            let told = json!({ "sessionId": "s", "toolName": "edit", "toolArgs": args });
            let (maker, d) = deed(&told).unwrap();
            assert_eq!(maker, Maker::Copilot);
            assert_eq!(d["files"], json!(["/a/b"]));
            assert_eq!(d["session"], "s");
        }
        assert_eq!(
            verdict(Maker::Copilot, "refuse", "no"),
            json!({ "permissionDecision": "deny", "permissionDecisionReason": "no" })
        );
        let told = json!({ "tool_input": { "command": "a", "timeout": 5 } });
        let mut v = verdict(Maker::Claude, "", "");
        change(Maker::Claude, &told, "b", &mut v);
        assert_eq!(
            v,
            json!({ "hookSpecificOutput": {
                "hookEventName": "PreToolUse", "updatedInput": { "command": "b", "timeout": 5 },
            } })
        );
        let mut v = verdict(Maker::Copilot, "", "");
        change(
            Maker::Copilot,
            &json!({ "toolArgs": "{\"command\":\"a\"}" }),
            "b",
            &mut v,
        );
        assert_eq!(v, json!({ "modifiedArgs": { "command": "b" } }));
        let v = verdict(Maker::Claude, "allow", "x");
        assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "allow");
        assert_eq!(v["hookSpecificOutput"]["permissionDecisionReason"], "");
    }
}
