//! A note: one thing, as a Markdown file a person can read and change.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;
use yaml_rust2::{Yaml, YamlLoader};

use crate::words;

/// What a note is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// How the person likes answers and what they decide themselves.
    Me,
    /// What an agent did wrong, and what was wanted.
    Correction,
    /// Style that no formatter says, tests, libraries.
    #[default]
    Code,
    /// Decisions and why, traps, how it is built and run.
    Project,
    /// Steps that worked.
    HowTo,
}

/// Where a note counts, the narrowest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// One repository.
    #[default]
    Project,
    /// All projects of one organisation.
    Organisation,
    /// Every project.
    Everywhere,
}

/// Where a note is from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum From {
    /// The person typed it.
    Said,
    /// Read from what the person did or said several times.
    Shown,
    /// An agent found it out.
    #[default]
    Agent,
    /// Taken over from another tool, after the person ticked it.
    Brought,
}

/// Whether a note counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Agents are told of it.
    #[default]
    On,
    /// It waits until it is seen again, or the person keeps it.
    Unsure,
    /// Nobody used it for long: found when asked for, not told by itself.
    Asleep,
    /// The person said it is wrong: never told, and not learned again.
    Wrong,
}

/// The longest text of a note.
pub(crate) const LONGEST: usize = 600;

/// Something of the code that a note names, and where it stood last.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rest {
    /// A class, a method or a file, as the note has it.
    pub name: String,
    /// The file, below the top of the project.
    pub file: String,
}

impl Rest {
    /// `OrderService in src/main/java/OrderService.java`.
    fn read(text: &str) -> Option<Self> {
        let (name, file) = text.split_once(" in ").unwrap_or((text, text));
        let fine = !file.is_empty()
            && !file.starts_with(['/', '\\'])
            && !file.contains(':')
            && !file.split(['/', '\\']).any(|s| s == "..");
        (fine && !name.trim().is_empty()).then(|| Self {
            name: name.trim().to_owned(),
            file: file.trim().to_owned(),
        })
    }
    /// It is one that a file of ours could have: no way out of the project.
    pub(crate) fn fine(&self) -> bool {
        Self::read(&self.kept()).as_ref() == Some(self)
    }
    fn kept(&self) -> String {
        if self.name == self.file {
            return self.file.clone();
        }
        format!("{} in {}", self.name, self.file)
    }
}

/// A note.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// The name of its file, without the ending.
    pub id: String,
    /// What it is about.
    pub kind: Kind,
    /// Where it counts.
    pub scope: Scope,
    /// The project it is from: its Git address without the protocol, else its folder.
    pub project: String,
    /// The organisation of that project, as `server/owner`.
    pub organisation: String,
    /// Only for projects with one of these languages; none: for all.
    pub languages: Vec<String>,
    /// Only for work on files like these, such as `*Test.java`; none: for all.
    pub files: Vec<String>,
    /// Where it is from.
    pub from: From,
    /// Whether it counts.
    pub state: State,
    /// Only for models on this computer.
    pub local: bool,
    /// It came up in a session that read pages or outside tools, so that it
    /// counts only once the person keeps it.
    pub outside: bool,
    /// In how many sessions it came up.
    pub seen: u32,
    /// The first day, and the last.
    pub first: String,
    /// The last day it was said or confirmed.
    pub last: String,
    /// The session it is from.
    pub chat: String,
    /// What it names of the code. Looked up before the note is told.
    pub rests_on: Vec<Rest>,
    /// The person said that it holds, whatever the code has.
    pub holds: bool,
    /// The words.
    #[serde(default)]
    pub text: String,
}

