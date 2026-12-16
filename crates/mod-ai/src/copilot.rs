//! GitHub Copilot inline completions through GitHub's official Copilot
//! language server (npm `@github/copilot-language-server`, run with
//! `--stdio`).
//!
//! The protocol is the Language Server Protocol plus a few Copilot methods:
//! `signIn` / `signOut`, the `didChangeStatus` notification,
//! `textDocument/inlineCompletion` (LSP 3.18), `textDocument/didShowCompletion`
//! and `textDocument/didPartiallyAcceptCompletion`. Sign-in is the GitHub
//! device flow: `signIn` returns a user code and a command; running that
//! command through `workspace/executeCommand` waits until the user has
//! entered the code in the browser (the server sends `window/showDocument`
//! with the address, which the UI opens).
//!
//! Completions never block the editor: each one is a separate request to a
//! separate process, and a newer request for the same document cancels the
//! older one (`$/cancelRequest`), so only the latest is ever waited for.

use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_lsp::{Framing, Handler, ResponseError, path_to_uri};
use plugin_sdk::{ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::peer::{Command, Peer, fail, lock, millis};

/// The supervised service's name.
pub const SERVICE: &str = "copilot";
const INIT_TIMEOUT: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// A completion slower than this is not worth showing.
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(5);
/// The device flow waits for the user in a browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Completion items kept for show and accept reports.
const ITEMS_KEPT: usize = 256;

/// What the server pushed to us.
#[derive(Debug, Default)]
struct Pushed {
    /// Last `didChangeStatus`: `{message, kind}`.
    status: Option<Value>,
    /// The address the server asked to open during sign-in.
    verification_uri: Option<String>,
    /// The command that finishes a started sign-in.
    finish: Option<Value>,
}

struct CopilotHandler {
    pushed: Arc<Mutex<Pushed>>,
}

impl Handler for CopilotHandler {
    fn notification(&self, method: &str, params: Value) {
        match method {
            "didChangeStatus" => lock(&self.pushed).status = Some(params),
            "window/logMessage" => {
                tracing::debug!(message = %params["message"], "copilot");
            }
            _ => {}
        }
    }

    fn request(&self, method: &str, params: &Value) -> Result<Value, ResponseError> {
        match method {
            // The UI opens it; the backend only keeps it for `ai.copilot.status`.
            "window/showDocument" => {
                lock(&self.pushed).verification_uri =
                    params.get("uri").and_then(Value::as_str).map(str::to_owned);
                Ok(json!({ "success": true }))
            }
            "window/showMessageRequest" => Ok(Value::Null),
            _ => core_lsp::default_request(method, params, |_| Value::Null),
        }
    }
}

struct Doc {
    version: i64,
    hash: u64,
}

#[derive(Default)]
struct Items {
    by_id: HashMap<String, Value>,
    order: VecDeque<String>,
}

/// A running Copilot language server.
pub struct Server {
    peer: Arc<Peer>,
    pushed: Arc<Mutex<Pushed>>,
    docs: Mutex<HashMap<String, Doc>>,
    /// uri → (generation, cancel) of the completion waited for.
    inflight: Mutex<HashMap<String, (u64, oneshot::Sender<()>)>>,
    items: Mutex<Items>,
    next: AtomicU64,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("service", &self.peer.service)
            .finish_non_exhaustive()
    }
}

/// Settings that go to the server in `workspace/didChangeConfiguration`.
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// HTTP proxy URL.
    pub proxy: Option<String>,
    /// Whether the proxy's certificate is checked.
    pub proxy_strict_ssl: Option<bool>,
    /// GitHub Enterprise address, for enterprise sign-in.
    pub enterprise_uri: Option<String>,
}

impl Config {
    fn settings(&self) -> Option<Value> {
        let mut s = serde_json::Map::new();
        let mut http = serde_json::Map::new();
        if let Some(p) = &self.proxy {
            http.insert("proxy".into(), json!(p));
        }
        if let Some(b) = self.proxy_strict_ssl {
            http.insert("proxyStrictSSL".into(), json!(b));
        }
        if !http.is_empty() {
            s.insert("http".into(), Value::Object(http));
        }
        if let Some(u) = &self.enterprise_uri {
            s.insert("github-enterprise".into(), json!({ "uri": u }));
        }
        (!s.is_empty()).then_some(Value::Object(s))
    }
}

