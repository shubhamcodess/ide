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
//! * Code actions: a quick fix for each diagnostic sent (replaces its range
//!   with `FIXED`), two extract-variable actions resolved lazily, a server
//!   command `test.fix` that sends `workspace/applyEdit` back, a client-only
//!   command, organise imports, and a disabled action; `context.only`
//!   filters them.
//! * Rename: refused at 0:0, else replaces the word range with the new name
//!   and renames the file. Formatting echoes the options it got.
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

/// `{ "changes": { uri: edits } }`.
fn changes(uri: &str, edits: Value) -> Value {
    let mut m = serde_json::Map::new();
    m.insert(uri.to_owned(), edits);
    json!({ "changes": m })
}

fn main() {
    eprintln!("test server started pid {}", std::process::id());
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut shut = false;
    // Started as the Kotlin server is, it behaves like it: it is asked for
    // diagnostics, answers "nothing" until it is ready, and writes the text
    // of a completion itself.
    let asked = std::env::args().any(|a| a.starts_with("--system-path="));
    let mut texts = std::collections::HashMap::<String, String>::new();
    let mut questions = 0;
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
        if asked && method.starts_with("textDocument/did") {
            let text = p
                .pointer("/textDocument/text")
                .or_else(|| p.pointer("/contentChanges/0/text"));
            texts.insert(
                uri,
                text.and_then(Value::as_str).unwrap_or_default().to_owned(),
            );
            continue;
        }
        match method {
            "initialize" if asked => reply(
                &mut out,
                json!({ "capabilities": { "textDocumentSync": 1, "hoverProvider": true, "completionProvider": {}, "diagnosticProvider": {}, "executeCommandProvider": { "commands": ["test.complete"] } }, "serverInfo": { "name": std::env::var("IJ_JAVA_OPTIONS").unwrap_or_default() } }),
            ),
            "textDocument/diagnostic" => {
                questions += 1;
                let mut items = Vec::new();
                if questions > 2 && texts.get(&uri).is_some_and(|t| t.contains("ERROR")) {
                    items.push(json!({ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } }, "severity": 1, "message": "found ERROR" }));
                }
                reply(&mut out, json!({ "kind": "full", "items": items }));
                if questions == 2 {
                    send(
                        &mut out,
                        &json!({ "jsonrpc": "2.0", "method": "intellij/ready-for-test", "params": {} }),
                    );
                }
            }
            "textDocument/completion" if asked => reply(
                &mut out,
                json!({ "isIncomplete": true, "items": [{
                    "label": "listOf",
                    "labelDetails": { "detail": "() (kotlin.collections)", "description": "List<T>" },
                    "textEdit": { "newText": "", "range": { "start": { "line": 1, "character": 5 }, "end": { "line": 1, "character": 5 } } },
                    "command": { "title": "Apply", "command": "test.complete", "arguments": [uri] },
                }] }),
            ),
            "workspace/executeCommand" if asked => {
                let u = p["arguments"][0].as_str().unwrap_or_default().to_owned();
                send(
                    &mut out,
                    &json!({ "jsonrpc": "2.0", "id": "s1", "method": "workspace/applyEdit", "params": { "edit": changes(&u, json!([{ "range": { "start": { "line": 1, "character": 5 }, "end": { "line": 1, "character": 5 } }, "newText": "f()" }])) } }),
                );
                send(
                    &mut out,
                    &json!({ "jsonrpc": "2.0", "id": "s2", "method": "window/showDocument", "params": { "uri": u, "selection": { "start": { "line": 1, "character": 7 }, "end": { "line": 1, "character": 7 } } } }),
                );
                while let Some(m) = read(&mut input) {
                    if m.get("id") == Some(&json!("s2")) && m.get("method").is_none() {
                        break;
                    }
                }
                reply(&mut out, json!(true));
            }
            "workspace/textDocumentContent" => reply(
                &mut out,
                json!({ "text": "package kotlin.io\n\npublic fun println()\n" }),
            ),
            "initialize" => reply(
                &mut out,
                json!({ "capabilities": { "textDocumentSync": 1, "hoverProvider": true, "definitionProvider": true, "completionProvider": {}, "implementationProvider": true, "typeDefinitionProvider": true, "callHierarchyProvider": true, "typeHierarchyProvider": true, "inlayHintProvider": true, "signatureHelpProvider": { "triggerCharacters": ["("] }, "codeActionProvider": { "resolveProvider": true }, "renameProvider": { "prepareProvider": true }, "documentFormattingProvider": true, "documentRangeFormattingProvider": true, "executeCommandProvider": { "commands": ["test.fix"] } }, "serverInfo": { "name": "test-server" } }),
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
            // One in the lines asked for, one far outside of them.
            "textDocument/inlayHint" => reply(
                &mut out,
                json!([
                    { "position": { "line": 1, "character": 2 }, "label": ": String", "kind": 1 },
                    { "position": { "line": 900, "character": 0 }, "label": "far:", "kind": 2 },
                ]),
            ),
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
            "textDocument/codeAction" => {
                let mut actions = Vec::new();
                for d in p
                    .pointer("/context/diagnostics")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                {
                    actions.push(json!({
                        "title": "Fix ERROR", "kind": "quickfix", "isPreferred": true, "diagnostics": [d],
                        "edit": changes(&uri, json!([{ "range": d["range"], "newText": "FIXED" }])),
                    }));
                }
                actions.push(json!({ "title": "Extract to local variable (replace all occurrences)", "kind": "refactor.extract.variable", "data": { "all": true, "uri": uri } }));
                actions.push(json!({ "title": "Extract to local variable", "kind": "refactor.extract.variable", "data": { "all": false, "uri": uri } }));
                actions.push(json!({ "title": "Run server command", "kind": "refactor.rewrite", "command": { "title": "fix", "command": "test.fix", "arguments": [uri] } }));
                actions.push(json!({ "title": "Client only", "kind": "source", "command": { "title": "c", "command": "client.only", "arguments": [1] } }));
                actions.push(json!({ "title": "Organize imports", "kind": "source.organizeImports",
                    "edit": changes(&uri, json!([{ "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } }, "newText": "import a.B;\n" }])) }));
                actions.push(json!({ "title": "Nope", "kind": "refactor.inline", "disabled": { "reason": "not here" } }));
                let only: Vec<String> = p
                    .pointer("/context/only")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                if !only.is_empty() {
                    actions.retain(|a| {
                        let k = a["kind"].as_str().unwrap_or("");
                        only.iter()
                            .any(|o| k == o || k.starts_with(&format!("{o}.")))
                    });
                }
                reply(&mut out, Value::Array(actions));
            }
            "codeAction/resolve" => {
                let mut a = p.clone();
                let u = a
                    .pointer("/data/uri")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let name = if a.pointer("/data/all") == Some(&Value::Bool(true)) {
                    "all"
                } else {
                    "one"
                };
                a["edit"] = changes(
                    &u,
                    json!([{ "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } }, "newText": format!("var {name} = 1;\n") }]),
                );
                reply(&mut out, a);
            }
            "workspace/executeCommand" => {
                let u = p
                    .pointer("/arguments/0")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                send(
                    &mut out,
                    &json!({ "jsonrpc": "2.0", "id": "s1", "method": "workspace/applyEdit", "params": { "edit": changes(&u, json!([{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } }, "newText": "// by command\n" }])) } }),
                );
                // Wait for the client's answer before answering the command.
                let mut applied = Value::Null;
                while let Some(m) = read(&mut input) {
                    if m.get("id") == Some(&json!("s1")) && m.get("method").is_none() {
                        applied = m.pointer("/result/applied").cloned().unwrap_or(Value::Null);
                        break;
                    }
                }
                reply(&mut out, json!({ "applied": applied }));
            }
            "textDocument/prepareRename" => {
                let line = p
                    .pointer("/position/line")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let ch = p
                    .pointer("/position/character")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if line == 0 && ch == 0 {
                    reply(&mut out, Value::Null);
                } else {
                    reply(
                        &mut out,
                        json!({ "range": { "start": { "line": line, "character": 6 }, "end": { "line": line, "character": 7 } }, "placeholder": "A" }),
                    );
                }
            }
            "textDocument/rename" => {
                let line = p
                    .pointer("/position/line")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let name = p
                    .get("newName")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let new_uri = uri.replace("/A.java", &format!("/{name}.java"));
                reply(
                    &mut out,
                    json!({ "documentChanges": [
                    { "textDocument": { "uri": uri, "version": 1 }, "edits": [{ "range": { "start": { "line": line, "character": 6 }, "end": { "line": line, "character": 7 } }, "newText": name }] },
                    { "kind": "rename", "oldUri": uri, "newUri": new_uri },
                ] }),
                );
            }
            "textDocument/formatting" | "textDocument/rangeFormatting" => {
                let o = &p["options"];
                let what = if method == "textDocument/formatting" {
                    "all"
                } else {
                    "range"
                };
                reply(
                    &mut out,
                    json!([{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                    "newText": format!("// {what} tab={} spaces={} final={}\n", o["tabSize"], o["insertSpaces"], o["insertFinalNewline"]) }]),
                );
            }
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
