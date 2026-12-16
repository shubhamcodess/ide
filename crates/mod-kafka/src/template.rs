//! Placeholders in produced messages: `{{uuid}}`, `{{now}}` (RFC 3339),
//! `{{now_ms}}`, `{{seq}}` (1, 2, 3 … within one send) and
//! `{{random_int}}` or `{{random_int:LOW:HIGH}}`. Unknown placeholders are
//! left as written.

use serde_json::Value;

/// Values shared by one expansion.
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    pub seq: u64,
    pub now_ms: u64,
}

fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    // A failing system RNG still gives a usable (if predictable) number.
    if getrandom::fill(&mut b).is_err() {
        return crate::now_ms().wrapping_mul(6_364_136_223_846_793_005);
    }
    u64::from_le_bytes(b)
}

fn uuid() -> String {
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&random_u64().to_le_bytes());
    b[8..].copy_from_slice(&random_u64().to_le_bytes());
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

fn now_text(ms: u64) -> String {
    let nanos = i128::from(ms) * 1_000_000;
    time::OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .ok()
        .and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default()
}

fn one(name: &str, c: Ctx) -> Option<String> {
    let (head, args) = name.split_once(':').unwrap_or((name, ""));
    Some(match head.trim() {
        "uuid" => uuid(),
        "now" => now_text(c.now_ms),
        "now_ms" => c.now_ms.to_string(),
        "seq" => c.seq.to_string(),
        "random_int" => {
            let (lo, hi) = match args.split_once(':') {
                Some((a, b)) => (a.trim().parse::<i64>().ok()?, b.trim().parse::<i64>().ok()?),
                None => (0, 1_000_000),
            };
            if hi < lo {
                return None;
            }
            let span = u64::try_from(i128::from(hi) - i128::from(lo) + 1).ok()?;
            let r = if span == 0 {
                random_u64()
            } else {
                random_u64() % span
            };
            (i128::from(lo) + i128::from(r)).to_string()
        }
        _ => return None,
    })
}

/// Expands placeholders in a string.
#[must_use]
pub fn expand_str(s: &str, c: Ctx) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        match one(&after[..end], c) {
            Some(v) => out.push_str(&v),
            None => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Expands placeholders in every string of a JSON value. A string that is
/// only `{{seq}}`, `{{now_ms}}` or `{{random_int…}}` becomes a number.
#[must_use]
pub fn expand(v: &Value, c: Ctx) -> Value {
    match v {
        Value::String(s) => {
            let t = s.trim();
            let numeric = t.starts_with("{{")
                && t.ends_with("}}")
                && t[2..t.len() - 2].matches("{{").count() == 0
                && ["seq", "now_ms", "random_int"]
                    .iter()
                    .any(|n| t[2..].trim_start().starts_with(n));
            let e = expand_str(s, c);
            if numeric && let Ok(n) = e.trim().parse::<i64>() {
                return Value::from(n);
            }
            Value::String(e)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| expand(x, c)).collect()),
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, x)| (k.clone(), expand(x, c))).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use serde_json::json;

    use super::*;

    const C: Ctx = Ctx {
        seq: 7,
        now_ms: 1_765_885_984_000,
    };

    #[test]
    fn placeholders() {
        assert_eq!(expand_str("order-{{seq}}", C), "order-7");
        assert_eq!(expand_str("{{now}}", C), "2025-12-16T11:53:04Z");
        assert_eq!(expand_str("{{nope}} and {{", C), "{{nope}} and {{");
        let u = expand_str("{{uuid}}", C);
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        assert_ne!(u, expand_str("{{uuid}}", C));
        for _ in 0..50 {
            let n: i64 = expand_str("{{random_int:5:7}}", C).parse().unwrap();
            assert!((5..=7).contains(&n));
        }
        assert_eq!(expand_str("{{random_int:9:1}}", C), "{{random_int:9:1}}");
        let v = expand(
            &json!({"id": "{{seq}}", "at": "{{now_ms}}", "tags": ["n{{seq}}"], "x": 1}),
            C,
        );
        assert_eq!(
            v,
            json!({"id": 7, "at": 1_765_885_984_000_i64, "tags": ["n7"], "x": 1})
        );
    }
}
