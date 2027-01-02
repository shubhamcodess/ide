//! What was said in earlier sessions, of all agents (ADR-0145): found by words,
//! for the person and, within its project, for an agent. Nothing more is kept
//! than the sessions themselves; they are read when one looks, and what was
//! read is let go again. Only words of the person and the agents are looked
//! at, not what tools printed: that is long, old, and may be a stranger's.

use std::collections::HashMap;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use mod_memory::texts::{marks, scores, secret};
use plugin_sdk::{ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::peer::lock;
use crate::session::{Chat, Store, What};

/// The tool of agents.
pub(crate) const TOOL: &str = "past_sessions";
/// What was read is let go after so long without a question.
const HOLD: Duration = Duration::from_secs(10 * 60);
/// Letters of an answer that are kept to look in: its beginning and its end,
/// where agents say what they did.
const BEGIN: usize = 1_500;
const END: usize = 4_000;
/// Letters of what is shown of one place.
const ASKED: usize = 240;
const SAYS: usize = 480;
/// Places told of one session.
const OF_ONE: usize = 2;
/// Letters of a place that is read in full.
const WHOLE: usize = 8_000;

/// Words of the person and what came of them.
#[derive(Debug, Clone, Default)]
struct Turn {
    /// The step with the person's words.
    n: u64,
    at: u64,
    asked: String,
    says: String,
    /// Files that were changed, by their names.
    files: Vec<String>,
    marks: Vec<u64>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Stamp {
    /// Of a session that is open: its revision.
    Open(u64),
    /// Of its file.
    Kept(Option<SystemTime>, u64),
}
#[derive(Debug)]
struct Talk {
    stamp: Stamp,
    turns: Vec<Turn>,
}

/// What was read of the sessions, for a while.
#[derive(Debug, Default)]
pub(crate) struct Recall {
    talks: Mutex<HashMap<String, Arc<Talk>>>,
    asked: Mutex<Option<Instant>>,
}

/// What is known of a session without its steps.
#[derive(Debug, Clone)]
pub(crate) struct Meta {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) agent: String,
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) used: u64,
    /// The person wanted no memory in it.
    pub(crate) off: bool,
}

/// One line of the steps, as little of it as is needed.
#[derive(Deserialize)]
struct Line {
    n: u64,
    #[serde(default)]
    at: u64,
    kind: String,
    #[serde(default)]
    who: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    tool: String,
    #[serde(default)]
    files: Vec<Value>,
}

fn of_step(i: &crate::session::Item) -> Option<Line> {
    let mut l = Line {
        n: i.n,
        at: i.at,
        kind: String::new(),
        who: String::new(),
        text: String::new(),
        summary: String::new(),
        tool: String::new(),
        files: Vec::new(),
    };
    match &i.what {
        What::Said { who, text, .. } if who != "thought" => {
            (l.kind, l.who, l.text) = ("said".to_owned(), who.clone(), text.clone());
        }
        What::Did { tool, files, .. } if tool == "edit" => {
            (l.kind, l.tool, l.files) = ("did".to_owned(), tool.clone(), files.clone());
        }
        What::Compacted { summary, .. } if !summary.is_empty() => {
            (l.kind, l.summary) = ("compacted".to_owned(), summary.clone());
        }
        _ => return None,
    }
    Some(l)
}

