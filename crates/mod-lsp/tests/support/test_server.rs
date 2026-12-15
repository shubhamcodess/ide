//! A tiny stdio language server for lifecycle tests (no JVM needed).
//!
//! * `initialize` answers with capabilities and asks nothing.
//! * `didOpen`/`didChange`: one diagnostic per line containing `ERROR`.
//! * `definition`: the first line of the same file.
//! * `hover`: `hover L:C`. `completion`: three items.
//! * `implementation` / `typeDefinition`: line 1 / line 2 of the same file.
//! * Call and type hierarchy: one item `root` at the position; incoming
//!   calls come from `caller`, outgoing go to `callee`; supertypes `Base`,
//!   subtypes `Impl`. Expanding echoes the item's `data`.
//! * `signatureHelp`: two overloads, the second active, offsets as labels.
//! * `test/crash`: exits with code 3 at once.
//! * `shutdown` then `exit`: exits 0.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn read(input: &mut impl BufRead) -> Option<Value> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0_u8; len?];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn send(out: &mut impl Write, msg: &Value) {
    let body = msg.to_string();
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len());
    let _ = out.flush();
}

fn diagnostics(out: &mut impl Write, uri: &str, text: &str) {
    let diags: Vec<Value> = text
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains("ERROR"))
        .map(|(i, _)| {
            json!({
                "range": { "start": { "line": i, "character": 0 }, "end": { "line": i, "character": 5 } },
                "severity": 1,
                "message": "found ERROR",
            })
        })
        .collect();
    send(
        out,
        &json!({ "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": { "uri": uri, "diagnostics": diags } }),
    );
}

fn main() {
    eprintln!("test server started pid {}", std::process::id());
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut shut = false;
    while let Some(msg) = read(&mut input) {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let p = msg.get("params").cloned().unwrap_or(Value::Null);
        let uri = p
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let reply = |out: &mut std::io::StdoutLock<'_>, result: Value| {
            send(
                out,
                &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            );
        };
        match method {
            "initialize" => reply(
                &mut out,
                json!({ "capabilities": { "textDocumentSync": 1, "hoverProvider": true, "definitionProvider": true, "completionProvider": {}, "implementationProvider": true, "typeDefinitionProvider": true, "callHierarchyProvider": true, "typeHierarchyProvider": true, "signatureHelpProvider": { "triggerCharacters": ["("] } }, "serverInfo": { "name": "test-server" } }),
            ),
            "textDocument/didOpen" => {
                let text = p
                    .pointer("/textDocument/text")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                diagnostics(&mut out, &uri, text);
            }
            "textDocument/didChange" => {
                let text = p
                    .pointer("/contentChanges/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                diagnostics(&mut out, &uri, text);
            }
            "textDocument/definition" => reply(
                &mut out,
                json!([{ "uri": uri, "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } } }]),
            ),
            "textDocument/hover" => {
                let line = p
                    .pointer("/position/line")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let ch = p
                    .pointer("/position/character")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                reply(
                    &mut out,
                    json!({ "contents": { "kind": "markdown", "value": format!("hover {line}:{ch}") } }),
                );
            }
            "textDocument/completion" => reply(
                &mut out,
                json!({ "isIncomplete": false, "items": [{ "label": "alpha" }, { "label": "beta" }, { "label": "gamma", "insertText": "gamma()" }] }),
            ),
            "textDocument/implementation" | "textDocument/typeDefinition" => {
                let line = if method.ends_with("implementation") {
                    1
                } else {
                    2
                };
                reply(
                    &mut out,
                    json!([{ "uri": uri, "range": { "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 1 } } }]),
                );
            }
            "textDocument/prepareCallHierarchy" | "textDocument/prepareTypeHierarchy" => reply(
                &mut out,
                json!([{ "name": "root", "kind": 6, "uri": uri, "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 4 } }, "selectionRange": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 4 } }, "data": { "id": 1 } }]),
            ),
            "callHierarchy/incomingCalls"
            | "callHierarchy/outgoingCalls"
            | "typeHierarchy/supertypes"
            | "typeHierarchy/subtypes" => {
                let item = p.get("item").cloned().unwrap_or(Value::Null);
                let iuri = item.get("uri").cloned().unwrap_or(Value::Null);
                let name = match method {
                    "callHierarchy/incomingCalls" => "caller",
                    "callHierarchy/outgoingCalls" => "callee",
                    "typeHierarchy/supertypes" => "Base",
                    _ => "Impl",
                };
                let other = json!({ "name": name, "kind": 5, "detail": item.get("data"), "uri": iuri, "range": { "start": { "line": 3, "character": 0 }, "end": { "line": 3, "character": 4 } }, "selectionRange": { "start": { "line": 3, "character": 0 }, "end": { "line": 3, "character": 4 } }, "data": { "id": 2 } });
                let range = json!({ "start": { "line": 5, "character": 2 }, "end": { "line": 5, "character": 6 } });
                let result = match method {
                    "callHierarchy/incomingCalls" => {
                        json!([{ "from": other, "fromRanges": [range] }])
                    }
                    "callHierarchy/outgoingCalls" => {
                        json!([{ "to": other, "fromRanges": [range] }])
                    }
                    _ => json!([other]),
                };
                reply(&mut out, result);
            }
            "textDocument/signatureHelp" => reply(
                &mut out,
                json!({ "activeSignature": 1, "activeParameter": 0, "signatures": [
                    { "label": "f(int a)", "parameters": [{ "label": [2, 7] }] },
                    { "label": "f(int a, String b)", "parameters": [{ "label": [2, 7] }, { "label": [9, 17] }] },
                ] }),
            ),
            "test/crash" => std::process::exit(3),
            "shutdown" => {
                shut = true;
                reply(&mut out, Value::Null);
            }
            "exit" => std::process::exit(if shut { 0 } else { 1 }),
            _ => {
                if id.is_some() && !method.is_empty() {
                    send(
                        &mut out,
                        &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "unknown" } }),
                    );
                }
            }
        }
    }
}
