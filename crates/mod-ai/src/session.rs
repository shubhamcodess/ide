//! Sessions with agents as we keep them (ADR-0094): what was said and done
//! in steps, where each stands, and what every file was before.
//!
//! A session outlives the agent's process. It is written to files of its own
//! that only their owner may read, never to the ledger: a transcript can be
//! deleted, the ledger cannot. Windows are told of news by a revision number
//! ([`Store::watch`]).

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plugin_sdk::PluginError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::peer::{fail, lock};
use crate::terms::end_of;

/// Longest text of one output kept; an agent can print a whole build.
pub(crate) const MAX_OUT: usize = 64 * 1024;
/// Longest side of a difference an agent tells.
const MAX_SIDE: usize = 256 * 1024;
/// Input of a step beyond this is not kept.
const MAX_INPUT: usize = 8 * 1024;
/// Stretches of one lane.
const MAX_LINE: usize = 80;
/// How long a window waits for news.
const WAIT: Duration = Duration::from_secs(8);
/// Words of an answer come in pieces; they are told together.
const GATHER: Duration = Duration::from_millis(60);
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// Milliseconds since 1970.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Something that goes along with a question: a piece of code, a log, rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    /// What it is, for example `Orders.java, lines 10 to 20`.
    pub title: String,
    /// Its text. Empty for a whole file or a folder: the agent reads it.
    #[serde(default)]
    pub text: String,
    /// Where it is from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Spot>,
}

/// Where a piece is from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    /// `file`, `folder`, `lines`, `method` or `answer`.
    pub kind: String,
    /// Full path; empty for a part of an answer.
    #[serde(default)]
    pub path: String,
    /// First line, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u32>,
    /// Last line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
}

/// A picture that was sent, kept beside the steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ShotKept")]
pub struct Shot {
    /// Its name.
    pub name: String,
    /// Its media type.
    pub mime: String,
    /// The file it is kept in; empty when it is not.
    pub file: String,
}

/// Before ADR-0099 only the name was kept.
#[derive(Deserialize)]
#[serde(untagged)]
enum ShotKept {
    Name(String),
    Whole {
        name: String,
        mime: String,
        file: String,
    },
}

impl From<ShotKept> for Shot {
    fn from(k: ShotKept) -> Self {
        match k {
            ShotKept::Name(name) => Self {
                name,
                mime: String::new(),
                file: String::new(),
            },
            ShotKept::Whole { name, mime, file } => Self { name, mime, file },
        }
    }
}

/// A place in the agent's own session just before something was said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    /// The agent's session.
    pub session: String,
    /// The agent's name for the place; none for its end.
    pub id: Option<String>,
}

/// A picture that goes along with a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// Its name.
    pub name: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub mime: String,
    /// The bytes as base64.
    pub data: String,
}

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    /// Words of the person, the agent, or its thinking.
    Said {
        /// `person`, `agent` or `thought`.
        who: String,
        /// The words, as Markdown.
        text: String,
        /// What went along.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pieces: Vec<Piece>,
        /// Pictures that went along.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<Shot>,
        /// Where the agent can begin again before these words.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<Cursor>,
    },
    /// A tool the agent used.
    Did {
        /// The agent's id for it.
        call: String,
        /// What it is, in the agent's words.
        title: String,
        /// `read`, `edit`, `execute`, … (ACP's kinds).
        tool: String,
        /// `pending`, `in_progress`, `completed`, `failed`.
        status: String,
        /// Files it is about, `{path, line}`.
        #[serde(default)]
        files: Vec<Value>,
        /// Texts and differences it gave.
        #[serde(default)]
        out: Vec<Value>,
        /// What it was asked with.
        #[serde(default)]
        input: Value,
        /// The tool of the IDE that it is, if it is one.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        ours: String,
        /// The step of a helper that it belongs to, if a helper did it.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        within: String,
    },
    /// The agent's list of what it means to do; the last one counts.
    Plan {
        /// `{content, status, priority}`.
        steps: Vec<Value>,
    },
    /// A small screen that the agent described (ADR-0124); its number in the
    /// session is its id.
    Panel {
        /// What it shows.
        title: String,
        /// `{kind, of}`, checked before.
        parts: Vec<Value>,
    },
    /// The agent put what was said into a summary, to have room again.
    Compacted {
        /// The agent's id for it.
        id: String,
        /// `in_progress`, `completed`, `failed`, `cancelled`.
        status: String,
        /// What it goes on from, where the agent tells it.
        #[serde(default)]
        summary: String,
        /// What went wrong.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        /// Tokens before and after, as the agent told them; 0: not told.
        #[serde(default)]
        before: u64,
        #[serde(default)]
        after: u64,
    },
    /// A question to the person.
    Asked {
        /// Ours, unique for all agents.
        id: String,
        /// What it is about.
        title: String,
        /// The step it is about.
        call: String,
        /// `{optionId, name, kind}`.
        options: Vec<Value>,
        /// The chosen option's name, once answered.
        answer: Option<String>,
        /// `person`, `setting`, `rule` or `cancelled`.
        by: Option<String>,
        /// About a tool of the IDE.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ours: bool,
        /// Whether several agents shall work on this, with the parts beside it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        plan: bool,
        /// A skill to add: its folder and files, to be read before the answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skill: Option<Value>,
        /// A plan for Git: its steps, to be seen before the answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git: Option<Value>,
    },
    /// A turn came to its end.
    Ended {
        /// The agent's reason, or `failed`.
        reason: String,
        /// What went wrong.
        error: Option<String>,
    },
}

/// A step with its time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Its number in the session.
    pub n: u64,
    /// When it began.
    pub at: u64,
    /// When it was over.
    pub until: Option<u64>,
    /// The revision it changed at last; not kept.
    #[serde(skip_deserializing, default)]
    pub rev: u64,
    /// What.
    #[serde(flatten)]
    pub what: What,
}

impl Item {
    fn of_person(&self) -> bool {
        matches!(&self.what, What::Said { who, .. } if who == "person")
    }
}

/// Lines of a file that a session is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Path below the folder of the session.
    pub path: String,
    /// First line, from 1.
    pub from: u32,
    /// Last line.
    pub to: u32,
    /// The code, to find it again.
    #[serde(default)]
    pub quote: String,
}

/// The text of a file before the agent changed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Before {
    /// The name it is kept under; none when there was no file.
    pub(crate) text: Option<String>,
}

/// What is kept of a session beside its steps.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct About {
    pub(crate) id: String,
    pub(crate) agent: String,
    pub(crate) root: PathBuf,
    /// Folders it works in besides `root`.
    #[serde(default)]
    pub(crate) also: Vec<PathBuf>,
    /// Those that an agent was told of in words, as its protocol has no
    /// place for them.
    #[serde(default)]
    pub(crate) told: Vec<PathBuf>,
    pub(crate) workspace: Option<PathBuf>,
    pub(crate) title: String,
    /// The person gave the title.
    pub(crate) named: bool,
    /// It has a name that tells its work, not only the first words.
    pub(crate) titled: bool,
    pub(crate) created: u64,
    pub(crate) used: u64,
    /// The session that started this one, or that it branched off.
    pub(crate) parent: Option<String>,
    /// The person's own group of sessions of its project.
    pub(crate) group: Option<String>,
    pub(crate) at: Option<Place>,
    /// The agent's own id, to go on with it.
    pub(crate) session: Option<String>,
    /// It goes on from here, in a session of the agent that is not made yet.
    pub(crate) fork: Option<Cursor>,
    pub(crate) turns: u64,
    pub(crate) files: BTreeMap<PathBuf, Before>,
    /// What each file was as a turn began, by the number of the words that
    /// began it.
    pub(crate) marks: BTreeMap<u64, BTreeMap<PathBuf, Before>>,
    /// Choices the agent offers: model, mode, …
    pub(crate) options: Vec<Value>,
    pub(crate) commands: Vec<Value>,
    pub(crate) usage: Value,
    /// What it used of a connection of one's own (ADR-0148).
    #[serde(default, skip_serializing_if = "is_nothing")]
    pub(crate) spent: crate::own_use::Spent,
    /// What fills its memory, as it told last: `{at, used, groups, text}`.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub(crate) fills: Value,
    /// What it did when: `[kind, from, to]`.
    pub(crate) line: Vec<(String, u64, u64)>,
    /// How the last turn ended.
    pub(crate) ended: Option<String>,
    pub(crate) error: Option<String>,
    /// The instructions were sent.
    pub(crate) instructed: bool,
    /// Instructions for just this session.
    #[serde(default)]
    pub(crate) rules: String,
    /// All of them, as they were told last. Under a name of its own: before,
    /// it was also set for sessions that were told nothing.
    #[serde(default, rename = "rules_said")]
    pub(crate) rules_told: Option<String>,
    /// It may lead other agents (ADR-0115), and was told how.
    #[serde(default)]
    pub(crate) team: bool,
    #[serde(default)]
    pub(crate) team_told: bool,
    /// The list of skills it was told last.
    #[serde(default)]
    pub(crate) skills_told: String,
    /// Skills the person switched on or off for all of this session.
    #[serde(default)]
    pub(crate) lasting: BTreeMap<String, bool>,
    /// Those that are on, as the agent was told them: their contents' sums.
    #[serde(default)]
    pub(crate) lasting_told: BTreeMap<String, String>,
    /// What went to it from memory and came out of it (ADR-0144).
    #[serde(default)]
    pub(crate) memory: crate::memory::Memory,
    /// A turn is running; still true after a crash.
    pub(crate) working: bool,
    /// Choices of the person, by the id or category of the option.
    pub(crate) want: BTreeMap<String, Value>,
    /// Counts texts kept.
    pub(crate) texts: u64,
}

fn is_nothing(s: &crate::own_use::Spent) -> bool {
    s.asked == 0
}

impl About {
    /// Every folder it works in, the first one first.
    pub(crate) fn roots(&self) -> Vec<PathBuf> {
        std::iter::once(&self.root)
            .chain(&self.also)
            .cloned()
            .collect()
    }
}

