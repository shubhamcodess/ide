//! Turning message bytes into something readable, and back (northstar §13).
//!
//! `auto` tries, in order: a Schema Registry frame (Avro or JSON Schema), a
//! JSON object or array, text, and finally base64 for binary data.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::registry::{self, Kind};

use Format as Fmt;

/// How to read or write a key or value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    #[default]
    Auto,
    String,
    Json,
    /// Registry-framed Avro.
    Avro,
    /// Registry-framed JSON Schema.
    JsonSchema,
    /// Raw bytes shown as base64.
    Bytes,
}

/// A decoded key or value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Decoded {
    pub value: Value,
    pub format: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn plain(value: Value, format: &'static str) -> Decoded {
    Decoded {
        value,
        format,
        schema_id: None,
        note: None,
    }
}

fn bytes(data: &[u8]) -> Decoded {
    plain(Value::String(crate::base64::encode(data)), "bytes")
}

fn guess(data: &[u8]) -> Decoded {
    match std::str::from_utf8(data) {
        Ok(s) => {
            let t = s.trim_start();
            if (t.starts_with('{') || t.starts_with('['))
                && let Ok(v) = serde_json::from_str::<Value>(s)
            {
                return plain(v, "json");
            }
            plain(Value::String(s.to_owned()), "string")
        }
        Err(_) => bytes(data),
    }
}

fn framed(data: &[u8], reg: Option<&registry::Client>) -> Result<Decoded, String> {
    let (id, body) = registry::unframe(data).ok_or("the data has no schema registry header")?;
    let reg = reg.ok_or("this cluster has no schema registry")?;
    let schema = reg.by_id(id)?;
    let (value, format, note) = match schema.kind {
        Kind::Avro => {
            let parsed = schema.avro.as_ref().ok_or("schema not parsed")?;
            (parsed.decode(body)?, "avro", None)
        }
        Kind::Json => (
            serde_json::from_slice(body).map_err(|e| format!("not JSON after the header: {e}"))?,
            "json-schema",
            None,
        ),
        Kind::Protobuf => (
            Value::String(crate::base64::encode(body)),
            "protobuf",
            Some("Protobuf messages are shown as base64 for now".to_owned()),
        ),
    };
    Ok(Decoded {
        value,
        format,
        schema_id: Some(id),
        note,
    })
}

/// Decodes a key or value; never fails (problems become a note).
#[must_use]
pub fn decode(data: Option<&[u8]>, fmt: Format, reg: Option<&registry::Client>) -> Decoded {
    let Some(data) = data else {
        return plain(Value::Null, "null");
    };
    let with_note = |mut d: Decoded, note: String| {
        d.note = Some(note);
        d
    };
    match fmt {
        Fmt::Auto if registry::unframe(data).is_some() && reg.is_some() => {
            match framed(data, reg) {
                Ok(d) => d,
                Err(e) => with_note(guess(data), e),
            }
        }
        Fmt::Auto => guess(data),
        Fmt::String => plain(
            Value::String(String::from_utf8_lossy(data).into_owned()),
            "string",
        ),
        Fmt::Json => match serde_json::from_slice(data) {
            Ok(v) => plain(v, "json"),
            Err(e) => with_note(guess(data), format!("not JSON: {e}")),
        },
        Fmt::Avro | Fmt::JsonSchema => match framed(data, reg) {
            Ok(d) => d,
            Err(e) => with_note(bytes(data), e),
        },
        Fmt::Bytes => bytes(data),
    }
}

