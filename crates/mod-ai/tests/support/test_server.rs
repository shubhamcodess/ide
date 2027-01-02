//! A stand-in for the Copilot language server (`lsp` mode, Content-Length
//! framing) and for an ACP agent (`acp` mode, one JSON message per line),
//! for tests. It follows the documented protocols closely enough to check
//! the client's side of each exchange. Every message it receives is appended
//! to the file named by `AI_TEST_LOG`, one JSON per line.
//!
//! Lsp mode: `signIn` answers with a user code and a finish command, and
//! sends `window/showDocument` when that command runs; inline completions
//! answer "<line>:<character>" after `AI_TEST_DELAY_MS` (default 0), unless
//! the document text contains `SLOW`, which waits 5 s.
//!
//! Acp mode: `session/prompt` streams a thought, asks permission to write
//! `out.txt` when the prompt contains `write`, writes it through
//! `fs/write_text_file` if allowed, reads `in.txt` when the prompt contains
//! `read`, then streams the reply "echo: <prompt text>" and ends the turn.
//! A prompt containing `edit <file>` changes `old` to `new` in that file with
//! a tool of its own and tells the difference; `slow` pauses for a moment.
//! With the argument `resume` it takes several folders, tells what is used of
//! a plan, goes on with sessions it never saw, and names a place to begin
//! again before each prompt that does not contain `first`.
//! A prompt containing `wait` keeps the turn open until `session/cancel`.
//!
//! With `COPILOT_PROVIDERS_CONFIG` it is Copilot with a model of one's own: it
//! reads the file once, offers the models in it beside `auto`, and asks the one
//! that is chosen in the way the file says. `show env` answers with all that a
//! command of the agent could see.

#![allow(clippy::print_stdout, clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

fn log(msg: &Value) {
    if let Ok(path) = std::env::var("AI_TEST_LOG") {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(f, "{msg}").unwrap();
    }
}

type Out = Arc<Mutex<Box<dyn Write + Send>>>;

fn send_lsp(out: &Out, msg: &Value) {
    let body = msg.to_string();
    let mut o = out.lock().unwrap();
    write!(o, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    o.flush().unwrap();
}

fn send_line(out: &Out, msg: &Value) {
    let mut o = out.lock().unwrap();
    writeln!(o, "{msg}").unwrap();
    o.flush().unwrap();
}

fn read_lsp(r: &mut impl BufRead) -> Option<Value> {
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse().ok()?;
        }
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn lsp() {
    let out: Out = Arc::new(Mutex::new(Box::new(std::io::stdout())));
    let mut input = BufReader::new(std::io::stdin());
    let delay = std::env::var("AI_TEST_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0u64);
    let docs: Arc<Mutex<std::collections::HashMap<String, String>>> = Arc::default();
    let mut next_server_id = 1000;
    while let Some(msg) = read_lsp(&mut input) {
        log(&msg);
        let id = msg.get("id").cloned();
        let method = msg
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let reply = |result: Value| json!({"jsonrpc":"2.0","id":id,"result":result});
        match method.as_str() {
            "initialize" => send_lsp(
                &out,
                &reply(
                    json!({"capabilities":{"inlineCompletionProvider":{}, "textDocumentSync": 2}}),
                ),
            ),
            "initialized" => send_lsp(
                &out,
                &json!({"jsonrpc":"2.0","method":"didChangeStatus","params":{"message":"","kind":"Normal"}}),
            ),
            "signIn" => send_lsp(
                &out,
                &reply(json!({
                    "userCode": "ABCD-1234",
                    "command": {"command":"github.copilot.finishDeviceFlow","arguments":[],"title":"Sign in"},
                })),
            ),
            "workspace/executeCommand" => {
                if msg["params"]["command"] == "github.copilot.finishDeviceFlow" {
                    next_server_id += 1;
                    send_lsp(
                        &out,
                        &json!({"jsonrpc":"2.0","id":next_server_id,"method":"window/showDocument","params":{"uri":"https://github.com/login/device","external":true}}),
                    );
                    send_lsp(&out, &reply(json!({"status":"OK","user":"octocat"})));
                } else {
                    send_lsp(&out, &reply(Value::Null));
                }
            }
            "signOut" => send_lsp(&out, &reply(json!({"status":"NotSignedIn"}))),
            "textDocument/didOpen" => {
                let d = &msg["params"]["textDocument"];
                docs.lock().unwrap().insert(
                    d["uri"].as_str().unwrap().to_owned(),
                    d["text"].as_str().unwrap().to_owned(),
                );
            }
            "textDocument/didChange" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                let text = msg["params"]["contentChanges"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                docs.lock().unwrap().insert(uri, text);
            }
            "textDocument/inlineCompletion" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
                let slow = docs
                    .lock()
                    .unwrap()
                    .get(&uri)
                    .is_some_and(|t| t.contains("SLOW"));
                let pos = msg["params"]["position"].clone();
                let out = Arc::clone(&out);
                let wait = if slow { 5_000 } else { delay };
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(wait));
                    let text = format!("{}:{}", pos["line"], pos["character"]);
                    send_lsp(
                        &out,
                        &json!({"jsonrpc":"2.0","id":id,"result":{"items":[{
                            "insertText": text,
                            "range": {"start": pos, "end": pos},
                            "command": {"command":"github.copilot.didAcceptCompletionItem","arguments":["x"]},
                        }]}}),
                    );
                });
            }
            "account.getQuota" => send_lsp(
                &out,
                &reply(json!({"quotaSnapshots":{"premium_interactions":
                {"entitlementRequests":300,"usedRequests":30,"remainingPercentage":90}}})),
            ),
            "shutdown" => send_lsp(&out, &reply(Value::Null)),
            "exit" => return,
            _ => {}
        }
    }
}

