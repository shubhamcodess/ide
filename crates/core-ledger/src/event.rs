//! Ledger event types and the on-disk line format.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::LedgerError;

/// Current schema version of the ledger envelope (`v`). Bumped only with an
/// ADR and a forward migration (rule C5).
pub const ENVELOPE_VERSION: u32 = 1;

/// Maximum serialized size of one event's `data`, in bytes. Ledger events
/// hold references and metadata, never file contents (northstar §6.3).
pub const MAX_DATA_BYTES: usize = 64 * 1024;

/// Who caused an event: `user`, `system`, `agent:<id>` or `plugin:<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Actor(String);

impl Actor {
    /// The human user.
    #[must_use]
    pub fn user() -> Self {
        Self("user".to_owned())
    }

    /// The product itself (kernel, supervisor, ...).
    #[must_use]
    pub fn system() -> Self {
        Self("system".to_owned())
    }

    /// An AI agent, for example `agent:copilot`.
    #[must_use]
    pub fn agent(id: &str) -> Self {
        Self(format!("agent:{id}"))
    }

    /// A plugin / module, for example `plugin:com.example.db`.
    #[must_use]
    pub fn plugin(id: &str) -> Self {
        Self(format!("plugin:{id}"))
    }

    /// Parses and validates an actor string.
    ///
    /// # Errors
    /// Returns [`LedgerError::InvalidEvent`] for unknown actor kinds.
    pub fn parse(raw: &str) -> Result<Self, LedgerError> {
        let ok = raw == "user"
            || raw == "system"
            || raw.strip_prefix("agent:").is_some_and(|id| !id.is_empty())
            || raw.strip_prefix("plugin:").is_some_and(|id| !id.is_empty());
        if ok {
            Ok(Self(raw.to_owned()))
        } else {
            Err(LedgerError::InvalidEvent(format!("unknown actor `{raw}`")))
        }
    }

    /// String form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An event to be appended. The ledger assigns `seq`, `ts` and `sum`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventDraft {
    /// Optional workspace scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws: Option<String>,
    /// Who caused the event.
    pub actor: Actor,
    /// Owning module namespace, for example `git`.
    pub module: String,
    /// Namespaced event type; must start with `<module>.`.
    #[serde(rename = "type")]
    pub event_type: String,
    /// Event payload: references and metadata only.
    #[serde(default)]
    pub data: Value,
    /// Optional correlation id linking events of one operation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corr: Option<String>,
}

impl EventDraft {
    /// Convenience constructor.
    #[must_use]
    pub fn new(actor: Actor, module: &str, event_type: &str, data: Value) -> Self {
        Self {
            ws: None,
            actor,
            module: module.to_owned(),
            event_type: event_type.to_owned(),
            data,
            corr: None,
        }
    }

    /// Sets the workspace scope.
    #[must_use]
    pub fn in_workspace(mut self, ws: &str) -> Self {
        self.ws = Some(ws.to_owned());
        self
    }

    /// Sets the correlation id.
    #[must_use]
    pub fn correlated(mut self, corr: &str) -> Self {
        self.corr = Some(corr.to_owned());
        self
    }

    /// Validates naming rules and size limits.
    ///
    /// # Errors
    /// Returns [`LedgerError::InvalidEvent`] describing the first violation.
    pub fn validate(&self) -> Result<(), LedgerError> {
        if !is_namespace(&self.module) {
            return Err(LedgerError::InvalidEvent(format!(
                "module `{}` must be lower-case [a-z0-9_-]",
                self.module
            )));
        }
        let rest = self
            .event_type
            .strip_prefix(&self.module)
            .and_then(|r| r.strip_prefix('.'));
        match rest {
            Some(r) if !r.is_empty() && r.split('.').all(is_namespace) => {}
            _ => {
                return Err(LedgerError::InvalidEvent(format!(
                    "event type `{}` must be namespaced as `{}.<name>`",
                    self.event_type, self.module
                )));
            }
        }
        Actor::parse(self.actor.as_str())?;
        let size = serde_json::to_vec(&self.data)?.len();
        if size > MAX_DATA_BYTES {
            return Err(LedgerError::InvalidEvent(format!(
                "event data is {size} bytes; the limit is {MAX_DATA_BYTES}"
            )));
        }
        Ok(())
    }
}