/// `ai.complete` parameters. `line` and `character` are LSP positions
/// (zero-based, UTF-16 code units).
#[derive(Debug, Deserialize)]
pub struct CompleteParams {
    /// The file.
    pub path: std::path::PathBuf,
    /// Its current text; read from disk when absent and not yet open.
    #[serde(default)]
    pub text: Option<String>,
    /// Line.
    pub line: u32,
    /// Character.
    pub character: u32,
    /// Indent width.
    #[serde(default)]
    pub tab_size: Option<u32>,
    /// Spaces or tabs.
    #[serde(default)]
    pub insert_spaces: Option<bool>,
    /// Asked for explicitly (a key press) rather than while typing.
    #[serde(default)]
    pub invoked: bool,
}

/// The LSP language id for a file, from its extension.
#[must_use]
pub fn language_id(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "scala" => "scala",
        "groovy" | "gradle" => "groovy",
        "rs" => "rust",
        "go" => "go",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "jsx" => "javascriptreact",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" | "pom" => "xml",
        "sql" => "sql",
        "md" => "markdown",
        "sh" | "bash" => "shellscript",
        "proto" => "proto3",
        "properties" => "properties",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        "cs" => "csharp",
        _ => "plaintext",
    }
}

fn hash(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn text_of(item: &Value) -> Option<String> {
    match item.get("insertText")? {
        Value::String(s) => Some(s.clone()),
        // A snippet string.
        Value::Object(o) => o.get("value").and_then(Value::as_str).map(str::to_owned),
        _ => None,
    }
}

impl Server {
    /// Starts the server, initialises it and sends the configuration.
    ///
    /// # Errors
    /// The program is missing or the handshake fails.
    pub(crate) async fn start(
        ctx: &ModuleContext,
        cmd: &Command,
        memory_bytes: Option<u64>,
        config: &Config,
    ) -> Result<Self, PluginError> {
        let pushed = Arc::new(Mutex::new(Pushed::default()));
        let handler = Arc::new(CopilotHandler {
            pushed: Arc::clone(&pushed),
        });
        let peer = Arc::new(
            Peer::start(
                ctx,
                SERVICE,
                cmd,
                memory_bytes,
                Framing::ContentLength,
                handler,
            )
            .await?,
        );
        let editor =
            json!({ "name": core_product::DISPLAY_NAME, "version": core_product::VERSION });
        let plugin = json!({
            "name": format!("{}-ai", core_product::ID),
            "version": core_product::VERSION,
        });
        let init = json!({
            "processId": std::process::id(),
            "clientInfo": editor,
            "rootUri": Value::Null,
            "workspaceFolders": Value::Null,
            "capabilities": {
                "workspace": { "workspaceFolders": true, "configuration": true },
                "window": { "showDocument": { "support": true } },
                "textDocument": {
                    "synchronization": { "dynamicRegistration": false },
                    "inlineCompletion": { "dynamicRegistration": false },
                },
            },
            "initializationOptions": { "editorInfo": editor, "editorPluginInfo": plugin },
        });
        if let Err(e) = peer.client.request("initialize", init, INIT_TIMEOUT).await {
            let logs = peer.logs(ctx, 5).join("\n");
            peer.stop(ctx, false).await;
            return Err(fail(format!(
                "the Copilot language server did not start: {e}{}",
                if logs.is_empty() {
                    String::new()
                } else {
                    format!("\n{logs}")
                }
            )));
        }
        let _ = peer.client.notify("initialized", json!({}));
        if let Some(settings) = config.settings() {
            let _ = peer.client.notify(
                "workspace/didChangeConfiguration",
                json!({ "settings": settings }),
            );
        }
        tracing::info!(pid = ?peer.pid, "Copilot language server started");
        Ok(Self {
            peer,
            pushed,
            docs: Mutex::new(HashMap::new()),
            inflight: Mutex::new(HashMap::new()),
            items: Mutex::new(Items::default()),
            next: AtomicU64::new(1),
        })
    }

    pub(crate) fn peer(&self) -> &Arc<Peer> {
        &self.peer
    }

    /// Running state, sign-in state and the server's own status.
    pub(crate) fn status(&self, ctx: &ModuleContext) -> Value {
        let pushed = lock(&self.pushed);
        json!({
            "running": self.peer.alive(ctx),
            "pid": self.peer.pid,
            "uptime_ms": millis(self.peer.started_at.elapsed()),
            "idle_ms": millis(self.peer.idle()),
            "open_documents": lock(&self.docs).len(),
            "status": pushed.status,
            "sign_in_pending": pushed.finish.is_some(),
            "verification_uri": pushed.verification_uri,
        })
    }

    /// Starts the device flow. Returns the user code to show; the user then
    /// finishes it with [`Server::sign_in_finish`].
    pub(crate) async fn sign_in(&self) -> Result<Value, PluginError> {
        self.peer.touch();
        let r = self
            .peer
            .client
            .request("signIn", json!({}), REQUEST_TIMEOUT)
            .await
            .map_err(|e| fail(format!("Copilot sign-in failed: {e}")))?;
        let command = r.get("command").cloned();
        let uri = r
            .get("verificationUri")
            .or_else(|| r.get("verification_uri"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        {
            let mut pushed = lock(&self.pushed);
            pushed.finish.clone_from(&command);
            if uri.is_some() {
                pushed.verification_uri.clone_from(&uri);
            }
        }
        Ok(json!({
            "status": r.get("status"),
            "user": r.get("user"),
            "user_code": r.get("userCode"),
            "verification_uri": uri,
            "pending": command.is_some(),
        }))
    }

    /// Runs the command that waits for the user to finish signing in.
    pub(crate) async fn sign_in_finish(&self) -> Result<Value, PluginError> {
        let command = lock(&self.pushed).finish.take().ok_or_else(|| {
            fail("no Copilot sign-in is waiting; start one with ai.copilot.sign_in")
        })?;
        let _busy = self.peer.busy();
        let r = self
            .peer
            .client
            .request(
                "workspace/executeCommand",
                json!({
                    "command": command.get("command"),
                    "arguments": command.get("arguments").cloned().unwrap_or(json!([])),
                }),
                SIGN_IN_TIMEOUT,
            )
            .await
            .map_err(|e| fail(format!("Copilot sign-in did not finish: {e}")))?;
        lock(&self.pushed).verification_uri = None;
        Ok(r)
    }

    pub(crate) async fn sign_out(&self) -> Result<Value, PluginError> {
        self.peer.touch();
        lock(&self.pushed).finish = None;
        self.peer
            .client
            .request("signOut", json!({}), REQUEST_TIMEOUT)
            .await
            .map_err(|e| fail(format!("Copilot sign-out failed: {e}")))
    }

    /// Opens or updates a document; returns its URI and version.
    fn sync(&self, path: &Path, text: Option<String>) -> Result<(String, i64), PluginError> {
        let uri = path_to_uri(path);
        let mut docs = lock(&self.docs);
        if let Some(doc) = docs.get_mut(&uri) {
            if let Some(text) = text {
                let h = hash(&text);
                if h != doc.hash {
                    doc.version += 1;
                    doc.hash = h;
                    // A change without a range replaces the whole text,
                    // which every sync kind accepts.
                    let _ = self.peer.client.notify(
                        "textDocument/didChange",
                        json!({
                            "textDocument": { "uri": uri, "version": doc.version },
                            "contentChanges": [{ "text": text }],
                        }),
                    );
                }
            }
            return Ok((uri, doc.version));
        }
        let text = match text {
            Some(t) => t,
            None => std::fs::read_to_string(path)
                .map_err(|e| fail(format!("cannot read {}: {e}", path.display())))?,
        };
        let _ = self.peer.client.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": language_id(path),
                    "version": 1,
                    "text": text,
                },
            }),
        );
        docs.insert(
            uri.clone(),
            Doc {
                version: 1,
                hash: hash(&text),
            },
        );
        Ok((uri, 1))
    }

    /// Closes a document the editor closed.
    pub(crate) fn close(&self, path: &Path) -> bool {
        let uri = path_to_uri(path);
        if lock(&self.docs).remove(&uri).is_none() {
            return false;
        }
        if let Some((_, cancel)) = lock(&self.inflight).remove(&uri) {
            let _ = cancel.send(());
        }
        let _ = self.peer.client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
        true
    }

    fn keep(&self, item: Value) -> String {
        let id = format!("c{}", self.next.fetch_add(1, Ordering::Relaxed));
        let mut items = lock(&self.items);
        items.by_id.insert(id.clone(), item);
        items.order.push_back(id.clone());
        while items.order.len() > ITEMS_KEPT {
            if let Some(old) = items.order.pop_front() {
                items.by_id.remove(&old);
            }
        }
        id
    }

    fn item(&self, id: &str) -> Result<Value, PluginError> {
        lock(&self.items).by_id.get(id).cloned().ok_or_else(|| {
            fail(format!(
                "unknown completion `{id}` (too old, or from before a restart)"
            ))
        })
    }

    /// Asks for inline completions. A newer call for the same document
    /// answers this one with `superseded: true`.
    pub(crate) async fn complete(&self, p: CompleteParams) -> Result<Value, PluginError> {
        self.peer.touch();
        let (uri, version) = self.sync(&p.path, p.text)?;
        let generation = self.next.fetch_add(1, Ordering::Relaxed);
        let (cancel_tx, cancel_rx) = oneshot::channel();
        if let Some((_, older)) = lock(&self.inflight).insert(uri.clone(), (generation, cancel_tx))
        {
            let _ = older.send(());
        }
        let params = json!({
            "textDocument": { "uri": uri, "version": version },
            "position": { "line": p.line, "character": p.character },
            // LSP 3.18 InlineCompletionTriggerKind: 1 invoked, 2 automatic.
            "context": { "triggerKind": if p.invoked { 1 } else { 2 } },
            "formattingOptions": {
                "tabSize": p.tab_size.unwrap_or(4),
                "insertSpaces": p.insert_spaces.unwrap_or(true),
            },
        });
        let started = std::time::Instant::now();
        let request =
            self.peer
                .client
                .request("textDocument/inlineCompletion", params, COMPLETION_TIMEOUT);
        let answer = tokio::select! {
            r = request => Some(r),
            _ = cancel_rx => None,
        };
        {
            let mut inflight = lock(&self.inflight);
            if inflight.get(&uri).is_some_and(|(g, _)| *g == generation) {
                inflight.remove(&uri);
            }
        }
        let Some(answer) = answer else {
            return Ok(json!({ "items": [], "superseded": true }));
        };
        let answer = answer.map_err(|e| fail(format!("Copilot completion failed: {e}")))?;
        let list = match &answer {
            Value::Array(a) => a.clone(),
            v => v
                .get("items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        };
        let items: Vec<Value> = list
            .into_iter()
            .filter_map(|item| {
                let text = text_of(&item)?;
                let range = item.get("range").cloned().unwrap_or(Value::Null);
                let id = self.keep(item);
                Some(json!({ "id": id, "text": text, "range": range }))
            })
            .collect();
        Ok(json!({
            "items": items,
            "version": version,
            "ms": millis(started.elapsed()),
        }))
    }

    /// Tells the server a completion was shown (its telemetry and ranking).
    pub(crate) fn shown(&self, id: &str) -> Result<(), PluginError> {
        let item = self.item(id)?;
        self.peer
            .client
            .notify("textDocument/didShowCompletion", json!({ "item": item }))
            .map_err(|e| fail(e.to_string()))
    }

    /// Tells the server a completion was accepted, whole or its first
    /// `length` UTF-16 code units.
    pub(crate) async fn accepted(&self, id: &str, length: Option<u32>) -> Result<(), PluginError> {
        let item = self.item(id)?;
        self.peer.touch();
        if let Some(n) = length {
            return self
                .peer
                .client
                .notify(
                    "textDocument/didPartiallyAcceptCompletion",
                    json!({ "item": item, "acceptedLength": n }),
                )
                .map_err(|e| fail(e.to_string()));
        }
        let Some(command) = item.get("command").filter(|c| c.get("command").is_some()) else {
            return Ok(());
        };
        self.peer
            .client
            .request(
                "workspace/executeCommand",
                json!({
                    "command": command["command"],
                    "arguments": command.get("arguments").cloned().unwrap_or(json!([])),
                }),
                REQUEST_TIMEOUT,
            )
            .await
            .map(|_| ())
            .map_err(|e| fail(format!("Copilot did not take the acceptance: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_items() {
        assert!(Config::default().settings().is_none());
        let c = Config {
            proxy: Some("http://proxy:8080".into()),
            proxy_strict_ssl: Some(false),
            enterprise_uri: Some("https://ghe.example.com".into()),
        };
        assert_eq!(
            c.settings().unwrap(),
            json!({
                "http": { "proxy": "http://proxy:8080", "proxyStrictSSL": false },
                "github-enterprise": { "uri": "https://ghe.example.com" },
            })
        );
        assert_eq!(text_of(&json!({"insertText": "a"})).as_deref(), Some("a"));
        assert_eq!(
            text_of(&json!({"insertText": {"kind": "snippet", "value": "b$0"}})).as_deref(),
            Some("b$0")
        );
        assert_eq!(language_id(Path::new("A.kt")), "kotlin");
        assert_eq!(language_id(Path::new("x.unknown")), "plaintext");
    }
}