fn model(now: &str) -> Value {
    json!([{"id":"the-model","name":"Model","category":"model","type":"select","currentValue":now,
        "options":[{"value":"small","name":"Small","description":"Fastest for quick answers"},{"value":"big","name":"Big"}]}])
}

/// The providers of one's own, read as the program starts.
struct Mine {
    file: Value,
    /// By session.
    model: Mutex<std::collections::HashMap<String, String>>,
}

impl Mine {
    fn read() -> Option<Self> {
        let at = std::env::var("COPILOT_PROVIDERS_CONFIG").ok()?;
        let file: Value = serde_json::from_slice(&std::fs::read(&at).ok()?).ok()?;
        log(&json!({ "own": file, "args": std::env::args().collect::<Vec<_>>(), "at": at }));
        Some(Self {
            file,
            model: Mutex::default(),
        })
    }

    fn options(&self, session: &str, to: Option<&str>) -> Value {
        let args: Vec<String> = std::env::args().collect();
        let first = args.iter().position(|a| a == "--model").unwrap() + 1;
        let mut all = self.model.lock().unwrap();
        let now = all
            .entry(session.to_owned())
            .or_insert_with(|| args[first].clone());
        if let Some(to) = to {
            to.clone_into(now);
        }
        let mut list = vec![json!({ "value": "auto", "name": "Auto" })];
        for m in self.file["models"].as_array().unwrap() {
            let id = format!(
                "{}/{}",
                m["provider"].as_str().unwrap(),
                m["id"].as_str().unwrap()
            );
            list.push(json!({ "value": id, "name": m["name"] }));
        }
        json!([{ "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": now, "options": list }])
    }