/// Text that filters match against.
#[must_use]
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Encodes a key or value for producing. `null` is a tombstone (no bytes).
///
/// # Errors
/// The value does not fit the format or the subject's schema.
pub fn encode(
    v: &Value,
    fmt: Format,
    subject: &str,
    reg: Option<&registry::Client>,
) -> Result<Option<Vec<u8>>, String> {
    if v.is_null() {
        return Ok(None);
    }
    let raw = |v: &Value| match v {
        Value::String(s) => s.clone().into_bytes(),
        other => other.to_string().into_bytes(),
    };
    Ok(Some(match fmt {
        Fmt::Auto | Fmt::String => raw(v),
        Fmt::Json => match v {
            Value::String(s) => {
                serde_json::from_str::<Value>(s).map_err(|e| format!("not JSON: {e}"))?;
                s.clone().into_bytes()
            }
            other => other.to_string().into_bytes(),
        },
        Fmt::Bytes => crate::base64::decode(v.as_str().ok_or("bytes are given as base64 text")?)
            .ok_or("not valid base64")?,
        Fmt::Avro | Fmt::JsonSchema => {
            let reg = reg.ok_or("this cluster has no schema registry")?;
            let schema = reg.latest(subject)?;
            let body = match (fmt, schema.kind) {
                (Fmt::Avro, Kind::Avro) => {
                    let parsed = schema.avro.as_ref().ok_or("schema not parsed")?;
                    // Text holding JSON is taken as that JSON.
                    let parsed_v;
                    let input = match v {
                        Value::String(s) if s.trim_start().starts_with('{') => {
                            parsed_v =
                                serde_json::from_str::<Value>(s).map_err(|e| e.to_string())?;
                            &parsed_v
                        }
                        other => other,
                    };
                    parsed
                        .encode(input)
                        .map_err(|e| format!("{subject}: {e}"))?
                }
                (Fmt::JsonSchema, Kind::Json) => raw(v),
                (_, k) => {
                    return Err(format!("the latest schema of {subject} is {}", k.name()));
                }
            };
            registry::frame(schema.id, &body)
        }
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use serde_json::json;

    use super::*;

    #[test]
    fn auto_guesses_json_text_and_bytes() {
        assert_eq!(
            decode(Some(br#"{"a":1}"#), Fmt::Auto, None).value,
            json!({"a": 1})
        );
        assert_eq!(decode(Some(br#"{"a":1}"#), Fmt::Auto, None).format, "json");
        assert_eq!(
            decode(Some(b"42"), Fmt::Auto, None).format,
            "string",
            "numbers stay text"
        );
        assert_eq!(decode(Some(b"{not json"), Fmt::Auto, None).format, "string");
        assert_eq!(
            decode(Some(&[0xff, 0xfe]), Fmt::Auto, None).value,
            json!("//4=")
        );
        assert_eq!(decode(None, Fmt::Auto, None).value, Value::Null);
        // A frame without a registry is just bytes.
        assert_eq!(
            decode(Some(&[0, 0, 0, 0, 1, 0xff]), Fmt::Auto, None).format,
            "bytes"
        );
        let d = decode(Some(&[0, 0, 0, 0, 1, 2]), Fmt::Avro, None);
        assert!(d.note.unwrap().contains("no schema registry"));
        let d = decode(Some(b"nope"), Fmt::Json, None);
        assert!(d.note.unwrap().contains("not JSON"));
    }

    #[test]
    fn encoding() {
        assert_eq!(
            encode(&json!({"a": 1}), Fmt::Auto, "t-value", None)
                .unwrap()
                .unwrap(),
            br#"{"a":1}"#
        );
        assert_eq!(
            encode(&json!("hi"), Fmt::String, "t-value", None)
                .unwrap()
                .unwrap(),
            b"hi"
        );
        assert!(encode(&json!("{x"), Fmt::Json, "t-value", None).is_err());
        assert_eq!(
            encode(&json!("aGk="), Fmt::Bytes, "t-value", None)
                .unwrap()
                .unwrap(),
            b"hi"
        );
        assert_eq!(
            encode(&Value::Null, Fmt::String, "t-value", None).unwrap(),
            None
        );
        assert!(
            encode(&json!({}), Fmt::Avro, "t-value", None)
                .unwrap_err()
                .contains("registry")
        );
    }
}
