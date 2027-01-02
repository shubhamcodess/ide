//! A note for the team (D-460): one line in the file of the project that all
//! agents are told, mostly `AGENTS.md`. By hand only: the person sees the
//! change first, and it is left in the working copy for them to review.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use plugin_sdk::ModuleContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::note::{Kind, Note, Scope, State};
use crate::place::Where;
use crate::words::marks;

/// Lines of one note that are remembered: it can be in several projects.
const MOST: usize = 20;

/// A line that came of a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shared {
    /// The folder of the project, where it was put in.
    pub(crate) root: PathBuf,
    /// The file there.
    pub(crate) name: String,
    pub(crate) line: String,
}
pub(crate) type All = BTreeMap<String, Vec<Shared>>;

/// What the person wants, or nothing yet: then it is proposed.
#[derive(Debug, Deserialize)]
pub(crate) struct Share {
    pub(crate) id: String,
    pub(crate) root: PathBuf,
    #[serde(default)]
    pub(crate) heading: Option<String>,
    #[serde(default)]
    pub(crate) line: Option<String>,
    /// The file as it was shown: with it the line is written.
    #[serde(default)]
    pub(crate) was: Option<String>,
}

/// Why a note is not one for the team, if it is none.
pub(crate) fn no(n: &Note, at: &Where) -> Option<&'static str> {
    if n.kind == Kind::Me {
        return Some("it is about you, not about the project");
    }
    if n.local {
        return Some("it is only for models on this computer");
    }
    if n.state != State::On {
        return Some("it does not count yet; keep it first");
    }
    if !at.holds(n) {
        return Some(match n.scope {
            Scope::Project => "it is of another project",
            _ => "it is of another organisation",
        });
    }
    None
}

pub(crate) fn line_of(n: &Note) -> String {
    let text = n.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if n.files.is_empty() {
        return text;
    }
    let like: Vec<String> = n.files.iter().map(|f| format!("`{f}`")).collect();
    format!("For {}: {text}", like.join(", "))
}

/// The heading of a new section, by what the note is.
pub(crate) fn heading_of(n: &Note) -> &'static str {
    match n.kind {
        Kind::Project => "Decisions",
        Kind::HowTo => "How to",
        _ => "Code",
    }
}
/// The one it fits below: a heading that shares a word with it, or is for
/// notes of its kind.
pub(crate) fn fits(n: &Note, headings: &[String]) -> Option<String> {
    let own = marks(&n.text);
    let shares = |h: &&String| marks(h).iter().any(|m| own.contains(m));
    let like: &[&str] = match n.kind {
        Kind::Project => &["decision", "architecture", "design"],
        Kind::HowTo => &["how to", "build", "command", "run"],
        _ => &["style", "convention", "code", "rule"],
    };
    let kind = |h: &&String| like.iter().any(|w| h.to_lowercase().contains(w));
    headings
        .iter()
        .find(shares)
        .or_else(|| headings.iter().find(kind))
        .cloned()
}

fn has(text: &str, line: &str) -> bool {
    text.lines()
        .any(|l| l.trim_start_matches(['-', '*', '+', ' ']).trim() == line)
}
/// Whether the line is still where it was put in.
pub(crate) fn stands(s: &Shared) -> bool {
    std::fs::read_to_string(s.root.join(&s.name)).is_ok_and(|t| has(&t, &s.line))
}
/// Notes whose words every agent has from the file of this project already.
pub(crate) fn told_by_file(all: &All, root: &Path) -> Vec<String> {
    let mut read: BTreeMap<&str, Option<String>> = BTreeMap::new();
    all.iter()
        .filter(|(_, l)| {
            l.iter().any(|s| {
                let t = read
                    .entry(s.name.as_str())
                    .or_insert_with(|| std::fs::read_to_string(root.join(&s.name)).ok());
                t.as_ref().is_some_and(|t| has(t, &s.line))
            })
        })
        .map(|(id, _)| id.clone())
        .collect()
}

pub(crate) fn add(all: &mut All, id: &str, s: Shared) {
    let l = all.entry(id.to_owned()).or_default();
    if !l.contains(&s) {
        l.push(s);
        let over = l.len().saturating_sub(MOST);
        l.drain(..over);
    }
}

/// Asks for the change, and writes it where `was` is there.
pub(crate) async fn ask(
    ctx: &ModuleContext,
    root: &Path,
    heading: &str,
    line: &str,
    was: Option<&str>,
) -> Result<Value, plugin_sdk::PluginError> {
    let q = json!({ "root": root, "title": heading, "line": line, "was": was });
    ctx.invoke("ai.rules.line", q).await
}
