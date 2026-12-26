//! What a review will say, worked out from the draft before anything is sent
//! (ADR-0059): the same plan is shown to the person and sent, and its stamp
//! tells if the draft changed between the two.

use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The longest text GitHub takes in one comment.
const LONGEST: usize = 65_536;

/// Which text a line belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Before the pull request.
    Old,
    /// As the pull request has it.
    New,
}

/// One thing a person wrote and has not sent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
    /// On lines `from..=to` of a file as commit `sha` has it.
    Comment {
        id: String,
        path: String,
        side: Side,
        from: u32,
        to: u32,
        sha: String,
        body: String,
        /// The lines as the person would have them.
        #[serde(default)]
        suggestion: Option<String>,
        /// The lines as they were read, to show and to find them again.
        #[serde(default)]
        quote: String,
    },
    /// An answer in a thread that is on the server.
    Reply {
        id: String,
        thread: String,
        body: String,
    },
    /// The text of the review as a whole.
    Summary { id: String, body: String },
    /// Sending began; the review's id once the server gave one.
    Attempt {
        id: String,
        review: Option<String>,
        /// The drafts that were in it.
        #[serde(default)]
        ids: Vec<String>,
    },
}

impl Item {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Comment { id, .. }
            | Self::Reply { id, .. }
            | Self::Summary { id, .. }
            | Self::Attempt { id, .. } => id,
        }
    }

    /// Why it cannot be kept, if so.
    #[must_use]
    pub fn wrong(&self) -> Option<&'static str> {
        match self {
            Self::Comment { from, to, .. } if *from == 0 || to < from => Some("no such lines"),
            Self::Comment {
                body, suggestion, ..
            } if body.trim().is_empty() && suggestion.is_none() => Some("an empty comment"),
            Self::Reply { body, .. } if body.trim().is_empty() => Some("an empty reply"),
            // Only sending makes one.
            Self::Attempt { .. } => Some("not a draft"),
            Self::Summary { id, .. } if id != "summary" => Some("there is one summary"),
            _ if self.id().is_empty() || self.id().len() > 100 => Some("no usable id"),
            _ => None,
        }
    }
}

/// What the person decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Comment,
    Approve,
    RequestChanges,
}

impl Verdict {
    #[must_use]
    pub fn event(self) -> &'static str {
        match self {
            Self::Comment => "COMMENT",
            Self::Approve => "APPROVE",
            Self::RequestChanges => "REQUEST_CHANGES",
        }
    }
}

/// Where the review goes and what it is about.
#[derive(Debug, Clone)]
pub struct About<'a> {
    /// The repository's address for people.
    pub web: &'a str,
    pub head: &'a str,
    pub from: &'a str,
    pub own: bool,
    pub open: bool,
}

/// A fence longer than any in the text.
fn fenced(kind: &str, text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(3.max(longest + 1));
    let end = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{fence}{kind}\n{text}{end}{fence}")
}

fn with_code(body: &str, kind: &str, code: Option<&str>) -> String {
    let body = body.trim();
    match code {
        None => body.to_owned(),
        Some(c) if body.is_empty() => fenced(kind, c),
        Some(c) => format!("{body}\n\n{}", fenced(kind, c)),
    }
}