/// What a person says next.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Say {
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) pieces: Vec<Piece>,
    #[serde(default)]
    pub(crate) pictures: Vec<Picture>,
    /// Its number while it waits.
    #[serde(default, skip_deserializing)]
    pub(crate) id: u64,
    /// It goes into the turn under way by itself, when the person had time to
    /// take it back.
    #[serde(default, skip_deserializing)]
    pub(crate) soon: bool,
    /// What a hook found, in place of words of the person.
    #[serde(skip)]
    pub(crate) by_hook: bool,
}

/// A session at work or at rest.
#[derive(Debug, Default)]
pub(crate) struct Chat {
    pub(crate) about: About,
    pub(crate) items: Vec<Item>,
    /// The steps were read from their file.
    pub(crate) loaded: bool,
    pub(crate) rev: u64,
    /// Steps up to this revision are written.
    pub(crate) written: u64,
    /// Steps were taken away: the file is written anew, and windows get all.
    pub(crate) anew: bool,
    pub(crate) cut: u64,
    pub(crate) running: bool,
    pub(crate) queue: Vec<Say>,
    /// The number of the last one that waited.
    pub(crate) waited: u64,
    /// Said before in a session that cannot be gone on with.
    pub(crate) carry: Option<String>,
    /// The agent tells the past again; we have it.
    pub(crate) muted: bool,
    /// Counts looks at the files that found something, so windows read them again.
    pub(crate) edits: u64,
    /// The person stopped the turn, perhaps before the agent was there.
    pub(crate) stop: bool,
    /// The answer to a question of the app's own in this session, which is not
    /// part of what is said. Not kept.
    pub(crate) aside: Option<String>,
    /// When the agent or the person last did something in it. Not kept.
    pub(crate) touched: Option<std::time::Instant>,
    /// Why it is silent: `{host, from, why}`. Not kept.
    pub(crate) note: Option<Value>,
    /// Where it is in the files: `{path, line, text, tool, call, live, at}`. Not kept.
    pub(crate) spot: Option<Value>,
    /// What the commands in terminals said, by the agent's id for them:
    /// `{text, less, term, title, ended, exit, stopped}`. Not kept.
    pub(crate) terms: BTreeMap<String, Value>,
    /// A question of ours (a commit summary): no writes, not shown, not kept.
    pub(crate) read_only: bool,
    /// Said in place of the agent's own beginnings, where it can be; it has no
    /// tools then. For small questions that are to be answered soon.
    pub(crate) bare: Option<String>,
    /// Files with changes when the turn began, by full path.
    pub(crate) dirty: HashMap<PathBuf, Option<String>>,
    /// The commit each repository was at.
    pub(crate) heads: HashMap<PathBuf, Option<String>>,
}

/// The colour of a lane for a step.
fn lane(tool: &str, title: &str, input: &Value) -> &'static str {
    match tool {
        "read" | "search" | "fetch" => "read",
        "edit" | "delete" | "move" => "edit",
        "execute" => {
            let said = input
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or(title)
                .to_lowercase();
            let test = said
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| matches!(w, "test" | "tests" | "verify" | "check" | "pytest" | "jest"));
            if test { "test" } else { "run" }
        }
        _ => "say",
    }
}

impl Chat {
    pub(crate) fn asks(&self) -> bool {
        self.items.iter().rev().any(|i| {
            matches!(
                &i.what,
                What::Asked {
                    answer: None,
                    by: None,
                    ..
                }
            )
        })
    }

