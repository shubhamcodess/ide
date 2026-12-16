//! AI-drafted commit messages (northstar §15.5).
//!
//! The git module owns the rules (org and repository layers, tokens,
//! checks). This module only fills the one token a human or an agent has to
//! write, `{summary}`: from the caller, else from a short read-only chat
//! with an agent over the staged diff, else the rules' own fallback (the
//! diff summary). The draft is returned with the rules' problems; the user
//! approves it and commits with `git.commit`.

use serde_json::{Value, json};

/// The longest staged diff sent to an agent, in bytes.
pub const DIFF_BUDGET: usize = 24 * 1024;
const SUMMARY_MAX: usize = 72;

/// A compact unified diff from `git.diff` output, cut to `budget` bytes.
#[must_use]
pub fn render_diff(diff: &Value, budget: usize) -> String {
    let mut out = String::new();
    let files = diff
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    'files: for f in &files {
        let path = f.get("path").and_then(Value::as_str).unwrap_or("?");
        let status = f
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("modified");
        let line = match f.get("old_path").and_then(Value::as_str) {
            Some(old) => format!("--- {status}: {old} -> {path}\n"),
            None => format!("--- {status}: {path}\n"),
        };
        if out.len() + line.len() > budget {
            break;
        }
        out.push_str(&line);
        if f.get("binary").and_then(Value::as_bool) == Some(true) {
            out.push_str("(binary)\n");
            continue;
        }
        for h in f
            .get("hunks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(section) = h
                .get("section")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                out.push_str("@@ ");
                out.push_str(section);
                out.push('\n');
            }
            for l in h
                .get("lines")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let kind = l.get("kind").and_then(Value::as_str).unwrap_or(" ");
                let text = l.get("text").and_then(Value::as_str).unwrap_or("");
                if out.len() + text.len() + 2 > budget {
                    out.push_str("... (diff cut)\n");
                    break 'files;
                }
                out.push_str(kind);
                out.push_str(text);
                out.push('\n');
            }
        }
    }
    out
}

/// The question put to the agent.
#[must_use]
pub fn prompt(diff: &str, ticket_title: Option<&str>) -> String {
    let ticket = ticket_title
        .map(|t| format!("The ticket for this work is titled: {t}\n"))
        .unwrap_or_default();
    format!(
        "Write the summary line of a git commit message for the staged change below. \
Answer with that one line only: imperative mood, no trailing period, at most 60 characters, \
no ticket id, no type prefix, no quotes. Do not use any tools and do not change any files.\n\
{ticket}\nStaged change:\n```diff\n{diff}```"
    )
}

/// The summary line from an agent's answer: its first non-empty line,
/// without quotes, code marks or a trailing period, at most 72 characters.
#[must_use]
pub fn clean_summary(answer: &str) -> Option<String> {
    let line = answer
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("```"))?;
    let line = line
        .trim_start_matches(['-', '*', '>', ' '])
        .trim_matches(['"', '\'', '`', ' '])
        .trim_end_matches('.')
        .trim();
    let line = line
        .strip_prefix("Summary:")
        .or_else(|| line.strip_prefix("summary:"))
        .map_or(line, str::trim);
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= SUMMARY_MAX {
        return Some(line.to_owned());
    }
    let cut: String = line.chars().take(SUMMARY_MAX).collect();
    Some(match cut.rfind(' ') {
        Some(i) if i > SUMMARY_MAX / 2 => cut[..i].to_owned(),
        _ => cut,
    })
}

/// The parameters for `git.commit_template`.
#[must_use]
pub fn template_params(
    root: &str,
    summary: Option<&str>,
    ticket_title: Option<&str>,
    agent: Option<&str>,
) -> Value {
    let mut p = json!({ "root": root });
    if let Some(s) = summary {
        p["summary"] = json!(s);
    }
    if let Some(t) = ticket_title {
        p["ticket_title"] = json!(t);
    }
    if let Some(a) = agent {
        p["agent"] = json!(a);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_are_cleaned() {
        assert_eq!(
            clean_summary("\n\"Add retries to payments.\"\n").as_deref(),
            Some("Add retries to payments")
        );
        assert_eq!(
            clean_summary("```\nSummary: Fix it\n```").as_deref(),
            Some("Fix it")
        );
        assert_eq!(clean_summary("  \n "), None);
        let long = "Refactor the payment retry policy so that transient gateway failures back off exponentially";
        let s = clean_summary(long).unwrap();
        assert!(
            s.len() <= 72 && long.starts_with(&s) && !s.ends_with(' '),
            "{s}"
        );
    }

    #[test]
    fn diffs_render_within_budget() {
        let diff = json!({ "files": [
            { "path": "a.txt", "status": "modified", "hunks": [
                { "section": "fn x", "lines": [ { "kind": "-", "text": "old" }, { "kind": "+", "text": "new" } ] }
            ]},
            { "path": "b.png", "status": "added", "binary": true },
        ]});
        assert_eq!(
            render_diff(&diff, 1000),
            "--- modified: a.txt\n@@ fn x\n-old\n+new\n--- added: b.png\n(binary)\n"
        );
        assert!(render_diff(&diff, 30).ends_with("... (diff cut)\n"));
    }
}
