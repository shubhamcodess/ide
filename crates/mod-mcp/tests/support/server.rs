//! A small MCP server on stdin and stdout. `old` speaks the version of 2025
//! and ends at a question before `initialize`; `new` that of 2026.
use std::io::{BufRead as _, Write as _};

use serde_json::{Value, json};

fn main() {
    let old = std::env::args().nth(1).as_deref() == Some("old");
    eprintln!(
        "started with {}",
        std::env::var("MADE_UP").unwrap_or_default()
    );
    let mut out = std::io::stdout();
    let _ = writeln!(out, "this line is no message");
    let mut greeted = !old;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        let Ok(m) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = m.get("id") else { continue };
        let p = &m["params"];
        let text = |t: String| json!({ "content": [{ "type": "text", "text": t }] });
        let tools = json!([
            { "name": "echo", "description": "Says it again", "annotations": { "readOnlyHint": true }, "inputSchema": { "type": "object" } },
            { "name": "boom", "inputSchema": { "type": "object" } },
            { "name": "bad", "inputSchema": { "type": "object" } },
        ]);
        let result = match m["method"].as_str().unwrap_or_default() {
            "initialize" if old => {
                greeted = true;
                json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": { "listChanged": true }, "logging": {} },
                    "serverInfo": { "name": "old one", "version": "1" }, "instructions": "Be kind." })
            }
            _ if !greeted => return,
            "server/discover" if !old => {
                assert_eq!(
                    p["_meta"]["io.modelcontextprotocol/protocolVersion"],
                    "2026-07-28"
                );
                json!({ "resultType": "complete", "supportedVersions": ["2026-07-28"], "capabilities": { "tools": {} },
                    "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "new one", "version": "2" } } })
            }
            // In two pages.
            "tools/list" if p["cursor"].is_null() => {
                json!({ "tools": [tools[0]], "nextCursor": "2" })
            }
            "tools/list" => json!({ "tools": [tools[1], tools[2]] }),
            "tools/call" => match p["name"].as_str() {
                Some("boom") => {
                    eprintln!(
                        "it broke over {}",
                        std::env::var("MADE_UP").unwrap_or_default()
                    );
                    return;
                }
                Some("bad") => {
                    json!({ "isError": true, "content": [{ "type": "text", "text": "no such thing" }] })
                }
                _ => text(format!(
                    "{} {} {}",
                    p["arguments"]["say"].as_str().unwrap_or_default(),
                    std::env::args().nth(2).unwrap_or_default(),
                    std::process::id()
                )),
            },
            _ => {
                let _ = writeln!(
                    out,
                    "{}",
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "unknown" } })
                );
                continue;
            }
        };
        let _ = writeln!(
            out,
            "{}",
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        );
        let _ = out.flush();
    }
}
