//! Speaks MCP with one server, in the version that it knows: the one of 2026
//! without sessions, or those before it, which begin with `initialize`.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::wire::{Http, Line, Trouble, head};

const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
/// How long a server may take to say what it is.
const HELLO: Duration = Duration::from_secs(60);
/// One that does not know our first question may stay silent.
const FIRST: Duration = Duration::from_secs(10);
const LISTS: Duration = Duration::from_secs(60);
const PAGES: usize = 100;

/// What a server said about itself. Holds no secret of ours.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Told {
    /// For which server this was: see `Server::mark`.
    #[serde(default)]
    pub(crate) mark: String,
    #[serde(default)]
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) info: Value,
    #[serde(default)]
    pub(crate) capabilities: Value,
    #[serde(default)]
    pub(crate) instructions: String,
    #[serde(default)]
    pub(crate) tools: Vec<Value>,
    #[serde(default)]
    pub(crate) prompts: Vec<Value>,
    #[serde(default)]
    pub(crate) resources: Vec<Value>,
    #[serde(default)]
    pub(crate) templates: Vec<Value>,
}

#[derive(Debug, Clone)]
pub(crate) enum Way {
    Line(Arc<Line>),
    Http(Arc<Http>),
}

#[derive(Debug)]
pub(crate) struct Client {
    way: Way,
    modern: bool,
    pub(crate) told: Told,
}

fn me() -> Value {
    json!({ "name": "workbench", "title": core_product::DISPLAY_NAME, "version": core_product::VERSION })
}

/// The headers that say again what is in the message, for those on the way.
fn heads(method: &str, params: &Value, told: &Told) -> Vec<(String, String)> {
    let mut out = vec![("Mcp-Method".to_owned(), method.to_owned())];
    let name = match method {
        "tools/call" | "prompts/get" => params["name"].as_str(),
        "resources/read" => params["uri"].as_str(),
        _ => None,
    };
    if let Some(n) = name {
        out.push(("Mcp-Name".to_owned(), head(n)));
    }
    if method == "tools/call" {
        let tool = told.tools.iter().find(|t| t["name"] == params["name"]);
        let props = tool.and_then(|t| t["inputSchema"]["properties"].as_object());
        for (key, p) in props.into_iter().flatten() {
            let Some(header) = p["x-mcp-header"].as_str() else {
                continue;
            };
            let value = match &params["arguments"][key] {
                Value::String(s) => head(s),
                Value::Null | Value::Array(_) | Value::Object(_) => continue,
                other => other.to_string(),
            };
            out.push((format!("Mcp-Param-{header}"), value));
        }
    }
    out
}

/// Whether an answer over HTTP says that the older way may be spoken there.
fn older(e: &Trouble) -> bool {
    matches!(
        e,
        Trouble::Status {
            status: 400 | 404 | 405 | 406 | 415 | 501,
            ..
        }
    )
}

impl Told {
    /// Whether it spoke a version before that of 2026.
    pub(crate) fn is_old(&self) -> bool {
        !self.version.is_empty() && self.version != MODERN
    }
}

impl Client {
    async fn put(&self, method: &str, mut params: Value, most: Duration) -> Result<Value, Trouble> {
        if self.modern {
            if !params.is_object() {
                params = json!({});
            }
            let meta = &mut params["_meta"];
            if !meta.is_object() {
                *meta = json!({});
            }
            meta["io.modelcontextprotocol/protocolVersion"] = json!(MODERN);
            meta["io.modelcontextprotocol/clientCapabilities"] = json!({});
            meta["io.modelcontextprotocol/clientInfo"] = me();
        }
        match &self.way {
            Way::Line(l) => l.ask(method, params, most).await,
            Way::Http(h) => {
                let more = if self.modern {
                    heads(method, &params, &self.told)
                } else {
                    Vec::new()
                };
                h.ask(method, params, more, most).await
            }
        }
    }