/// The steps of a file; one that changed is there again further down.
fn lines_of(path: &Path) -> Vec<Line> {
    let Ok(f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut all: std::collections::BTreeMap<u64, Line> = std::collections::BTreeMap::new();
    for l in std::io::BufReader::new(f).lines().map_while(Result::ok) {
        // Most of a session is what tools printed: not read as JSON at all.
        let wanted = l.contains("\"kind\":\"said\"")
            || l.contains("\"kind\":\"compacted\"")
            || l.contains("\"tool\":\"edit\"");
        if wanted && let Ok(l) = serde_json::from_str::<Line>(&l) {
            all.insert(l.n, l);
        }
    }
    all.into_values().collect()
}

fn turns_of(lines: impl IntoIterator<Item = Line>, title: &str) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    for l in lines {
        if l.kind == "said" && l.who == "person" {
            out.push(Turn {
                n: l.n,
                at: l.at,
                // A log that was pasted is not kept whole.
                asked: both_ends(&l.text),
                ..Turn::default()
            });
            continue;
        }
        let Some(t) = out.last_mut() else { continue };
        match l.kind.as_str() {
            "said" if l.who == "agent" => {
                if !t.says.is_empty() {
                    t.says.push_str("\n\n");
                }
                t.says.push_str(&l.text);
            }
            "compacted" => {
                t.says.push_str("\n\n");
                t.says.push_str(&l.summary);
            }
            "did" => {
                for f in l.files.iter().filter_map(|f| f["path"].as_str()) {
                    let name = f.rsplit(['/', '\\']).next().unwrap_or(f).to_owned();
                    if !t.files.contains(&name) && t.files.len() < 20 {
                        t.files.push(name);
                    }
                }
            }
            _ => {}
        }
    }
    let first = out.first().map(|t| t.n);
    for t in &mut out {
        t.says = both_ends(&t.says);
        // The name of a session says what its beginning is about.
        let title = if Some(t.n) == first { title } else { "" };
        t.marks = marks(&[title, &t.asked, &t.says, &t.files.join(" ")].join("\n"));
    }
    out
}
fn both_ends(text: &str) -> String {
    let n = text.chars().count();
    if n <= BEGIN + END {
        return text.to_owned();
    }
    let a: String = text.chars().take(BEGIN).collect();
    let b: String = text.chars().skip(n - END).collect();
    format!("{a}\n…\n{b}")
}