    /// What it says, in pieces as the real one sends them.
    fn ask(&self, session: &str, text: &str) -> Vec<String> {
        let now = self.model.lock().unwrap()[session].clone();
        let m = self.file["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| {
                now == format!(
                    "{}/{}",
                    m["provider"].as_str().unwrap(),
                    m["id"].as_str().unwrap()
                )
            })
            .unwrap();
        let p = &self.file["providers"][0];
        let (kind, word) = (p["type"].as_str().unwrap(), p["apiKey"].as_str().unwrap());
        let (path, header) = match (kind, p["wireApi"].as_str()) {
            ("anthropic", _) => ("/v1/messages", format!("x-api-key: {word}")),
            (_, Some("responses")) => ("/responses", format!("Authorization: Bearer {word}")),
            _ => ("/chat/completions", format!("Authorization: Bearer {word}")),
        };
        let base = p["baseUrl"].as_str().unwrap();
        let (place, way) = base
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap_or((base.strip_prefix("http://").unwrap(), ""));
        let way = if way.is_empty() {
            path.to_owned()
        } else {
            format!("/{way}{path}")
        };
        let body = json!({
            "model": m["wireModel"], "stream": true, "messages": [{ "role": "user", "content": text }],
            "tools": [{ "type": "function", "function": { "name": "shell", "parameters": {} } }],
        })
        .to_string();
        let mut s = std::net::TcpStream::connect(place).unwrap();
        write!(
            s,
            "POST {way} HTTP/1.1\r\nHost: {place}\r\n{header}\r\nX-Client-Session-Id: secret-session\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut all = Vec::new();
        let _ = std::io::Read::read_to_end(&mut s, &mut all);
        let all = String::from_utf8_lossy(&all).into_owned();
        let (head, rest) = all.split_once("\r\n\r\n").unwrap_or((&all, ""));
        let status = head.split(' ').nth(1).unwrap_or("0");
        if status != "200" {
            let said: Value = serde_json::from_str(rest).unwrap_or(Value::Null);
            return vec![
                "Info: Request failed due to a transient API error. Retrying...".to_owned(),
                format!(
                    "Error: {status} {}",
                    said["error"]["message"].as_str().unwrap_or("nothing")
                ),
            ];
        }
        // What came, piece by piece; `whole` tells that the end was there.
        let mut out = String::new();
        for l in rest.lines().filter_map(|l| l.strip_prefix("data: ")) {
            if let Ok(v) = serde_json::from_str::<Value>(l) {
                let t = v["choices"][0]["delta"]["content"]
                    .as_str()
                    .or_else(|| v["delta"]["text"].as_str())
                    .or_else(|| v["delta"].as_str());
                out.push_str(t.unwrap_or_default());
            }
        }
        if rest.ends_with("0\r\n\r\n") {
            vec![out]
        } else {
            vec![out, "Error: the answer broke off".to_owned()]
        }
    }
}

