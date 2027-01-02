//! Why a model of one's own does not answer, in a sentence with what to do
//! (ADR-0148). The providers answer alike in form and differ in the words; what
//! is not known is passed on in theirs, short and without the key.

use serde_json::Value;

use crate::own::{Connection, Kind, Model};

/// What of a provider's own words is shown.
const MOST: usize = 300;

/// Something went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Trouble {
    /// For the person.
    pub(crate) text: String,
    /// Asking again changes nothing.
    pub(crate) last: bool,
    /// For the window: `key`, `credit`, `many`, `model`, `long`, `tools`,
    /// `server`, `address`, `certificate`, `refused`, `limit`, `other`.
    pub(crate) what: &'static str,
}

impl Trouble {
    pub(crate) fn last(what: &'static str, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            last: true,
            what,
        }
    }

    fn passes(what: &'static str, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            last: false,
            what,
        }
    }
}

/// Words of a provider: one line, not long, without the key.
pub(crate) fn plain(text: &str, key: Option<&str>) -> String {
    let mut t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(k) = key.filter(|k| k.len() >= 4) {
        t = t.replace(k, "(the key)");
    }
    t.retain(|c| !c.is_control());
    if t.chars().count() > MOST {
        t = t.chars().take(MOST).collect::<String>() + "…";
    }
    t
}

/// The message, type and code of an error, wherever the maker puts them.
pub(crate) fn of_error(body: &Value) -> (String, String, String) {
    let e = match &body["error"] {
        Value::Null => body,
        e => e,
    };
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    if let Value::String(s) = e {
        return (s.clone(), String::new(), String::new());
    }
    let message = ["message", "detail", "msg"]
        .iter()
        .map(|k| text(&e[*k]))
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    (message, text(&e["type"]), text(&e["code"]))
}

fn any(text: &str, of: &[&str]) -> bool {
    of.iter().any(|w| text.contains(w))
}

/// What an answer that is none means.
pub(crate) fn of_answer(
    c: &Connection,
    model: Option<&Model>,
    status: u16,
    body: &str,
    key: Option<&str>,
) -> Trouble {
    let json: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let (message, kind, code) = of_error(&json);
    let said = plain(&message, key);
    let low = message.to_lowercase();
    let code = code.to_lowercase();
    let host = c.host();
    let name = model.map_or_else(|| "the model".to_owned(), |m| m.title().to_owned());
    let theirs = if said.is_empty() {
        String::new()
    } else {
        format!(" It says: {said}")
    };

    let credit = any(
        &code,
        &[
            "insufficient_quota",
            "credit_balance",
            "billing",
            "spend_limit_exceeded",
            "usage_limit_exceeded",
        ],
    ) || kind == "insufficient_quota"
        || any(
            &low,
            &[
                "credit balance",
                "insufficient credit",
                "exceeded your current quota",
            ],
        );
    if status == 402 || (credit && matches!(status, 400 | 403 | 429)) {
        return Trouble::last(
            "credit",
            format!(
                "There is no credit left at {host}, or a limit you set there is reached. Look at your account there, or choose another model.{theirs}"
            ),
        );
    }
    if status == 401 || (status == 403 && any(&low, &["api key", "api-key", "authentication"])) {
        return Trouble::last(
            "key",
            if key.is_some() {
                format!("{host} refused the key. Put in another one in Settings, Agents.{theirs}")
            } else {
                format!("{host} wants a key. Put it in in Settings, Agents.{theirs}")
            },
        );
    }
    if code == "context_length_exceeded"
        || status == 413
        || (status == 400
            && any(
                &low,
                &[
                    "context length",
                    "context window",
                    "context size",
                    "prompt is too long",
                    "too many tokens",
                    "maximum context",
                    "input length",
                ],
            ))
    {
        let reads = model.and_then(|m| m.reads).map_or_else(String::new, |r| {
            format!(", which reads {} tokens at once", thousands(r))
        });
        return Trouble::passes(
            "long",
            format!(
                "This session is too long for {name}{reads}. Compact it, begin a new one, or choose a model that reads more.{theirs}"
            ),
        );
    }
    if any(
        &low,
        &[
            "support tools",
            "support tool",
            "tool use is not supported",
            "support function",
        ],
    ) && matches!(status, 400 | 404 | 422 | 500)
    {
        return Trouble::last(
            "tools",
            format!(
                "{name} cannot use tools, so it cannot work as an agent. Choose another model, or mark it as one for questions only in Settings, Agents.{theirs}"
            ),
        );
    }
    if status == 404 {
        let about_model = any(&code, &["model_not_found", "deploymentnotfound"])
            || kind == "not_found_error"
            || low.contains("model")
            || low.contains("deployment");
        return if about_model {
            let get = match c.kind {
                Kind::Ollama => format!(
                    " Get it with `ollama pull {}`, or choose another one.",
                    model.map_or(name.as_str(), |m| m.id.as_str())
                ),
                Kind::Azure => " With Azure the name is that of your deployment.".to_owned(),
                _ => " Choose another one in Settings, Agents.".to_owned(),
            };
            Trouble::last(
                "model",
                format!("There is no model {name} at {host}.{get}{theirs}"),
            )
        } else {
            Trouble::last(
                "address",
                format!(
                    "{host} answers, but not at this address ({}). Look at the address in Settings, Agents; for most it ends in /v1.{theirs}",
                    c.address
                ),
            )
        };
    }
    if status == 429 {
        return Trouble::passes(
            "many",
            format!(
                "Too many requests at {host} just now. Wait a little and say it again.{theirs}"
            ),
        );
    }
    if status == 403 {
        return Trouble::last("refused", format!("{host} refuses this.{theirs}"));
    }
    if (300..400).contains(&status) {
        return Trouble::last(
            "address",
            format!(
                "{host} sends on to another address, and the key does not go there. Put the new address in in Settings, Agents."
            ),
        );
    }
    if status >= 500 {
        return Trouble::passes(
            "server",
            format!(
                "{host} has trouble of its own (HTTP {status}). Say it again in a moment.{theirs}"
            ),
        );
    }
    Trouble::last(
        "other",
        format!("{host} did not take the question (HTTP {status}).{theirs}"),
    )
}

