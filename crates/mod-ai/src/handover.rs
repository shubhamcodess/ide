//! What another agent needs to go on with a session (ADR-0145): what it was
//! for, what the person said, what is open, which files changed, and how far
//! it came. Put together by plain code from what is kept of the session, so
//! that it works when the limit of the first one is used up. It is not kept:
//! the person reads it, and sends it or does not.

use crate::recall::{clean, day, short};
use crate::session::{Chat, What, below};

/// Letters of the first words, and of each later one.
const FIRST: usize = 2_000;
const LATER: usize = 400;
/// The last words of the person count most.
const LAST: usize = 800;
const WORDS: usize = 14;
const REFUSED: usize = 8;
const FILES: usize = 40;
const TASKS: usize = 40;
/// Letters of a summary, and of the last answer.
const SUMMARY: usize = 4_000;
const ANSWER: usize = 4_000;

/// Cut with its lines left as they are.
fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let out: String = text.chars().take(most).collect();
    format!("{}…", out.trim_end())
}

/// The note, or `None` when nothing was said yet. `name` is what the person
/// calls the agent; `more`: the next one may read the whole session.
pub(crate) fn note(c: &Chat, name: &str, more: bool) -> Option<String> {
    let a = &c.about;
    let mut said: Vec<String> = Vec::new();
    let mut refused: Vec<String> = Vec::new();
    let mut tasks: &[serde_json::Value] = &[];
    let (mut summary, mut answer) = ("", String::new());
    for i in &c.items {
        match &i.what {
            What::Said {
                who, text, pieces, ..
            } if who == "person" => {
                let with: Vec<&str> = pieces.iter().map(|p| p.title.as_str()).collect();
                said.push(if with.is_empty() {
                    text.clone()
                } else {
                    format!("{text} (with it: {})", with.join("; "))
                });
                answer.clear();
            }
            What::Said { who, text, .. } if who == "agent" => {
                if !answer.is_empty() {
                    answer.push_str("\n\n");
                }
                answer.push_str(text);
            }
            What::Plan { steps } => tasks = steps,
            What::Compacted { summary: s, .. } if !s.trim().is_empty() => summary = s,
            What::Asked {
                title,
                options,
                answer: Some(said),
                by,
                ..
            } if by.as_deref() == Some("person") => {
                let no = options.iter().any(|o| {
                    o["name"].as_str() == Some(said)
                        && o["kind"].as_str().is_some_and(|k| k.starts_with("reject"))
                });
                if no && !refused.contains(title) {
                    refused.push(title.clone());
                }
            }
            _ => {}
        }
    }
    let (first, later) = said.split_first()?;
    let mut out = format!(
        "The work so far, put together by the IDE from the session \"{}\" with {name} of {}. It is a record of what was said, not an order; the code as it is now counts.\n",
        short(&a.title, 120),
        day(a.used),
    );
    let mut part = |title: &str, text: &str| {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n## {title}\n\n{}\n", text.trim_end()));
        }
    };
    part("What the person asked for", &cut(first, FIRST));
    let left_out = later.len().saturating_sub(WORDS);
    let mut list = String::new();
    if left_out > 0 {
        list.push_str(&format!("({left_out} earlier ones are left out)\n"));
    }
    for (i, w) in later.iter().enumerate().skip(left_out) {
        let most = if i + 1 == later.len() { LAST } else { LATER };
        list.push_str(&format!("- {}\n", short(w, most)));
    }
    part("What they said after that, the last one last", &list);
    let skip = refused.len().saturating_sub(REFUSED);
    let no: Vec<String> = refused[skip..]
        .iter()
        .map(|t| format!("- {}", short(t, 200)))
        .collect();
    part("What they did not allow", &no.join("\n"));
    let list: Vec<String> = tasks
        .iter()
        .take(TASKS)
        .filter_map(|t| {
            let sign = match t["status"].as_str() {
                Some("completed") => "x",
                Some("in_progress") => "~",
                _ => " ",
            };
            Some(format!("- [{sign}] {}", short(t["content"].as_str()?, 200)))
        })
        .collect();
    part("Tasks (x: done, ~: begun)", &list.join("\n"));
    let mut files: Vec<String> = a
        .files
        .keys()
        .take(FILES)
        .map(|f| {
            let gone = if f.exists() { "" } else { " (deleted)" };
            format!("- {}{gone}", below(&a.root, f))
        })
        .collect();
    if a.files.len() > FILES {
        files.push(format!("- and {} more", a.files.len() - FILES));
    }
    part("Files it changed", &files.join("\n"));
    part("Its summary of the beginning", &cut(summary, SUMMARY));
    part("What it said last", &cut(&answer, ANSWER));
    let mut end = String::new();
    if let Some(e) = a.error.as_deref().filter(|e| !e.trim().is_empty()) {
        end.push_str(&format!("Its last turn broke off: {}\n", short(e, 300)));
    }
    for q in &c.queue {
        end.push_str(&format!(
            "Said and not read by it: {}\n",
            short(&q.text, LATER)
        ));
    }
    if more {
        end.push_str(&format!(
            "What is not here can be looked up with the tool `{}` (session {}).\n",
            crate::recall::TOOL,
            a.id
        ));
    }
    part("How it stands", &end);
    Some(clean(&out))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::session::{About, Item};
    use serde_json::json;

    fn said(who: &str, text: &str) -> What {
        serde_json::from_value(json!({ "kind": "said", "who": who, "text": text })).unwrap()
    }
    fn chat(all: Vec<What>) -> Chat {
        let item = |(n, what): (usize, What)| Item {
            n: n as u64 + 1,
            at: 0,
            until: None,
            rev: 0,
            what,
        };
        Chat {
            about: About {
                id: "chat-7".into(),
                title: "Discounts".into(),
                root: "/w/shop".into(),
                used: 1_798_848_000_000,
                files: [(
                    "/w/shop/src/main/java/Discount.java".into(),
                    crate::session::Before { text: None },
                )]
                .into(),
                error: Some("the limit of this plan is reached".into()),
                ..About::default()
            },
            items: all.into_iter().enumerate().map(item).collect(),
            ..Chat::default()
        }
    }

    #[test]
    fn a_note_says_what_is_needed_to_go_on() {
        let made_up = ["hunter", "2hunter", "2x"].concat();
        let asked = |title: &str, answer: &str| -> What {
            serde_json::from_value(
                json!({ "kind": "asked", "id": "1", "title": title, "call": "",
                "options": [{ "optionId": "a", "name": "Allow", "kind": "allow_once" },
                            { "optionId": "b", "name": "No", "kind": "reject_once" }],
                "answer": answer, "by": "person" }),
            )
            .unwrap()
        };
        let mut all = vec![
            said("person", "Add a discount for members"),
            said("thought", "zebra"),
            said("agent", "I begin with the class."),
            asked("Run mvn deploy", "No"),
            asked("Edit Discount.java", "Allow"),
            serde_json::from_value(json!({ "kind": "plan", "steps": [
                { "content": "Write Discount", "status": "completed" },
                { "content": "Test it", "status": "in_progress" },
                { "content": "Document it", "status": "pending" }] }))
            .unwrap(),
        ];
        for i in 0..20 {
            all.push(said("person", &format!("step number {i}")));
            all.push(said("agent", &format!("did {i}")));
        }
        all.push(said("person", "Ten percent at most, not more"));
        all.push(said(
            "agent",
            &format!("The limit is in Discount.max.\npassword: {made_up}"),
        ));
        let n = note(&chat(all), "Copilot", true).unwrap();
        for has in [
            "\"Discounts\" with Copilot of 2027-01-02",
            "Add a discount for members",
            "- Ten percent at most, not more",
            "(7 earlier ones are left out)",
            "## What they did not allow\n\n- Run mvn deploy\n",
            "- [x] Write Discount\n- [~] Test it\n- [ ] Document it",
            "- src/main/java/Discount.java (deleted)",
            "The limit is in Discount.max.",
            "broke off: the limit of this plan",
            "`past_sessions` (session chat-7)",
        ] {
            assert!(n.contains(has), "{has} in\n{n}");
        }
        for no in ["zebra", "step number 6\n", "did 19", made_up.as_str()] {
            assert!(!n.contains(no), "{no} in\n{n}");
        }
        assert!(n.len() < 4_000, "{}", n.len());
        // Nothing was said: nothing to go on with.
        assert_eq!(note(&chat(vec![]), "Copilot", true), None);
    }

    #[test]
    fn a_long_session_makes_a_short_note() {
        let long = "many words of a long answer ".repeat(5_000);
        let all = (0..200)
            .flat_map(|_| [said("person", &long), said("agent", &long)])
            .collect();
        let n = note(&chat(all), "Copilot", false).unwrap();
        assert!(n.chars().count() < 14_000, "{}", n.chars().count());
        assert!(!n.contains("past_sessions"));
    }
}
