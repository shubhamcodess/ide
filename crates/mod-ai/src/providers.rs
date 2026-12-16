//! The provider abstraction (northstar §15.1, §15.2).
//!
//! Two kinds, so a new AI tool plugs in without redesign:
//!
//! - a **completion provider** gives inline ghost text for a position in a
//!   document ([`Kind::Completion`]); today GitHub Copilot through its
//!   language server;
//! - an **agent provider** holds chat sessions with tool use
//!   ([`Kind::Agent`]); any process that speaks the Agent Client Protocol,
//!   GitHub Copilot's CLI first.
//!
//! Providers are named by vendor (`copilot`, or the id a user gives an ACP
//! agent). Org policy `ai.providers.allowed` (lockable, like any setting)
//! lists the vendors that may run; when it is unset every provider may.

use plugin_sdk::{ModuleContext, PluginError};
use serde::Serialize;
use serde_json::{Value, json};

use crate::peer::Command;

/// Setting: vendors allowed to run (org policy).
pub const ALLOWED: &str = "ai.providers.allowed";
/// Setting: the completion command line.
pub const COPILOT_COMMAND: &str = "ai.copilot.command";
/// Setting: extra environment for the language server, for example
/// `NODE_EXTRA_CA_CERTS` behind a corporate proxy.
pub const COPILOT_ENV: &str = "ai.copilot.env";
/// Setting: ACP agents, `{ "<id>": { "command": [...], "env": {...} } }`.
pub const AGENTS: &str = "ai.agents";

/// The vendor id of GitHub Copilot.
pub const COPILOT: &str = "copilot";

/// The kind of provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Inline completions.
    Completion,
    /// Chat and tool use.
    Agent,
}

/// A provider the module knows how to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    /// Vendor or agent id.
    pub id: String,
    /// Kind.
    pub kind: Kind,
    pub(crate) command: Command,
}

impl Provider {
    /// What a listing shows.
    #[must_use]
    pub fn describe(&self, allowed: bool) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "command": std::iter::once(&self.command.program)
                .chain(self.command.args.iter())
                .collect::<Vec<_>>(),
            "allowed": allowed,
        })
    }
}

/// Whether an id is a usable provider id.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The default Copilot language server command (npm
/// `@github/copilot-language-server`).
fn copilot_ls() -> Command {
    Command {
        program: "copilot-language-server".into(),
        args: vec!["--stdio".into()],
        env: std::collections::BTreeMap::new(),
    }
}

/// The default Copilot chat agent: the official Copilot CLI in ACP mode.
fn copilot_cli() -> Command {
    Command {
        program: "copilot".into(),
        args: vec!["--acp".into(), "--stdio".into()],
        env: std::collections::BTreeMap::new(),
    }
}

/// The completion provider, from settings.
#[must_use]
pub fn completion(setting: impl Fn(&str) -> Option<Value>) -> Provider {
    let mut command = setting(COPILOT_COMMAND)
        .as_ref()
        .and_then(Command::from_value)
        .unwrap_or_else(copilot_ls);
    if let Some(env) = setting(COPILOT_ENV) {
        command.env = env_of(&env);
    }
    Provider {
        id: COPILOT.into(),
        kind: Kind::Completion,
        command,
    }
}

fn env_of(v: &Value) -> std::collections::BTreeMap<String, String> {
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
        .collect()
}

/// Agent providers: the built-in Copilot CLI, then those in `ai.agents`
/// (which may replace it). Invalid entries are skipped with a warning.
#[must_use]
pub fn agents(setting: impl Fn(&str) -> Option<Value>) -> Vec<Provider> {
    let mut out = vec![Provider {
        id: COPILOT.into(),
        kind: Kind::Agent,
        command: copilot_cli(),
    }];
    let Some(Value::Object(map)) = setting(AGENTS) else {
        return out;
    };
    for (id, spec) in map {
        if !valid_id(&id) {
            tracing::warn!(agent = %id, "ignoring ACP agent with an invalid id");
            continue;
        }
        let Some(mut command) = spec.get("command").and_then(Command::from_value) else {
            tracing::warn!(agent = %id, "ignoring ACP agent without a command");
            continue;
        };
        if let Some(env) = spec.get("env") {
            command.env = env_of(env);
        }
        out.retain(|p| p.id != id);
        out.push(Provider {
            id,
            kind: Kind::Agent,
            command,
        });
    }
    out
}

/// Whether org policy lets a vendor run.
#[must_use]
pub fn allowed(setting: Option<Value>, id: &str) -> bool {
    match setting {
        Some(Value::Array(list)) => list.iter().any(|v| v.as_str() == Some(id)),
        _ => true,
    }
}

/// Refuses a provider the org has not allowed.
///
/// # Errors
/// The provider is not on the allowed list.
pub fn check(ctx: &ModuleContext, id: &str) -> Result<(), PluginError> {
    if allowed(ctx.setting(ALLOWED), id) {
        Ok(())
    } else {
        Err(PluginError::PermissionDenied {
            id: ctx.manifest().id.clone(),
            capability: format!("AI provider `{id}` (not in organisation policy `{ALLOWED}`)"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_merge_settings_and_policy_filters() {
        let settings = json!({
            "claude": { "command": ["claude-code-acp"], "env": { "A": "1" } },
            "copilot": { "command": "my-copilot" },
            "Bad Id": { "command": ["x"] },
            "nocmd": {},
        });
        let list = agents(|k| (k == AGENTS).then(|| settings.clone()));
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["claude", "copilot"]);
        assert_eq!(list[1].command.program, "my-copilot");
        assert_eq!(list[0].command.env.get("A").map(String::as_str), Some("1"));
        assert!(allowed(None, "anything"));
        assert!(allowed(Some(json!(["copilot"])), "copilot"));
        assert!(!allowed(Some(json!(["copilot"])), "claude"));
        assert_eq!(completion(|_| None).command.args, ["--stdio"]);
    }
}