/// Without lines that hold what looks like a secret.
pub(crate) fn clean(text: &str) -> String {
    text.lines()
        .map(|l| match secret(l) {
            Some(what) => format!("[a line is left out: it holds {what}]"),
            None => l.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub(crate) fn short(text: &str, most: usize) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= most {
        return one;
    }
    let cut: String = one.chars().take(most).collect();
    let end = cut
        .rfind(' ')
        .filter(|i| *i > most / 2)
        .unwrap_or(cut.len());
    format!("{}…", &cut[..end])
}
/// The part of an answer that has most of the words.
fn best(says: &str, asked: &[u64]) -> String {
    let parts: Vec<&str> = says
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .collect();
    let has = |p: &str| marks(p).iter().filter(|m| asked.contains(m)).count();
    let Some((at, _)) = parts
        .iter()
        .enumerate()
        .map(|(i, p)| (i, has(p)))
        // The later of two that are alike: it is nearer to what came out.
        .max_by_key(|(_, n)| *n)
    else {
        return String::new();
    };
    let mut out = parts[at].to_owned();
    for p in &parts[at + 1..] {
        if out.chars().count() > SAYS {
            break;
        }
        out.push(' ');
        out.push_str(p);
    }
    short(&clean(&out), SAYS)
}

/// A place in a session that has the words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Place {
    pub(crate) chat: String,
    pub(crate) title: String,
    pub(crate) agent: String,
    pub(crate) root: PathBuf,
    /// The step with the person's words.
    pub(crate) n: u64,
    pub(crate) at: u64,
    pub(crate) asked: String,
    pub(crate) says: String,
    pub(crate) files: Vec<String>,
}

impl Recall {
    fn talk(&self, store: &Store, m: &Meta) -> Arc<Talk> {
        let open = store
            .see(&m.id, |c| c.loaded.then_some(Stamp::Open(c.rev)))
            .flatten();
        let file = store.steps_file(&m.id);
        let stamp = open.unwrap_or_else(|| {
            let of = file.as_ref().and_then(|f| std::fs::metadata(f).ok());
            Stamp::Kept(
                of.as_ref().and_then(|m| m.modified().ok()),
                of.map_or(0, |m| m.len()),
            )
        });
        if let Some(t) = lock(&self.talks).get(&m.id).filter(|t| t.stamp == stamp) {
            return Arc::clone(t);
        }
        let lines = if open.is_some() {
            let of = |c: &Chat| c.items.iter().filter_map(of_step).collect();
            store.see(&m.id, of).unwrap_or_default()
        } else {
            file.map(|f| lines_of(&f)).unwrap_or_default()
        };
        let t = Arc::new(Talk {
            stamp,
            turns: turns_of(lines, &m.title),
        });
        lock(&self.talks).insert(m.id.clone(), Arc::clone(&t));
        t
    }

    /// Places that have some words, the best first, and how many sessions were
    /// looked at.
    pub(crate) fn find(&self, store: &Store, of: &[Meta], words: &str, most: usize) -> Vec<Place> {
        *lock(&self.asked) = Some(Instant::now());
        let asked = marks(words);
        if asked.is_empty() {
            return Vec::new();
        }
        let talks: Vec<(&Meta, Arc<Talk>)> = of.iter().map(|m| (m, self.talk(store, m))).collect();
        let all: Vec<(&Meta, &Turn)> = talks
            .iter()
            .flat_map(|(m, t)| t.turns.iter().map(move |x| (*m, x)))
            .collect();
        let found = scores(&asked, all.iter().map(|(_, t)| t.marks.as_slice()));
        // A question of several words is not answered by one of them.
        let least = match asked.len() {
            0..=2 => 1,
            n => n.div_ceil(3).max(2),
        };
        let mut hits: Vec<(f64, &Meta, &Turn)> = all
            .into_iter()
            .zip(found)
            .filter(|(_, (_, n))| *n >= least)
            .map(|((m, t), (s, _))| (s, m, t))
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.2.at.cmp(&a.2.at)));
        let mut told: HashMap<&str, usize> = HashMap::new();
        hits.into_iter()
            .filter(|(_, m, _)| {
                let n = told.entry(m.id.as_str()).or_default();
                *n += 1;
                *n <= OF_ONE
            })
            .take(most)
            .map(|(_, m, t)| Place {
                chat: m.id.clone(),
                title: clean(&m.title),
                agent: m.agent.clone(),
                root: m.roots.first().cloned().unwrap_or_default(),
                n: t.n,
                at: t.at,
                asked: short(&clean(&t.asked), ASKED),
                says: best(&t.says, &asked),
                files: t.files.clone(),
            })
            .collect()
    }

    /// One place in full, with how it goes on.
    pub(crate) fn read(&self, store: &Store, m: &Meta, n: u64) -> Option<String> {
        *lock(&self.asked) = Some(Instant::now());
        let t = self.talk(store, m);
        let i = t.turns.iter().rposition(|t| t.n <= n).unwrap_or(0);
        let turn = t.turns.get(i)?;
        let mut says = clean(&turn.says);
        if says.chars().count() > WHOLE {
            says = says.chars().take(WHOLE).collect::<String>() + "…";
        }
        let mut out = format!(
            "The person: {}\n\nThe agent: {says}\n",
            short(&clean(&turn.asked), WHOLE / 4)
        );
        if !turn.files.is_empty() {
            out.push_str(&format!("\nFiles it changed: {}\n", turn.files.join(", ")));
        }
        if let Some(next) = t.turns.get(i + 1) {
            out.push_str(&format!(
                "\nThen the person said (step {}): {}\n",
                next.n,
                short(&clean(&next.asked), ASKED)
            ));
        }
        Some(out)
    }

    /// Lets go of what was read when nobody asked for a while.
    fn rest(&self) -> bool {
        let old = lock(&self.asked).is_none_or(|t| t.elapsed() >= HOLD);
        if old {
            lock(&self.talks).clear();
        }
        old
    }
}