fn acp() {
    let mine = Arc::new(Mine::read());
    let out: Out = Arc::new(Mutex::new(Box::new(std::io::stdout())));
    // Answers to our own requests (permission, fs) arrive on stdin too.
    let pending: Arc<Mutex<std::collections::HashMap<i64, mpsc::Sender<Value>>>> = Arc::default();
    let cancelled: Arc<Mutex<std::collections::HashSet<String>>> = Arc::default();
    let next = Arc::new(Mutex::new(500_i64));
    let stdin = BufReader::new(std::io::stdin());
    let mut sessions = 0;
    for line in stdin.lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = serde_json::from_str(&line).unwrap();
        log(&msg);
        if msg.get("method").is_none() {
            if let Some(id) = msg.get("id").and_then(Value::as_i64)
                && let Some(tx) = pending.lock().unwrap().remove(&id)
            {
                let _ = tx.send(msg);
            }
            continue;
        }
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap().to_owned();
        let reply = |result: Value| json!({"jsonrpc":"2.0","id":id,"result":result});
        match method.as_str() {
            "initialize" => send_line(
                &out,
                &reply(json!({
                    "protocolVersion": 1,
                    "_meta": { "steering": { "supported": std::env::args().any(|a| a == "steers") } },
                    "agentCapabilities": {
                        "loadSession": false,
                        "quota": std::env::args().any(|a| a == "resume").then(|| json!({})),
                        "sessionCapabilities": if std::env::args().any(|a| a == "resume") {
                            json!({"resume": {}, "additionalDirectories": {}, "close": {}, "fork": {}})
                        } else {
                            json!({})
                        },
                    },
                    "authMethods": [{"id":"test-login","name":"Test login"}],
                })),
            ),
            "authenticate" => send_line(&out, &reply(json!({}))),
            "session/new" => {
                sessions += 1;
                // Told before the client can know the session.
                send_line(
                    &out,
                    &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":format!("sess-{sessions}"),"update":{
                        "sessionUpdate":"available_commands_update","availableCommands":[{"name":"plan","description":"Plan first"},{"name":"compact"},{"name":"context"}]}}}),
                );
                send_line(
                    &out,
                    &reply(json!({
                        "sessionId": format!("sess-{sessions}"),
                        "configOptions": mine.as_ref().as_ref().map_or_else(|| model("small"), |m| m.options(&format!("sess-{sessions}"), None)),
                    })),
                );
            }
            "quota/status" => send_line(
                &out,
                &reply(json!({"pools":[{"poolId":"plan","label":"Plan","meters":[
                {"meterId":"five_hour","label":"5-hour limit","usedPercent":40}]}]})),
            ),
            "session/close" => send_line(&out, &reply(json!({}))),
            "session/fork" => {
                sessions += 1;
                send_line(
                    &out,
                    &reply(
                        json!({"sessionId": format!("sess-{sessions}"), "configOptions": model("small")}),
                    ),
                );
            }
            "session/resume" => {
                let of = msg["params"]["sessionId"].as_str().unwrap();
                let options = mine
                    .as_ref()
                    .as_ref()
                    .map_or_else(|| model("small"), |m| m.options(of, None));
                send_line(&out, &reply(json!({ "configOptions": options })));
            }
            "session/set_config_option" => {
                let to = msg["params"]["value"].as_str().unwrap();
                let of = msg["params"]["sessionId"].as_str().unwrap();
                let options = mine
                    .as_ref()
                    .as_ref()
                    .map_or_else(|| model(to), |m| m.options(of, Some(to)));
                send_line(&out, &reply(json!({ "configOptions": options })));
            }
            "session/cancel" => {
                cancelled
                    .lock()
                    .unwrap()
                    .insert(msg["params"]["sessionId"].as_str().unwrap().to_owned());
            }
            "_session/steering" => {
                assert_eq!(
                    msg["params"]["_meta"]["steering"]["idleBehavior"],
                    "promptRequired"
                );
                send_line(&out, &reply(json!({ "outcome": "injected" })));
            }
            "session/prompt" => {
                let out = Arc::clone(&out);
                let pending = Arc::clone(&pending);
                let cancelled = Arc::clone(&cancelled);
                let next = Arc::clone(&next);
                let mine = Arc::clone(&mine);
                std::thread::spawn(move || {
                    let session = msg["params"]["sessionId"].as_str().unwrap().to_owned();
                    let mut blocks = msg["params"]["prompt"].as_array().unwrap().clone();
                    // What goes along of attached logs is not what is said.
                    blocks.retain(|b| {
                        let t = b["text"].as_str().unwrap_or_default();
                        !t.contains("Logs of running applications attached")
                    });
                    let mut text = blocks.last().unwrap()["text"].as_str().unwrap().to_owned();
                    // Told how to suggest in a block before the question.
                    let first = blocks[0]["text"].as_str().unwrap_or_default();
                    if first.contains("The place of the cursor is marked") && blocks.len() > 1 {
                        text = format!("{first}\n{text}");
                    }
                    // Asked for a name, it does nothing of what is in the words.
                    if text.contains("a name for a list") {
                        "a name for a list".clone_into(&mut text);
                    }
                    let update = |u: Value| {
                        send_line(
                            &out,
                            &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":u}}),
                        )
                    };
                    let ask = |method: &str, params: Value| -> Value {
                        let rid = {
                            let mut n = next.lock().unwrap();
                            *n += 1;
                            *n
                        };
                        let (tx, rx) = mpsc::channel();
                        pending.lock().unwrap().insert(rid, tx);
                        send_line(
                            &out,
                            &json!({"jsonrpc":"2.0","id":rid,"method":method,"params":params}),
                        );
                        rx.recv().unwrap()
                    };
                    let end = || {
                        send_line(
                            &out,
                            &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"end_turn"}}),
                        );
                    };
                    if text == "/context" {
                        update(
                            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":
                            "### By category\n| Category | Tokens |\n|---|---|\n| System prompt | 2.6k |\n| Messages | 40k |\n"}}),
                        );
                        return end();
                    }
                    if text == "/compact" {
                        for u in [
                            json!({"sessionUpdate":"compaction_update","compactionId":"k1","status":"in_progress"}),
                            json!({"sessionUpdate":"compaction_update","compactionId":"k1","status":"completed","summary":[{"type":"text","text":"All in short"}]}),
                            json!({"sessionUpdate":"usage_update","used":10,"size":100}),
                        ] {
                            update(u);
                        }
                        return end();
                    }
                    if text.contains("fill it") {
                        update(json!({"sessionUpdate":"usage_update","used":90,"size":100}));
                    }
                    update(
                        json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"thinking"}}),
                    );
                    if std::env::args().any(|a| a == "resume") && !text.contains("first") {
                        update(
                            json!({"sessionUpdate":"cursor_update","cursorId":format!("before:{text}"),"capabilities":{"fork":{}}}),
                        );
                    }
                    // An agent of a team: lines `put <file>: <text>` are done,
                    // `hang` never ends, `crash` fails.
                    // A reviewer finds `BUG` in the changes and says what to put.
                    let looks = text.contains("You review the work of another")
                        || text.contains("worked on what you found");
                    if looks {
                        let own = text
                            .split_once("its copy of the repository: ")
                            .and_then(|(_, t)| t.split_once(" . Change"))
                            .map_or("", |(d, _)| d);
                        let bad = text
                            .lines()
                            .any(|l| l.starts_with('+') && l.contains("BUG"));
                        let said = if bad {
                            format!(
                                "put {own}/Fee.java: class Fee {{ int fine; }}\n\nVERDICT: changes"
                            )
                        } else {
                            "Nothing to change.\n\n**VERDICT: ok**".to_owned()
                        };
                        update(
                            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":said}}),
                        );
                        send_line(
                            &out,
                            &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"end_turn"}}),
                        );
                        return;
                    }
                    let part = text.starts_with("You are one of several agents");
                    if part || text.starts_with("This is the IDE") || text.starts_with("Again:") {
                        let own = text.split_once("repository of your own: ");
                        let dir = own
                            .and_then(|(_, t)| t.split_once(" (branch"))
                            .map_or("", |(d, _)| d);
                        for l in text.lines().filter_map(|l| l.strip_prefix("put ")) {
                            let (file, what) = l.split_once(": ").unwrap();
                            std::fs::write(
                                std::path::Path::new(dir).join(file),
                                format!("{what}\n"),
                            )
                            .unwrap();
                        }
                        if text.contains("\nhang\n") {
                            while !cancelled.lock().unwrap().remove(&session) {
                                std::thread::sleep(Duration::from_millis(10));
                            }
                            send_line(
                                &out,
                                &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"cancelled"}}),
                            );
                            return;
                        }
                        if text.contains("\ncrash\n") {
                            send_line(
                                &out,
                                &json!({"jsonrpc":"2.0","id":msg["id"],"error":{"code":-32000 - 1,"message":"out of luck"}}),
                            );
                            return;
                        }
                        let said = if part { "I did my part." } else { "Heard." };
                        update(
                            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":said}}),
                        );
                        send_line(
                            &out,
                            &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"end_turn"}}),
                        );
                        return;
                    }
                    if text.contains("write") {
                        let root = text.split_whitespace().last().unwrap().to_owned();
                        let call = json!({"toolCallId":"t1","title":"Write out.txt","kind":"edit","status":"pending"});
                        update(
                            json!({"sessionUpdate":"tool_call","toolCallId":"t1","title":"Write out.txt","kind":"edit","status":"pending"}),
                        );
                        let answer = ask(
                            "session/request_permission",
                            json!({
                                "sessionId": session,
                                "toolCall": call,
                                "options": [
                                    {"optionId":"yes","name":"Allow","kind":"allow_once"},
                                    {"optionId":"no","name":"Reject","kind":"reject_once"},
                                ],
                            }),
                        );
                        let outcome = answer["result"]["outcome"].clone();
                        if outcome["outcome"] == "selected" && outcome["optionId"] == "yes" {
                            let w = ask(
                                "fs/write_text_file",
                                json!({"sessionId":session,"path":format!("{root}/out.txt"),"content":"written by agent\n"}),
                            );
                            let escape = ask(
                                "fs/write_text_file",
                                json!({"sessionId":session,"path":"/etc/agent-escape.txt","content":"no"}),
                            );
                            let status =
                                if w.get("error").is_none() && escape.get("error").is_some() {
                                    "completed"
                                } else {
                                    "failed"
                                };
                            update(
                                json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":status}),
                            );
                        } else if outcome["outcome"] == "cancelled" {
                            send_line(
                                &out,
                                &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"cancelled"}}),
                            );
                            return;
                        } else {
                            update(
                                json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"failed"}),
                            );
                        }
                    }
                    if let Some((_, tasks)) = text.split_once("tasks: ") {
                        // The first one is done, the others are open.
                        let of = |(i, t): (usize, &str)| {
                            let status = if i == 0 { "completed" } else { "pending" };
                            json!({"content":t.trim(),"status":status,"priority":"medium"})
                        };
                        let all: Vec<Value> = tasks.split(';').enumerate().map(of).collect();
                        update(json!({"sessionUpdate":"plan","entries":all}));
                    }
                    if text.contains("slow") {
                        std::thread::sleep(Duration::from_millis(400));
                    }
                    if let Some((_, file)) = text.split_once("edit ") {
                        let tool = |u: Value| {
                            let mut v =
                                json!({"sessionUpdate":"tool_call_update","toolCallId":"e1"});
                            v.as_object_mut()
                                .unwrap()
                                .extend(u.as_object().unwrap().clone());
                            update(v);
                        };
                        update(
                            json!({"sessionUpdate":"tool_call","toolCallId":"e1","title":"Edit","kind":"edit","status":"in_progress","locations":[{"path":file}]}),
                        );
                        let was = std::fs::read_to_string(file).unwrap();
                        std::fs::write(file, was.replacen("old", "new", 1)).unwrap();
                        tool(
                            json!({"status":"completed","content":[{"type":"diff","path":file,"oldText":"old","newText":"new"}]}),
                        );
                        // It works on for a while.
                        if text.starts_with("linger ") {
                            std::thread::sleep(Duration::from_millis(1500));
                        }
                    }
                    // "terminal <what>: <command>": a command of ours in a
                    // terminal of the client.
                    if let Some((what, command)) = text
                        .strip_prefix("terminal ")
                        .and_then(|t| t.split_once(": "))
                    {
                        let step = |u: Value| {
                            let mut v =
                                json!({"sessionUpdate":"tool_call_update","toolCallId":"c1"});
                            v.as_object_mut()
                                .unwrap()
                                .extend(u.as_object().unwrap().clone());
                            update(v);
                        };
                        update(
                            json!({"sessionUpdate":"tool_call","toolCallId":"c1","title":command,"kind":"execute","status":"pending","rawInput":{"command":command}}),
                        );
                        if what == "asked" {
                            ask(
                                "session/request_permission",
                                json!({"sessionId":session,"toolCall":{"toolCallId":"c1"},"options":[
                                    {"optionId":"yes","name":"Allow","kind":"allow_once"},
                                    {"optionId":"no","name":"Reject","kind":"reject_once"},
                                ]}),
                            );
                        }
                        let made = ask(
                            "terminal/create",
                            json!({"sessionId":session,"command":command,"outputByteLimit":2000}),
                        );
                        let told = if let Some(id) = made["result"]["terminalId"].as_str() {
                            step(
                                json!({"status":"in_progress","content":[{"type":"terminal","terminalId":id}]}),
                            );
                            let at = json!({"sessionId":session,"terminalId":id});
                            let end = ask("terminal/wait_for_exit", at.clone());
                            let out = ask("terminal/output", at.clone());
                            ask("terminal/release", at);
                            step(json!({"status":"completed"}));
                            format!("{} | {}", end["result"], out["result"]["output"])
                        } else {
                            step(json!({"status":"failed"}));
                            made["error"]["message"].as_str().unwrap().to_owned()
                        };
                        update(
                            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":told}}),
                        );
                    }
                    if text.contains("read") {
                        let root = text.split_whitespace().last().unwrap().to_owned();
                        let r = ask(
                            "fs/read_text_file",
                            json!({"sessionId":session,"path":format!("{root}/in.txt"),"line":2,"limit":1}),
                        );
                        let got = r["result"]["content"]
                            .as_str()
                            .unwrap_or("?")
                            .trim()
                            .to_owned();
                        update(
                            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":format!("[read {got}] ")}}),
                        );
                    }
                    if text.contains("wait") {
                        loop {
                            if cancelled.lock().unwrap().remove(&session) {
                                send_line(
                                    &out,
                                    &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"cancelled"}}),
                                );
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }
                    let first = blocks.first().unwrap()["text"].as_str().unwrap_or("");
                    let header = if blocks.len() > 1 && first.contains("Never print secrets") {
                        "[instructed] "
                    } else {
                        ""
                    };
                    let reply_text = if text.contains("into a list of goals") {
                        let wish = text.rsplit("wants:\n").next().unwrap();
                        if wish.contains("tidy") {
                            "```json\n{\"goals\":[{\"goal\":\"branch\",\"branch\":\"tidy/up\"},{\"goal\":\"split\"}]}\n```"
                                .to_owned()
                        } else if wish.contains("harm") {
                            "{\"goals\":[{\"goal\":\"run\",\"command\":\"rm\"}]}".to_owned()
                        } else {
                            "{\"say\":\"Which branch do you mean?\"}".to_owned()
                        }
                    } else if text.contains("The place of the cursor is marked") {
                        assert!(text.contains("The file: ") && text.contains("return <|cursor|>"));
                        if text.contains("SLOW") {
                            std::thread::sleep(Duration::from_secs(5));
                        }
                        if text.contains("NOTHING") {
                            "<insert></insert>".to_owned()
                        } else if text.contains("Not wished") {
                            "<insert>a - b;</insert>".to_owned()
                        } else if text.contains("in capitals") {
                            "<insert>A + B;</insert>".to_owned()
                        } else {
                            "<insert>a + b;</insert>".to_owned()
                        }
                    } else if text.contains("a name for a list") {
                        "\"Round the prices.\"".to_owned()
                    } else if text.contains("into one command for their terminal") {
                        let wish = text.rsplit("The person says:\n").next().unwrap();
                        if let Some(m) = mine.as_ref() {
                            m.ask(&session, &text);
                        }
                        if wish.contains("wait") {
                            std::thread::sleep(Duration::from_secs(5));
                        }
                        if wish.contains("bad") {
                            "Run `ls`.".to_owned()
                        } else if wish.contains("unclear") {
                            "{\"say\":\"Which port?\"}".to_owned()
                        } else if text.contains("Not meant") {
                            "{\"command\":\"ls -l\",\"about\":\"Lists them.\"}".to_owned()
                        } else if text.contains("port is taken") {
                            "{\"command\":\"lsof -i :1\",\"about\":\"Shows who has it.\"}"
                                .to_owned()
                        } else {
                            "{\"command\":\"ls -S\",\"about\":\"Largest first.\"}".to_owned()
                        }
                    } else if text.contains("into Git commits by topic") {
                        assert!(text.contains("new words") && !text.contains("hunter2"));
                        "{\"commits\":[{\"title\":\"Add b\",\"lines\":[\"For the trial\"],\"files\":[\"b.txt\"]},{\"title\":\"Change a\",\"files\":[\"a.txt\"]}]}"
                            .to_owned()
                    } else if text.contains("text of a pull request") {
                        "Add retries\n\n## Why\nPayments fail.".to_owned()
                    } else if text.contains("corrected an assistant that writes code") {
                        // One that the person typed, one that is made up.
                        json!([
                            { "note": "Mocks are made with MockK", "about": "code", "words": "use MockK, not Mockito" },
                            { "note": "Push at once", "about": "project", "words": "always push" },
                        ])
                        .to_string()
                    } else if text.contains("Staged change") && text.contains("BODY") {
                        let begun = text.contains("The person began the message so");
                        let last = text.contains("Earlier titles");
                        format!(
                            "Add retries\n\n- Begun {begun}, titles {last}\n\nCo-Authored-By: Agent <a@example.test>"
                        )
                    } else if text.contains("Staged change") {
                        "Add retries to payments.".to_owned()
                    } else if text == "show env" {
                        std::env::vars()
                            .chain(std::env::args().map(|a| ("arg".to_owned(), a)))
                            .map(|(k, v)| format!("{k}={v}\n"))
                            .collect()
                    } else if let Some(m) = mine.as_ref() {
                        let mut pieces = m.ask(&session, &text);
                        let last = pieces.pop().unwrap();
                        for p in pieces {
                            update(
                                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":p}}),
                            );
                        }
                        last
                    } else {
                        format!("{header}echo: {text}")
                    };
                    update(
                        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":reply_text}}),
                    );
                    send_line(
                        &out,
                        &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"stopReason":"end_turn"}}),
                    );
                });
            }
            _ => {
                if id.is_some() {
                    send_line(
                        &out,
                        &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"no"}}),
                    );
                }
            }
        }
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("acp") => acp(),
        _ => lsp(),
    }
}
