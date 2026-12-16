//! The commit rules engine (northstar §15.5): a declarative template for
//! commit messages, per org and per repository, filled from tokens (branch
//! parts, ticket, diff summary, author, date) and checked before a commit.
//!
//! Rules come from two layers, field by field:
//! 1. the setting `git.commit_rules` (user, or org policy, which may lock
//!    it);
//! 2. the repository's `.ide/commit.toml` (`[commit]` table), ignored with
//!    a note when org policy locks the setting.
//!
//! No rules means no checks: commits behave as before.

use std::collections::BTreeMap;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::repo::Repo;
use crate::{R, fail};

/// The setting holding the org or user rules.
pub(crate) const SETTING: &str = "git.commit_rules";
/// The repository's own rules, relative to the worktree root.
pub(crate) const REPO_FILE: &str = ".ide/commit.toml";
/// Ticket keys when no pattern is configured: `ABC-123`.
pub(crate) const DEFAULT_TICKET_PATTERN: &str = r"[A-Z][A-Z0-9]{1,9}-\d{1,7}";
const DEFAULT_MAX_TITLE: usize = 72;
const MAX_TEMPLATE: usize = 4096;

/// Every token a template may use.
pub(crate) const TOKENS: &[&str] = &[
    "summary",
    "branch",
    "branch.type",
    "branch.name",
    "branch.ticket",
    "ticket",
    "ticket.title",
    "jira.title",
    "diff.summary",
    "diff.bullets",
    "author",
    "author.email",
    "date",
];

/// Trailer rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Trailers {
    /// Drafts made by an agent add `Co-authored-by` for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) co_authored_by_agent: Option<bool>,
    /// Every commit carries `Signed-off-by` for its author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) signed_off_by: Option<bool>,
    /// Trailer keys a commit must not carry (`Co-authored-by`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) forbid: Option<Vec<String>>,
}

/// One layer of rules as written. Every field is optional so a repository
/// can change one thing and keep the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) summary_source: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) trailers: Option<Trailers>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ticket_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) require_ticket: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) max_title_length: Option<usize>,
    /// Allowed conventional-commit types (`feat`, `fix`); empty = any title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) types: Option<Vec<String>>,
    /// Block commits whose message breaks the rules (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) enforce: Option<bool>,
}