    fn state(&self) -> &'static str {
        if self.running && self.aside.is_none() {
            return if self.asks() { "asks" } else { "works" };
        }
        match self.about.ended.as_deref() {
            None => "new",
            Some("failed" | "sign_in") => "failed",
            Some("cancelled") => "stopped",
            Some("refusal" | "max_tokens" | "max_turn_requests") => "halted",
            Some(_) => "done",
        }
    }

    /// Puts time on the lane.
    fn mark(&mut self, kind: &str, at: u64) {
        let line = &mut self.about.line;
        match line.last_mut() {
            Some(l) if l.0 == kind => l.2 = l.2.max(at),
            Some(l) => {
                // Without a gap while it works.
                l.2 = l.2.max(at);
                line.push((kind.to_owned(), at, at));
            }
            None => line.push((kind.to_owned(), at, at)),
        }
        if line.len() > MAX_LINE {
            // The shortest goes into the one before it.
            let i = (1..line.len() - 1)
                .min_by_key(|&i| line[i].2 - line[i].1)
                .unwrap_or(1);
            let gone = line.remove(i);
            line[i - 1].2 = line[i - 1].2.max(gone.2);
        }
    }

    fn push(&mut self, what: What, rev: u64) -> &mut Item {
        let n = self.items.last().map_or(1, |i| i.n + 1);
        self.items.push(Item {
            n,
            at: now(),
            until: None,
            rev,
            what,
        });
        let last = self.items.len() - 1;
        &mut self.items[last]
    }

    /// The number of the words that began the last turn.
    fn turn(&self) -> Option<u64> {
        self.items.iter().rev().find(|i| i.of_person()).map(|i| i.n)
    }

    /// Whether the last turn has a mark of this file.
    pub(crate) fn marked(&self, path: &Path) -> bool {
        self.turn()
            .and_then(|n| self.about.marks.get(&n))
            .is_some_and(|m| m.contains_key(path))
    }

    fn brief(&self) -> Value {
        let a = &self.about;
        let asks: Vec<&Item> = if self.running {
            self.items
                .iter()
                .filter(|i| {
                    matches!(
                        &i.what,
                        What::Asked {
                            answer: None,
                            by: None,
                            ..
                        }
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        json!({
            "chat": a.id,
            "agent": a.agent,
            "root": a.root,
            "also": a.also,
            "title": a.title,
            "created": a.created,
            "used": a.used,
            "parent": a.parent,
            "group": a.group,
            "team": a.team,
            "lasting": a.lasting,
            "memory": a.memory.brief(),
            "at": a.at,
            "turns": a.turns,
            "running": self.running && self.aside.is_none(),
            "state": self.state(),
            "ended": a.ended,
            "error": a.error,
            "files": a.files.keys().map(|p| below(&a.root, p)).collect::<Vec<_>>(),
            "edits": self.edits,
            "want": a.want,
            "options": a.options,
            "commands": a.commands,
            "terminals": self.at_work_in(),
            "usage": a.usage,
            "spent": (a.spent.asked > 0).then_some(a.spent),
            "fills": crate::fills::again(&a.fills),
            "line": a.line,
            "queue": self.queue.iter().map(|q| json!({ "id": q.id, "text": q.text, "soon": q.soon })).collect::<Vec<_>>(),
            "asks": asks,
            "note": self.note,
            "spot": self.spot,
            "rev": self.rev,
        })
    }

    /// Commands that go on in terminals of the app after their step.
    fn at_work_in(&self) -> Vec<Value> {
        // Those of a step at work are seen there.
        let seen: Vec<&str> = self
            .items
            .iter()
            .filter_map(|i| match &i.what {
                What::Did { status, out, .. } if status == "in_progress" => Some(out),
                _ => None,
            })
            .flatten()
            .filter_map(|o| o["terminal"].as_str())
            .collect();
        let runs = |(id, t): &(&String, &Value)| {
            t["term"].is_u64() && t["ended"] != true && !seen.contains(&id.as_str())
        };
        let told = |(_, t): (_, &Value)| json!({ "term": t["term"], "title": t["title"] });
        self.terms.iter().filter(runs).map(told).collect()
    }

    /// Whether the agent said or did anything since the person spoke.
    pub(crate) fn answered(&self) -> bool {
        self.items.last().is_some_and(|i| {
            !i.of_person() && !matches!(&i.what, What::Ended { reason, .. } if reason != "end_turn")
        })
    }

    /// Puts words behind those that wait; their number.
    pub(crate) fn wait(&mut self, say: &Say, soon: bool) -> u64 {
        self.waited += 1;
        let mut say = say.clone();
        (say.id, say.soon) = (self.waited, soon);
        self.queue.push(say);
        self.waited
    }

    /// Takes words out of those that wait, with their place.
    pub(crate) fn no_wait(&mut self, id: u64) -> Option<(usize, Say)> {
        let i = self.queue.iter().position(|q| q.id == id)?;
        Some((i, self.queue.remove(i)))
    }

    /// Whether the agent has a command of this name.
    pub(crate) fn knows(&self, name: &str) -> bool {
        self.about.commands.iter().any(|c| c["name"] == name)
    }

    /// What the person said, the first one first.
    pub(crate) fn persons_words(&self) -> impl Iterator<Item = &str> {
        self.items.iter().filter_map(|i| match &i.what {
            What::Said { who, text, .. } if who == "person" => Some(text.as_str()),
            _ => None,
        })
    }

    /// Whether these words stand in what the person typed.
    pub(crate) fn person_wrote(&self, words: &str) -> bool {
        self.items.iter().any(|i| {
            matches!(&i.what, What::Said { who, text, .. } if who == "person" && text.contains(words))
        })
    }

    /// What the agent said and how many tools it used since the person spoke.
    pub(crate) fn answer(&self) -> (String, u64) {
        let from = self
            .items
            .iter()
            .rposition(|i| matches!(&i.what, What::Said { who, .. } if who == "person"))
            .map_or(0, |i| i + 1);
        let mut text = String::new();
        let mut tools = 0;
        for i in &self.items[from..] {
            match &i.what {
                What::Said { who, text: t, .. } if who == "agent" => text.push_str(t),
                What::Did { .. } => tools += 1,
                _ => {}
            }
        }
        (text, tools)
    }

    /// The command of a step, if it has one.
    pub(crate) fn command(&self, id: &str) -> Option<String> {
        self.items.iter().rev().find_map(|i| match &i.what {
            What::Did { call, input, .. } if call == id => {
                input["command"].as_str().map(str::to_owned)
            }
            _ => None,
        })
    }

    /// The words of the person that this turn is about.
    pub(crate) fn asked_last(&self) -> u64 {
        let last = self.items.iter().rev().find(|i| i.of_person());
        last.map_or(0, |i| i.n)
    }

    /// Seconds since the words of the person that began the last turn.
    pub(crate) fn took(&self) -> u64 {
        let last = self.items.iter().rev().find(|i| i.of_person());
        last.map_or(0, |i| now().saturating_sub(i.at) / 1000)
    }

    /// The kind and the files of a step.
    pub(crate) fn step(&self, id: &str) -> Option<(String, Vec<PathBuf>)> {
        self.items.iter().rev().find_map(|i| match &i.what {
            What::Did {
                call, tool, files, ..
            } if call == id => Some((
                tool.clone(),
                files
                    .iter()
                    .filter_map(|f| f.get("path").and_then(Value::as_str))
                    .map(PathBuf::from)
                    .collect(),
            )),
            _ => None,
        })
    }

    /// How long nothing was heard of a turn, when that says something: a
    /// tool at work and an open question are silent for a reason.
    pub(crate) fn silent(&self) -> Option<std::time::Duration> {
        let last = self.items.last()?;
        let at_work = matches!(&last.what, What::Did { status, .. } if status == "pending" || status == "in_progress");
        (self.running && !at_work && !self.asks()).then(|| {
            std::time::Duration::from_millis(now().saturating_sub(last.until.unwrap_or(last.at)))
        })
    }

    /// The conversation as text, the newest part when it is long.
    /// A step as hooks know it, and what came out of it.
    pub(crate) fn did(&self, of: &str) -> Option<(crate::hooks::Deed, String)> {
        self.items.iter().rev().find_map(|i| match &i.what {
            What::Did {
                call,
                tool,
                files,
                out,
                input,
                ours,
                ..
            } if call == of => {
                let mut paths: Vec<String> = ["file_path", "notebook_path", "path"]
                    .iter()
                    .filter_map(|k| input[*k].as_str().map(str::to_owned))
                    .collect();
                paths.extend(
                    files
                        .iter()
                        .filter_map(|f| f["path"].as_str().map(str::to_owned)),
                );
                paths.sort();
                paths.dedup();
                let text: Vec<&str> = out.iter().filter_map(|o| o["text"].as_str()).collect();
                let deed = crate::hooks::Deed {
                    command: input["command"].as_str().map(str::to_owned),
                    files: paths,
                    tool: ["subagent_type", "agent_type", "agent_name"]
                        .iter()
                        .find_map(|k| input[*k].as_str().map(str::to_owned))
                        .unwrap_or_else(|| if ours.is_empty() { tool } else { ours }.clone()),
                    pattern: None,
                };
                Some((deed, text.join("\n")))
            }
            _ => None,
        })
    }

    pub(crate) fn transcript(&self, most: usize) -> String {
        let mut out = String::new();
        for i in &self.items {
            match &i.what {
                What::Said { who, text, .. } if who != "thought" => {
                    let who = if who == "person" { "Person" } else { "Agent" };
                    out.push_str(&format!("{who}: {text}\n\n"));
                }
                What::Did { title, status, .. } => {
                    out.push_str(&format!("({title}: {status})\n\n"));
                }
                _ => {}
            }
        }
        if out.len() > most {
            let mut from = out.len() - most;
            while !out.is_char_boundary(from) {
                from += 1;
            }
            out = format!("…{}", &out[from..]);
        }
        out
    }
}

/// `path` below `root` with `/`, or whole when it is elsewhere.
pub(crate) fn below(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut to = most;
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    format!("{}\n… ({} more characters)", &text[..to], text.len() - to)
}

/// What a tool gave, without what we do not show.
fn outputs(update: &Value) -> Option<Vec<Value>> {
    let list = update.get("content").and_then(Value::as_array);
    let mut out: Vec<Value> = list
        .into_iter()
        .flatten()
        .filter_map(|c| match c.get("type").and_then(Value::as_str)? {
            "content" => {
                let b = c.get("content")?;
                let text = b
                    .get("text")
                    .or_else(|| b.pointer("/resource/text"))
                    .and_then(Value::as_str);
                Some(match text {
                    Some(t) => json!({ "text": cut(t, MAX_OUT) }),
                    None => json!({ "other": b.get("type") }),
                })
            }
            "diff" => {
                let side = |k: &str| {
                    c.get(k)
                        .and_then(Value::as_str)
                        .filter(|t| t.len() <= MAX_SIDE)
                };
                Some(json!({ "path": c.get("path"), "old": side("oldText"), "new": side("newText") }))
            }
            "terminal" => Some(json!({ "terminal": c.get("terminalId")? })),
            _ => None,
        })
        .collect();
    if out.is_empty() {
        let raw = update.get("rawOutput")?;
        let text = raw.as_str().or_else(|| {
            [
                "output",
                "formatted_output",
                "aggregated_output",
                "stdout",
                "content",
                // Why it was refused.
                "message",
            ]
            .iter()
            .find_map(|k| raw.get(*k).and_then(Value::as_str))
        })?;
        if !text.trim().is_empty() {
            out.push(json!({ "text": cut(text, MAX_OUT) }));
        }
    }
    (list.is_some() || !out.is_empty()).then_some(out)
}

fn input_of(update: &Value) -> Option<Value> {
    let raw = update.get("rawInput").filter(|v| !v.is_null())?;
    let mut v = raw.clone();
    // A command may come as its words.
    if let Some(words) = raw.get("command").and_then(Value::as_array) {
        let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
        v["command"] = json!(words.join(" "));
    }
    if v.to_string().len() > MAX_INPUT {
        let mut small = serde_json::Map::new();
        for k in [
            "command",
            "path",
            "file_path",
            "pattern",
            "description",
            "query",
        ] {
            if let Some(x) = v.get(k).and_then(Value::as_str) {
                small.insert(k.to_owned(), json!(cut(x, 2_000)));
            }
        }
        return Some(Value::Object(small));
    }
    Some(v)
}

/// How texts of ours begin that go before the person's words. An agent that
/// names a session by its first words must not name it by these.
pub(crate) const RULES: &str = "Instructions for this session";
pub(crate) const PAST: &str = "What was said in this session before";
pub(crate) const INSIDE: &str = "The person asks from inside the file";
pub(crate) const WHERE: &str = "This session works in these folders";

pub(crate) const LOGS: &str = "Attached logs";

/// It names what was attached, such as `PayApp.java:`, not what was asked.
fn piece_in(items: &[Item], title: &str) -> bool {
    items.iter().any(|i| match &i.what {
        What::Said { pieces, .. } => pieces
            .iter()
            .filter_map(|p| title.trim().strip_prefix(&p.title))
            .any(|rest| rest.starts_with(':') || rest.starts_with(" (`")),
        _ => false,
    })
}

fn ours_in(title: &str) -> bool {
    let t = title.trim_start_matches(|c: char| !c.is_alphanumeric());
    // What was attached, as some agents write it before the words.
    [
        RULES,
        PAST,
        INSIDE,
        WHERE,
        LOGS,
        "Resource link: ",
        "Embedded resource",
    ]
    .iter()
    .any(|o| t.starts_with(&o[..o.len().min(24)]))
}

/// The first line of what was asked, as a title.
pub(crate) fn title_of(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    let line = line.unwrap_or("New session");
    if line.chars().count() <= 70 {
        return line.to_owned();
    }
    let short: String = line.chars().take(69).collect();
    format!("{}…", short.trim_end())
}

/// A tool that came to its end.
#[derive(Debug, Clone)]
pub(crate) struct Finished {
    pub(crate) call: String,
    pub(crate) title: String,
    pub(crate) tool: String,
    pub(crate) status: String,
    /// Differences it told: `{path, old, new}`.
    pub(crate) told: Vec<Value>,
}

/// All sessions.
pub(crate) struct Store {
    dir: Mutex<Option<PathBuf>>,
    all: Mutex<HashMap<String, Chat>>,
    gone: Mutex<Vec<(u64, String)>>,
    rev: AtomicU64,
    next: AtomicU64,
    told: tokio::sync::Notify,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            dir: Mutex::new(None),
            all: Mutex::new(HashMap::new()),
            gone: Mutex::new(Vec::new()),
            // Never a number that a window still has from the run before.
            rev: AtomicU64::new(now()),
            next: AtomicU64::new(1),
            told: tokio::sync::Notify::new(),
        }
    }
}

pub(crate) fn own_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn own_file(path: &Path, append: bool) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.create(true).write(true);
    if append {
        o.append(true);
    } else {
        o.truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

pub(crate) fn put_own(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("new");
    own_file(&tmp, false)?.write_all(bytes)?;
    std::fs::rename(&tmp, path)
}

/// A title from the first words of the person in a kept session.
fn first_words(at: &Path) -> Option<String> {
    let text = std::fs::read_to_string(at.join("steps.jsonl")).ok()?;
    text.lines()
        .filter_map(|l| serde_json::from_str::<Item>(l).ok())
        .find_map(|i| match i.what {
            What::Said { who, text, .. } if who == "person" => Some(title_of(&text)),
            _ => None,
        })
}

fn ours(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl Store {
    /// Reads what is kept and throws away what is older than `days`; with 0
    /// nothing is thrown away.
    pub(crate) fn begin(&self, dir: PathBuf, days: u64) {
        let mut kept = lock(&self.dir);
        if kept.is_some() {
            return;
        }
        if let Err(e) = own_dir(&dir) {
            tracing::warn!(error = %e, "sessions with agents cannot be kept");
            return;
        }
        let oldest = match days {
            0 => 0,
            n => now().saturating_sub(n.saturating_mul(DAY_MS)),
        };
        let mut all = lock(&self.all);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let at = e.path();
            let Ok(text) = std::fs::read_to_string(at.join("about.json")) else {
                continue;
            };
            let Ok(mut about) = serde_json::from_str::<About>(&text) else {
                tracing::warn!(path = %at.display(), "a session with an agent cannot be read");
                continue;
            };
            if about.used < oldest {
                let _ = std::fs::remove_dir_all(&at);
                continue;
            }
            if std::mem::take(&mut about.working) {
                about.ended = Some("cancelled".to_owned());
                about.error = Some("The program was closed while it worked.".to_owned());
            }
            if ours_in(&about.title) && !about.named {
                about.title = first_words(&at).unwrap_or_default();
            }
            all.entry(about.id.clone()).or_insert_with(|| Chat {
                rev: self.rev.fetch_add(1, Ordering::Relaxed) + 1,
                about,
                ..Chat::default()
            });
        }
        *kept = Some(dir);
    }

    /// The file with the steps of a session.
    pub(crate) fn steps_file(&self, id: &str) -> Option<PathBuf> {
        Some(self.place(id)?.join("steps.jsonl"))
    }
    /// What is known of all sessions of the person without their steps.
    pub(crate) fn metas(&self) -> Vec<crate::recall::Meta> {
        lock(&self.all)
            .values()
            .filter(|c| !c.read_only)
            .map(|c| crate::recall::Meta {
                id: c.about.id.clone(),
                title: c.about.title.clone(),
                agent: c.about.agent.clone(),
                roots: c.about.roots(),
                used: c.about.used,
                off: c.about.memory.off,
            })
            .collect()
    }

    fn place(&self, id: &str) -> Option<PathBuf> {
        lock(&self.dir)
            .as_ref()
            .filter(|_| ours(id))
            .map(|d| d.join(id))
    }

    /// A short name nobody else has.
    pub(crate) fn name(&self, what: &str) -> String {
        format!(
            "{what}-{}-{}",
            now(),
            self.next.fetch_add(1, Ordering::Relaxed)
        )
    }

    pub(crate) fn add(&self, mut chat: Chat) {
        let rev = self.bump();
        chat.rev = rev;
        chat.loaded = true;
        let id = chat.about.id.clone();
        lock(&self.all).insert(id.clone(), chat);
        self.save(&id);
        self.told.notify_waiters();
    }

    fn bump(&self) -> u64 {
        self.rev.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Changes a session and tells the windows.
    pub(crate) fn with<T>(&self, id: &str, f: impl FnOnce(&mut Chat, u64) -> T) -> Option<T> {
        let mut all = lock(&self.all);
        let chat = all.get_mut(id)?;
        let rev = self.bump();
        chat.rev = rev;
        let out = f(chat, rev);
        drop(all);
        self.told.notify_waiters();
        Some(out)
    }

    /// Looks at a session.
    /// Shows a panel in a session, or changes one that is there.
    pub(crate) fn panel(
        &self,
        id: &str,
        change: Option<u64>,
        title: String,
        parts: Vec<Value>,
    ) -> Result<u64, String> {
        let done = self.with(id, |c, rev| {
            let what = What::Panel { title, parts };
            let Some(n) = change else {
                return Ok(c.push(what, rev).n);
            };
            let there = c
                .items
                .iter_mut()
                .find(|i| i.n == n && matches!(i.what, What::Panel { .. }));
            let i = there.ok_or_else(|| format!("there is no panel {n} in this session"))?;
            i.what = what;
            i.rev = rev;
            Ok(n)
        });
        done.ok_or("this session is not open any more")?
    }

    pub(crate) fn see<T>(&self, id: &str, f: impl FnOnce(&Chat) -> T) -> Option<T> {
        lock(&self.all).get(id).map(f)
    }

    pub(crate) fn need<T>(&self, id: &str, f: impl FnOnce(&Chat) -> T) -> Result<T, PluginError> {
        self.see(id, f)
            .ok_or_else(|| fail(format!("unknown chat `{id}`")))
    }

    /// A session by our id for it, or by the agent's own.
    pub(crate) fn known(&self, id: &str) -> Option<String> {
        let all = lock(&self.all);
        if all.contains_key(id) {
            return Some(id.to_owned());
        }
        all.iter()
            .find(|(_, c)| c.about.session.as_deref() == Some(id))
            .map(|(k, _)| k.clone())
    }

    /// Reads the steps of an old session when they are first needed.
    pub(crate) fn load(&self, id: &str) {
        if self.see(id, |c| c.loaded).unwrap_or(true) {
            return;
        }
        let mut items: BTreeMap<u64, Item> = BTreeMap::new();
        if let Some(at) = self.place(id) {
            let text = std::fs::read_to_string(at.join("steps.jsonl")).unwrap_or_default();
            // A step that changed is there again further down; the last one counts.
            for i in text
                .lines()
                .filter_map(|l| serde_json::from_str::<Item>(l).ok())
            {
                items.insert(i.n, i);
            }
        }
        let mut all = lock(&self.all);
        let Some(c) = all.get_mut(id).filter(|c| !c.loaded) else {
            return;
        };
        let rev = c.rev;
        c.items = items.into_values().collect();
        for i in &mut c.items {
            i.rev = rev;
            // The terminals of a run before are gone.
            if let What::Did { out, .. } = &mut i.what {
                for o in out.iter_mut().filter(|o| o.get("terminal").is_some()) {
                    if let Some(o) = o.as_object_mut() {
                        o.remove("term");
                        o.insert("ended".to_owned(), json!(true));
                    }
                }
            }
        }
        c.written = rev;
        c.loaded = true;
        close(c, rev);
    }

    /// Writes what is new of a session.
    pub(crate) fn save(&self, id: &str) {
        let Some(at) = self.place(id) else { return };
        let mut all = lock(&self.all);
        let Some(c) = all.get_mut(id).filter(|c| !c.read_only) else {
            return;
        };
        let done = (|| -> std::io::Result<()> {
            own_dir(&at)?;
            let mut lines = String::new();
            for i in c.items.iter().filter(|i| c.anew || i.rev > c.written) {
                lines.push_str(&serde_json::to_string(i)?);
                lines.push('\n');
            }
            if c.anew {
                put_own(&at.join("steps.jsonl"), lines.as_bytes())?;
            } else if !lines.is_empty() {
                own_file(&at.join("steps.jsonl"), true)?.write_all(lines.as_bytes())?;
            }
            put_own(&at.join("about.json"), &serde_json::to_vec(&c.about)?)
        })();
        match done {
            Ok(()) => {
                c.written = self.rev.load(Ordering::Relaxed);
                c.anew = false;
            }
            Err(e) => tracing::warn!(error = %e, "a session with an agent was not written"),
        }
    }

    /// Deletes a session for good.
    pub(crate) fn forget(&self, id: &str) -> bool {
        let there = lock(&self.all).remove(id);
        let Some(c) = there else { return false };
        if !c.read_only {
            if let Some(at) = self.place(id) {
                let _ = std::fs::remove_dir_all(at);
            }
            lock(&self.gone).push((self.bump(), id.to_owned()));
            self.told.notify_waiters();
        }
        true
    }

    /// What was before in a file of a session.
    pub(crate) fn before(&self, id: &str, path: &Path) -> Option<Option<String>> {
        let b = self.see(id, |c| c.about.files.get(path).cloned())??;
        self.text(id, &b)
    }

    /// A text that was kept; none when it is gone.
    pub(crate) fn text(&self, id: &str, b: &Before) -> Option<Option<String>> {
        let Some(name) = &b.text else {
            return Some(None);
        };
        self.see(id, |c| c.dirty.get(&kept_at(name)).cloned())
            .flatten()
            .or_else(|| {
                self.place(id)
                    .and_then(|at| std::fs::read_to_string(at.join("before").join(name)).ok())
                    .map(Some)
            })
    }

    /// Remembers what a file was, unless it is known already or `anew`.
    pub(crate) fn remember(&self, id: &str, path: &Path, text: Option<&str>, anew: bool) {
        let at = self.place(id);
        self.with(id, |c, _| {
            if c.read_only || (c.about.files.contains_key(path) && !anew) {
                return;
            }
            let old = c.about.files.get(path).and_then(|b| b.text.clone());
            let before = keep_text(c, at.as_deref(), text);
            c.edits += 1;
            c.about.files.insert(path.to_path_buf(), before);
            drop_text(at.as_deref(), old.as_ref());
        });
    }

    /// Remembers what a file was as the turn began: the first look at it in
    /// a turn counts.
    pub(crate) fn mark(&self, id: &str, path: &Path, text: Option<&str>) {
        let at = self.place(id);
        self.with(id, |c, _| {
            let Some(n) = c.turn().filter(|_| !c.read_only && !c.marked(path)) else {
                return;
            };
            let before = keep_text(c, at.as_deref(), text);
            c.about
                .marks
                .entry(n)
                .or_default()
                .insert(path.to_path_buf(), before);
        });
    }

    /// What every file was before the words `n` that a turn since then changed.
    pub(crate) fn stood(&self, id: &str, n: u64) -> BTreeMap<PathBuf, Before> {
        let mut out = BTreeMap::new();
        self.see(id, |c| {
            for (path, b) in c.about.marks.range(n..).flat_map(|(_, m)| m) {
                out.entry(path.clone()).or_insert_with(|| b.clone());
            }
        });
        out
    }

    /// Takes away the words `n` and all that came of them. Answers with what
    /// was said, to say it again.
    pub(crate) fn rewind(&self, id: &str, n: u64) -> Result<Say, PluginError> {
        let at = self.place(id);
        let (said, shots) = self
            .with(id, |c, rev| {
                if c.running {
                    return Err(fail("it works; stop it first"));
                }
                let from = c
                    .items
                    .iter()
                    .position(|i| i.n == n && i.of_person())
                    .ok_or_else(|| fail("those words are not in the session any more"))?;
                let gone = c.items.split_off(from);
                let begun = gone.first().map_or(0, |i| i.at);
                for (_, m) in c.about.marks.split_off(&n) {
                    for b in m.values() {
                        drop_text(at.as_deref(), b.text.as_ref());
                    }
                }
                let a = &mut c.about;
                a.line.retain(|l| l.1 < begun);
                a.usage = Value::Null;
                a.memory.went_back(c.items.is_empty());
                a.error = None;
                a.session = None;
                a.fork = None;
                a.turns = 0;
                a.ended = None;
                for i in &c.items {
                    if let What::Ended { reason, .. } = &i.what {
                        a.turns += 1;
                        a.ended = Some(reason.clone());
                    }
                }
                if c.items.is_empty() && !a.named {
                    a.title.clear();
                    a.titled = false;
                }
                c.anew = true;
                c.cut = rev;
                let Some(What::Said {
                    text,
                    pieces,
                    pictures,
                    cursor,
                    ..
                }) = gone.into_iter().next().map(|i| i.what)
                else {
                    return Err(fail("those words are not in the session any more"));
                };
                if !c.items.is_empty() {
                    c.about.fork = cursor;
                }
                Ok((
                    Say {
                        text,
                        pieces,
                        pictures: Vec::new(),
                        ..Say::default()
                    },
                    pictures,
                ))
            })
            .ok_or_else(|| fail(format!("unknown chat `{id}`")))??;
        self.save(id);
        let pictures = shots.iter().filter_map(|s| self.picture(id, s)).collect();
        Ok(Say { pictures, ..said })
    }

    /// A picture that was sent, with its bytes.
    pub(crate) fn picture(&self, id: &str, shot: &Shot) -> Option<Picture> {
        if shot.file.is_empty() || !ours(&shot.file) {
            return None;
        }
        let at = self.place(id)?.join("pictures").join(&shot.file);
        Some(Picture {
            name: shot.name.clone(),
            mime: shot.mime.clone(),
            data: std::fs::read_to_string(at).ok()?,
        })
    }

    /// Finds a picture by the file it is kept in.
    pub(crate) fn shot(&self, id: &str, file: &str) -> Option<Shot> {
        self.see(id, |c| {
            c.items.iter().find_map(|i| match &i.what {
                What::Said { pictures, .. } => pictures.iter().find(|s| s.file == file).cloned(),
                _ => None,
            })
        })
        .flatten()
    }

    /// Another session with all that was said up to the turn that has the
    /// step `n`; both go on by themselves from there.
    pub(crate) fn branch(&self, id: &str, n: u64) -> Result<String, PluginError> {
        self.load(id);
        let name = self.name("chat");
        let made = self.need(id, |c| {
            let next = c
                .items
                .iter()
                .find(|i| i.n > n && i.of_person())
                .map(|i| (i.n, i.what.clone()));
            if c.running && next.is_none() {
                return Err(fail("this turn is not done yet"));
            }
            let a = &c.about;
            let fork = match &next {
                Some((_, What::Said { cursor, .. })) => cursor.clone(),
                _ => a
                    .session
                    .clone()
                    .map(|session| Cursor { session, id: None })
                    .or_else(|| a.fork.clone()),
            };
            let until = next.map_or(u64::MAX, |(n, _)| n);
            let items: Vec<Item> = c.items.iter().filter(|i| i.n < until).cloned().collect();
            let mut ends = items.iter().filter_map(|i| match &i.what {
                What::Ended { reason, .. } => Some(reason.clone()),
                _ => None,
            });
            Ok(Chat {
                about: About {
                    id: name.clone(),
                    agent: a.agent.clone(),
                    root: a.root.clone(),
                    also: a.also.clone(),
                    told: a.told.clone(),
                    workspace: a.workspace.clone(),
                    // Its name comes from what is said in it next.
                    parent: Some(a.id.clone()),
                    group: a.group.clone(),
                    created: now(),
                    used: now(),
                    fork,
                    turns: ends.clone().count() as u64,
                    ended: ends.next_back(),
                    options: a.options.clone(),
                    commands: a.commands.clone(),
                    instructed: a.instructed,
                    rules: a.rules.clone(),
                    rules_told: a.rules_told.clone(),
                    memory: a.memory.branch(),
                    want: a.want.clone(),
                    ..About::default()
                },
                items,
                anew: true,
                ..Chat::default()
            })
        })??;
        if let (Some(from), Some(to)) = (self.place(id), self.place(&name)) {
            let pictures = from.join("pictures");
            if pictures.is_dir() && own_dir(&to).is_ok() && own_dir(&to.join("pictures")).is_ok() {
                for e in std::fs::read_dir(pictures).into_iter().flatten().flatten() {
                    let _ = std::fs::copy(e.path(), to.join("pictures").join(e.file_name()));
                }
            }
        }
        self.add(made);
        Ok(name)
    }

    /// The person is done with a file.
    pub(crate) fn settle(&self, id: &str, path: &Path, text: Option<String>) {
        let at = self.place(id);
        self.with(id, |c, _| {
            if let Some(Before { text: Some(name) }) = c.about.files.remove(path)
                && let Some(at) = &at
            {
                let _ = std::fs::remove_file(at.join("before").join(name));
            }
            c.edits += 1;
            // As it is now is what a later step is measured against.
            c.dirty.insert(path.to_path_buf(), text);
        });
    }

    /// Takes in what an agent tells of a session.
    pub(crate) fn heard(&self, id: &str, update: &Value) -> Option<Finished> {
        let kind = update.get("sessionUpdate").and_then(Value::as_str)?;
        let done = self.with(id, |c, rev| {
            let t = now();
            c.touched = Some(std::time::Instant::now());
            if let (Some(told), true) = (&mut c.aside, kind.ends_with("_chunk")) {
                if kind == "agent_message_chunk" {
                    told.push_str(
                        update
                            .pointer("/content/text")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    );
                }
                return None;
            }
            if !kind.ends_with("_update") || kind == "tool_call_update" {
                c.note = None;
            }
            let words = |who: &str, c: &mut Chat| {
                let text = update
                    .pointer("/content/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                if let Some(Item {
                    what:
                        What::Said {
                            who: w,
                            text: before,
                            ..
                        },
                    until,
                    rev: r,
                    ..
                }) = c.items.last_mut()
                    && w == who
                {
                    before.push_str(text);
                    *until = Some(t);
                    *r = rev;
                } else {
                    c.push(
                        What::Said {
                            who: who.to_owned(),
                            text: text.to_owned(),
                            pieces: Vec::new(),
                            pictures: Vec::new(),
                            cursor: None,
                        },
                        rev,
                    );
                }
                c.mark("say", t);
            };
            match kind {
                "config_option_update" => {
                    if let Some(o) = update.get("configOptions").and_then(Value::as_array) {
                        c.about.options.clone_from(o);
                    }
                    None
                }
                "current_mode_update" => {
                    let now = update.get("currentModeId").cloned().unwrap_or(Value::Null);
                    for o in &mut c.about.options {
                        if o["id"] == "mode" {
                            o["currentValue"] = now.clone();
                        }
                    }
                    None
                }
                "available_commands_update" => {
                    if let Some(l) = update.get("availableCommands").and_then(Value::as_array) {
                        c.about.commands.clone_from(l);
                    }
                    None
                }
                "compaction_update" => {
                    compacting(c, update, rev, t);
                    None
                }
                "compaction_summary_chunk" => {
                    let of = update.get("compactionId").and_then(Value::as_str);
                    let more = update.pointer("/content/text").and_then(Value::as_str);
                    if let Some(i) = c.items.iter_mut().rev().find(|i| {
                        matches!(&i.what, What::Compacted { id, .. } if Some(id.as_str()) == of)
                    }) && let What::Compacted { summary, .. } = &mut i.what
                    {
                        summary.push_str(more.unwrap_or_default());
                        i.rev = rev;
                    }
                    None
                }
                "usage_update" => {
                    c.about.usage = json!({
                        "used": update.get("used"),
                        "size": update.get("size"),
                        "cost": update.get("cost"),
                    });
                    after_compacting(c, rev);
                    None
                }
                "session_info_update" => {
                    if let Some(t) = update.get("title").and_then(Value::as_str)
                        && !c.about.named
                        && !t.trim().is_empty()
                        && !ours_in(t)
                        && !piece_in(&c.items, t)
                    {
                        // Some only repeat the first words: that is no name.
                        let t = title_of(t);
                        let first = c.persons_words().next().map(title_of);
                        if first.as_ref() != Some(&t) {
                            c.about.titled = true;
                            c.about.title = t;
                        } else if !c.about.titled {
                            c.about.title = t;
                        }
                    }
                    None
                }
                _ if c.muted => None,
                "cursor_update" => {
                    let id = update.get("cursorId").and_then(Value::as_str);
                    let session = c.about.session.clone();
                    if let (Some(id), Some(session)) = (id, session)
                        && let Some(Item {
                            what: What::Said { cursor, .. },
                            rev: r,
                            ..
                        }) = c.items.iter_mut().rev().find(|i| i.of_person())
                    {
                        *cursor = Some(Cursor {
                            session,
                            id: Some(id.to_owned()),
                        });
                        *r = rev;
                    }
                    None
                }
                "agent_message_chunk" => {
                    words("agent", c);
                    None
                }
                "agent_thought_chunk" => {
                    words("thought", c);
                    None
                }
                "plan" => {
                    let steps = update.get("entries").and_then(Value::as_array);
                    planned(c, steps.cloned().unwrap_or_default(), rev, t);
                    None
                }
                "tool_call" | "tool_call_update" => {
                    // Some keep their list with a tool and tell no plan of it.
                    if let Some(steps) = listed(update) {
                        planned(c, steps, rev, t);
                    }
                    tool(c, update, rev, t)
                }
                _ => None,
            }
        })?;
        if done.is_some() {
            self.save(id);
        }
        done
    }

    /// What a command in a terminal of ours said, for the step it belongs to.
    pub(crate) fn term(&self, id: &str, terminal: &str, new: &Value) {
        self.with(id, |c, rev| {
            let known = c.terms.entry(terminal.to_owned()).or_default();
            learn(known, new);
            for i in &mut c.items {
                if let What::Did { out, .. } = &mut i.what
                    && let Some(o) = out.iter_mut().find(|o| o["terminal"] == terminal)
                {
                    learn(o, known);
                    i.rev = rev;
                }
            }
        });
        if new["ended"] == true {
            self.save(id);
        }
    }

    /// News of all sessions after revision `rev`, and of the steps of those in
    /// `after`, each since a revision of its own (0 for all steps). Waits a
    /// little when there is nothing.
    pub(crate) async fn watch(&self, rev: u64, after: &BTreeMap<String, u64>) -> Value {
        for id in after.keys() {
            self.load(id);
        }
        // Steps looked at for the first time are news as well.
        let first = after.values().any(|n| *n == 0);
        let until = tokio::time::Instant::now() + WAIT;
        loop {
            let news = self.told.notified();
            tokio::pin!(news);
            news.as_mut().enable();
            let at = self.rev.load(Ordering::Relaxed);
            if at != rev || first {
                return self.news(at, rev, after);
            }
            if tokio::time::timeout_at(until, news).await.is_err() {
                return json!({ "rev": rev, "chats": [], "gone": [], "items": {}, "whole": false });
            }
            tokio::time::sleep(GATHER).await;
        }
    }

    fn news(&self, at: u64, rev: u64, after: &BTreeMap<String, u64>) -> Value {
        let all = lock(&self.all);
        // Another run of the daemon, or the first look: everything.
        let from = if rev > at { 0 } else { rev };
        let chats: Vec<Value> = all
            .values()
            .filter(|c| !c.read_only && c.rev > from)
            .map(Chat::brief)
            .collect();
        // Those of which all steps are told, not only the new ones.
        let mut anew: Vec<&String> = Vec::new();
        let items: BTreeMap<&String, Vec<&Item>> = after
            .iter()
            .filter_map(|(id, after)| {
                let c = all.get(id)?;
                let after = if *after > at || *after < c.cut {
                    anew.push(id);
                    0
                } else {
                    *after
                };
                Some((id, c.items.iter().filter(|i| i.rev > after).collect()))
            })
            .collect();
        let gone: Vec<String> = lock(&self.gone)
            .iter()
            .filter(|(r, _)| *r > from)
            .map(|(_, id)| id.clone())
            .collect();
        json!({ "rev": at, "chats": chats, "gone": gone, "items": items, "anew": anew, "whole": from == 0 })
    }

    pub(crate) fn list(&self) -> Vec<Value> {
        let mut out: Vec<Value> = lock(&self.all)
            .values()
            .filter(|c| !c.read_only)
            .map(Chat::brief)
            .collect();
        out.sort_by_key(|v| std::cmp::Reverse(v["used"].as_u64()));
        out
    }

    /// Whether one works and does not wait for the person.
    pub(crate) fn at_work(&self) -> bool {
        lock(&self.all).values().any(|c| c.running && !c.asks())
    }

    pub(crate) fn running(&self) -> usize {
        lock(&self.all).values().filter(|c| c.running).count()
    }

    // --- turns ---------------------------------------------------------------

    /// What the person said, as a step.
    pub(crate) fn said(&self, id: &str, say: &Say) {
        let at = self.place(id);
        self.with(id, |c, rev| {
            c.about.used = now();
            c.about.working = true;
            c.about.ended = None;
            c.about.error = None;
            if c.about.title.is_empty() {
                c.about.title = title_of(&say.text);
            }
            let shots = say
                .pictures
                .iter()
                .map(|p| {
                    c.about.texts += 1;
                    let name = c.about.texts.to_string();
                    let kept = at.as_ref().filter(|_| !c.read_only).is_some_and(|at| {
                        let dir = at.join("pictures");
                        own_dir(at)
                            .and_then(|()| own_dir(&dir))
                            .and_then(|()| put_own(&dir.join(&name), p.data.as_bytes()))
                            .is_ok()
                    });
                    Shot {
                        name: p.name.clone(),
                        mime: p.mime.clone(),
                        file: if kept { name } else { String::new() },
                    }
                })
                .collect();
            let i = c.push(
                What::Said {
                    who: "person".to_owned(),
                    text: say.text.clone(),
                    pieces: say.pieces.clone(),
                    pictures: shots,
                    cursor: None,
                },
                rev,
            );
            i.until = Some(i.at);
            // A new stretch: what lies between turns is empty on the lane.
            let t = now();
            c.about.line.push(("say".to_owned(), t, t));
        });
        self.save(id);
    }

    /// A question, or none when a setting answers it.
    pub(crate) fn asked(
        &self,
        id: &str,
        q: &str,
        call: &Value,
        options: &[Value],
        by: Option<(&str, &str)>,
    ) {
        self.with(id, |c, rev| {
            let t = now();
            // The question may tell more of the step than was known.
            if call.get("toolCallId").is_some() {
                tool(c, call, rev, t);
            }
            let known = call.get("toolCallId").and_then(Value::as_str).unwrap_or("");
            let title = call
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| {
                    c.items.iter().rev().find_map(|i| match &i.what {
                        What::Did { call, title, .. } if call == known => Some(title.clone()),
                        _ => None,
                    })
                })
                .unwrap_or_default();
            let i = c.push(
                What::Asked {
                    id: q.to_owned(),
                    title,
                    call: known.to_owned(),
                    options: options.to_vec(),
                    answer: by.map(|(a, _)| a.to_owned()),
                    by: by.map(|(_, b)| b.to_owned()),
                    ours: call["ours"] == true,
                    plan: call["plan"] == true,
                    skill: call.get("skill").filter(|s| s.is_object()).cloned(),
                    git: call.get("git").filter(|s| s.is_object()).cloned(),
                },
                rev,
            );
            if by.is_some() {
                i.until = Some(i.at);
            } else {
                c.mark("ask", t);
            }
        });
    }

    /// The answer to a question, or that nobody will give one.
    pub(crate) fn answered(&self, id: &str, q: &str, name: Option<&str>, who: &str) {
        self.with(id, |c, rev| {
            let t = now();
            for i in c.items.iter_mut().rev() {
                if let What::Asked { id, answer, by, .. } = &mut i.what
                    && id == q
                {
                    *answer = name.map(str::to_owned);
                    *by = Some(who.to_owned());
                    i.until = Some(t);
                    i.rev = rev;
                    break;
                }
            }
            c.mark("ask", t);
        });
        self.save(id);
    }

    /// An agent without a message for it was told to compact and holds less now.
    pub(crate) fn holds_less(&self, id: &str, before: u64) -> bool {
        let less = self.with(id, |c, rev| {
            let after = c.about.usage["used"].as_u64().unwrap_or(before);
            let n = c.asked_last();
            let told = |i: &Item| i.n >= n && matches!(i.what, What::Compacted { .. });
            if after < before && !c.items.iter().any(told) {
                let what = What::Compacted {
                    id: String::new(),
                    status: "completed".to_owned(),
                    summary: String::new(),
                    error: None,
                    before,
                    after,
                };
                let i = c.push(what, rev);
                i.until = Some(i.at);
                tell_anew(c);
                return true;
            }
            false
        });
        less.unwrap_or(false)
    }

    /// A compaction that the person wished for did not come about.
    pub(crate) fn not_compacted(&self, id: &str, why: &str) {
        self.with(id, |c, rev| {
            let what = What::Compacted {
                id: String::new(),
                status: "failed".to_owned(),
                summary: String::new(),
                error: Some(why.to_owned()),
                before: 0,
                after: 0,
            };
            let i = c.push(what, rev);
            i.until = Some(i.at);
        });
        self.save(id);
    }

    /// What the app itself asked is answered; no turn of the person ended.
    pub(crate) fn rest(&self, id: &str, reason: &str) {
        self.with(id, |c, rev| {
            c.running = false;
            c.touched = Some(std::time::Instant::now());
            c.stop = false;
            c.note = None;
            c.aside = None;
            c.about.working = false;
            if reason != "end_turn" {
                c.about.ended = Some(reason.to_owned());
            }
            close(c, rev);
        });
        self.save(id);
    }

    /// The turn is over.
    pub(crate) fn ended(&self, id: &str, reason: &str, error: Option<String>) {
        self.with(id, |c, rev| {
            c.running = false;
            c.stop = false;
            c.note = None;
            c.about.working = false;
            c.muted = false;
            c.about.turns += 1;
            c.about.used = now();
            c.about.ended = Some(reason.to_owned());
            c.about.error.clone_from(&error);
            close(c, rev);
            let t = now();
            if let Some(l) = c.about.line.last_mut() {
                l.2 = l.2.max(t);
            }
            let i = c.push(
                What::Ended {
                    reason: reason.to_owned(),
                    error,
                },
                rev,
            );
            i.until = Some(i.at);
        });
        self.save(id);
    }
}

/// A summary holds none of the rules we told at the beginning: they are told
/// again with the next words.
fn tell_anew(c: &mut Chat) {
    let a = &mut c.about;
    a.instructed = false;
    a.rules_told = None;
    a.team_told = false;
    a.skills_told.clear();
    a.lasting_told.clear();
    a.memory.tell_anew();
    a.fills = Value::Null;
}

/// How a compaction stands.
fn compacting(c: &mut Chat, update: &Value, rev: u64, t: u64) {
    let of = update
        .get("compactionId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let used = c.about.usage["used"].as_u64().unwrap_or(0);
    let known = |i: &Item| matches!(&i.what, What::Compacted { id, .. } if id == of);
    if !c.items.iter().rev().any(known) {
        let what = What::Compacted {
            id: of.to_owned(),
            status: "in_progress".to_owned(),
            summary: String::new(),
            error: None,
            before: used,
            after: 0,
        };
        c.push(what, rev);
    }
    let Some(i) = c.items.iter_mut().rev().find(|i| known(i)) else {
        return;
    };
    let What::Compacted {
        status,
        summary,
        error,
        ..
    } = &mut i.what
    else {
        return;
    };
    if let Some(s) = update.get("status").and_then(Value::as_str) {
        s.clone_into(status);
    }
    if let Some(parts) = update.get("summary").and_then(Value::as_array) {
        let words: Vec<&str> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
        if !words.is_empty() {
            *summary = words.join("\n");
        }
    }
    if let Some(e) = update.get("error").and_then(Value::as_str) {
        *error = Some(e.to_owned());
    }
    i.rev = rev;
    if status != "in_progress" {
        i.until = Some(t);
    }
    if status == "completed" {
        tell_anew(c);
    }
}

/// The first count after a compaction says what it brought.
fn after_compacting(c: &mut Chat, rev: u64) {
    let used = c.about.usage["used"].as_u64().unwrap_or(0);
    if let Some(i) = c
        .items
        .iter_mut()
        .rev()
        .find(|i| matches!(i.what, What::Compacted { .. }))
        && let What::Compacted {
            status,
            before,
            after,
            ..
        } = &mut i.what
        && status == "completed"
        && *after == 0
        && used < *before
    {
        *after = used;
        i.rev = rev;
    }
}

/// Keeps a text of before, in a file of the session or with it in memory.
fn keep_text(c: &mut Chat, at: Option<&Path>, text: Option<&str>) -> Before {
    let name = text.map(|t| {
        c.about.texts += 1;
        let name = c.about.texts.to_string();
        let kept = at.is_some_and(|at| {
            let dir = at.join("before");
            own_dir(&dir)
                .and_then(|()| put_own(&dir.join(&name), t.as_bytes()))
                .is_ok()
        });
        if !kept {
            // Nothing is written: it lives as long as the session does.
            c.dirty.insert(kept_at(&name), Some(t.to_owned()));
        }
        name
    });
    Before { text: name }
}

fn drop_text(at: Option<&Path>, name: Option<&String>) {
    if let (Some(at), Some(name)) = (at, name) {
        let _ = std::fs::remove_file(at.join("before").join(name));
    }
}

/// Where a text lives that is not written.
fn kept_at(name: &str) -> PathBuf {
    PathBuf::from(format!("\0before/{name}"))
}

/// Nothing goes on after the end of a turn, or after the daemon ended.
fn close(c: &mut Chat, rev: u64) {
    c.spot = None;
    let t = c.about.used;
    for i in &mut c.items {
        match &mut i.what {
            What::Did { status, .. } if status == "pending" || status == "in_progress" => {
                "failed".clone_into(status);
                i.until.get_or_insert(t);
                i.rev = rev;
            }
            What::Compacted { status, .. } if status == "in_progress" => {
                "cancelled".clone_into(status);
                i.until.get_or_insert(t);
                i.rev = rev;
            }
            What::Asked {
                answer: None, by, ..
            } if by.is_none() => {
                *by = Some("cancelled".to_owned());
                i.until.get_or_insert(t);
                i.rev = rev;
            }
            _ => {}
        }
    }
}

/// News of a command in a terminal goes into what is known of it.
fn learn(known: &mut Value, new: &Value) {
    if !known.is_object() {
        *known = json!({ "text": "" });
    }
    for (k, v) in new.as_object().into_iter().flatten() {
        known[k] = v.clone();
    }
}

/// Agents that run commands themselves tell what comes out beside the step:
/// `terminal_output` or `terminal_output_delta`, and `terminal_exit`.
fn said_in_terminal(terms: &mut BTreeMap<String, Value>, out: &mut Vec<Value>, u: &Value) {
    let of = |v: &Value| v["terminal_id"].as_str().map(str::to_owned);
    let meta = u.get("_meta").unwrap_or(&Value::Null);
    let new = [&meta["terminal_output_delta"], &meta["terminal_output"]];
    let new = new.into_iter().find(|v| v["data"].is_string());
    let end = &meta["terminal_exit"];
    let id = new.and_then(of).or_else(|| of(end));
    if let Some(id) = &id {
        let known = terms
            .entry(id.clone())
            .or_insert_with(|| json!({ "text": "" }));
        if let Some(data) = new.and_then(|n| n["data"].as_str()) {
            let before = known["text"].as_str().unwrap_or_default();
            // Some tell the whole again at the end.
            let all = if !before.is_empty() && data.starts_with(before) {
                data.to_owned()
            } else {
                format!("{before}{data}")
            };
            let (text, less) = end_of(&all, MAX_OUT);
            let less = less || known["less"] == true;
            learn(known, &json!({ "text": text, "less": less }));
        }
        if end.is_object() {
            let signal = end["signal"].is_string();
            let say = json!({ "ended": true, "exit": end["exit_code"], "stopped": signal });
            learn(known, &say);
        }
        if !out.iter().any(|o| o["terminal"] == id.as_str()) {
            // All of it as a text, where not all was told before.
            if end.is_object() && out.iter().any(|o| o["text"].is_string()) {
                let whole = out
                    .iter()
                    .find_map(|o| o["text"].as_str().map(str::to_owned));
                learn(known, &json!({ "text": whole }));
                out.retain(|o| !o["text"].is_string());
            }
            out.push(json!({ "terminal": id }));
        }
    }
    for o in out {
        let said = o["terminal"].as_str().and_then(|t| terms.get(t));
        if let Some(said) = said {
            learn(o, said);
        }
    }
}

/// What the agent means to do: one list for each turn, as it is now.
fn planned(c: &mut Chat, steps: Vec<Value>, rev: u64, t: u64) {
    let this = c
        .items
        .iter_mut()
        .rev()
        .take_while(|i| !matches!(i.what, What::Ended { .. }))
        .find(|i| matches!(i.what, What::Plan { .. }));
    if let Some(i) = this {
        i.what = What::Plan { steps };
        i.until = Some(t);
        i.rev = rev;
    } else if !steps.is_empty() {
        c.push(What::Plan { steps }, rev);
    }
}

/// The list in a call of a tool that keeps one: `todos`, as a list of
/// `{content, status}` or as lines with boxes to tick.
fn listed(update: &Value) -> Option<Vec<Value>> {
    let todos = update.pointer("/rawInput/todos")?;
    let steps: Vec<Value> = match todos {
        Value::Array(l) => l
            .iter()
            .filter_map(|x| {
                let content = ["content", "title", "description"]
                    .iter()
                    .find_map(|k| x.get(*k).and_then(Value::as_str))?;
                let status = match x.get("status").and_then(Value::as_str) {
                    Some("completed" | "done") => "completed",
                    Some("in_progress" | "in-progress") => "in_progress",
                    _ => "pending",
                };
                Some(json!({ "content": cut(content, 400), "status": status }))
            })
            .collect(),
        Value::String(s) => s
            .lines()
            .filter_map(|l| {
                let l = l.trim_start().trim_start_matches(['-', '*', ' ']);
                let (mark, said) = l.strip_prefix('[')?.split_once(']')?;
                let status = match mark.trim() {
                    "" => "pending",
                    "x" | "X" => "completed",
                    _ => "in_progress",
                };
                Some(json!({ "content": cut(said.trim(), 400), "status": status }))
            })
            .collect(),
        _ => return None,
    };
    (!steps.is_empty()).then_some(steps)
}

/// A tool call, or more of one.
fn tool(c: &mut Chat, u: &Value, rev: u64, t: u64) -> Option<Finished> {
    let call_id = u.get("toolCallId").and_then(Value::as_str)?;
    let at = c
        .items
        .iter()
        .rposition(|i| matches!(&i.what, What::Did { call, .. } if call == call_id));
    let at = at.unwrap_or_else(|| {
        c.push(
            What::Did {
                call: call_id.to_owned(),
                title: String::new(),
                tool: "other".to_owned(),
                status: "pending".to_owned(),
                files: Vec::new(),
                out: Vec::new(),
                input: Value::Null,
                ours: String::new(),
                within: String::new(),
            },
            rev,
        );
        c.items.len() - 1
    });
    let item = &mut c.items[at];
    item.rev = rev;
    let What::Did {
        title,
        tool,
        status,
        files,
        out,
        input,
        ours,
        within,
        ..
    } = &mut item.what
    else {
        return None;
    };
    let text = |k: &str| u.get(k).and_then(Value::as_str);
    let named = u
        .pointer("/_meta/claudeCode/toolName")
        .and_then(Value::as_str)
        .or_else(|| text("title"));
    if let Some(t) = named.and_then(crate::serve::ours) {
        t.name.clone_into(ours);
    }
    let one_of_two =
        |n: &str| named.is_some_and(|x| x.contains(crate::serve::SERVER) && x.contains(n));
    let (finds, uses) = (
        one_of_two(crate::serve::FIND),
        one_of_two(crate::serve::USE),
    );
    if let Some(up) = u.pointer("/_meta/claudeCode/parentToolUseId") {
        up.as_str()
            .filter(|p| *p != call_id)
            .unwrap_or_default()
            .clone_into(within);
    }
    if let Some(x) = text("title") {
        *title = cut(x, 2_000);
    }
    if let Some(x) = text("kind") {
        x.clone_into(tool);
    }
    if let Some(l) = u.get("locations").and_then(Value::as_array)
        && !l.is_empty()
    {
        files.clone_from(l);
    }
    let in_terminal = |o: &Value| o.get("terminal").is_some();
    // Beside a terminal, the raw answer says the same once more.
    let again = u.get("content").is_none() && out.iter().any(in_terminal);
    if let Some(o) = outputs(u).filter(|_| !again) {
        *out = o;
    }
    said_in_terminal(&mut c.terms, out, u);
    if let Some(i) = input_of(u) {
        *input = i;
    }
    if finds {
        "Looked for tools of the app".clone_into(title);
        "search".clone_into(tool);
    }
    // It is told as the tool that was used through it.
    let through = input["name"].as_str().and_then(crate::tools::find);
    if let Some(t) =
        through.filter(|t| (uses || *ours == t.name) && input.get("arguments").is_some())
    {
        t.name.clone_into(ours);
        *input = input["arguments"].take();
    }
    // A tool of ours is told in our words, whatever the agent calls it.
    if let Some(t) = crate::tools::find(ours) {
        let args = input.as_object().cloned().unwrap_or_default();
        *title = t.says(&args);
        t.step().clone_into(tool);
    }
    let was = status.clone();
    if let Some(s) = text("status") {
        s.clone_into(status);
    }
    let over = matches!(status.as_str(), "completed" | "failed");
    let first = over && was != *status;
    if over {
        item.until.get_or_insert(t);
    }
    let done = first.then(|| Finished {
        call: call_id.to_owned(),
        title: title.clone(),
        tool: tool.clone(),
        status: status.clone(),
        told: out
            .iter()
            .filter(|o| o.get("path").is_some())
            .cloned()
            .collect(),
    });
    let kind = lane(tool, title, input);
    let spot = (status != "failed")
        .then(|| spot(tool, files, out, input, !ours.is_empty()))
        .flatten();
    if let Some(mut s) = spot {
        // The end of a step often tells less than its beginning.
        let was = c
            .spot
            .as_ref()
            .filter(|w| w["path"] == s["path"] && w["tool"] == s["tool"] && w["call"] == *call_id);
        if let Some(w) = was.filter(|_| s["text"].is_null()) {
            s["text"] = w["text"].clone();
        }
        s["call"] = json!(call_id);
        s["live"] = json!(!over);
        s["at"] = json!(t);
        c.spot = Some(s);
    } else if status == "failed" && c.spot.as_ref().is_some_and(|w| w["call"] == *call_id) {
        c.spot = None;
    }
    c.mark(kind, t);
    done
}

/// The place in a file a step is about, for the editor to show it there.
fn spot(tool: &str, files: &[Value], out: &[Value], input: &Value, ours: bool) -> Option<Value> {
    if !matches!(tool, "read" | "edit" | "move") {
        return None;
    }
    let text = |v: &Value| v.as_str().filter(|p| !p.is_empty()).map(str::to_owned);
    // The last file of a step is the one it is at now.
    let diff = out.iter().rev().find(|o| o["path"].is_string());
    let told = files.iter().rev().find(|f| f["path"].is_string());
    let mine = (ours && input["project"].is_null()).then_some(input);
    let path = diff
        .and_then(|d| text(&d["path"]))
        .or_else(|| told.and_then(|f| text(&f["path"])))
        .or_else(|| mine.and_then(|i| text(&i["file"])))?;
    let line = told
        .filter(|f| f["path"] == json!(path))
        .and_then(|f| f["line"].as_u64())
        .or_else(|| mine.and_then(|i| i["line"].as_u64()));
    let new = diff.and_then(|d| {
        let old = d["old"].as_str().unwrap_or_default();
        first_new(old, d["new"].as_str()?)
    });
    Some(json!({ "path": path, "line": line, "text": new, "tool": tool }))
}

/// The first line with words from where the new text differs from the old one.
fn first_new(old: &str, new: &str) -> Option<String> {
    let same = new.lines().zip(old.lines()).take_while(|(n, o)| n == o);
    let line = new
        .lines()
        .skip(same.count())
        .find(|l| !l.trim().is_empty())?;
    Some(cut(line, 400))
}

#[cfg(test)]
mod spots {
    use super::*;

    #[test]
    fn a_step_says_where_it_is() {
        let files = [json!({ "path": "/a/B.kt", "line": 4 })];
        let s = spot("read", &files, &[], &Value::Null, false).unwrap();
        assert_eq!(
            (s["path"].as_str(), s["line"].as_u64()),
            (Some("/a/B.kt"), Some(4))
        );
        let out = [json!({ "path": "/a/B.kt", "old": "a\nb\n", "new": "a\n\nc\nb\n" })];
        let s = spot("edit", &files, &out, &Value::Null, false).unwrap();
        assert_eq!(
            (s["text"].as_str(), s["line"].as_u64()),
            (Some("c"), Some(4))
        );
        let out = [json!({ "path": "/a/C.kt", "old": null, "new": "x\ny\n" })];
        let s = spot("edit", &files, &out, &Value::Null, false).unwrap();
        assert_eq!(
            (s["path"].as_str(), s["text"].as_str()),
            (Some("/a/C.kt"), Some("x"))
        );
        assert!(s["line"].is_null());
        // A tool of ours names the file in its arguments; a command is nowhere.
        let args = json!({ "file": "B.kt", "line": 9 });
        assert_eq!(spot("read", &[], &[], &args, true).unwrap()["line"], 9);
        assert!(spot("read", &[], &[], &args, false).is_none());
        assert!(spot("execute", &files, &[], &Value::Null, false).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(id: &str) -> Store {
        let s = Store::default();
        s.add(Chat {
            about: About {
                id: id.to_owned(),
                root: PathBuf::from("/w"),
                ..About::default()
            },
            ..Chat::default()
        });
        s
    }

    #[test]
    fn words_grow_and_tools_change_in_place() {
        let s = store("a");
        let say = |t: &str| json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":t}});
        s.heard("a", &say("Hel"));
        s.heard("a", &say("lo"));
        s.heard("a", &json!({"sessionUpdate":"tool_call","toolCallId":"1","title":"mvn test","kind":"execute","rawInput":{"command":["mvn","test"]}}));
        let done = s.heard("a", &json!({"sessionUpdate":"tool_call_update","toolCallId":"1","status":"completed","rawOutput":{"output":"ok"}}));
        assert_eq!(done.unwrap().title, "mvn test");
        // Told twice, finished once.
        assert!(
            s.heard(
                "a",
                &json!({"sessionUpdate":"tool_call_update","toolCallId":"1","status":"completed"})
            )
            .is_none()
        );
        s.see("a", |c| {
            assert_eq!(c.items.len(), 2);
            assert!(matches!(&c.items[0].what, What::Said { text, .. } if text == "Hello"));
            let What::Did { out, input, .. } = &c.items[1].what else {
                panic!()
            };
            assert_eq!(out[0]["text"], "ok");
            assert_eq!(input["command"], "mvn test");
            assert_eq!(c.about.line.last().unwrap().0, "test");
        })
        .unwrap();
    }

    #[test]
    fn kept_and_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::default();
        s.begin(dir.path().join("sessions"), 90);
        s.add(Chat {
            about: About {
                id: "x".into(),
                used: now(),
                root: "/w".into(),
                ..About::default()
            },
            running: true,
            ..Chat::default()
        });
        s.said(
            "x",
            &Say {
                text: "Do it\nnow".into(),
                ..Say::default()
            },
        );
        s.heard(
            "x",
            &json!({"sessionUpdate":"tool_call","toolCallId":"1","title":"t","kind":"read"}),
        );
        s.remember("x", Path::new("/w/a"), Some("old"), false);
        s.remember("x", Path::new("/w/a"), Some("later"), false);
        s.save("x");
        let again = Store::default();
        again.begin(dir.path().join("sessions"), 90);
        again.load("x");
        again
            .see("x", |c| {
                assert_eq!(c.about.title, "Do it");
                assert_eq!(c.items.len(), 2);
                // It was cut off, so it does not go on for ever.
                assert!(matches!(&c.items[1].what, What::Did { status, .. } if status == "failed"));
                assert_eq!(c.state(), "stopped");
            })
            .unwrap();
        assert_eq!(
            again.before("x", Path::new("/w/a")),
            Some(Some("old".into()))
        );
        assert!(again.forget("x"));
        assert!(!dir.path().join("sessions/x").exists());
    }

    #[test]
    fn a_lane_stays_short() {
        let mut c = Chat::default();
        for i in 0..500 {
            c.mark(if i % 2 == 0 { "read" } else { "edit" }, i);
        }
        assert!(c.about.line.len() <= MAX_LINE);
        assert_eq!(c.about.line.last().unwrap().2, 499);
    }

    #[test]
    fn our_own_words_are_no_title_and_old_pictures_are_read() {
        assert!(ours_in("The person asks from inside the file `Prices…"));
        assert!(ours_in("**Instructions for this session** (from"));
        assert!(ours_in(
            "[Resource link: file:///pretend/shop/Prices.java] rep"
        ));
        assert!(ours_in("Attached logs:"));
        assert!(!ours_in("Repair the prices"));
        let mut c = Chat::default();
        c.push(
            serde_json::from_value(json!({"kind":"said","who":"person","text":"why?","pieces":[{"title":"Till.kt","text":"x"}]}))
                .unwrap(),
            1,
        );
        assert!(piece_in(&c.items, "Till.kt: fun main()"));
        assert!(piece_in(&c.items, "Till.kt (`src/Till.kt`, lines 1 to 9):"));
        assert!(!piece_in(&c.items, "Till fails at the start"));
        let s: Shot = serde_json::from_value(json!("a.png")).unwrap();
        assert_eq!((s.name.as_str(), s.file.as_str()), ("a.png", ""));
        let s: Shot =
            serde_json::from_value(json!({"name":"b","mime":"image/png","file":"3"})).unwrap();
        assert_eq!(s.file, "3");
    }

    #[test]
    fn a_command_tells_what_comes_out_beside_its_step() {
        let s = store("a");
        let step = |u: Value| {
            let mut v = json!({"sessionUpdate":"tool_call_update","toolCallId":"c"});
            for (k, x) in u.as_object().unwrap() {
                v[k] = x.clone();
            }
            s.heard("a", &v);
            s.see("a", |c| match &c.items.last().unwrap().what {
                What::Did { out, .. } => out.clone(),
                _ => Vec::new(),
            })
            .unwrap()
        };
        let said =
            |t: &str| json!({"_meta":{"terminal_output_delta":{"terminal_id":"c","data":t}}});
        step(json!({"kind":"execute","content":[{"type":"terminal","terminalId":"c"}]}));
        step(said("one\n"));
        let out = step(said("two\n"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["text"], "one\ntwo\n");
        // The end, with the raw answer that says it again.
        let out = step(
            json!({"status":"completed","rawOutput":{"output":"one two"},
            "_meta":{"terminal_exit":{"terminal_id":"c","exit_code":3,"signal":null}}}),
        );
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (&out[0]["exit"], &out[0]["ended"]),
            (&json!(3), &json!(true))
        );
        // Told whole at the end, not in pieces.
        let out =
            step(json!({"_meta":{"terminal_output":{"terminal_id":"c","data":"one\ntwo\nthree"}}}));
        assert_eq!(out[0]["text"], "one\ntwo\nthree");
    }

    #[test]
    fn a_list_kept_with_a_tool_is_a_plan() {
        let of = |todos: Value| listed(&json!({ "rawInput": { "todos": todos } }));
        let a =
            of(json!([{ "content": "Look", "status": "in_progress" }, { "title": "Do" }])).unwrap();
        assert_eq!(a[0]["status"], "in_progress");
        assert_eq!(a[1], json!({ "content": "Do", "status": "pending" }));
        let b = of(json!("- [x] Look\n- [ ] Do\nno box")).unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b[0]["status"], "completed");
        assert!(of(json!(3)).is_none());
    }

    #[test]
    fn a_tool_used_through_another_is_told_as_itself() {
        let s = Store::default();
        s.add(Chat {
            about: About {
                id: "a".into(),
                ..About::default()
            },
            ..Chat::default()
        });
        let u = json!({ "sessionUpdate": "tool_call", "toolCallId": "1", "title": "mcp__workbench__tool_use",
            "rawInput": { "name": "git_log", "arguments": { "project": "svc" } } });
        s.heard("a", &u);
        s.heard("a", &json!({ "sessionUpdate": "tool_call_update", "toolCallId": "1", "status": "completed" }));
        s.see("a", |c| {
            let What::Did { ours, input, .. } = &c.items[0].what else {
                panic!()
            };
            assert_eq!(
                (ours.as_str(), &input["project"]),
                ("git_log", &json!("svc"))
            );
        })
        .unwrap();
    }

    #[test]
    fn silence_counts_only_while_nothing_is_at_work() {
        let mut c = Chat {
            running: true,
            ..Chat::default()
        };
        c.push(
            What::Said {
                who: "person".into(),
                text: "hi".into(),
                pieces: vec![],
                pictures: vec![],
                cursor: None,
            },
            1,
        );
        c.items[0].at = now() - 9_000;
        assert!(c.silent().unwrap() >= std::time::Duration::from_secs(9));
        c.note = Some(json!({ "host": "a" }));
        assert_eq!(c.brief()["note"]["host"], "a");
        tool(
            &mut c,
            &json!({ "toolCallId": "1", "kind": "execute", "status": "in_progress" }),
            2,
            now(),
        );
        assert_eq!(c.silent(), None);
        c.running = false;
        assert_eq!(c.silent(), None);
    }
}
