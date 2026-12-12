//! Transport-independent JSON-RPC 2.0 routing. The WebSocket server, the
//! future Tauri IPC bridge and a CLI all feed the same [`Router`].

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// JSON-RPC error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[error("{message} ({code})")]
pub struct RpcError {
    /// Error code.
    pub code: i64,
    /// Human-readable message.
    pub message: String,
    /// Optional structured detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    /// Invalid JSON.
    pub const PARSE: i64 = -32700;
    /// Not a valid request object.
    pub const INVALID_REQUEST: i64 = -32600;
    /// Unknown method.
    pub const METHOD_NOT_FOUND: i64 = -32601;
    /// Bad params.
    pub const INVALID_PARAMS: i64 = -32602;
    /// Server-side failure.
    pub const INTERNAL: i64 = -32603;
    /// Not authenticated.
    pub const UNAUTHORIZED: i64 = -32001;
    /// Refused by policy or permission.
    pub const FORBIDDEN: i64 = -32003;
    /// Target not found.
    pub const NOT_FOUND: i64 = -32004;

    /// Builds an error.
    #[must_use]
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// Bad params.
    #[must_use]
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(Self::INVALID_PARAMS, message)
    }

    /// Internal failure.
    #[must_use]
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(Self::INTERNAL, message)
    }
}

/// Boxed handler future.
pub type HandlerFuture = Pin<Box<dyn Future<Output = Result<Value, RpcError>> + Send>>;
type Handler = Arc<dyn Fn(Value) -> HandlerFuture + Send + Sync>;

/// Method table.
#[derive(Default, Clone)]
pub struct Router {
    methods: BTreeMap<String, Handler>,
}

impl std::fmt::Debug for Router {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Router")
            .field("methods", &self.methods.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// Deserialises params into `T`, mapping failures to `INVALID_PARAMS`.
///
/// # Errors
/// [`RpcError::invalid_params`].
pub fn params<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, RpcError> {
    let value = if value.is_null() { json!({}) } else { value };
    serde_json::from_value(value).map_err(|e| RpcError::invalid_params(e.to_string()))
}

impl Router {
    /// Empty router.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `method`. Later registrations replace earlier ones.
    pub fn register<F, Fut>(&mut self, method: &str, handler: F)
    where
        F: Fn(Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value, RpcError>> + Send + 'static,
    {
        self.methods
            .insert(method.to_owned(), Arc::new(move |p| Box::pin(handler(p))));
    }

    /// Registered method names.
    #[must_use]
    pub fn methods(&self) -> Vec<String> {
        self.methods.keys().cloned().collect()
    }

    /// Calls a method directly.
    ///
    /// # Errors
    /// Unknown method or the handler's error.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let Some(handler) = self.methods.get(method) else {
            return Err(RpcError::new(
                RpcError::METHOD_NOT_FOUND,
                format!("unknown method `{method}`"),
            ));
        };
        handler(params).await
    }

    /// Handles one JSON-RPC message (single or batch). Returns the response
    /// text, or `None` when nothing must be sent (notifications).
    pub async fn handle_text(&self, text: &str) -> Option<String> {
        let parsed: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => {
                return Some(error_response(
                    Value::Null,
                    RpcError::new(RpcError::PARSE, e.to_string()),
                ));
            }
        };
        match parsed {
            Value::Array(items) if !items.is_empty() => {
                let mut out = Vec::new();
                for item in items {
                    if let Some(resp) = self.handle_value(item).await {
                        out.push(resp);
                    }
                }
                if out.is_empty() {
                    None
                } else {
                    Some(format!("[{}]", out.join(",")))
                }
            }
            other => self.handle_value(other).await,
        }
    }

    async fn handle_value(&self, value: Value) -> Option<String> {
        let id = value.get("id").cloned();
        let valid = value.get("jsonrpc") == Some(&json!("2.0"))
            && value.get("method").is_some_and(Value::is_string)
            && id
                .as_ref()
                .is_none_or(|i| i.is_string() || i.is_number() || i.is_null());
        if !valid {
            return Some(error_response(
                id.unwrap_or(Value::Null),
                RpcError::new(RpcError::INVALID_REQUEST, "not a JSON-RPC 2.0 request"),
            ));
        }
        let method = value
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let params = value.get("params").cloned().unwrap_or(Value::Null);
        let result = self.call(&method, params).await;
        let id = id?; // notification: no response
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string(),
            Err(err) => error_response(id, err),
        })
    }
}

/// Serialises an error response.
#[must_use]
pub fn error_response(id: Value, error: RpcError) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn router() -> Router {
        let mut r = Router::new();
        r.register("math.add", |p: Value| async move {
            let (a, b): (i64, i64) = params(p)?;
            Ok(json!(a + b))
        });
        r
    }

    #[tokio::test]
    async fn dispatch_errors_notifications_and_batches() {
        let r = router();
        let ok = r
            .handle_text(r#"{"jsonrpc":"2.0","id":1,"method":"math.add","params":[2,3]}"#)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&ok).unwrap()["result"],
            json!(5)
        );
        let bad = r
            .handle_text(r#"{"jsonrpc":"2.0","id":2,"method":"math.add","params":"x"}"#)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&bad).unwrap()["error"]["code"],
            json!(RpcError::INVALID_PARAMS)
        );
        let missing = r
            .handle_text(r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#)
            .await
            .unwrap();
        assert!(missing.contains("-32601"));
        assert!(
            r.handle_text(r#"{"jsonrpc":"2.0","method":"math.add","params":[1,1]}"#)
                .await
                .is_none()
        );
        assert!(r.handle_text("{not json").await.unwrap().contains("-32700"));
        let batch = r
            .handle_text(r#"[{"jsonrpc":"2.0","id":1,"method":"math.add","params":[1,2]},{"jsonrpc":"1.0","id":2}]"#)
            .await
            .unwrap();
        let batch: Vec<Value> = serde_json::from_str(&batch).unwrap();
        assert_eq!(batch.len(), 2);
    }
}