/// Why there is no answer at all.
pub(crate) fn of_silence(c: &Connection, e: &ureq::Error) -> Trouble {
    use std::io::ErrorKind;
    let host = c.host();
    let start = match c.kind {
        Kind::Ollama => " Start Ollama, or look at the address in Settings, Agents.",
        Kind::Lmstudio => {
            " Start the server in LM Studio under Developer, or look at the address in Settings, Agents."
        }
        _ if c.here() => " Start the server, or look at the address in Settings, Agents.",
        _ => " Look at your network, or at the address in Settings, Agents.",
    };
    // The certificate of a company is told by the system in its own words.
    let text = e.to_string();
    let low = text.to_lowercase();
    if any(&low, &["certificate", "tls", "ssl", "handshake"]) {
        return Trouble::last(
            "certificate",
            format!(
                "The certificate of {host} is not trusted on this computer. If it is one of your company, add that company's certificate to those your system trusts. ({})",
                plain(&text, None)
            ),
        );
    }
    match e {
        ureq::Error::HostNotFound => {
            Trouble::last("address", format!("No server is called {host}.{start}"))
        }
        ureq::Error::Io(e) if e.kind() == ErrorKind::ConnectionRefused => {
            Trouble::last("server", format!("Nothing answers at {host}.{start}"))
        }
        ureq::Error::Timeout(_) => {
            Trouble::last("server", format!("{host} did not answer in time.{start}"))
        }
        _ => Trouble::passes(
            "server",
            format!(
                "The connection to {host} broke off. Say it again. ({})",
                plain(&text, None)
            ),
        ),
    }
}

