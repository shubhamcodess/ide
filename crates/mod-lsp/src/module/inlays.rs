//! What the editor writes in quiet letters between the code: the names of
//! parameters beside values that do not say what they are, and types the
//! code leaves out. Both servers are asked for a part of a file only.

use std::path::PathBuf;
use std::sync::Arc;

use plugin_sdk::PluginError;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::{Inner, REQUEST_TIMEOUT, hover_text};
use crate::servers::Language;

/// Types asked for by hover at the same time, and for one answer.
const AT_ONCE: usize = 4;
const MOST: usize = 60;

#[derive(Debug, Deserialize)]
pub(super) struct InlayParams {
    path: PathBuf,
    /// First and last line, counted from 0.
    from: u32,
    to: u32,
}

/// What the Kotlin server asks its client which hints to give.
pub(super) fn kotlin_settings() -> Value {
    json!({ "jetbrains": { "kotlin": {
        "hints.parameters": true,
        "hints.parameters.compiled": true,
        "hints.type.property": true,
        "hints.type.variable": true,
        "hints.type.function.return": true,
        "hints.type.function.parameter": true,
        "hints.lambda.return": false,
        "hints.lambda.receivers.parameters": false,
        "hints.value.ranges": false,
        "hints.value.kotlin.time": false,
        "hints.call.chains": false,
    } } })
}

impl Inner {
    /// `lsp.inlays`: `{hints: [{line, character, kind, text}]}`, in order.
    pub(super) async fn inlays(self: &Arc<Self>, q: InlayParams) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(&q.path).await?;
        let text = super::lock(&server.docs)
            .get(&uri)
            .map(|d| Arc::clone(&d.text))
            .unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let end = u32::try_from(lines.len()).unwrap_or(u32::MAX).min(q.to + 1);
        let r = self
            .request(
                &server,
                "textDocument/inlayHint",
                json!({
                    "textDocument": { "uri": uri },
                    "range": {
                        "start": { "line": q.from, "character": 0 },
                        "end": { "line": end, "character": 0 },
                    },
                }),
            )
            .await?;
        let mut hints: Vec<Hint> = r
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| hint(h, &lines))
            .filter(|h| (q.from..=q.to).contains(&h.line))
            .collect();
        if server.key.lang == Language::Java {
            hints.extend(self.var_types(&server, &uri, &lines, &q).await);
        }
        hints.sort_by_key(|h| (h.line, h.character));
        hints.dedup_by_key(|h| (h.line, h.character, h.kind));
        let list: Vec<Value> = hints
            .into_iter()
            .map(|h| json!({ "line": h.line, "character": h.character, "kind": h.kind, "text": h.text }))
            .collect();
        Ok(json!({ "hints": list }))
    }

    /// The Java server says nothing about `var`; its hover does.
    async fn var_types(
        &self,
        server: &Arc<super::Server>,
        uri: &str,
        lines: &[&str],
        q: &InlayParams,
    ) -> Vec<Hint> {
        let mut places = Vec::new();
        for n in q.from..=q.to {
            let Some(line) = usize::try_from(n).ok().and_then(|n| lines.get(n)) else {
                break;
            };
            places.extend(vars(line).into_iter().map(|(from, to)| (n, from, to)));
        }
        places.truncate(MOST);
        let gate = Arc::new(Semaphore::new(AT_ONCE));
        let mut running = JoinSet::new();
        for (line, from, to) in places {
            let (server, uri, gate) = (Arc::clone(server), uri.to_owned(), Arc::clone(&gate));
            running.spawn(async move {
                let _turn = gate.acquire().await;
                let said = server
                    .client
                    .request(
                        "textDocument/hover",
                        json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": line, "character": from },
                        }),
                        REQUEST_TIMEOUT,
                    )
                    .await
                    .ok()?;
                let text = declared_type(&hover_text(&said)?)?;
                Some(Hint {
                    line,
                    character: to,
                    kind: "type",
                    text,
                })
            });
        }
        let mut out = Vec::new();
        while let Some(done) = running.join_next().await {
            if let Ok(Some(h)) = done {
                out.push(h);
            }
        }
        server.touch();
        out
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Hint {
    line: u32,
    character: u32,
    /// `name` or `type`.
    kind: &'static str,
    text: String,
}

/// One hint in plain form; `None` for one that would only repeat the code.
fn hint(h: &Value, lines: &[&str]) -> Option<Hint> {
    let line = u32::try_from(h.pointer("/position/line")?.as_u64()?).ok()?;
    let character = u32::try_from(h.pointer("/position/character")?.as_u64()?).ok()?;
    let label = match h.get("label")? {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.get("value").and_then(Value::as_str))
            .collect(),
        _ => return None,
    };
    let label = label.trim();
    let name = h.get("kind").and_then(Value::as_u64) == Some(2)
        || (label.ends_with(':') && !label.starts_with(':'))
        || label.ends_with('=');
    let text = label
        .trim_start_matches(':')
        .trim_end_matches([':', '='])
        .trim()
        .to_owned();
    if text.is_empty() {
        return None;
    }
    if name {
        let code = lines.get(usize::try_from(line).ok()?)?;
        let (before, value) = split(code, character);
        if !unclear(&value) || !tells(&text, &before) {
            return None;
        }
    }
    Some(Hint {
        line,
        character,
        kind: if name { "name" } else { "type" },
        text,
    })
}

/// A line's text before and from a column in UTF-16 units.
fn split(line: &str, character: u32) -> (String, String) {
    let units: Vec<u16> = line.encode_utf16().collect();
    let at = usize::try_from(character).map_or(units.len(), |c| c.min(units.len()));
    let (before, value) = units.split_at(at);
    (
        String::from_utf16_lossy(before),
        String::from_utf16_lossy(value),
    )
}