impl Layer {
    /// `other` over `self`, field by field.
    fn overlay(&mut self, other: Self) {
        macro_rules! take {
            ($($f:ident),*) => { $( if other.$f.is_some() { self.$f = other.$f; } )* };
        }
        take!(
            title,
            summary_source,
            body,
            ticket_pattern,
            require_ticket,
            max_title_length,
            types,
            enforce
        );
        if let Some(t) = other.trailers {
            let mine = self.trailers.get_or_insert_with(Trailers::default);
            if t.co_authored_by_agent.is_some() {
                mine.co_authored_by_agent = t.co_authored_by_agent;
            }
            if t.signed_off_by.is_some() {
                mine.signed_off_by = t.signed_off_by;
            }
            if t.forbid.is_some() {
                mine.forbid = t.forbid;
            }
        }
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The effective rules for a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Rules {
    pub(crate) title: String,
    pub(crate) summary_source: Vec<String>,
    pub(crate) body: Option<String>,
    pub(crate) co_authored_by_agent: bool,
    pub(crate) signed_off_by: bool,
    pub(crate) forbid_trailers: Vec<String>,
    pub(crate) ticket_pattern: String,
    pub(crate) require_ticket: bool,
    pub(crate) max_title_length: usize,
    pub(crate) types: Vec<String>,
    pub(crate) enforce: bool,
    /// Whether any layer set anything; without rules nothing is checked.
    pub(crate) active: bool,
}

impl Rules {
    fn from_layer(l: Layer) -> R<Self> {
        let active = !l.is_empty();
        let trailers = l.trailers.unwrap_or_default();
        let rules = Self {
            title: l.title.unwrap_or_else(|| "{summary}".to_owned()),
            summary_source: l
                .summary_source
                .unwrap_or_else(|| vec!["summary".to_owned(), "diff.summary".to_owned()]),
            body: l.body.filter(|b| !b.trim().is_empty()),
            co_authored_by_agent: trailers.co_authored_by_agent.unwrap_or(false),
            signed_off_by: trailers.signed_off_by.unwrap_or(false),
            forbid_trailers: trailers.forbid.unwrap_or_default(),
            ticket_pattern: l
                .ticket_pattern
                .unwrap_or_else(|| DEFAULT_TICKET_PATTERN.to_owned()),
            require_ticket: l.require_ticket.unwrap_or(false),
            max_title_length: l.max_title_length.unwrap_or(DEFAULT_MAX_TITLE).max(10),
            types: l.types.unwrap_or_default(),
            enforce: l.enforce.unwrap_or(true),
            active,
        };
        rules.check()?;
        Ok(rules)
    }

    /// Rejects templates with unknown tokens and bad patterns.
    fn check(&self) -> R<()> {
        for (name, t) in [("title", Some(&self.title)), ("body", self.body.as_ref())] {
            let Some(t) = t else { continue };
            if t.len() > MAX_TEMPLATE {
                return Err(fail(format!("the {name} template is too long")));
            }
            for token in tokens_of(t)? {
                if !TOKENS.contains(&token.as_str()) {
                    return Err(fail(format!(
                        "the {name} template uses `{{{token}}}`, which is not a token; known: {}",
                        TOKENS.join(", ")
                    )));
                }
            }
        }
        for s in &self.summary_source {
            if !["summary", "ticket.title", "jira.title", "diff.summary"].contains(&s.as_str()) {
                return Err(fail(format!(
                    "summary_source `{s}` is not one of summary, ticket.title, jira.title, diff.summary"
                )));
            }
        }
        self.ticket_regex()?;
        Ok(())
    }

    fn ticket_regex(&self) -> R<Regex> {
        Regex::new(&self.ticket_pattern)
            .map_err(|e| fail(format!("ticket_pattern is not a valid pattern: {e}")))
    }
}

/// Where the rules came from.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Loaded {
    pub(crate) rules: Rules,
    /// `setting`, `org` (locked setting) and/or `repo`, in order applied.
    pub(crate) sources: Vec<&'static str>,
    /// Why a layer was not used.
    pub(crate) ignored: Vec<String>,
}

/// Parses the setting's value (an object in the layer's shape).
fn setting_layer(v: Option<Value>) -> R<Layer> {
    match v {
        None | Some(Value::Null) => Ok(Layer::default()),
        Some(v) => serde_json::from_value(v)
            .map_err(|e| fail(format!("setting `{SETTING}` is invalid: {e}"))),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoFile {
    #[serde(default)]
    commit: Layer,
}

/// Reads `.ide/commit.toml` under `root`.
fn repo_layer(root: &Path) -> R<Option<Layer>> {
    let path = root.join(REPO_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(format!("cannot read {}: {e}", path.display()))),
    };
    let f: RepoFile =
        toml::from_str(&text).map_err(|e| fail(format!("{REPO_FILE} is invalid: {e}")))?;
    Ok(Some(f.commit))
}

/// The effective rules: the setting, then the repository's file unless the
/// setting is locked by org policy.
pub(crate) fn load(root: &Path, setting: Option<Value>, locked: bool) -> R<Loaded> {
    let mut layer = setting_layer(setting)?;
    let mut sources = Vec::new();
    let mut ignored = Vec::new();
    if !layer.is_empty() {
        sources.push(if locked { "org" } else { "setting" });
    }
    if let Some(repo) = repo_layer(root)? {
        if locked {
            ignored.push(format!(
                "{REPO_FILE} is ignored: the org locks the commit rules"
            ));
        } else if !repo.is_empty() {
            layer.overlay(repo);
            sources.push("repo");
        }
    }
    Ok(Loaded {
        rules: Rules::from_layer(layer)?,
        sources,
        ignored,
    })
}

/// The `{token}` names in a template; `{{` and `}}` are literal braces.
fn tokens_of(t: &str) -> R<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = t;
    while let Some(i) = rest.find(['{', '}']) {
        let tail = &rest[i..];
        if let Some(after) = tail.strip_prefix("{{").or_else(|| tail.strip_prefix("}}")) {
            rest = after;
            continue;
        }
        if tail.starts_with('}') {
            return Err(fail(
                "a template has a `}` with no `{`; write `}}` for a brace",
            ));
        }
        let end = tail
            .find('}')
            .ok_or_else(|| fail("a template has a `{` with no `}`; write `{{` for a brace"))?;
        out.push(tail[1..end].trim().to_owned());
        rest = &tail[end + 1..];
    }
    Ok(out)
}

/// Fills a template; tokens with no value become empty.
fn render(t: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find(['{', '}']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(after) = tail.strip_prefix("{{") {
            out.push('{');
            rest = after;
        } else if let Some(after) = tail.strip_prefix("}}") {
            out.push('}');
            rest = after;
        } else if let Some(end) = tail.find('}') {
            if let Some(v) = values.get(tail[1..end].trim()) {
                out.push_str(v);
            }
            rest = &tail[end + 1..];
        } else {
            out.push_str(tail);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

/// A staged change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Change {
    /// `A`, `M`, `D`, `R`, `C`, `T`.
    pub(crate) status: char,
    pub(crate) path: String,
    pub(crate) from: Option<String>,
}

/// What is staged, from `git diff --cached --name-status -z`.
pub(crate) fn staged(repo: &Repo) -> R<Vec<Change>> {
    let raw = repo.run(["diff", "--cached", "--name-status", "-z", "--find-renames"])?;
    Ok(parse_name_status(&raw))
}

fn parse_name_status(raw: &str) -> Vec<Change> {
    let mut parts = raw.split('\0').filter(|s| !s.is_empty());
    let mut out = Vec::new();
    while let Some(code) = parts.next() {
        let status = code.chars().next().unwrap_or('M');
        let two = matches!(status, 'R' | 'C');
        let first = parts.next().map(str::to_owned);
        let (from, path) = if two {
            (first, parts.next().map(str::to_owned))
        } else {
            (None, first)
        };
        if let Some(path) = path {
            out.push(Change { status, path, from });
        }
    }
    out
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn verb(status: char) -> &'static str {
    match status {
        'A' => "Add",
        'D' => "Delete",
        'R' => "Rename",
        'C' => "Copy",
        _ => "Update",
    }
}

/// One line for the whole change: "Update OrderService.java and 2 other files".
pub(crate) fn diff_summary(changes: &[Change]) -> Option<String> {
    let first = changes.first()?;
    let same = changes.iter().all(|c| c.status == first.status);
    let v = if same { verb(first.status) } else { "Update" };
    let name = file_name(&first.path);
    Some(match changes.len() {
        1 => format!("{v} {name}"),
        2 => format!("{v} {name} and {}", file_name(&changes[1].path)),
        n => format!("{v} {name} and {} other files", n - 1),
    })
}

/// One bullet per file, at most 20 then a count.
pub(crate) fn diff_bullets(changes: &[Change]) -> String {
    let mut lines: Vec<String> = changes
        .iter()
        .take(20)
        .map(|c| match &c.from {
            Some(from) => format!("- {} {from} to {}", verb(c.status), c.path),
            None => format!("- {} {}", verb(c.status), c.path),
        })
        .collect();
    if changes.len() > 20 {
        lines.push(format!("- and {} more files", changes.len() - 20));
    }
    lines.join("\n")
}

/// Inputs to a draft.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    pub(crate) branch: Option<String>,
    pub(crate) summary: Option<String>,
    pub(crate) ticket_title: Option<String>,
    /// Overrides the diff bullets (an agent's own wording).
    pub(crate) bullets: Option<Vec<String>>,
    pub(crate) changes: Vec<Change>,
    pub(crate) author: Option<String>,
    pub(crate) email: Option<String>,
    pub(crate) date: String,
    /// The agent that drafted the message, for `co_authored_by_agent`.
    pub(crate) agent: Option<String>,
}

/// The ticket in a branch name: the pattern as written, then on the
/// upper-cased name (`feature/pay-12-x` gives `PAY-12`).
pub(crate) fn branch_ticket(re: &Regex, branch: &str) -> Option<String> {
    re.find(branch).map(|m| m.as_str().to_owned()).or_else(|| {
        re.find(&branch.to_uppercase())
            .map(|m| m.as_str().to_owned())
    })
}

/// Every token's value for these facts.
pub(crate) fn values(rules: &Rules, f: &Facts) -> R<BTreeMap<String, String>> {
    let re = rules.ticket_regex()?;
    let mut v = BTreeMap::new();
    let mut put = |k: &str, val: Option<String>| {
        if let Some(val) = val.filter(|s| !s.trim().is_empty()) {
            v.insert(k.to_owned(), val);
        }
    };
    let branch = f.branch.clone();
    let ticket = branch.as_deref().and_then(|b| branch_ticket(&re, b));
    put("branch", branch.clone());
    put(
        "branch.type",
        branch
            .as_deref()
            .and_then(|b| b.split_once('/'))
            .map(|(t, _)| t.to_owned()),
    );
    put(
        "branch.name",
        branch
            .as_deref()
            .map(|b| b.rsplit('/').next().unwrap_or(b).to_owned()),
    );
    put("branch.ticket", ticket.clone());
    put("ticket", ticket);
    put("ticket.title", f.ticket_title.clone());
    put("jira.title", f.ticket_title.clone());
    put("diff.summary", diff_summary(&f.changes));
    put(
        "diff.bullets",
        match &f.bullets {
            Some(b) => Some(
                b.iter()
                    .map(|l| format!("- {}", l.trim().trim_start_matches("- ")))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            None => Some(diff_bullets(&f.changes)),
        },
    );
    put("author", f.author.clone());
    put("author.email", f.email.clone());
    put("date", Some(f.date.clone()));
    let summary = rules.summary_source.iter().find_map(|s| match s.as_str() {
        "summary" => f.summary.clone().filter(|s| !s.trim().is_empty()),
        other => v.get(other).cloned(),
    });
    if let Some(s) = summary {
        v.insert("summary".to_owned(), s);
    }
    Ok(v)
}

/// A drafted message and its parts.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Draft {
    pub(crate) message: String,
    pub(crate) title: String,
    pub(crate) body: Option<String>,
    pub(crate) trailers: Vec<String>,
}

/// Fills the templates: one-line title (cut at the limit on a word), body,
/// then trailers.
pub(crate) fn draft(rules: &Rules, f: &Facts) -> R<Draft> {
    let v = values(rules, f)?;
    let raw = render(&rules.title, &v);
    let title = tidy_title(&raw, rules.max_title_length);
    let body = rules
        .body
        .as_deref()
        .map(|b| render(b, &v).trim().to_owned())
        .filter(|b| !b.is_empty());
    let mut trailers = Vec::new();
    if rules.co_authored_by_agent
        && let Some(agent) = &f.agent
    {
        trailers.push(format!("Co-authored-by: {agent}"));
    }
    if rules.signed_off_by
        && let (Some(n), Some(e)) = (&f.author, &f.email)
    {
        trailers.push(format!("Signed-off-by: {n} <{e}>"));
    }
    let mut message = title.clone();
    if let Some(b) = &body {
        message.push_str("\n\n");
        message.push_str(b);
    }
    if !trailers.is_empty() {
        message.push_str("\n\n");
        message.push_str(&trailers.join("\n"));
    }
    Ok(Draft {
        message,
        title,
        body,
        trailers,
    })
}

/// Collapses whitespace and empty separators left by missing tokens
/// (`": summary"` becomes `"summary"`), then cuts at `max` on a word.
fn tidy_title(raw: &str, max: usize) -> String {
    let joined = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = joined.trim_matches(|c: char| c == ':' || c == '-' || c.is_whitespace());
    if t.chars().count() <= max {
        return t.to_owned();
    }
    let cut: String = t.chars().take(max).collect();
    match cut.rfind(' ') {
        Some(i) if i > max / 2 => cut[..i].trim_end_matches([',', ':', '-']).to_owned(),
        _ => cut,
    }
}

/// One finding of a check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Problem {
    /// `error` blocks an enforced commit; `warning` does not.
    pub(crate) level: &'static str,
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

fn error(code: &'static str, message: String) -> Problem {
    Problem {
        level: "error",
        code,
        message,
    }
}

/// Splits a message into title, body and trailers (the last paragraph when
/// every line in it is `Key: value`).
fn parts(message: &str) -> (String, Vec<(String, String)>) {
    let text = message.replace("\r\n", "\n");
    let title = text.lines().next().unwrap_or_default().trim().to_owned();
    let last = text.trim_end().rsplit("\n\n").next().unwrap_or_default();
    let trailer_re = |l: &str| {
        l.split_once(": ")
            .filter(|(k, _)| {
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
            .map(|(k, v)| (k.to_owned(), v.trim().to_owned()))
    };
    let is_block = text.trim_end().contains("\n\n")
        && !last.trim().is_empty()
        && last.lines().all(|l| trailer_re(l).is_some());
    let trailers = if is_block {
        last.lines().filter_map(trailer_re).collect()
    } else {
        Vec::new()
    };
    (title, trailers)
}

/// Checks a message against the rules.
pub(crate) fn validate(rules: &Rules, message: &str, f: &Facts) -> R<Vec<Problem>> {
    let mut out = Vec::new();
    if !rules.active {
        return Ok(out);
    }
    let (title, trailers) = parts(message);
    if title.is_empty() {
        out.push(error("empty_title", "the first line is empty".to_owned()));
        return Ok(out);
    }
    let len = title.chars().count();
    if len > rules.max_title_length {
        out.push(error(
            "title_too_long",
            format!(
                "the first line has {len} characters; the limit is {}",
                rules.max_title_length
            ),
        ));
    }
    let second = message
        .replace("\r\n", "\n")
        .lines()
        .nth(1)
        .map(str::trim)
        .map(str::is_empty);
    if second == Some(false) {
        out.push(error(
            "no_blank_line",
            "leave an empty line between the first line and the body".to_owned(),
        ));
    }
    let re = rules.ticket_regex()?;
    let expected = f.branch.as_deref().and_then(|b| branch_ticket(&re, b));
    if rules.require_ticket {
        match (&expected, re.find(&title)) {
            (_, None) => out.push(error(
                "missing_ticket",
                format!(
                    "the first line needs a ticket key matching `{}`",
                    rules.ticket_pattern
                ),
            )),
            (Some(want), Some(found)) if found.as_str() != want => out.push(Problem {
                level: "warning",
                code: "other_ticket",
                message: format!(
                    "the first line names {} but the branch is for {want}",
                    found.as_str()
                ),
            }),
            _ => {}
        }
    }
    if !rules.types.is_empty() {
        let ty = title
            .split_once(':')
            .map(|(head, _)| head.split('(').next().unwrap_or(head).trim_end_matches('!'));
        match ty {
            Some(t) if rules.types.iter().any(|x| x == t) => {}
            _ => out.push(error(
                "bad_type",
                format!(
                    "the first line must start with a type ({}) and a colon",
                    rules.types.join(", ")
                ),
            )),
        }
    }
    if rules.signed_off_by {
        let want = match (&f.author, &f.email) {
            (Some(n), Some(e)) => Some(format!("{n} <{e}>")),
            _ => None,
        };
        let has = trailers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("Signed-off-by") && want.as_ref().is_none_or(|w| v == w)
        });
        if !has {
            out.push(error(
                "missing_sign_off",
                match want {
                    Some(w) => format!("add the trailer `Signed-off-by: {w}`"),
                    None => "add a `Signed-off-by` trailer".to_owned(),
                },
            ));
        }
    }
    for (k, _) in &trailers {
        if rules
            .forbid_trailers
            .iter()
            .any(|f| f.eq_ignore_ascii_case(k))
        {
            out.push(error(
                "forbidden_trailer",
                format!("the `{k}` trailer is not allowed here"),
            ));
        }
    }
    Ok(out)
}

/// Whether the problems block an enforced commit.
pub(crate) fn blocks(rules: &Rules, problems: &[Problem]) -> bool {
    rules.enforce && problems.iter().any(|p| p.level == "error")
}

/// The answer when a commit is blocked: the problems and a one-command fix
/// that drafts a message following the rules (D-062).
pub(crate) fn blocked(root: &Path, problems: &[Problem], summary: Option<&str>) -> Value {
    json!({
        "blocked": "commit_rules",
        "problems": problems,
        "fix": {
            "command": "git.commit_template",
            "params": { "root": root.to_string_lossy(), "summary": summary },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(layer: Layer) -> Rules {
        Rules::from_layer(layer).unwrap()
    }

    fn example() -> Layer {
        Layer {
            title: Some("{branch.ticket}: {summary}".into()),
            summary_source: Some(vec!["jira.title".into(), "diff.summary".into()]),
            body: Some("{diff.bullets}".into()),
            trailers: Some(Trailers {
                co_authored_by_agent: Some(false),
                signed_off_by: Some(true),
                forbid: None,
            }),
            ticket_pattern: Some(r"[A-Z]+-\d+".into()),
            require_ticket: Some(true),
            max_title_length: Some(72),
            ..Layer::default()
        }
    }

    fn facts() -> Facts {
        Facts {
            branch: Some("feature/PAY-42-retry-payments".into()),
            changes: vec![
                Change {
                    status: 'M',
                    path: "src/Pay.java".into(),
                    from: None,
                },
                Change {
                    status: 'A',
                    path: "src/Retry.java".into(),
                    from: None,
                },
            ],
            author: Some("Ana Dev".into()),
            email: Some("ana@corp.example".into()),
            date: "2026-12-16".into(),
            ..Facts::default()
        }
    }

    #[test]
    fn templates_fill_from_branch_ticket_and_diff() {
        let r = rules(example());
        let d = draft(&r, &facts()).unwrap();
        assert_eq!(d.title, "PAY-42: Update Pay.java and Retry.java");
        assert_eq!(
            d.message,
            "PAY-42: Update Pay.java and Retry.java\n\n- Update src/Pay.java\n- Add src/Retry.java\n\nSigned-off-by: Ana Dev <ana@corp.example>"
        );
        assert!(validate(&r, &d.message, &facts()).unwrap().is_empty());

        let mut f = facts();
        f.ticket_title = Some("Retry failed card payments".into());
        assert_eq!(
            draft(&r, &f).unwrap().title,
            "PAY-42: Retry failed card payments"
        );
    }

    #[test]
    fn checks_find_each_problem() {
        let r = rules(example());
        let codes = |m: &str| -> Vec<&'static str> {
            validate(&r, m, &facts())
                .unwrap()
                .into_iter()
                .map(|p| p.code)
                .collect()
        };
        assert_eq!(codes("Fix it"), ["missing_ticket", "missing_sign_off"]);
        assert_eq!(
            codes(&format!(
                "PAY-42: {}\n\nSigned-off-by: Ana Dev <ana@corp.example>",
                "x".repeat(80)
            )),
            ["title_too_long"]
        );
        assert_eq!(
            codes("PAY-42: a\nbody\n\nSigned-off-by: Ana Dev <ana@corp.example>"),
            ["no_blank_line"]
        );
        let other = validate(
            &r,
            "PAY-7: a\n\nSigned-off-by: Ana Dev <ana@corp.example>",
            &facts(),
        )
        .unwrap();
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].level, "warning");
        assert!(!blocks(&r, &other));
        assert!(blocks(&r, &validate(&r, "Fix it", &facts()).unwrap()));
    }

    #[test]
    fn types_and_forbidden_trailers() {
        let r = rules(Layer {
            types: Some(vec!["feat".into(), "fix".into()]),
            trailers: Some(Trailers {
                forbid: Some(vec!["Co-authored-by".into()]),
                ..Trailers::default()
            }),
            ..Layer::default()
        });
        let ok = |m: &str| validate(&r, m, &Facts::default()).unwrap().is_empty();
        assert!(ok("feat(api): add retries"));
        assert!(ok("fix!: drop old flag"));
        assert!(!ok("chore: tidy"));
        assert!(!ok("add retries"));
        assert!(!ok("fix: a\n\nCo-authored-by: Bot <bot@example.com>"));
    }

    #[test]
    fn no_rules_checks_nothing() {
        let r = rules(Layer::default());
        assert!(!r.active);
        assert!(validate(&r, "", &Facts::default()).unwrap().is_empty());
    }

    #[test]
    fn bad_rules_are_refused() {
        let bad = |l: Layer| Rules::from_layer(l).unwrap_err().to_string();
        assert!(
            bad(Layer {
                title: Some("{nope}".into()),
                ..Layer::default()
            })
            .contains("not a token")
        );
        assert!(
            bad(Layer {
                title: Some("{summary".into()),
                ..Layer::default()
            })
            .contains("no `}`")
        );
        assert!(
            bad(Layer {
                ticket_pattern: Some("[".into()),
                ..Layer::default()
            })
            .contains("ticket_pattern")
        );
        assert!(
            bad(Layer {
                summary_source: Some(vec!["x".into()]),
                ..Layer::default()
            })
            .contains("summary_source")
        );
    }

    #[test]
    fn layers_and_lock() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join(".ide")).unwrap();
        std::fs::write(
            t.path().join(REPO_FILE),
            "[commit]\nmax_title_length = 50\ntrailers = { signed_off_by = false }\n",
        )
        .unwrap();
        let org = serde_json::to_value(example()).unwrap();
        let open = load(t.path(), Some(org.clone()), false).unwrap();
        assert_eq!(open.sources, ["setting", "repo"]);
        assert_eq!(open.rules.max_title_length, 50);
        assert!(!open.rules.signed_off_by);
        assert_eq!(open.rules.title, "{branch.ticket}: {summary}");

        let locked = load(t.path(), Some(org), true).unwrap();
        assert_eq!(locked.sources, ["org"]);
        assert_eq!(locked.rules.max_title_length, 72);
        assert!(locked.rules.signed_off_by);
        assert_eq!(locked.ignored.len(), 1);

        std::fs::write(t.path().join(REPO_FILE), "[commit]\nwrong = 1\n").unwrap();
        assert!(load(t.path(), None, false).is_err());
    }

    #[test]
    fn helpers() {
        assert_eq!(
            render("{{x}} {a}", &BTreeMap::from([("a".into(), "1".into())])),
            "{x} 1"
        );
        assert_eq!(tidy_title(": fix  it ", 72), "fix it");
        assert_eq!(tidy_title("one two three four", 12), "one two");
        let re = Regex::new(DEFAULT_TICKET_PATTERN).unwrap();
        assert_eq!(
            branch_ticket(&re, "feature/pay-12-x").as_deref(),
            Some("PAY-12")
        );
        assert_eq!(branch_ticket(&re, "main"), None);
        let c = parse_name_status("M\0a.txt\0R100\0old.rs\0new.rs\0D\0gone\0");
        assert_eq!(c.len(), 3);
        assert_eq!(c[1].from.as_deref(), Some("old.rs"));
        assert_eq!(diff_summary(&c).unwrap(), "Update a.txt and 2 other files");
        assert!(diff_bullets(&c).contains("- Rename old.rs to new.rs"));
    }
}
