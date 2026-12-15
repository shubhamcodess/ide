//! Shapes for navigation answers: hierarchy items, calls and signature help,
//! turned from LSP JSON into the module's plain form.

use core_lsp::uri_to_path;
use serde_json::{Value, json};

/// LSP `SymbolKind` names, index = kind number.
const SYMBOL_KINDS: &[&str] = &[
    "",
    "file",
    "module",
    "namespace",
    "package",
    "class",
    "method",
    "property",
    "field",
    "constructor",
    "enum",
    "interface",
    "function",
    "variable",
    "constant",
    "string",
    "number",
    "boolean",
    "array",
    "object",
    "key",
    "null",
    "enum_member",
    "struct",
    "event",
    "operator",
    "type_parameter",
];

/// The name of an LSP symbol kind number.
#[must_use]
pub fn kind_name(kind: Option<u64>) -> &'static str {
    kind.and_then(|k| usize::try_from(k).ok())
        .and_then(|k| SYMBOL_KINDS.get(k).copied())
        .filter(|k| !k.is_empty())
        .unwrap_or("unknown")
}

/// A call or type hierarchy item in plain form. The original item is kept
/// under `item`, to be passed back to expand it.
#[must_use]
pub fn item(raw: &Value) -> Value {
    let uri = raw.get("uri").and_then(Value::as_str).unwrap_or_default();
    json!({
        "name": raw.get("name"),
        "kind": kind_name(raw.get("kind").and_then(Value::as_u64)),
        "detail": raw.get("detail"),
        "path": uri_to_path(uri),
        "range": raw.get("range"),
        "selection": raw.get("selectionRange"),
        "item": raw,
    })
}

/// Items of a `prepare...Hierarchy` answer.
#[must_use]
pub fn items(v: &Value) -> Vec<Value> {
    v.as_array()
        .map(|a| a.iter().map(item).collect())
        .unwrap_or_default()
}

/// Calls of an `incomingCalls` (`from`) or `outgoingCalls` (`to`) answer.
#[must_use]
pub fn calls(v: &Value, side: &str) -> Vec<Value> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let other = c.get(side)?;
                    Some(json!({
                        "item": item(other),
                        "ranges": c.get("fromRanges").cloned().unwrap_or(json!([])),
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn doc_text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Object(o) => o
            .get("value")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        _ => None,
    }
}

/// The substring of `s` between UTF-16 offsets `start` and `end`.
fn utf16_slice(s: &str, start: u64, end: u64) -> Option<String> {
    let mut unit = 0_u64;
    let mut from = None;
    let mut to = None;
    for (byte, ch) in s.char_indices() {
        if unit == start {
            from = Some(byte);
        }
        if unit == end {
            to = Some(byte);
        }
        unit += u64::try_from(ch.len_utf16()).unwrap_or(1);
    }
    if unit == start {
        from = Some(s.len());
    }
    if unit == end {
        to = Some(s.len());
    }
    s.get(from?..to?).map(str::to_owned)
}

/// UTF-16 offsets of the first `needle` in `s`.
fn utf16_find(s: &str, needle: &str) -> Option<(u64, u64)> {
    let byte = s.find(needle)?;
    let start: usize = s.get(..byte)?.encode_utf16().count();
    let len = needle.encode_utf16().count();
    Some((u64::try_from(start).ok()?, u64::try_from(start + len).ok()?))
}

/// Signature help in plain form: each signature with its parameters as text
/// and as UTF-16 offsets into the label, plus which one is active.
#[must_use]
pub fn signature_help(v: &Value) -> Value {
    let active_sig = v
        .get("activeSignature")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let active_param = v.get("activeParameter").and_then(Value::as_u64);
    let sigs: Vec<Value> = v
        .get("signatures")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|s| {
                    let label = s.get("label").and_then(Value::as_str).unwrap_or_default();
                    let params: Vec<Value> = s
                        .get("parameters")
                        .and_then(Value::as_array)
                        .map(|ps| {
                            ps.iter()
                                .map(|p| {
                                    let (text, span) = match p.get("label") {
                                        Some(Value::Array(off)) => {
                                            let a = off.first().and_then(Value::as_u64);
                                            let b = off.get(1).and_then(Value::as_u64);
                                            match (a, b) {
                                                (Some(a), Some(b)) => {
                                                    (utf16_slice(label, a, b), Some((a, b)))
                                                }
                                                _ => (None, None),
                                            }
                                        }
                                        Some(Value::String(t)) => {
                                            (Some(t.clone()), utf16_find(label, t))
                                        }
                                        _ => (None, None),
                                    };
                                    json!({
                                        "label": text,
                                        "span": span.map(|(a, b)| json!([a, b])),
                                        "documentation": doc_text(p.get("documentation")),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    json!({
                        "label": label,
                        "documentation": doc_text(s.get("documentation")),
                        "parameters": params,
                        "active_parameter": s.get("activeParameter").and_then(Value::as_u64).or(active_param),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "signatures": sigs,
        "active_signature": active_sig,
        "active_parameter": active_param,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn parameters_from_offsets_and_strings() {
        let v = json!({
            "activeSignature": 1,
            "activeParameter": 1,
            "signatures": [
                { "label": "add(int a, int b) : int", "parameters": [{ "label": [4, 9] }, { "label": [11, 16] }] },
                { "label": "put(K key, V value)", "documentation": { "kind": "markdown", "value": "Puts." },
                  "parameters": [{ "label": "K key", "documentation": "the key" }, { "label": "V value" }] },
            ],
        });
        let h = signature_help(&v);
        assert_eq!(h["active_signature"], 1);
        assert_eq!(h["signatures"][0]["parameters"][1]["label"], "int b");
        assert_eq!(h["signatures"][1]["parameters"][1]["span"], json!([11, 18]));
        assert_eq!(
            h["signatures"][1]["parameters"][0]["documentation"],
            "the key"
        );
        assert_eq!(h["signatures"][1]["documentation"], "Puts.");
        assert_eq!(h["signatures"][1]["active_parameter"], 1);
    }

    #[test]
    fn utf16_offsets_count_surrogate_pairs() {
        let label = "f(\u{1F600} x, y)";
        assert_eq!(utf16_slice(label, 2, 6).as_deref(), Some("\u{1F600} x"));
        assert_eq!(utf16_find(label, "y"), Some((8, 9)));
        assert_eq!(utf16_slice(label, 3, 4), None);
    }

    #[test]
    fn hierarchy_items_and_calls() {
        let raw = json!({ "name": "run", "kind": 6, "uri": "file:///a/B.java", "range": {}, "selectionRange": {}, "data": 7 });
        let i = item(&raw);
        assert_eq!(i["kind"], "method");
        assert_eq!(i["item"]["data"], 7);
        let c = calls(&json!([{ "from": raw, "fromRanges": [{}] }]), "from");
        assert_eq!(c[0]["item"]["name"], "run");
        assert_eq!(kind_name(Some(99)), "unknown");
    }
}
