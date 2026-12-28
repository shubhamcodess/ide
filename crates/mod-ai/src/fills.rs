//! What fills the memory of a session, read from what an agent answers to its
//! own `/context` command. There is no message for it in ACP. Nothing is
//! guessed: lines without a number of tokens are left out, and an answer that
//! cannot be read is shown as it came.

use serde_json::{Value, json};

/// `23.4k`, `1.2M`, `1,234` or `57`, with or without the word tokens.
fn count(s: &str) -> Option<u64> {
    let s = s.trim().trim_start_matches(['~', '≈']);
    let s = s.split_whitespace().next()?.replace([',', '*', '`'], "");
    let last = s.chars().last()?.to_ascii_lowercase();
    let (n, times) = match last {
        'k' => (s.get(..s.len() - 1)?, 1e3),
        'm' => (s.get(..s.len() - 1)?, 1e6),
        _ => (s.as_str(), 1.0),
    };
    let n: f64 = n.parse().ok()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (n.is_finite() && (0.0..1e12).contains(&n)).then_some((n * times).round() as u64)
}

fn cells(line: &str) -> Option<Vec<String>> {
    let l = line.trim().strip_prefix('|')?;
    let l = l.strip_suffix('|').unwrap_or(l);
    Some(l.split('|').map(plain).collect())
}

fn plain(s: &str) -> String {
    s.replace(['*', '`'], "").trim().to_owned()
}

/// `⛁ System prompt: 2.6k tokens (1.3%)`.
fn listed(line: &str) -> Option<Value> {
    let l = line.trim_start_matches(|c: char| !c.is_alphanumeric());
    let (name, rest) = l.split_once(':')?;
    let name = plain(name);
    let rest = plain(rest);
    // The sum is known already; `model: 4` is no number of tokens.
    let says = rest.contains("token") || rest.contains('%');
    if name.is_empty() || name.len() > 60 || rest.contains('/') || !says {
        return None;
    }
    let first = rest.split_whitespace().next()?;
    Some(json!({ "name": name, "tokens": count(first)? }))
}

/// `[{title, parts: [{name, tokens}]}]`; the first one is the whole, the others
/// are the details of its parts.
pub(crate) fn read(text: &str) -> Vec<Value> {
    let mut out: Vec<(String, Vec<Value>)> = Vec::new();
    let mut title = String::new();
    let mut at: Option<usize> = None;
    for line in text.lines() {
        let Some(row) = cells(line) else {
            at = None;
            if let Some(t) = line.trim().strip_prefix('#') {
                title = plain(t.trim_start_matches('#'));
            }
            continue;
        };
        let Some(col) = at else {
            at = row.iter().position(|c| c.to_lowercase().contains("token"));
            if at.is_some() {
                out.push((title.clone(), Vec::new()));
            }
            continue;
        };
        let (Some(name), Some(tokens)) = (row.first(), row.get(col).and_then(|c| count(c))) else {
            continue;
        };
        if let Some((_, parts)) = out.last_mut() {
            parts.push(json!({ "name": name, "tokens": tokens }));
        }
    }
    out.retain(|(_, parts)| !parts.is_empty());
    // Claude's adapter tells the answer twice.
    let mut once: Vec<(String, Vec<Value>)> = Vec::new();
    for g in out {
        if !once.contains(&g) {
            once.push(g);
        }
    }
    let mut out = once;
    if out.is_empty() {
        let parts: Vec<Value> = text.lines().filter_map(listed).collect();
        if parts.len() > 1 {
            out.push((String::new(), parts));
        }
    }
    out.into_iter()
        .map(|(title, parts)| json!({ "title": title, "parts": parts }))
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn tables_and_lists_are_read() {
        let t = "## Context Usage\n**Tokens:** 23.4k / 200k (12%)\n\n### By category\n\n| Category | Tokens | Percentage |\n|---|---|---|\n| System prompt | 2.6k | 1.3% |\n| Free space | 1,234 | 1% |\n\n### MCP tools\n| Tool | Server | Tokens |\n|---|---|---|\n| find | tracker | 57 |\n";
        assert_eq!(read(&t.repeat(2)).len(), 2, "each is told once");
        let r = read(t);
        assert_eq!(r.len(), 2);
        assert_eq!(
            r[0]["parts"][0],
            json!({ "name": "System prompt", "tokens": 2600 })
        );
        assert_eq!(r[0]["parts"][1]["tokens"], 1234);
        assert_eq!(r[1]["title"], "MCP tools");
        assert_eq!(r[1]["parts"][0]["tokens"], 57);
        let r = read(
            "Model: 4\n⛁ System prompt: 2.6k tokens (1.3%)\n○ Free: 1.5M (90%)\nUsed: 3k/200k tokens",
        );
        assert_eq!(r[0]["parts"].as_array().unwrap().len(), 2);
        assert!(read("I cannot tell.").is_empty());
    }
}