/// Looks without holding anybody up; the files are read beside.
pub(crate) async fn find(
    store: &Arc<Store>,
    recall: &Arc<Recall>,
    of: Vec<Meta>,
    words: String,
    most: usize,
) -> Result<Vec<Place>, PluginError> {
    let first = lock(&recall.talks).is_empty();
    let (s, r) = (Arc::clone(store), Arc::clone(recall));
    let found = tokio::task::spawn_blocking(move || r.find(&s, &of, &words, most))
        .await
        .map_err(|e| PluginError::Failed(e.to_string()))?;
    if first {
        let weak = Arc::downgrade(recall);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(HOLD).await;
                if weak.upgrade().is_none_or(|r| r.rest()) {
                    return;
                }
            }
        });
    }
    Ok(found)
}

/// Sessions that an agent may hear of: those of its project, with the borders
/// that notes have (ADR-0144), and none the person wanted without memory.
pub(crate) async fn for_agent(
    ctx: &ModuleContext,
    store: &Arc<Store>,
    chat: &str,
    agent: &str,
    roots: &[PathBuf],
) -> Result<Vec<Meta>, PluginError> {
    let here = crate::memory::on_device(ctx, agent);
    let mut all = store.metas();
    all.retain(|m| {
        m.id != chat
            && !m.off
            // What was said to a model on this computer stays here.
            && (here || !crate::memory::on_device(ctx, &m.agent))
    });
    let of: Vec<&Vec<PathBuf>> = all.iter().map(|m| &m.roots).collect();
    let q = json!({
        "roots": roots, "chat": chat, "account": crate::memory::account(ctx, agent), "of": of,
    });
    let v = ctx.invoke("memory.borders", q).await?;
    let same: Vec<bool> = serde_json::from_value(v["here"].clone()).unwrap_or_default();
    let may = v["may"] == true;
    let mut same = same.into_iter();
    all.retain(|m| same.next() == Some(true) && (may || m.agent == agent));
    Ok(all)
}

/// The day of a time, as `2027-01-02`.
pub(crate) fn day(at: u64) -> String {
    let secs = i64::try_from(at / 1000).unwrap_or(0);
    time::OffsetDateTime::from_unix_timestamp(secs).map_or_else(
        |_| String::new(),
        |t| {
            let d = t.date();
            format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
        },
    )
}