/// The head between two lines of `---`, and what follows it.
pub(crate) fn head(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

/// The head as YAML; nothing where it cannot be read.
pub(crate) fn yaml(head: &str) -> Option<Yaml> {
    YamlLoader::load_from_str(head).ok()?.into_iter().next()
}

/// A word of the head, as one of the values of a type.
fn one<T: serde::de::DeserializeOwned + Default>(y: &Yaml) -> Option<T> {
    match y {
        Yaml::BadValue | Yaml::Null => Some(T::default()),
        y => serde_json::from_value(json!(y.as_str()?)).ok(),
    }
}

impl Note {
    /// Reads a file's text. A head with a word that is not known makes no note:
    /// it could be for fewer than we think.
    pub(crate) fn read(path: &Path, whole: &str) -> Option<Self> {
        let (h, body) = head(whole)?;
        let y = yaml(h)?;
        let word = |k: &str| y[k].as_str().unwrap_or_default().trim().to_owned();
        // A date without quotes is a text for this reader.
        let n = Self {
            id: path.file_stem()?.to_str()?.to_owned(),
            kind: one(&y["kind"])?,
            scope: one(&y["scope"])?,
            project: word("project"),
            organisation: word("organisation"),
            languages: y["languages"]
                .as_vec()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().map(str::to_lowercase))
                .collect(),
            files: words::files_like(
                y["files"]
                    .as_vec()
                    .into_iter()
                    .flatten()
                    .filter_map(Yaml::as_str),
            )
            // For fewer than we can tell: no note is better than one for all.
            .ok()?,
            from: one(&y["from"])?,
            state: one(&y["state"])?,
            local: y["local"].as_bool().unwrap_or(false),
            outside: y["outside"].as_bool().unwrap_or(false),
            seen: y["seen"]
                .as_i64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(1),
            first: word("first"),
            last: word("last"),
            chat: word("session"),
            rests_on: y["rests_on"]
                .as_vec()
                .into_iter()
                .flatten()
                .filter_map(|r| Rest::read(r.as_str()?))
                .collect(),
            holds: y["holds"].as_bool().unwrap_or(false),
            text: body.trim().to_owned(),
        };
        (!n.text.is_empty()).then_some(n)
    }

    /// As it is kept.
    pub(crate) fn whole(&self) -> String {
        let word = |v: serde_json::Value| v.as_str().unwrap_or_default().to_owned();
        let mut out = format!(
            "---\nkind: {}\nscope: {}\n",
            word(json!(self.kind)),
            word(json!(self.scope))
        );
        for (k, v) in [
            ("project", &self.project),
            ("organisation", &self.organisation),
        ] {
            if !v.is_empty() {
                out.push_str(&format!("{k}: {}\n", json!(v)));
            }
        }
        if !self.languages.is_empty() {
            out.push_str(&format!("languages: {}\n", json!(self.languages)));
        }
        if !self.files.is_empty() {
            out.push_str(&format!("files: {}\n", json!(self.files)));
        }
        out.push_str(&format!("from: {}\n", word(json!(self.from))));
        if self.state != State::On {
            out.push_str(&format!("state: {}\n", word(json!(self.state))));
        }
        for (k, v) in [
            ("local", self.local),
            ("outside", self.outside),
            ("holds", self.holds),
        ] {
            if v {
                out.push_str(&format!("{k}: true\n"));
            }
        }
        out.push_str(&format!("seen: {}\n", self.seen));
        for (k, v) in [
            ("first", &self.first),
            ("last", &self.last),
            ("session", &self.chat),
        ] {
            if !v.is_empty() {
                out.push_str(&format!("{k}: {}\n", json!(v)));
            }
        }
        if !self.rests_on.is_empty() {
            let all: Vec<String> = self.rests_on.iter().map(Rest::kept).collect();
            out.push_str(&format!("rests_on: {}\n", json!(all)));
        }
        out.push_str(&format!("---\n{}\n", self.text.trim()));
        out
    }

    /// One line of it, for an agent.
    pub(crate) fn line(&self) -> String {
        let words = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.files.is_empty() {
            return format!("- [{}] {words}", self.id);
        }
        format!(
            "- [{}] {words} (for files like {})",
            self.id,
            like(&self.files)
        )
    }
}

/// `*Test.java`, `*IT.java`, each in its marks.
pub(crate) fn like(files: &[String]) -> String {
    let all: Vec<String> = files.iter().map(|f| format!("`{f}`")).collect();
    all.join(", ")
}

/// Today, as `2026-12-29`.
pub(crate) fn today() -> String {
    day(time::OffsetDateTime::now_utc())
}
fn day(t: time::OffsetDateTime) -> String {
    let d = t.date();
    format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}
/// The day so many days ago.
pub(crate) fn days_ago(days: i64) -> String {
    day(time::OffsetDateTime::now_utc() - time::Duration::days(days))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_note_is_a_file_one_can_write_by_hand() {
        let n = Note {
            id: "assertj".into(),
            kind: Kind::HowTo,
            scope: Scope::Organisation,
            project: "github.com/acme/shop".into(),
            organisation: "github.com/acme".into(),
            languages: vec!["kotlin".into()],
            files: vec!["*Test.kt".into(), "**/controller/**".into()],
            from: From::Said,
            state: State::Unsure,
            local: true,
            outside: true,
            seen: 3,
            first: "2026-12-29".into(),
            last: "2026-12-31".into(),
            chat: "chat-1".into(),
            rests_on: vec![
                Rest {
                    name: "OrderService".into(),
                    file: "src/main/java/OrderService.java".into(),
                },
                Rest {
                    name: "docs/set up.md".into(),
                    file: "docs/set up.md".into(),
                },
            ],
            holds: true,
            text: "Tests use AssertJ, not Hamcrest. Why: \"reads better\".".into(),
        };
        let at = Path::new("/m/assertj.md");
        assert_eq!(Note::read(at, &n.whole()).unwrap(), n);
        // By hand, with little in it and a date without quotes.
        let n = Note::read(
            at,
            "---\nkind: me\nscope: everywhere\nfirst: 2026-12-29\n---\nShort answers.\n",
        )
        .unwrap();
        assert_eq!((n.kind, n.scope, n.seen), (Kind::Me, Scope::Everywhere, 1));
        assert_eq!((n.first.as_str(), n.from), ("2026-12-29", From::Agent));
        // A way out of the project is none.
        for bad in ["A in ../x", "/etc/passwd", "A in C:/x", "", "A in "] {
            assert!(Rest::read(bad).is_none(), "{bad}");
        }
        // A scope nobody knows is not taken for the widest, nor for any.
        for bad in [
            "---\nscope: galaxy\n---\nx",
            "no head",
            "---\nkind: me\n---\n \n",
        ] {
            assert!(Note::read(at, bad).is_none(), "{bad}");
        }
    }
}
