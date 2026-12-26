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

/// Longest text of one output kept; an agent can print a whole build.
const MAX_OUT: usize = 64 * 1024;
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
    /// Its text.
    pub text: String,
}

/// A picture that goes along with a question. Only its name is kept.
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
        /// Names of the pictures that went along.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<String>,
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
    },
    /// The agent's list of what it means to do; the last one counts.
    Plan {
        /// `{content, status, priority}`.
        steps: Vec<Value>,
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
        /// `person`, `setting` or `cancelled`.
        by: Option<String>,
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
    pub(crate) created: u64,
    pub(crate) used: u64,
    /// The session that started this one.
    pub(crate) parent: Option<String>,
    pub(crate) at: Option<Place>,
    /// The agent's own id, to go on with it.
    pub(crate) session: Option<String>,
    pub(crate) turns: u64,
    pub(crate) files: BTreeMap<PathBuf, Before>,
    /// Choices the agent offers: model, mode, …
    pub(crate) options: Vec<Value>,
    pub(crate) commands: Vec<Value>,
    pub(crate) usage: Value,
    /// What it did when: `[kind, from, to]`.
    pub(crate) line: Vec<(String, u64, u64)>,
    /// How the last turn ended.
    pub(crate) ended: Option<String>,
    pub(crate) error: Option<String>,
    /// The instructions were sent.
    pub(crate) instructed: bool,
    /// A turn is running; still true after a crash.
    pub(crate) working: bool,
    /// Choices of the person, by the id or category of the option.
    pub(crate) want: BTreeMap<String, Value>,
    /// Counts texts kept.
    pub(crate) texts: u64,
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
    pub(crate) running: bool,
    pub(crate) queue: Vec<Say>,
    pub(crate) instructions: String,
    /// Said before in a session that cannot be gone on with.
    pub(crate) carry: Option<String>,
    /// The agent tells the past again; we have it.
    pub(crate) muted: bool,
    /// Counts looks at the files that found something, so windows read them again.
    pub(crate) edits: u64,
    /// The person stopped the turn, perhaps before the agent was there.
    pub(crate) stop: bool,
    /// Why it is silent: `{host, from, why}`. Not kept.
    pub(crate) note: Option<Value>,
    /// A question of ours (a commit summary): no writes, not shown, not kept.
    pub(crate) read_only: bool,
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
        if self.running {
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
            "at": a.at,
            "turns": a.turns,
            "running": self.running,
            "state": self.state(),
            "ended": a.ended,
            "error": a.error,
            "files": a.files.keys().map(|p| below(&a.root, p)).collect::<Vec<_>>(),
            "edits": self.edits,
            "want": a.want,
            "options": a.options,
            "commands": a.commands,
            "usage": a.usage,
            "line": a.line,
            "queue": self.queue.iter().map(|q| &q.text).collect::<Vec<_>>(),
            "asks": asks,
            "note": self.note,
            "rev": self.rev,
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

fn put_own(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("new");
    own_file(&tmp, false)?.write_all(bytes)?;
    std::fs::rename(&tmp, path)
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
            all.entry(about.id.clone()).or_insert_with(|| Chat {
                rev: self.rev.fetch_add(1, Ordering::Relaxed) + 1,
                about,
                ..Chat::default()
            });
        }
        *kept = Some(dir);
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
    pub(crate) fn see<T>(&self, id: &str, f: impl FnOnce(&Chat) -> T) -> Option<T> {
        lock(&self.all).get(id).map(f)
    }

    pub(crate) fn need<T>(&self, id: &str, f: impl FnOnce(&Chat) -> T) -> Result<T, PluginError> {
        self.see(id, f)
            .ok_or_else(|| fail(format!("unknown chat `{id}`")))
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
            for i in c.items.iter().filter(|i| i.rev > c.written) {
                lines.push_str(&serde_json::to_string(i)?);
                lines.push('\n');
            }
            if !lines.is_empty() {
                own_file(&at.join("steps.jsonl"), true)?.write_all(lines.as_bytes())?;
            }
            put_own(&at.join("about.json"), &serde_json::to_vec(&c.about)?)
        })();
        match done {
            Ok(()) => c.written = self.rev.load(Ordering::Relaxed),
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
        let Some(name) = b.text else {
            return Some(None);
        };
        self.see(id, |c| c.dirty.get(&kept_at(&name)).cloned())
            .flatten()
            .or_else(|| {
                self.place(id)
                    .and_then(|at| std::fs::read_to_string(at.join("before").join(&name)).ok())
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
            let name = text.map(|t| {
                c.about.texts += 1;
                let name = format!("{}", c.about.texts);
                let kept = at.as_ref().is_some_and(|at| {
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
            c.edits += 1;
            c.about
                .files
                .insert(path.to_path_buf(), Before { text: name });
            if let (Some(old), Some(at)) = (old, &at) {
                let _ = std::fs::remove_file(at.join("before").join(old));
            }
        });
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
                "usage_update" => {
                    c.about.usage = json!({
                        "used": update.get("used"),
                        "size": update.get("size"),
                        "cost": update.get("cost"),
                    });
                    None
                }
                "session_info_update" => {
                    if let Some(t) = update.get("title").and_then(Value::as_str)
                        && !c.about.named
                        && !t.trim().is_empty()
                    {
                        c.about.title = title_of(t);
                    }
                    None
                }
                _ if c.muted => None,
                "agent_message_chunk" => {
                    words("agent", c);
                    None
                }
                "agent_thought_chunk" => {
                    words("thought", c);
                    None
                }
                "plan" => {
                    let steps = update
                        .get("entries")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    match c
                        .items
                        .iter_mut()
                        .rev()
                        .take_while(|i| !matches!(i.what, What::Ended { .. }))
                        .find(|i| matches!(i.what, What::Plan { .. }))
                    {
                        Some(i) => {
                            i.what = What::Plan { steps };
                            i.until = Some(t);
                            i.rev = rev;
                        }
                        None => {
                            c.push(What::Plan { steps }, rev);
                        }
                    }
                    None
                }
                "tool_call" | "tool_call_update" => tool(c, update, rev, t),
                _ => None,
            }
        })?;
        if done.is_some() {
            self.save(id);
        }
        done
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
        let items: BTreeMap<&String, Vec<&Item>> = after
            .iter()
            .filter_map(|(id, after)| {
                let after = if *after > at { 0 } else { *after };
                let list = all.get(id)?.items.iter().filter(|i| i.rev > after);
                Some((id, list.collect()))
            })
            .collect();
        let gone: Vec<String> = lock(&self.gone)
            .iter()
            .filter(|(r, _)| *r > from)
            .map(|(_, id)| id.clone())
            .collect();
        json!({ "rev": at, "chats": chats, "gone": gone, "items": items, "whole": from == 0 })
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

    pub(crate) fn running(&self) -> usize {
        lock(&self.all).values().filter(|c| c.running).count()
    }

    // --- turns ---------------------------------------------------------------

    /// What the person said, as a step.
    pub(crate) fn said(&self, id: &str, say: &Say) {
        self.with(id, |c, rev| {
            c.about.used = now();
            c.about.working = true;
            c.about.ended = None;
            c.about.error = None;
            if c.about.title.is_empty() {
                c.about.title = title_of(&say.text);
            }
            let i = c.push(
                What::Said {
                    who: "person".to_owned(),
                    text: say.text.clone(),
                    pieces: say.pieces.clone(),
                    pictures: say.pictures.iter().map(|p| p.name.clone()).collect(),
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

/// Where a text lives that is not written.
fn kept_at(name: &str) -> PathBuf {
    PathBuf::from(format!("\0before/{name}"))
}

/// Nothing goes on after the end of a turn, or after the daemon ended.
fn close(c: &mut Chat, rev: u64) {
    let t = c.about.used;
    for i in &mut c.items {
        match &mut i.what {
            What::Did { status, .. } if status == "pending" || status == "in_progress" => {
                "failed".clone_into(status);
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
        ..
    } = &mut item.what
    else {
        return None;
    };
    let text = |k: &str| u.get(k).and_then(Value::as_str);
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
    if let Some(o) = outputs(u) {
        *out = o;
    }
    if let Some(i) = input_of(u) {
        *input = i;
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
    c.mark(kind, t);
    done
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