/// 64,000.
pub(crate) fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(kind: &str, status: u16, body: Value) -> Trouble {
        let c = Connection::read(
            "x",
            &json!({ "kind": kind, "address": "https://llm.test/v1", "models": [{ "id": "m", "reads": 8192 }] }),
        )
        .unwrap();
        of_answer(
            &c,
            c.model("m"),
            status,
            &body.to_string(),
            Some("sk-12345"),
        )
    }

    #[test]
    fn what_the_makers_say_in_their_forms() {
        for (kind, status, body, what, last) in [
            (
                "openai",
                401,
                json!({ "error": { "message": "Incorrect API key provided: sk-12345.", "type": "invalid_request_error", "code": "invalid_api_key" } }),
                "key",
                true,
            ),
            (
                "anthropic",
                401,
                json!({ "type": "error", "error": { "type": "authentication_error", "message": "invalid x-api-key" } }),
                "key",
                true,
            ),
            (
                "anthropic",
                400,
                json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "Your credit balance is too low to access the Anthropic API." } }),
                "credit",
                true,
            ),
            (
                "openrouter",
                402,
                json!({ "error": { "code": 402, "message": "Insufficient credits" } }),
                "credit",
                true,
            ),
            (
                "openai",
                429,
                json!({ "error": { "message": "You exceeded your current quota", "type": "insufficient_quota", "code": "credit_balance_exhausted" } }),
                "credit",
                true,
            ),
            (
                "openai",
                429,
                json!({ "error": { "message": "Slow down", "type": "rate_limit_error", "code": "slow_down" } }),
                "many",
                false,
            ),
            (
                "ollama",
                404,
                json!({ "error": "model 'm' not found" }),
                "model",
                true,
            ),
            (
                "ollama",
                404,
                json!({ "error": { "message": "model \"m\" not found, try pulling it first", "type": "api_error", "param": null, "code": null } }),
                "model",
                true,
            ),
            (
                "azure",
                404,
                json!({ "error": { "code": "DeploymentNotFound", "message": "The API deployment for this resource does not exist." } }),
                "model",
                true,
            ),
            (
                "anthropic",
                404,
                json!({ "type": "error", "error": { "type": "not_found_error", "message": "model: m" } }),
                "model",
                true,
            ),
            ("other", 404, json!(null), "address", true),
            (
                "openai",
                400,
                json!({ "error": { "message": "This model's maximum context length is 8192 tokens.", "code": "context_length_exceeded" } }),
                "long",
                false,
            ),
            (
                "anthropic",
                400,
                json!({ "error": { "type": "invalid_request_error", "message": "prompt is too long: 210000 tokens > 200000 maximum" } }),
                "long",
                false,
            ),
            (
                "ollama",
                400,
                json!({ "error": { "message": "registry.ollama.ai/library/m does not support tools", "type": "invalid_request_error" } }),
                "tools",
                true,
            ),
            (
                "openrouter",
                404,
                json!({ "error": { "message": "No endpoints found that support tool use.", "code": 404 } }),
                "tools",
                true,
            ),
            (
                "openai",
                503,
                json!({ "error": { "message": "overloaded" } }),
                "server",
                false,
            ),
            ("other", 302, json!(null), "address", true),
            (
                "openai",
                403,
                json!({ "error": { "message": "Country not supported" } }),
                "refused",
                true,
            ),
            ("other", 422, json!({ "detail": "bad" }), "other", true),
        ] {
            let t = of(kind, status, body.clone());
            assert_eq!(
                (t.what, t.last),
                (what, last),
                "{status} {body}: {}",
                t.text
            );
            assert!(!t.text.contains("sk-12345"), "{}", t.text);
            assert!(t.text.contains("llm.test") || t.what == "long" || t.what == "tools");
        }
        assert!(
            of(
                "openai",
                400,
                json!({ "error": { "message": "maximum context length" } })
            )
            .text
            .contains("8,192")
        );
    }

    #[test]
    fn long_words_are_cut() {
        let t = of(
            "openai",
            500,
            json!({ "error": { "message": "é".repeat(5000) } }),
        );
        assert!(t.text.chars().count() < 500);
        assert_eq!(plain("a\n b\u{7}  c", None), "a b c");
        assert_eq!(
            (thousands(5), thousands(64_000), thousands(1_048_576)),
            ("5".into(), "64,000".into(), "1,048,576".into())
        );
    }
}