/// Whether the lines stand together in one part of the difference, which is
/// where the server takes comments.
fn inside(diff: &Value, path: &str, side: Side, from: u32, to: u32) -> bool {
    let key = match side {
        Side::Old => "old",
        Side::New => "new",
    };
    diff["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["path"] == path)
        .flat_map(|f| f["hunks"].as_array().into_iter().flatten())
        .any(|h| {
            let has = |n: u32| {
                h["lines"]
                    .as_array()
                    .is_some_and(|l| l.iter().any(|x| x[key] == n))
            };
            has(from) && has(to)
        })
}

fn in_url(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// What would be sent, and what stands in the way.
#[must_use]
pub fn plan(items: &[Item], diff: &Value, verdict: Verdict, about: &About<'_>) -> Value {
    let (mut threads, mut replies, mut problems) = (Vec::new(), Vec::new(), Vec::<String>::new());
    let (mut body, mut beside) = (String::new(), 0_u32);
    let mut old_code = 0_u32;
    for i in items {
        if let Item::Summary { body: b, .. } = i {
            b.trim().clone_into(&mut body);
        }
    }
    for i in items {
        match i {
            Item::Comment {
                id,
                path,
                side,
                from,
                to,
                sha,
                body: said,
                suggestion,
                ..
            } => {
                let now = if *side == Side::Old {
                    about.from
                } else {
                    about.head
                };
                if sha != now {
                    old_code += 1;
                    continue;
                }
                if inside(diff, path, *side, *from, *to) {
                    // Only lines that are there can be replaced by a suggestion.
                    let kind = if *side == Side::New { "suggestion" } else { "" };
                    let s = if *side == Side::Old { "LEFT" } else { "RIGHT" };
                    let mut t = json!({ "path": path, "side": s, "line": to,
                                        "body": with_code(said, kind, suggestion.as_deref()) });
                    if from < to {
                        t["startLine"] = json!(from);
                        t["startSide"] = json!(s);
                    }
                    threads.push(json!({ "id": id, "send": t }));
                } else {
                    beside += 1;
                    let lines = if from == to {
                        format!("line {from}")
                    } else {
                        format!("lines {from} to {to}")
                    };
                    let end = if from == to {
                        String::new()
                    } else {
                        format!("-L{to}")
                    };
                    if !body.is_empty() {
                        body.push_str("\n\n");
                    }
                    let _ = write!(
                        body,
                        "[{path}, {lines}]({}/blob/{sha}/{}#L{from}{end})\n\n{}",
                        about.web,
                        in_url(path),
                        with_code(said, "", suggestion.as_deref())
                    );
                }
            }
            Item::Reply { id, thread, body } => {
                replies.push(json!({ "id": id, "thread": thread, "body": body.trim() }));
            }
            Item::Summary { .. } | Item::Attempt { .. } => {}
        }
    }
    if old_code > 0 {
        problems.push(if old_code == 1 {
            "One comment is on code that has changed: place it again or remove it.".to_owned()
        } else {
            format!(
                "{old_code} comments are on code that has changed: place them again or remove them."
            )
        });
    }
    if verdict != Verdict::Comment {
        if about.own {
            problems
                .push("GitHub lets nobody approve or refuse their own pull request.".to_owned());
        } else if !about.open {
            problems.push("It is no longer open, so it can only be commented on.".to_owned());
        }
    }
    if verdict == Verdict::RequestChanges && body.is_empty() {
        problems.push("Say in the summary what has to change.".to_owned());
    }
    if verdict == Verdict::Comment && body.is_empty() && threads.is_empty() && replies.is_empty() {
        problems.push("There is nothing to send yet.".to_owned());
    }
    let long = |s: &Value| s.as_str().is_some_and(|s| s.chars().count() > LONGEST);
    if body.chars().count() > LONGEST
        || threads.iter().any(|t| long(&t["send"]["body"]))
        || replies.iter().any(|r| long(&r["body"]))
    {
        problems.push("A text is longer than GitHub takes (65,536 characters).".to_owned());
    }
    let mut out = json!({ "event": verdict.event(), "head": about.head, "body": body,
                          "threads": threads, "replies": replies });
    let mut h = DefaultHasher::new();
    out.to_string().hash(&mut h);
    out["stamp"] = json!(format!("{:016x}", h.finish()));
    out["beside"] = json!(beside);
    out["problems"] = json!(problems);
    out
}

/// Whether an unfinished review on the server is the one begun here.
#[must_use]
pub fn is_ours(pending: &Value, plan: &Value) -> bool {
    let list = |v: &Value, path: &[&str], body: &[&str]| -> Vec<(String, String)> {
        let at = |x: &Value, k: &[&str]| {
            k.iter()
                .fold(x, |x, k| &x[*k])
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        let mut all: Vec<_> = v
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| (at(x, path), at(x, body)))
            .collect();
        all.sort();
        all
    };
    let there = list(&pending["comments"]["nodes"], &["path"], &["body"]);
    let mut here = list(&plan["threads"], &["send", "path"], &["send", "body"]);
    let replies: Vec<&str> = plan["replies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["body"].as_str())
        .collect();
    // Replies come after the comments, so some may be missing.
    let mut rest = there.clone();
    here.retain(|x| match rest.iter().position(|y| y == x) {
        Some(i) => {
            rest.remove(i);
            false
        }
        None => true,
    });
    here.is_empty() && rest.iter().all(|(_, b)| replies.contains(&b.as_str()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn comment(id: &str, side: Side, from: u32, to: u32, fix: Option<&str>) -> Item {
        Item::Comment {
            id: id.to_owned(),
            path: "src/a b.rs".to_owned(),
            side,
            from,
            to,
            sha: if side == Side::Old { "f" } else { "h" }.to_owned(),
            body: "Why?".to_owned(),
            suggestion: fix.map(str::to_owned),
            quote: String::new(),
        }
    }

    fn diff() -> Value {
        json!({ "files": [{ "path": "src/a b.rs", "hunks": [
            { "lines": [{ "kind": " ", "old": 3, "new": 3 }, { "kind": "-", "old": 4 }, { "kind": "+", "new": 4 }, { "kind": " ", "old": 5, "new": 5 }] },
            { "lines": [{ "kind": "+", "new": 40 }] } ] }] })
    }

    const ABOUT: About<'static> = About {
        web: "https://git.example/acme/pay",
        head: "h",
        from: "f",
        own: false,
        open: true,
    };

    #[test]
    fn comments_go_to_their_lines_and_the_rest_into_the_text() {
        let items = [
            comment("1", Side::New, 3, 4, Some("a\n```\nb")),
            comment("2", Side::Old, 4, 4, None),
            comment("3", Side::New, 5, 40, None),
        ];
        let p = plan(&items, &diff(), Verdict::Approve, &ABOUT);
        assert_eq!(
            p["threads"][0]["send"],
            json!({ "path": "src/a b.rs", "side": "RIGHT", "line": 4, "startLine": 3, "startSide": "RIGHT",
                    "body": "Why?\n\n````suggestion\na\n```\nb\n````" })
        );
        assert_eq!(
            p["threads"][1]["send"],
            json!({ "path": "src/a b.rs", "side": "LEFT", "line": 4, "body": "Why?" })
        );
        // Two parts of the difference: the server would refuse the whole review for it.
        assert_eq!(
            p["body"],
            "[src/a b.rs, lines 5 to 40](https://git.example/acme/pay/blob/h/src/a%20b.rs#L5-L40)\n\nWhy?"
        );
        assert_eq!((&p["beside"], &p["problems"]), (&json!(1), &json!([])));
    }

    #[test]
    fn what_cannot_be_sent_is_said_before() {
        let said = |items: &[Item], v, about: &About<'_>| {
            plan(items, &diff(), v, about)["problems"]
                .as_array()
                .unwrap()
                .len()
        };
        let own = About { own: true, ..ABOUT };
        let closed = About {
            open: false,
            ..ABOUT
        };
        let newer = About { head: "n", ..ABOUT };
        let one = [comment("1", Side::New, 4, 4, None)];
        assert_eq!(said(&[], Verdict::Approve, &ABOUT), 0);
        assert_eq!(said(&[], Verdict::Comment, &ABOUT), 1);
        assert_eq!(said(&one, Verdict::RequestChanges, &ABOUT), 1);
        assert_eq!(said(&one, Verdict::Approve, &own), 1);
        assert_eq!(said(&one, Verdict::Approve, &closed), 1);
        assert_eq!(said(&one, Verdict::Approve, &newer), 1);
        assert_eq!(said(&one, Verdict::Comment, &own), 0);
    }

    #[test]
    fn only_a_review_begun_here_is_taken_for_ours() {
        let p = plan(
            &[comment("1", Side::New, 4, 4, None)],
            &diff(),
            Verdict::Comment,
            &ABOUT,
        );
        let there =
            |b: &str| json!({ "comments": { "nodes": [{ "path": "src/a b.rs", "body": b }] } });
        assert!(is_ours(&there("Why?"), &p));
        assert!(!is_ours(&there("Written on the web"), &p));
        assert!(!is_ours(&json!({ "comments": { "nodes": [] } }), &p));
    }
}