fn is_namespace(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// A committed, sequenced ledger event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEvent {
    /// Envelope schema version.
    pub v: u32,
    /// Global, gap-free sequence number starting at 1.
    pub seq: u64,
    /// UTC timestamp, RFC 3339 with millisecond precision.
    pub ts: String,
    /// Optional workspace scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws: Option<String>,
    /// Who caused the event.
    pub actor: Actor,
    /// Owning module namespace.
    pub module: String,
    /// Namespaced event type.
    #[serde(rename = "type")]
    pub event_type: String,
    /// Payload.
    #[serde(default)]
    pub data: Value,
    /// Optional correlation id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corr: Option<String>,
}

const SUM_PREFIX: &str = ",\"sum\":\"crc32c:";
const SUM_SUFFIX: &str = "\"}";
const SUM_HEX_LEN: usize = 8;

/// Encodes an event as one ledger line (without the trailing newline).
///
/// The checksum covers the exact bytes of the event body, so verification
/// never depends on re-serialising JSON.
pub(crate) fn encode_line(event: &LedgerEvent) -> Result<String, LedgerError> {
    let body = serde_json::to_string(event)?;
    let sum = crc32c::crc32c(body.as_bytes());
    let Some(open) = body.strip_suffix('}') else {
        return Err(LedgerError::InvalidEvent(
            "event did not serialise to an object".to_owned(),
        ));
    };
    Ok(format!("{open}{SUM_PREFIX}{sum:08x}{SUM_SUFFIX}"))
}

/// Why a line failed to decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LineFault {
    MissingChecksum,
    ChecksumMismatch,
    Malformed(String),
}

impl std::fmt::Display for LineFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingChecksum => f.write_str("missing checksum"),
            Self::ChecksumMismatch => f.write_str("checksum mismatch"),
            Self::Malformed(m) => write!(f, "malformed event: {m}"),
        }
    }
}

/// Decodes and verifies one ledger line.
pub(crate) fn decode_line(line: &str) -> Result<LedgerEvent, LineFault> {
    let Some(without_suffix) = line.strip_suffix(SUM_SUFFIX) else {
        return Err(LineFault::MissingChecksum);
    };
    let split = without_suffix
        .len()
        .checked_sub(SUM_PREFIX.len() + SUM_HEX_LEN)
        .ok_or(LineFault::MissingChecksum)?;
    let (open, tail) = without_suffix
        .split_at_checked(split)
        .ok_or(LineFault::MissingChecksum)?;
    let hex = tail
        .strip_prefix(SUM_PREFIX)
        .ok_or(LineFault::MissingChecksum)?;
    let expected = u32::from_str_radix(hex, 16).map_err(|_| LineFault::MissingChecksum)?;
    let body = format!("{open}}}");
    if crc32c::crc32c(body.as_bytes()) != expected {
        return Err(LineFault::ChecksumMismatch);
    }
    serde_json::from_str(&body).map_err(|e| LineFault::Malformed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> LedgerEvent {
        LedgerEvent {
            v: 1,
            seq: 7,
            ts: "2026-12-12T11:52:03.120Z".to_owned(),
            ws: Some("ws_payments".to_owned()),
            actor: Actor::user(),
            module: "git".to_owned(),
            event_type: "git.worktree.created".to_owned(),
            data: json!({"repo": "acme/router", "nested": {"b": 1, "a": [1.5, "x"]}}),
            corr: Some("op_1".to_owned()),
        }
    }

    #[test]
    fn line_round_trips() {
        let line = encode_line(&sample()).unwrap();
        assert!(line.ends_with("\"}"));
        assert!(line.contains("\"sum\":\"crc32c:"));
        assert_eq!(decode_line(&line).unwrap(), sample());
    }

    #[test]
    fn tampering_is_detected() {
        let line = encode_line(&sample()).unwrap().replace("acme", "evil");
        assert_eq!(decode_line(&line), Err(LineFault::ChecksumMismatch));
        assert_eq!(decode_line("{\"v\":1}"), Err(LineFault::MissingChecksum));
        assert!(decode_line("").is_err());
    }

    #[test]
    fn validation_rules() {
        let ok = EventDraft::new(Actor::user(), "git", "git.commit.created", json!({}));
        assert!(ok.validate().is_ok());
        let bad_ns = EventDraft::new(Actor::user(), "git", "run.started", json!({}));
        assert!(bad_ns.validate().is_err());
        let bad_mod = EventDraft::new(Actor::user(), "Git", "Git.x", json!({}));
        assert!(bad_mod.validate().is_err());
        let big = EventDraft::new(
            Actor::user(),
            "git",
            "git.x",
            json!("a".repeat(MAX_DATA_BYTES + 1)),
        );
        assert!(big.validate().is_err());
        assert!(Actor::parse("agent:").is_err());
        assert!(Actor::parse("agent:copilot").is_ok());
    }
}