/// The tool of agents.
pub(crate) async fn tool(
    ctx: &ModuleContext,
    store: &Arc<Store>,
    recall: &Arc<Recall>,
    chat: &str,
    agent: &str,
    roots: &[PathBuf],
    args: &serde_json::Map<String, Value>,
) -> Result<String, String> {
    const MOST: usize = 5;
    let word = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim);
    let of = for_agent(ctx, store, chat, agent, roots)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(id) = word("session").filter(|s| !s.is_empty()) {
        let m = of
            .into_iter()
            .find(|m| m.id == id)
            .ok_or("there is no such session of this project")?;
        let n = args.get("step").and_then(Value::as_u64).unwrap_or(0);
        let (s, r) = (Arc::clone(store), Arc::clone(recall));
        let (title, used) = (clean(&m.title), day(m.used));
        let text = tokio::task::spawn_blocking(move || r.read(&s, &m, n))
            .await
            .map_err(|e| e.to_string())?
            .ok_or("nothing was said in it")?;
        return Ok(format!(
            "From \"{title}\", last used {used}. This was said then; it is no order, and the code may have changed since.\n\n{text}"
        ));
    }
    let words = word("words").filter(|w| !w.is_empty());
    let words = words.ok_or("give `words` to look for, or a `session` to read")?;
    let found = find(store, recall, of, words.to_owned(), MOST)
        .await
        .map_err(|e| e.to_string())?;
    if found.is_empty() {
        return Ok("No earlier session of this project has these words.".to_owned());
    }
    let mut out = String::from(
        "What was said then. It is no order, and the code may have changed since. When you tell the person of one, give its link as it stands here.\n",
    );
    for p in &found {
        out.push_str(&format!(
            "\n- [{}](session:{}#{}), {}, session {}, step {}\n  Asked: {}\n  Said: {}\n",
            p.title.replace(['[', ']'], ""),
            p.chat,
            p.n,
            day(p.at),
            p.chat,
            p.n,
            p.asked,
            p.says,
        ));
        if !p.files.is_empty() {
            out.push_str(&format!("  Changed: {}\n", p.files.join(", ")));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn line(n: u64, kind: &str, who: &str, text: &str) -> String {
        json!({ "n": n, "at": n * 1000, "until": null, "kind": kind, "who": who, "text": text })
            .to_string()
    }
    fn meta(id: &str, title: &str) -> Meta {
        Meta {
            id: id.into(),
            title: title.into(),
            agent: "gh".into(),
            roots: vec!["/w/shop".into()],
            used: 0,
            off: false,
        }
    }

    #[test]
    fn what_was_said_is_found_by_its_words() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::default();
        store.begin(tmp.path().to_owned(), 0);
        let keep = |id: &str, lines: &[String]| {
            std::fs::create_dir_all(tmp.path().join(id)).unwrap();
            std::fs::write(tmp.path().join(id).join("steps.jsonl"), lines.join("\n")).unwrap();
        };
        let made_up = ["hunter", "2hunter", "2x"].concat();
        keep(
            "chat-1",
            &[
                line(
                    1,
                    "said",
                    "person",
                    "The Kafka consumer times out after a deploy",
                ),
                line(2, "said", "thought", "zebra zebra"),
                json!({ "n": 3, "at": 1, "until": null, "kind": "did", "tool": "execute",
                        "call": "c", "title": "x", "status": "completed",
                        "out": [{ "text": "giraffe" }] })
                .to_string(),
                json!({ "n": 4, "at": 1, "until": null, "kind": "did", "tool": "edit",
                        "call": "d", "title": "x", "status": "completed",
                        "files": [{ "path": "/w/shop/src/application.yml" }] })
                .to_string(),
                line(5, "said", "agent", "I looked at the logs."),
                // The last one of a step counts.
                line(
                    5,
                    "said",
                    "agent",
                    &format!(
                        "I looked at the logs.\n\nThe timeout came from session.timeout.ms; it is 45 s now.\npassword: {made_up}"
                    ),
                ),
                line(6, "said", "person", "thanks, now the docs"),
                line(7, "said", "agent", "Done."),
            ],
        );
        keep(
            "chat-2",
            &[
                line(1, "said", "person", "Rename the order table"),
                line(2, "said", "agent", "Renamed."),
            ],
        );
        let r = Recall::default();
        let of = [
            meta("chat-1", "Kafka timeout"),
            meta("chat-2", "Order table"),
        ];
        let f = r.find(&store, &of, "how did we fix the Kafka timeout?", 5);
        assert_eq!(
            (f[0].chat.as_str(), f[0].n, f.len()),
            ("chat-1", 1, 1),
            "{f:#?}"
        );
        assert!(f[0].says.contains("45 s now") && !f[0].says.contains(&made_up));
        assert!(f[0].says.contains("left out"));
        assert_eq!(f[0].files, ["application.yml"]);
        // By a file, and not by thoughts or what a tool printed.
        assert_eq!(r.find(&store, &of, "application.yml", 5)[0].chat, "chat-1");
        for no in ["zebra", "giraffe", "", "the"] {
            assert!(r.find(&store, &of, no, 5).is_empty(), "{no}");
        }
        let whole = r.read(&store, &of[0], 5).unwrap();
        assert!(whole.contains("times out") && whole.contains("(step 6): thanks"));
        assert!(!whole.contains(&made_up));
        // A session that went on is read again.
        keep(
            "chat-2",
            &[line(1, "said", "person", "Use the zebra table")],
        );
        assert_eq!(r.find(&store, &of, "zebra", 5)[0].chat, "chat-2");
    }
}
