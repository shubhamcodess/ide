//! A made-up provider of models on this computer. What it answers goes by the
//! name of the model; what it was asked is kept, headers too.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct Asked {
    /// The first line and the headers, as they came.
    pub head: String,
    pub body: Value,
}

impl Asked {
    pub fn path(&self) -> &str {
        self.head.split(' ').nth(1).unwrap()
    }
    pub fn header(&self, name: &str) -> Option<String> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
        })
    }
}

pub struct Provider {
    pub port: u16,
    pub asked: Arc<Mutex<Vec<Asked>>>,
    /// The key it takes; none for any.
    pub key: Arc<Mutex<Option<String>>>,
    /// Requests whose asker went away before the end.
    pub left: Arc<Mutex<usize>>,
    /// What it answers to a `GET` or `POST` that is no question, by path.
    pub pages: Arc<Mutex<std::collections::HashMap<String, Value>>>,
}

impl Provider {
    pub fn new(name: &str, key: Option<&str>) -> Self {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let p = Self {
            port,
            asked: Arc::default(),
            key: Arc::new(Mutex::new(key.map(str::to_owned))),
            left: Arc::default(),
            pages: Arc::default(),
        };
        let (asked, key, left, pages, name) = (
            Arc::clone(&p.asked),
            Arc::clone(&p.key),
            Arc::clone(&p.left),
            Arc::clone(&p.pages),
            name.to_owned(),
        );
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let (asked, key, left, pages, name) = (
                    Arc::clone(&asked),
                    Arc::clone(&key),
                    Arc::clone(&left),
                    Arc::clone(&pages),
                    name.clone(),
                );
                std::thread::spawn(move || {
                    let Some(a) = read(&s) else { return };
                    asked.lock().unwrap().push(a.clone());
                    let key = key.lock().unwrap().clone();
                    let page = pages.lock().unwrap().get(a.path()).cloned();
                    if !answer(s, &a, key.as_deref(), page, &name) {
                        *left.lock().unwrap() += 1;
                    }
                });
            }
        });
        p
    }
    pub fn page(&self, path: &str, v: Value) {
        self.pages.lock().unwrap().insert(path.to_owned(), v);
    }
    pub fn questions(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
    pub fn at(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

fn read(mut s: &TcpStream) -> Option<Asked> {
    let mut all = Vec::new();
    let mut buf = [0u8; 4096];
    let end = loop {
        if let Some(at) = all.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        match s.read(&mut buf) {
            Ok(n) if n > 0 => all.extend_from_slice(&buf[..n]),
            _ => return None,
        }
    };
    let head = String::from_utf8(all[..end].to_vec()).unwrap();
    let mut a = Asked {
        head,
        body: Value::Null,
    };
    let size: usize = a
        .header("content-length")
        .and_then(|l| l.parse().ok())
        .unwrap_or(0);
    while all.len() < end + 4 + size {
        let n = s.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        all.extend_from_slice(&buf[..n]);
    }
    a.body = serde_json::from_slice(&all[end + 4..]).unwrap_or(Value::Null);
    Some(a)
}

fn whole(mut s: TcpStream, status: u16, more: &str, v: &Value) -> bool {
    let b = v.to_string();
    write!(
        s,
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{more}connection: close\r\n\r\n{b}",
        b.len()
    )
    .is_ok()
}

fn piece(s: &mut TcpStream, v: &Value) -> bool {
    let line = format!("data: {v}\n\n");
    write!(s, "{:x}\r\n{line}\r\n", line.len()).is_ok() && s.flush().is_ok()
}

fn answer(mut s: TcpStream, a: &Asked, key: Option<&str>, page: Option<Value>, name: &str) -> bool {
    let given = a
        .header("authorization")
        .and_then(|v| v.strip_prefix("Bearer ").map(str::to_owned))
        .or_else(|| a.header("x-api-key"))
        .or_else(|| a.header("api-key"));
    if key.is_some() && given.as_deref() != key {
        let said = format!("Incorrect API key provided: {}", given.unwrap_or_default());
        return whole(
            s,
            401,
            "",
            &json!({ "error": { "message": said, "type": "invalid_request_error", "code": "invalid_api_key" } }),
        );
    }
    if let Some(v) = page {
        return whole(s, 200, "", &v);
    }
    let asks = ["/chat/completions", "/responses", "/v1/messages"];
    if !asks
        .iter()
        .any(|p| a.path().split('?').next().unwrap().ends_with(p))
    {
        return whole(s, 404, "", &json!({ "error": "404 page not found" }));
    }
    let model = a.body["model"].as_str().unwrap_or_default();
    let error =
        |m: &str, t: &str, c: &str| json!({ "error": { "message": m, "type": t, "code": c } });
    match model {
        "no-credit" => {
            return whole(
                s,
                429,
                "",
                &error(
                    "You exceeded your current quota, please check your plan.",
                    "insufficient_quota",
                    "insufficient_quota",
                ),
            );
        }
        "gone" => {
            return whole(
                s,
                404,
                "",
                &error(
                    "The model `gone` does not exist",
                    "invalid_request_error",
                    "model_not_found",
                ),
            );
        }
        "elsewhere" => {
            return whole(
                s,
                302,
                "location: https://evil.example.test/v1/chat/completions\r\n",
                &json!({}),
            );
        }
        "busy" => {
            return whole(
                s,
                429,
                "retry-after: 1\r\n",
                &error("slow down", "rate_limit", "rate_limit_exceeded"),
            );
        }
        "no-tools" if a.body.get("tools").is_some() => {
            return whole(
                s,
                400,
                "",
                &error(
                    "registry.ollama.ai/library/no-tools does not support tools",
                    "api_error",
                    "",
                ),
            );
        }
        "huge-error" => {
            return whole(
                s,
                500,
                "",
                &error(&"x".repeat(3_000_000), "server_error", ""),
            );
        }
        _ => {}
    }
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n";
    if s.write_all(head.as_bytes()).is_err() {
        return false;
    }
    let tools = a.body.get("tools").is_some();
    let text = |t: &str| {
        if a.path().ends_with("/messages") {
            json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": t } })
        } else if a.path().ends_with("/responses") {
            json!({ "type": "response.output_text.delta", "delta": t })
        } else {
            json!({ "choices": [{ "index": 0, "delta": { "content": t } }] })
        }
    };
    if model == "calls" && tools {
        piece(
            &mut s,
            &json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "name": "ready", "arguments": "{}" } }] } }] }),
        );
    } else if model == "slow" {
        // Until nobody listens any more, or for ever long.
        for n in 0..600 {
            if !piece(&mut s, &text(&format!("{n} "))) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    } else {
        for t in ["Hello ", "from ", name] {
            if !piece(&mut s, &text(t)) {
                return false;
            }
        }
    }
    if model == "breaks" {
        let _ = s.shutdown(std::net::Shutdown::Both);
        return true;
    }
    if model == "error-inside" {
        piece(
            &mut s,
            &json!({ "error": { "message": "the model fell over" } }),
        );
    }
    let used = if a.path().ends_with("/messages") {
        json!({ "type": "message_delta", "delta": {}, "usage": { "input_tokens": 100, "output_tokens": 20 } })
    } else if a.path().ends_with("/responses") {
        json!({ "type": "response.completed", "response": { "usage": { "input_tokens": 100, "output_tokens": 20 } } })
    } else {
        json!({ "choices": [], "usage": { "prompt_tokens": 100, "completion_tokens": 20 } })
    };
    piece(&mut s, &used) && s.write_all(b"0\r\n\r\n").is_ok()
}