/// Names libraries give to what needs none.
const PLAIN: &[&str] = &[
    "arg", "obj", "object", "value", "str", "string", "other", "pair", "element", "message",
    "format", "key",
];

/// Whether a parameter's name adds something: not one letter with a number,
/// not one of many alike, not what the method's own name says (`setLimit(10)`).
fn tells(name: &str, before: &str) -> bool {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if stem.chars().count() < 3 || PLAIN.contains(&stem) || name.starts_with(['…', '.']) {
        return false;
    }
    let called = before.trim_end().strip_suffix('(').unwrap_or_default();
    !called.to_lowercase().ends_with(&stem.to_lowercase())
}

/// Whether a value says nothing of what it is for: a number, a text, `null`,
/// `true`, something just made. A variable or a call has a name of its own.
fn unclear(value: &str) -> bool {
    let v = value.trim_start();
    let word: String = v
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    matches!(word.as_str(), "null" | "true" | "false" | "new")
        || v.trim_start_matches(['-', '+', '!', '~'])
            .starts_with(|c: char| c.is_ascii_digit())
        || v.starts_with(['"', '\''])
}

/// The names declared with `var` in one line of Java, as columns in UTF-16
/// units: the first of a name and the one after it.
fn vars(line: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let code = line.split("//").next().unwrap_or(line);
    let trimmed = code.trim_start();
    if trimmed.starts_with('*') || trimmed.starts_with("/*") {
        return out;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    for (at, _) in code.match_indices("var ") {
        if code[..at].chars().next_back().is_some_and(is_word) || inside_text(&code[..at]) {
            continue;
        }
        let after = &code[at + 4..];
        let start = at + 4 + (after.len() - after.trim_start().len());
        let name: String = code[start..].chars().take_while(|c| is_word(*c)).collect();
        let next = code[start + name.len()..].trim_start();
        // The code says it: `var order = new Order()`.
        if next
            .trim_start_matches('=')
            .trim_start()
            .starts_with("new ")
        {
            continue;
        }
        // `var x = …`, `for (var x : list)`; anything else is no declaration.
        if name.is_empty() || !next.starts_with(['=', ':']) || next.starts_with("==") {
            continue;
        }
        let units = |to: usize| u32::try_from(code[..to].encode_utf16().count()).unwrap_or(0);
        out.push((units(start), units(start + name.len())));
    }
    out
}

fn inside_text(before: &str) -> bool {
    let mut open = false;
    let mut chars = before.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => open = !open,
            _ => {}
        }
    }
    open
}

/// The type in a hover on a variable: "```java\nList<String> names - demo.A.b()\n```".
fn declared_type(hover: &str) -> Option<String> {
    let line = hover
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("```"))?;
    let declared = line.split(" - ").next()?.split(" = ").next()?.trim();
    let (ty, name) = declared.rsplit_once(' ')?;
    let ty = ty.trim();
    (!ty.is_empty() && ty != "var" && !name.contains(['(', ')'])).then(|| ty.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_var_declares() {
        assert_eq!(vars("    var names = list();"), vec![(8, 13)]);
        assert_eq!(vars("for (var é : all) {"), vec![(9, 10)]);
        assert_eq!(
            vars("try (var a = x(); var b = y()) {"),
            vec![(9, 10), (22, 23)]
        );
        for none in [
            "// var a = 1;",
            " * var a = 1",
            "s = \"var a = 1\";",
            "myvar a = 1;",
            "var a = new A();",
            "var == 1",
        ] {
            assert!(vars(none).is_empty(), "{none}");
        }
    }

    #[test]
    fn reads_the_type_from_a_hover() {
        let t = |s: &str| declared_type(s);
        assert_eq!(
            t("```java\nMap<String, List<Integer>> m - demo.A.b()\n```").as_deref(),
            Some("Map<String, List<Integer>>")
        );
        assert_eq!(t("int n").as_deref(), Some("int"));
        assert_eq!(t("var x"), None);
        assert_eq!(t("names"), None);
    }

    #[test]
    fn names_only_what_does_not_say_what_it_is() {
        for yes in ["42)", "-1", "\"a\"", "null)", "true, x", "new A()", "'c'"] {
            assert!(unclear(yes), "{yes}");
        }
        for no in ["user", "nullable", "find(1)", "newest", "this::a", "x -> 1"] {
            assert!(!unclear(no), "{no}");
        }
    }

    #[test]
    fn a_name_that_says_nothing_new_is_left_out() {
        assert!(tells("limit", "new Page("));
        assert!(tells("urgent", "send(a, "));
        assert!(!tells("limit", "p.setLimit("));
        assert!(!tells("x", "println("));
        assert!(!tells("e1", "List.of("));
        assert!(!tells("arg0", "call("));
        assert!(!tells("…elements", "listOf("));
    }

    #[test]
    fn one_form_for_both_servers() {
        let lines = ["f(1, a)", "val x = 1"];
        let java = json!({ "position": { "line": 0, "character": 2 }, "label": "max:", "kind": 2 });
        let own = json!({ "position": { "line": 0, "character": 5 }, "label": "b:", "kind": 2 });
        let kotlin = json!({ "position": { "line": 1, "character": 5 }, "label": [{ "value": ": " }, { "value": "Int" }], "kind": 1 });
        assert_eq!(
            hint(&java, &lines).map(|h| (h.kind, h.text)),
            Some(("name", "max".to_owned()))
        );
        assert_eq!(hint(&own, &lines), None);
        assert_eq!(
            hint(&kotlin, &lines).map(|h| (h.kind, h.text)),
            Some(("type", "Int".to_owned()))
        );
    }
}