    /// Finds out what a server speaks, and all that it offers. One that is
    /// known to be `old` is not asked in the newer way first.
    pub(crate) async fn meet(way: Way, mark: String, old: bool) -> Result<Self, Trouble> {
        let mut c = Self {
            way,
            modern: true,
            told: Told {
                mark,
                ..Told::default()
            },
        };
        if old {
            c.initialize().await?;
            c.lists().await?;
            return Ok(c);
        }
        if let Way::Http(h) = &c.way {
            h.speak(MODERN);
        }
        match c.put("server/discover", json!({}), FIRST).await {
            Ok(v)
                if v["supportedVersions"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|x| x == MODERN)) =>
            {
                c.told.version = MODERN.to_owned();
                c.told.info = v["_meta"]["io.modelcontextprotocol/serverInfo"].clone();
                c.heard(&v);
            }
            Err(e @ (Trouble::SignIn(_) | Trouble::Gone(_))) => return Err(e),
            // A server that only answers its own first word is an older one.
            Ok(_) | Err(_) => c.initialize().await?,
        }
        c.lists().await?;
        Ok(c)
    }

    fn heard(&mut self, v: &Value) {
        self.told.capabilities = v["capabilities"].clone();
        v["instructions"]
            .as_str()
            .unwrap_or_default()
            .clone_into(&mut self.told.instructions);
    }

    /// The first word of the versions before 2026.
    pub(crate) async fn initialize(&mut self) -> Result<(), Trouble> {
        self.modern = false;
        if let Way::Http(h) = &self.way {
            h.speak(LEGACY);
        }
        let hello = json!({ "protocolVersion": LEGACY, "capabilities": {}, "clientInfo": me() });
        let v = self.put("initialize", hello, HELLO).await?;
        let version = v["protocolVersion"].as_str().unwrap_or(LEGACY).to_owned();
        self.told.info = v["serverInfo"].clone();
        self.heard(&v);
        match &self.way {
            Way::Line(l) => l.tell("notifications/initialized", json!({})),
            Way::Http(h) => {
                h.speak(&version);
                h.tell("notifications/initialized").await;
            }
        }
        self.told.version = version;
        Ok(())
    }

    /// Whether the older way is worth a try after this.
    pub(crate) fn try_older(e: &Trouble) -> bool {
        older(e)
    }

    async fn list(&self, method: &str, key: &str) -> Result<Vec<Value>, Trouble> {
        let mut out = Vec::new();
        let mut cursor = Value::Null;
        for _ in 0..PAGES {
            let ask = if cursor.is_null() {
                json!({})
            } else {
                json!({ "cursor": cursor })
            };
            let mut v = match self.put(method, ask, LISTS).await {
                Ok(v) => v,
                // Said to have them, but knows no list.
                Err(Trouble::Says { code: -32601, .. }) => break,
                Err(e) => return Err(e),
            };
            if let Value::Array(a) = v[key].take() {
                out.extend(a);
            }
            cursor = v["nextCursor"].take();
            if cursor.is_null() {
                break;
            }
        }
        Ok(out)
    }

    async fn lists(&mut self) -> Result<(), Trouble> {
        let has = |k: &str| self.told.capabilities.get(k).is_some_and(|v| !v.is_null());
        let (tools, prompts, resources) = (has("tools"), has("prompts"), has("resources"));
        if tools {
            self.told.tools = self.list("tools/list", "tools").await?;
        }
        if prompts {
            self.told.prompts = self.list("prompts/list", "prompts").await?;
        }
        if resources {
            self.told.resources = self.list("resources/list", "resources").await?;
            self.told.templates = self
                .list("resources/templates/list", "resourceTemplates")
                .await?;
        }
        Ok(())
    }

    /// Asks something for an agent, as the agents speak it.
    pub(crate) async fn ask(
        &self,
        method: &str,
        params: Value,
        most: Duration,
    ) -> Result<Value, Trouble> {
        let mut v = self.put(method, params, most).await?;
        if v["resultType"] == "input_required" {
            return Err(Trouble::Gone(
                "it asks the person for something more, which cannot be answered here yet"
                    .to_owned(),
            ));
        }
        if let Some(o) = v.as_object_mut() {
            for k in ["resultType", "ttlMs", "cacheScope"] {
                o.remove(k);
            }
        }
        Ok(v)
    }

    pub(crate) fn is_gone(&self) -> bool {
        match &self.way {
            Way::Line(l) => l.is_gone(),
            Way::Http(_) => false,
        }
    }

    pub(crate) fn close(&self) {
        match &self.way {
            Way::Line(l) => l.close(),
            Way::Http(h) => h.close(),
        }
    }

    pub(crate) fn way(&self) -> &Way {
        &self.way
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_repeat_what_a_message_asks() {
        let told = Told {
            tools: vec![json!({ "name": "q", "inputSchema": { "properties": {
                "region": { "type": "string", "x-mcp-header": "Region" }, "n": { "type": "integer" } } } })],
            ..Told::default()
        };
        let h = heads(
            "tools/call",
            &json!({ "name": "q", "arguments": { "region": "eu", "n": 1 } }),
            &told,
        );
        let want = [
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "q"),
            ("Mcp-Param-Region", "eu"),
        ];
        assert_eq!(h, want.map(|(a, b)| (a.to_owned(), b.to_owned())));
    }
}
