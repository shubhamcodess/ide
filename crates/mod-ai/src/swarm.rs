//! A swarm: several agents on one task (ADR-0115, ADR-0116). There is no agent of ours: the
//! person's own agent leads and proposes parts, the person agrees, and plain
//! code does the rest. Each part gets a copy of the repository on a branch of
//! its own and a session below the one that leads. Nothing reaches the
//! person's branch without their word.

mod limit;
mod proof;
mod together;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use plugin_sdk::{ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::module::{ChatStart, Inner};
use crate::peer::{fail, lock};
use crate::serve;
use crate::session::{Say, now, own_dir, put_own};
use crate::skills;
use crate::tools::TEAM;

/// For each size of a part, and for the review: `agent` (nothing: the one that
/// leads) and `model` (nothing: see [`Inner::who_for`]).
const WHO: &str = "ai.swarm";
/// No agent: nobody reviews.
const NOBODY: &str = "rules";
/// The account's own model.
const USUAL_MODEL: &str = "=usual";
/// Agents of a swarm that work at the same time.
const WORKERS: &str = "ai.swarm.workers";
const DEFAULT_WORKERS: u64 = 3;
/// Minutes after which a part is stopped; 0 is never.
const MINUTES: &str = "ai.swarm.minutes";
const DEFAULT_MINUTES: u64 = 60;
/// How often the lead may send a part back.
const TRIES: &str = "ai.swarm.tries";
const DEFAULT_TRIES: u64 = 3;
const MOST_PARTS: usize = 12;
const CHANGED: &str = "ai.swarm.changed";

/// Said to the lead once, before the person's next words.
pub(crate) const LEADS: &str = "The person switched on a swarm for this session: you may lead other agents. \
When the task has parts that can be done apart from each other, look at the code first, then call `propose_plan` \
with those parts; the person agrees to it or not. Each part is done by an agent in a copy of the repository of its \
own, so give parts that touch different files, and say in `after` what must be done before. Say in `size` how heavy \
each is, honestly: small ones go to a quicker model. Give in `check` one command that shows whether the part works; \
the IDE runs it and sends the part back by itself when it fails. Another agent may review each part the same way, so \
do not plan parts for reviewing. A small task you do yourself. After the plan is agreed, end your turn: you are told \
when the parts are done, so do not wait or ask again and again. Then read what came of them, send a part back if \
something is missing, and tell the person in a few lines what is ready to bring in. Bringing it in is up to the person.";

/// The repository a part is done in: a folder of the session, or a repository
/// inside one that only holds them.
fn repository(roots: &[PathBuf], said: Option<&str>) -> Result<PathBuf, String> {
    let copy = |p: &Path| {
        p.components()
            .any(|c| c.as_os_str().to_string_lossy().ends_with(".worktrees"))
    };
    let mut all: Vec<PathBuf> = Vec::new();
    for root in roots {
        if root.ancestors().any(|a| a.join(".git").exists()) {
            all.push(root.clone());
        } else {
            let mut inside = crate::files::repos(root);
            inside.retain(|r| !r.strip_prefix(root).is_ok_and(copy));
            inside.sort();
            all.extend(inside);
        }
    }
    let names = || {
        let list: Vec<String> = all.iter().map(|r| format!("`{}`", r.display())).collect();
        list.join(", ")
    };
    let said = said.map(str::trim).filter(|f| !f.is_empty() && *f != ".");
    if all.is_empty() {
        return Err(
            "a swarm needs a Git repository, and there is none in the folders of this session"
                .to_owned(),
        );
    }
    let Some(said) = said.map(Path::new) else {
        return match all.as_slice() {
            [one] => Ok(one.clone()),
            // Several folders were chosen by the person: the first one leads.
            [first, ..] if roots.contains(first) => Ok(first.clone()),
            _ => Err(format!(
                "say in `folder` of each part which repository it is for: {}",
                names()
            )),
        };
    };
    if let Some(r) = all
        .iter()
        .find(|r| r.as_path() == said || r.ends_with(said))
    {
        return Ok(r.clone());
    }
    // A folder inside a repository means that repository.
    let holds = |p: &Path| {
        all.iter()
            .filter(|r| p.starts_with(r))
            .max_by_key(|r| r.components().count())
            .cloned()
    };
    roots
        .iter()
        .filter_map(|r| r.join(said).canonicalize().ok())
        .find_map(|p| holds(&p))
        .ok_or_else(|| {
            format!(
                "`{}` is not a repository of this session; there are: {}",
                said.display(),
                names()
            )
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    /// Proposed; the person has not agreed yet.
    Planned,
    /// For its turn, or for parts before it.
    Waits,
    Works,
    Done,
    Failed,
    Stopped,
    /// In the person's branch.
    Brought,
    /// Put away; its branch stays.
    Dropped,
}

/// How heavy a part is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Size {
    Small,
    #[default]
    Usual,
    Hard,
}

impl Size {
    fn word(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Usual => "usual",
            Self::Hard => "hard",
        }
    }
}

/// Where a part is that works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    #[default]
    Writes,
    Checks,
    Reviews,
    /// What the check or the review found.
    Mends,
}

/// What was chosen of an account, by category or id: its model, its effort.
type Want = BTreeMap<String, Value>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Who {
    agent: String,
    #[serde(default)]
    want: Want,
}

/// What a check or a review said.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Verdict {
    ok: bool,
    said: String,
    /// The commit it is about.
    at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Part {
    name: String,
    title: String,
    brief: String,
    /// The repository it is about.
    root: PathBuf,
    after: Vec<String>,
    agent: String,
    #[serde(default)]
    want: Want,
    #[serde(default)]
    size: Size,
    /// The command that shows whether it works; the person agreed to it.
    #[serde(default)]
    check: Option<String>,
    /// Skills its agent has to work by.
    #[serde(default)]
    skills: Vec<String>,
    state: State,
    #[serde(default)]
    stage: Stage,
    chat: Option<String>,
    /// The session that reviews it.
    #[serde(default)]
    reviewer: Option<String>,
    #[serde(default)]
    checked: Option<Verdict>,
    #[serde(default)]
    reviewed: Option<Verdict>,
    /// How often it was sent back by a check or a review.
    #[serde(default)]
    rounds: u64,
    /// Which look at its work this is.
    #[serde(default)]
    turn: u64,
    dir: Option<PathBuf>,
    branch: Option<String>,
    /// The commit it began at, with the parts before it.
    #[serde(default)]
    base: Option<String>,
    tries: u64,
    /// Why it stands as it does.
    note: Option<String>,
    began: u64,
    /// The lead knows how it ended.
    told: bool,
    /// The plan of its account is nearly used: it is not begun yet.
    #[serde(default)]
    held: Option<limit::Held>,
    /// The person wants it begun however much is used.
    #[serde(default)]
    anyway: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Swarm {
    /// The session that leads.
    chat: String,
    goal: String,
    created: u64,
    /// Who reviews the parts; nobody when not given.
    #[serde(default)]
    review: Option<Who>,
    parts: Vec<Part>,
    /// What is ready, all together in a copy: one for each repository.
    #[serde(default)]
    trials: Vec<together::Trial>,
    /// How many there were.
    #[serde(default)]
    tried: u64,
}

impl Swarm {
    fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// The first part whose turn it is.
    fn ready(&self, free: impl Fn(&Part) -> bool) -> Option<&Part> {
        let there = |n: &String| {
            self.part(n)
                .is_none_or(|p| matches!(p.state, State::Done | State::Brought))
        };
        self.parts
            .iter()
            .find(|p| p.state == State::Waits && free(p) && p.after.iter().all(there))
    }

    fn at_work(&self) -> usize {
        self.parts
            .iter()
            .filter(|p| p.state == State::Works)
            .count()
    }
}

/// The swarms, by the session that leads.
#[derive(Debug, Default)]
pub(crate) struct Teams {
    dir: Mutex<Option<PathBuf>>,
    all: Mutex<BTreeMap<String, Swarm>>,
    /// Parts begin and end one after the other.
    turn: tokio::sync::Mutex<()>,
    /// The program is being closed: what works stands as it is.
    pub(crate) closing: std::sync::atomic::AtomicBool,
    /// Somebody looks again once a plan is new.
    looks: std::sync::atomic::AtomicBool,
}

impl Teams {
    /// Reads what is kept. What worked when the program was closed stands
    /// still: going on costs money, so the person says when.
    pub(crate) fn begin(&self, dir: PathBuf) {
        if let Err(e) = own_dir(&dir) {
            tracing::warn!(error = %e, "swarms cannot be kept");
            return;
        }
        let mut all = lock(&self.all);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Some(mut s) = std::fs::read(e.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<Swarm>(&b).ok())
            else {
                continue;
            };
            s.parts.retain(|p| p.state != State::Planned);
            for p in s.parts.iter_mut().filter(|p| p.state == State::Works) {
                p.state = State::Stopped;
                p.note = Some("The program was closed while it worked.".to_owned());
            }
            for t in &mut s.trials {
                if t.state == together::Stands::Checks {
                    t.state = together::Stands::Stopped;
                }
            }
            all.entry(s.chat.clone()).or_insert(s);
        }
        *lock(&self.dir) = Some(dir);
    }

    fn save(&self, chat: &str) {
        let Some(at) = lock(&self.dir)
            .as_ref()
            .map(|d| d.join(format!("{chat}.json")))
        else {
            return;
        };
        let bytes = lock(&self.all)
            .get(chat)
            .and_then(|s| serde_json::to_vec(s).ok());
        let done = match bytes {
            Some(b) => put_own(&at, &b),
            None => std::fs::remove_file(&at),
        };
        if let Err(e) = done
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(error = %e, "a swarm could not be kept");
        }
    }

    fn see<T>(&self, chat: &str, f: impl FnOnce(&Swarm) -> T) -> Option<T> {
        lock(&self.all).get(chat).map(f)
    }

    /// Changes a part, if it is still there.
    fn put(&self, chat: &str, name: &str, f: impl FnOnce(&mut Part)) {
        if let Some(p) = lock(&self.all)
            .get_mut(chat)
            .and_then(|s| s.parts.iter_mut().find(|p| p.name == name))
        {
            f(p);
        }
        self.save(chat);
    }

    /// Whose part a session does or reviews: the lead's session and the part's name.
    fn of(&self, worker: &str) -> Option<(String, String)> {
        lock(&self.all).values().find_map(|s| {
            s.parts
                .iter()
                .find(|p| [&p.chat, &p.reviewer].contains(&&Some(worker.to_owned())))
                .map(|p| (s.chat.clone(), p.name.clone()))
        })
    }

    /// Whether a session does a part for another.
    pub(crate) fn works_for_another(&self, chat: &str) -> bool {
        self.of(chat).is_some()
    }
}

/// A part as the lead gives it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposed {
    name: String,
    title: String,
    brief: String,
    #[serde(default)]
    after: Vec<String>,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    size: Size,
    #[serde(default)]
    check: Option<String>,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct PartRef {
    chat: String,
    #[serde(default)]
    part: Option<String>,
    /// For a part that is only planned: another agent does it.
    #[serde(default)]
    agent: Option<String>,
    /// Choices of that agent, such as its model.
    #[serde(default)]
    want: Option<Want>,
    #[serde(default)]
    brief: Option<String>,
    /// Another check; empty for none.
    #[serde(default)]
    check: Option<String>,
    /// Without a part: who reviews. An empty agent is nobody.
    #[serde(default)]
    reviewer: Option<Who>,
    /// It is left out of the plan.
    #[serde(default)]
    leave_out: bool,
    /// Words for a part that goes on.
    #[serde(default)]
    text: Option<String>,
    /// Bring it in as changes that are not committed.
    #[serde(default)]
    uncommitted: bool,
}

fn number(ctx: &ModuleContext, key: &str, usual: u64) -> u64 {
    ctx.setting(key).and_then(|v| v.as_u64()).unwrap_or(usual)
}

/// The repository that a copy belongs to, from the file Git keeps in it.
pub(crate) fn home_of(root: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(root.join(".git")).ok()?;
    let git = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let trees = git.parent().filter(|p| p.ends_with("worktrees"))?;
    let own = trees.parent().filter(|p| p.ends_with(".git"))?;
    own.parent().map(Path::to_path_buf)
}

/// The ticket in the name of a branch, such as `ABC-12`: rules for messages
/// look for it there.
fn ticket(branch: &str) -> Option<&str> {
    branch.split(['/', '_']).find_map(|s| {
        let (key, rest) = s.split_once('-')?;
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let is_key = key.len() > 1
            && key.starts_with(|c: char| c.is_ascii_alphabetic())
            && key.chars().all(|c| c.is_ascii_alphanumeric());
        (is_key && digits > 0).then(|| &s[..key.len() + 1 + digits])
    })
}

/// A name for a branch out of a title.
fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let mut out = String::new();
    for w in words {
        if out.len() + w.len() > 32 {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&w);
    }
    if out.is_empty() {
        "part".clone_into(&mut out);
    }
    out
}

/// Whether the parts can be done one after the other at all.
fn sound(parts: &[Part]) -> Result<(), String> {
    for (i, p) in parts.iter().enumerate() {
        if parts[..i].iter().any(|o| o.name == p.name) {
            return Err(format!("two parts are named `{}`", p.name));
        }
        if let Some(a) = p
            .after
            .iter()
            .find(|a| !parts.iter().any(|o| o.name == **a))
        {
            return Err(format!("`{}` is after `{a}`, which is no part", p.name));
        }
    }
    let mut done: Vec<&str> = Vec::new();
    while done.len() < parts.len() {
        let next = parts.iter().find(|p| {
            !done.contains(&p.name.as_str()) && p.after.iter().all(|a| done.contains(&a.as_str()))
        });
        let Some(p) = next else {
            return Err("the parts wait for each other in a circle".to_owned());
        };
        done.push(&p.name);
    }
    Ok(())
}

/// The end of a long text.
fn end_of(text: &str, most: usize) -> String {
    let n = text.chars().count();
    if n <= most {
        return text.to_owned();
    }
    let end: String = text.chars().skip(n - most).collect();
    format!("…{end}")
}

type Later<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

impl Inner {
    fn team_news(&self, ctx: &ModuleContext, chat: &str) {
        let _ = ctx.tell(CHANGED, json!({ "chat": chat }));
    }

    /// Whether messages of this session may be the words of other agents.
    pub(crate) fn hears_agents(&self, chat: &str) -> bool {
        self.teams.of(chat).is_some() || self.teams.see(chat, |_| ()).is_some()
    }

    /// It does a part, or leads parts that are not brought in or put away.
    pub(crate) fn in_swarm(&self, chat: &str) -> bool {
        self.teams.of(chat).is_some()
            || self.teams.see(chat, |s| {
                s.parts
                    .iter()
                    .any(|p| !matches!(p.state, State::Planned | State::Brought | State::Dropped))
            }) == Some(true)
    }

    /// All swarms as the window shows them.
    pub(crate) fn teams_shown(&self) -> Value {
        let all: Vec<Swarm> = lock(&self.teams.all).values().cloned().collect();
        let shown: Vec<Value> = all
            .iter()
            .map(|s| {
                let parts: Vec<Value> = s.parts.iter().map(|p| self.part_shown(p)).collect();
                let trials: Vec<Value> = s.trials.iter().map(|t| t.shown(&s.parts)).collect();
                json!({
                    "chat": s.chat, "goal": s.goal, "created": s.created, "review": s.review,
                    "parts": parts, "trials": trials,
                })
            })
            .collect();
        json!({ "teams": shown })
    }

    fn part_shown(&self, p: &Part) -> Value {
        json!({
            "name": p.name, "title": p.title, "brief": p.brief, "root": p.root,
            "after": p.after, "agent": p.agent, "state": p.state, "chat": p.chat,
            "dir": p.dir, "branch": p.branch, "base": p.base, "note": p.note, "began": p.began,
            "want": p.want, "size": p.size, "check": p.check, "stage": p.stage,
            "reviewer": p.reviewer, "checked": p.checked, "reviewed": p.reviewed, "rounds": p.rounds,
            "held": p.held, "skills": p.skills,
        })
    }

    /// A session leads others from now on, or not any more.
    pub(crate) fn team_switch(
        &self,
        ctx: &ModuleContext,
        chat: &str,
        on: bool,
    ) -> Result<Value, PluginError> {
        if on && !serve::group_on(ctx, TEAM) {
            return Err(fail("swarms are switched off in Settings, Agents"));
        }
        if on && self.teams.works_for_another(chat) {
            return Err(fail("this session does a part for another one"));
        }
        self.store
            .with(chat, |c, _| {
                if c.running {
                    return Err(fail("it works; switch it once it is done"));
                }
                c.about.team = on;
                c.about.team_told = false;
                Ok(())
            })
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))??;
        // Its agent reads the list of tools as its session is opened.
        if let Some(a) = self.chat_agent(chat)? {
            a.leave(chat);
        }
        self.store.save(chat);
        Ok(json!({ "team": on }))
    }

    /// A tool of the group `swarm`, used by the session `chat`.
    pub(crate) fn team_tool<'a>(
        self: &'a Arc<Self>,
        ctx: &'a ModuleContext,
        chat: &'a str,
        tool: &'a str,
        args: Map<String, Value>,
        step: Option<String>,
    ) -> Later<'a, Result<String, String>> {
        Box::pin(async move {
            let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
            match tool {
                "propose_plan" => self.propose(ctx, chat, &args, step).await,
                "check_workers" => self
                    .teams
                    .see(chat, |s| self.standing(s))
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| "there is no plan yet; `propose_plan` makes one".to_owned()),
                "get_result" => self.result(chat, text("part")),
                "message_worker" => {
                    let p = self
                        .teams
                        .see(chat, |s| s.part(text("part")).cloned())
                        .flatten()
                        .ok_or_else(|| format!("there is no part `{}`", text("part")))?;
                    let most = number(ctx, TRIES, DEFAULT_TRIES);
                    if p.tries >= most {
                        return Err(format!(
                            "`{}` was sent back {most} times already; tell the person how it stands",
                            p.name
                        ));
                    }
                    self.go_on(ctx, chat, &p.name, text("text"))
                        .await
                        .map_err(|e| e.to_string())?;
                    self.teams.put(chat, &p.name, |p| p.tries += 1);
                    Ok("Sent. End your turn; you are told when it is done.".to_owned())
                }
                other => Err(format!("there is no tool `{other}`")),
            }
        })
    }

    /// One line for each part.
    fn standing(&self, s: &Swarm) -> String {
        s.parts
            .iter()
            .map(|p| {
                let asks = p
                    .chat
                    .as_deref()
                    .and_then(|c| self.store.see(c, |c| c.running && c.asks()));
                let how = match p.state {
                    State::Planned => "not agreed yet".to_owned(),
                    State::Waits if p.after.is_empty() => "waits for its turn".to_owned(),
                    State::Waits => format!("waits; it is after {}", p.after.join(", ")),
                    State::Works if asks == Some(true) => {
                        "waits for an answer of the person".into()
                    }
                    State::Works => match p.stage {
                        Stage::Writes => "works",
                        Stage::Checks => "is checked",
                        Stage::Reviews => "is reviewed",
                        Stage::Mends => "mends what the check or the review found",
                    }
                    .to_owned(),
                    State::Done => format!("done{}", proof::in_words(p)),
                    State::Failed => "failed".to_owned(),
                    State::Stopped => "stopped".to_owned(),
                    State::Brought => "brought in by the person".to_owned(),
                    State::Dropped => "put away by the person".to_owned(),
                };
                let note = p
                    .note
                    .as_deref()
                    .map_or(String::new(), |n| format!(" ({n})"));
                format!("{}: {}: {how}{note}", p.name, p.title)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn result(&self, chat: &str, name: &str) -> Result<String, String> {
        let p = self
            .teams
            .see(chat, |s| s.part(name).cloned())
            .flatten()
            .ok_or_else(|| format!("there is no part `{name}`"))?;
        let Some(worker) = &p.chat else {
            return Err(format!("`{name}` has not begun"));
        };
        self.store.load(worker);
        let (said, files) = self
            .store
            .see(worker, |c| {
                let root = &c.about.root;
                let files: Vec<String> = c
                    .about
                    .files
                    .keys()
                    .map(|f| crate::session::below(root, f))
                    .collect();
                (c.answer().0, files)
            })
            .ok_or_else(|| "its session was deleted".to_owned())?;
        let mut out = vec![format!("State: {:?}", p.state).to_lowercase()];
        if let Some(b) = &p.branch {
            out.push(format!(
                "Branch: {b} (compare it with `git diff HEAD...{b}`)"
            ));
        }
        if !files.is_empty() {
            out.push(format!("Files: {}", files.join(", ")));
        }
        if let Some(n) = &p.note {
            out.push(format!("Note: {n}"));
        }
        if let Some(v) = &p.checked {
            let how = if v.ok { "passed" } else { "failed" };
            out.push(format!(
                "Check `{}`: {how}",
                p.check.as_deref().unwrap_or_default()
            ));
        }
        if let Some(v) = &p.reviewed {
            out.push(format!("The review:\n{}", end_of(&v.said, 4000)));
        }
        out.push(format!("What it said at the end:\n{}", end_of(&said, 8000)));
        Ok(out.join("\n"))
    }

    /// Reads the plan of the lead and asks the person.
    async fn propose(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        chat: &str,
        args: &Map<String, Value>,
        step: Option<String>,
    ) -> Result<String, String> {
        let goal = args.get("goal").and_then(Value::as_str).unwrap_or_default();
        let given: Vec<Proposed> =
            serde_json::from_value(args.get("parts").cloned().unwrap_or(Value::Null))
                .map_err(|e| format!("`parts` has the wrong form: {e}"))?;
        if given.is_empty() {
            return Err("a plan has at least one part".to_owned());
        }
        let (lead, roots) = self
            .store
            .see(chat, |c| (c.about.agent.clone(), c.about.roots()))
            .ok_or("this session is gone")?;
        let mut parts = Vec::new();
        for g in given {
            if g.name.trim().is_empty() || g.title.trim().is_empty() || g.brief.trim().is_empty() {
                return Err("each part has a name, a title and a brief".to_owned());
            }
            let root = repository(&roots, g.folder.as_deref())?;
            // Where an account may not work, its copies are no way around it.
            if let Some(a) = &g.agent {
                Self::may_work(ctx, a, &root)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let size = g.size.word();
            let mut who = self
                .who_for(ctx, chat, size, &root, g.agent.as_deref())
                .await
                .ok_or("no account may work in this folder")?;
            // Skills are asked of the one who does the part, not of the one who leads.
            let its = vec![root.clone()];
            if let Some(n) = skills::unknown(ctx, &who.agent, its, &g.skills).await {
                return Err(format!(
                    "{} has no skill `{n}` for that folder; `skills` lists yours",
                    who.agent
                ));
            }
            if let Some(m) = g.model.as_deref().filter(|m| !m.trim().is_empty()) {
                let m = self.model_named(ctx, &who.agent, &root, m).await?;
                who.want.insert("model".to_owned(), json!(m));
            }
            parts.push(Part {
                name: g.name,
                title: g.title,
                brief: g.brief,
                root,
                after: g.after,
                agent: who.agent,
                want: who.want,
                size: g.size,
                check: g
                    .check
                    .map(|c| c.trim().to_owned())
                    .filter(|c| !c.is_empty() && proof::may_check(ctx)),
                skills: g.skills,
                state: State::Planned,
                stage: Stage::Writes,
                chat: None,
                reviewer: None,
                checked: None,
                reviewed: None,
                rounds: 0,
                turn: 0,
                dir: None,
                branch: None,
                base: None,
                tries: 0,
                note: None,
                began: 0,
                told: false,
                held: None,
                anyway: false,
            });
        }
        let mut loose = 0;
        let mut seen: Vec<&PathBuf> = Vec::new();
        for r in parts.iter().map(|p| &p.root) {
            if seen.contains(&r) {
                continue;
            }
            seen.push(r);
            let st = ctx
                .invoke("git.status", json!({ "root": r }))
                .await
                .map_err(|e| format!("{} cannot be worked on by a swarm: {e}", r.display()))?;
            loose += st["files"].as_array().map_or(0, Vec::len);
        }
        let count = parts.len();
        let review = match parts.first() {
            Some(p) => self.who_for(ctx, chat, "review", &p.root, None).await,
            None => None,
        };
        {
            let mut all = lock(&self.teams.all);
            let mut s = all.get(chat).cloned().unwrap_or_else(|| Swarm {
                chat: chat.to_owned(),
                goal: goal.to_owned(),
                created: now(),
                review,
                parts: Vec::new(),
                trials: Vec::new(),
                tried: 0,
            });
            // A plan that was never answered makes room for the new one.
            s.parts.retain(|p| p.state != State::Planned);
            s.parts.extend(parts);
            if s.parts.len() > MOST_PARTS {
                return Err(format!("a swarm has at most {MOST_PARTS} parts"));
            }
            sound(&s.parts)?;
            goal.clone_into(&mut s.goal);
            all.insert(chat.to_owned(), s);
        }
        self.teams.save(chat);
        self.team_news(ctx, chat);
        let mut title = format!(
            "Let {count} {} work on this?",
            if count == 1 { "agent" } else { "agents" }
        );
        if loose > 0 {
            title.push_str(&format!(
                "\nThey begin at the last commit: {loose} changed {} not part of it",
                if loose == 1 { "file is" } else { "files are" }
            ));
        }
        let option = |id: &str, name: &str| json!({ "optionId": id, "name": name, "kind": id });
        let options = vec![
            option("allow_once", "Start"),
            option("reject_once", "Not like this"),
        ];
        let call = json!({
            "toolCallId": step, "title": title, "kind": "other", "ours": true, "plan": true,
        });
        let yes = self
            .asks
            .put(ctx, &self.store, chat, &lead, &call, &options)
            .await;
        let agreed = matches!(yes.as_deref(), Ok("allow_once"));
        let left = {
            let mut all = lock(&self.teams.all);
            let mut left = 0;
            if let Some(s) = all.get_mut(chat) {
                if agreed {
                    for p in s.parts.iter_mut().filter(|p| p.state == State::Planned) {
                        p.state = State::Waits;
                        left += 1;
                    }
                } else {
                    s.parts.retain(|p| p.state != State::Planned);
                }
                if s.parts.is_empty() {
                    all.remove(chat);
                }
            }
            left
        };
        self.teams.save(chat);
        self.team_news(ctx, chat);
        yes?;
        if !agreed {
            return Err("The person does not want it like this. Ask them what to change, or do the task yourself.".to_owned());
        }
        self.advance(ctx).await;
        let plan = self
            .teams
            .see(chat, |s| self.standing(s))
            .unwrap_or_default();
        Ok(format!(
            "The person agreed to {left} of {count} parts. They are begun by themselves, in their order:\n{plan}\nEnd your turn now; you are told when they are done."
        ))
    }

    /// The person changes a plan before they agree to it.
    pub(crate) async fn team_change(
        &self,
        ctx: &ModuleContext,
        q: PartRef,
    ) -> Result<Value, PluginError> {
        if let Some(who) = &q.reviewer {
            return self.change_review(ctx, &q.chat, who).await;
        }
        let p = self.part_of(&q)?;
        if p.state != State::Planned {
            return Err(fail("the plan is agreed already"));
        }
        if let Some(a) = &q.agent {
            Self::may_work(ctx, a, &p.root).await?;
            // Its models are others; the choice begins anew.
            let who = self
                .who_for(ctx, &q.chat, p.size.word(), &p.root, Some(a))
                .await
                .unwrap_or_default();
            self.teams.put(&q.chat, &p.name, |p| {
                p.agent.clone_from(a);
                p.want = who.want;
            });
        }
        self.teams.put(&q.chat, &p.name, |p| {
            p.want.extend(q.want.clone().unwrap_or_default());
            if let Some(b) = q.brief.as_ref().filter(|b| !b.trim().is_empty()) {
                p.brief.clone_from(b);
            }
            if let Some(c) = &q.check {
                let c = c.trim();
                p.check = (!c.is_empty() && proof::may_check(ctx)).then(|| c.to_owned());
            }
        });
        if q.leave_out {
            let mut all = lock(&self.teams.all);
            if let Some(s) = all.get_mut(&q.chat) {
                s.parts.retain(|o| o.name != p.name);
                // Those after it do not wait for what never comes.
                for o in &mut s.parts {
                    o.after.retain(|a| *a != p.name);
                }
            }
        }
        self.teams.save(&q.chat);
        self.team_news(ctx, &q.chat);
        Ok(self.teams_shown())
    }

    fn part_of(&self, q: &PartRef) -> Result<Part, PluginError> {
        let name = q.part.as_deref().unwrap_or_default();
        self.teams
            .see(&q.chat, |s| s.part(name).cloned())
            .flatten()
            .ok_or_else(|| fail(format!("there is no part `{name}`")))
    }

    /// Begins the parts whose turn it is, as many as may work at once.
    pub(crate) fn advance<'a>(self: &'a Arc<Self>, ctx: &'a ModuleContext) -> Later<'a, ()> {
        Box::pin(async move {
            let _one = self.teams.turn.lock().await;
            let most = usize::try_from(number(ctx, WORKERS, DEFAULT_WORKERS).clamp(1, 8));
            let most = most.unwrap_or(1);
            let chats: Vec<String> = lock(&self.teams.all).keys().cloned().collect();
            for chat in chats {
                let mut held: Vec<String> = Vec::new();
                loop {
                    let next = self.teams.see(&chat, |s| {
                        (s.at_work() < most)
                            .then(|| s.ready(|p| !held.contains(&p.name)).cloned())
                            .flatten()
                    });
                    let Some(p) = next.flatten() else { break };
                    // The person's own sessions take room too; it is tried
                    // again when one of them rests.
                    if !self.room(ctx) {
                        break;
                    }
                    let full = if p.anyway {
                        None
                    } else {
                        self.held(ctx, &p.agent, p.held.clone()).await
                    };
                    if full != p.held {
                        self.teams.put(&chat, &p.name, |p| p.held.clone_from(&full));
                        self.team_news(ctx, &chat);
                    }
                    if full.is_some() {
                        held.push(p.name);
                        continue;
                    }
                    if let Err(e) = self.start_part(ctx, &chat, &p).await {
                        let why = e.to_string();
                        self.teams.put(&chat, &p.name, |p| {
                            p.state = State::Failed;
                            p.note = Some(why);
                        });
                    }
                    self.team_news(ctx, &chat);
                }
                self.tell_lead(ctx, &chat);
            }
            self.look_again();
        })
    }

    async fn start_part(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        p: &Part,
    ) -> Result<(), PluginError> {
        let (goal, others, before) = self
            .teams
            .see(lead, |s| {
                let others: Vec<String> = s
                    .parts
                    .iter()
                    .filter(|o| o.name != p.name)
                    .map(|o| format!("- {}", o.title))
                    .collect();
                // Only what is in the same repository can be built upon.
                let before: Vec<String> = p
                    .after
                    .iter()
                    .filter_map(|a| s.part(a))
                    .filter(|o| o.root == p.root)
                    .filter_map(|o| o.branch.clone())
                    .collect();
                (s.goal.clone(), others, before)
            })
            .ok_or_else(|| fail("the swarm is gone"))?;
        let (dir, branch) = match (&p.dir, &p.branch) {
            (Some(d), Some(b)) if d.exists() => (d.clone(), b.clone()),
            _ => self.copy_for(ctx, lead, p, &before).await?,
        };
        let q = ChatStart {
            agent: Some(p.agent.clone()),
            root: dir.clone(),
            title: Some(p.title.clone()),
            parent: Some(lead.to_owned()),
            options: p.want.clone(),
            ..ChatStart::default()
        };
        let started = self.start_chat(ctx, q).await?;
        let worker = started["chat"].as_str().unwrap_or_default().to_owned();
        self.take(ctx, &worker)?;
        self.teams.put(lead, &p.name, |p| {
            p.state = State::Works;
            p.stage = Stage::Writes;
            p.chat = Some(worker.clone());
            p.note = None;
            p.began = now();
        });
        let mut text = format!(
            "You are one of several agents, each doing a part of one task. Yours is: {}\n\n{}\n\n\
             The whole task: {goal}\n\n\
             You work in a copy of the repository of your own: {} (branch {branch}). Stay in it. \
             Do not commit, push or switch branches: what you change is committed when you are done.",
            p.title,
            p.brief,
            dir.display()
        );
        if !others.is_empty() {
            text.push_str(&format!(
                "\n\nOthers do these parts; leave them alone:\n{}",
                others.join("\n")
            ));
        }
        if let Some(c) = &p.check {
            text.push_str(&format!(
                "\n\nWhen you are done, this is run in your copy and has to pass: `{c}`"
            ));
        }
        text.push_str("\n\nCheck your work. At the end say in a few lines what you did, what you checked and what is open.");
        let at = vec![dir.clone(), p.root.clone()];
        let mut pieces = Vec::new();
        for n in &p.skills {
            // The person may have given the part to an agent this skill is not for.
            let one = std::slice::from_ref(n);
            if skills::unknown(ctx, &p.agent, at.clone(), one)
                .await
                .is_some()
            {
                text.push_str(&format!(
                    "\n\nThe plan names the skill `{n}`, which you do not have: say so at the end."
                ));
            } else {
                pieces.push(skills::picked(n));
            }
        }
        // One that went away since the plan was made: it is said, not passed over.
        if let Err(e) = skills::fill(ctx, at, &mut pieces).await {
            pieces.clear();
            text.push_str(&format!(
                "\n\nYou were to work by skills that cannot be read: {e}"
            ));
        }
        self.go(
            ctx,
            worker.clone(),
            Say {
                text,
                pieces,
                ..Say::default()
            },
        );
        self.mind_time(ctx, lead, &p.name);
        Ok(())
    }

    /// A copy of the repository on a branch of its own, with what the parts
    /// before it did.
    async fn copy_for(
        &self,
        ctx: &ModuleContext,
        lead: &str,
        p: &Part,
        before: &[String],
    ) -> Result<(PathBuf, String), PluginError> {
        let mut q = json!({ "root": p.root });
        let branch = if let Some(b) = &p.branch {
            // It was begun before; its copy is gone, its work is not.
            b.clone()
        } else {
            let st = ctx.invoke("git.status", json!({ "root": p.root })).await?;
            let of = ticket(st["branch"].as_str().unwrap_or_default());
            let of = of.map_or(String::new(), |t| format!("{t}-"));
            // The end of the session's name keeps two teams apart.
            let id: String = lead.chars().filter(char::is_ascii_digit).collect();
            let id = &id[id.len().saturating_sub(5)..];
            if let Some(b) = before.first() {
                q["from"] = json!(b);
            }
            format!("agents/{of}{}-{id}", slug(&p.title))
        };
        q["branch"] = json!(branch);
        let made = ctx.invoke("git.worktree.add", q).await?;
        let dir = PathBuf::from(made["path"].as_str().unwrap_or_default());
        self.teams.put(lead, &p.name, |p| {
            p.dir = Some(dir.clone());
            p.branch = Some(branch.clone());
        });
        // The first is there already in a new one; to merge it is nothing then.
        for b in before {
            let r = ctx
                .invoke("git.merge", json!({ "root": dir, "branch": b }))
                .await?;
            if r["stopped"] == true {
                ctx.invoke("git.abort", json!({ "root": dir, "confirm": true }))
                    .await?;
                // Begun again it is made anew, with all of them.
                let copy = Part {
                    dir: Some(dir),
                    ..p.clone()
                };
                self.put_copy_away(ctx, lead, &copy).await;
                return Err(fail(
                    "the parts before it changed the same lines in different ways",
                ));
            }
        }
        if p.base.is_none() {
            let st = ctx.invoke("git.status", json!({ "root": dir })).await?;
            self.teams.put(lead, &p.name, |p| {
                p.base = st["head"].as_str().map(str::to_owned);
            });
        }
        Ok((dir, branch))
    }

    /// Stops a part that takes too long.
    fn mind_time(self: &Arc<Self>, ctx: &ModuleContext, lead: &str, name: &str) {
        let minutes = number(ctx, MINUTES, DEFAULT_MINUTES);
        if minutes == 0 {
            return;
        }
        let began = self.teams.see(lead, |s| s.part(name).map(|p| p.began));
        let (me, lead) = (Arc::downgrade(self), lead.to_owned());
        let name = name.to_owned();
        // It holds nothing while it waits: the kernel could not end meanwhile.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(minutes.saturating_mul(60))).await;
            let Some(me) = me.upgrade() else { return };
            let Ok(ctx) = me.ctx() else { return };
            let same = me.teams.see(&lead, |s| s.part(&name).map(|p| p.began)) == began;
            let works = me.teams.see(&lead, |s| s.part(&name).map(|p| p.state));
            if same && works == Some(Some(State::Works)) {
                let note = format!("It took longer than {minutes} minutes.");
                me.halt(ctx, &lead, &name, Some(note)).await;
                me.team_news(ctx, &lead);
            }
        });
    }

    /// A session has nothing more to do: if it did a part, that is over.
    pub(crate) fn rested<'a>(
        self: &'a Arc<Self>,
        ctx: &'a ModuleContext,
        chat: &'a str,
    ) -> Later<'a, ()> {
        Box::pin(async move {
            if self
                .teams
                .closing
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                return;
            }
            if let Some((lead, name)) = self.teams.of(chat) {
                self.part_over(ctx, &lead, &name, chat).await;
                self.team_news(ctx, &lead);
            }
            if !lock(&self.teams.all).is_empty() {
                self.advance(ctx).await;
            }
        })
    }

    async fn part_over(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        name: &str,
        worker: &str,
    ) {
        let Some(p) = self.teams.see(lead, |s| s.part(name).cloned()).flatten() else {
            return;
        };
        if p.reviewer.as_deref() == Some(worker) {
            return self.review_over(ctx, lead, &p, worker).await;
        }
        // The person may say more to one that was done; put away is put away.
        if matches!(p.state, State::Brought | State::Dropped | State::Planned) {
            return;
        }
        let how = self
            .store
            .see(worker, |c| (c.about.ended.clone(), c.about.error.clone()));
        let (ended, error) = how.unwrap_or_default();
        let ended = ended.as_deref().unwrap_or("cancelled");
        let kept = self.keep_work(ctx, &p).await;
        if kept.is_ok() && !matches!(ended, "cancelled" | "failed" | "sign_in" | "refusal") {
            if p.state == State::Works && matches!(p.stage, Stage::Checks | Stage::Reviews) {
                self.leave_proof(ctx, lead, &p).await;
            }
            return self.prove(ctx, lead, name);
        }
        self.teams.put(lead, name, |p| {
            match ended {
                "cancelled" => {
                    p.state = State::Stopped;
                    // Who stops one by hand knows it; one that took too long is news.
                    p.told = p.note.is_none();
                }
                "failed" | "sign_in" | "refusal" => {
                    p.state = State::Failed;
                    p.note = error;
                    p.told = false;
                }
                _ => {
                    p.state = State::Done;
                    p.note = None;
                    p.told = false;
                }
            }
            if let Err(e) = kept {
                p.note = Some(format!("Its changes are not committed: {e}"));
            }
        });
    }

    /// Commits what a part changed on its own branch.
    async fn keep_work(&self, ctx: &ModuleContext, p: &Part) -> Result<(), PluginError> {
        let Some(dir) = p.dir.as_ref().filter(|d| d.exists()) else {
            return Ok(());
        };
        let st = ctx.invoke("git.status", json!({ "root": dir })).await?;
        let clash = |f: &Value| f["conflicted"] == true;
        if st["files"].as_array().is_some_and(|l| l.iter().any(clash)) {
            return Err(fail("it has conflicts that are not solved"));
        }
        let paths: Vec<&str> = st["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["path"].as_str())
            .collect();
        if paths.is_empty() {
            return Ok(());
        }
        ctx.invoke("git.stage", json!({ "root": dir, "paths": paths }))
            .await?;
        let commit =
            |message: &str| json!({ "root": dir, "message": message, "protected_ok": true });
        let mut r = ctx.invoke("git.commit", commit(&p.title)).await?;
        if !r["blocked"].is_null() {
            // The repository has rules for messages; its template follows them.
            let ask = json!({ "root": dir, "summary": p.title });
            let draft = ctx.invoke("git.commit_template", ask).await?;
            let text = draft["message"].as_str().unwrap_or(&p.title);
            r = ctx.invoke("git.commit", commit(text)).await?;
        }
        if r["blocked"].is_null() {
            return Ok(());
        }
        let why = r["problems"][0]["message"].as_str().unwrap_or_default();
        Err(fail(format!("the rules for messages refuse it: {why}")))
    }

    /// Tells the lead what came of the parts, once nothing is left to begin
    /// or something went wrong.
    fn tell_lead(self: &Arc<Self>, ctx: &ModuleContext, chat: &str) {
        let news = {
            let all = lock(&self.teams.all);
            let Some(s) = all.get(chat) else { return };
            let fresh: Vec<Part> = s
                .parts
                .iter()
                .filter(|p| {
                    !p.told && matches!(p.state, State::Done | State::Failed | State::Stopped)
                })
                .cloned()
                .collect();
            let wrong = fresh.iter().any(|p| p.state != State::Done);
            let busy = s.at_work() > 0 || s.ready(|p| p.held.is_none()).is_some();
            if fresh.is_empty() || (busy && !wrong) {
                return;
            }
            fresh
        };
        let lines: Vec<String> = news
            .iter()
            .map(|p| {
                let how = match p.state {
                    State::Done => "is done",
                    State::Failed => "failed",
                    _ => "was stopped",
                };
                let note = p
                    .note
                    .as_deref()
                    .map_or(String::new(), |n| format!(": {n}"));
                format!(
                    "- {} ({}) {how}{}{note}",
                    p.name,
                    p.title,
                    proof::in_words(p)
                )
            })
            .collect();
        let say = Say {
            text: format!(
                "This is the IDE, not the person. News of your swarm:\n{}\n\nRead each with `get_result`. Send one back with `message_worker` if something is missing; else tell the person in a few lines what is ready to bring in and what is not.",
                lines.join("\n")
            ),
            ..Say::default()
        };
        let queued = self.store.with(chat, |c, _| {
            if c.running {
                c.wait(&say, false);
            }
            c.running
        });
        let sent = match queued {
            Some(true) => true,
            Some(false) => match self.take(ctx, chat) {
                Ok(()) => {
                    self.go(ctx, chat.to_owned(), say);
                    true
                }
                // It is told when there is room.
                Err(_) => false,
            },
            None => true,
        };
        if sent {
            for p in news {
                self.teams.put(chat, &p.name, |p| p.told = true);
            }
        }
    }

    /// A part goes on with new words: from the lead, or from the person.
    pub(crate) async fn go_on(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        name: &str,
        text: &str,
    ) -> Result<(), PluginError> {
        let p = self
            .teams
            .see(lead, |s| s.part(name).cloned())
            .flatten()
            .ok_or_else(|| fail(format!("there is no part `{name}`")))?;
        match p.state {
            State::Planned => return Err(fail("the person has not agreed to it yet")),
            State::Brought | State::Dropped => {
                return Err(fail("it is over; propose a new part for more"));
            }
            State::Waits => return Err(fail("it has not begun")),
            State::Works | State::Done | State::Failed | State::Stopped => {}
        }
        if p.state == State::Works && matches!(p.stage, Stage::Checks | Stage::Reviews) {
            // New words come first; what it was tested for may change.
            self.leave_proof(ctx, lead, &p).await;
        } else if text.trim().is_empty() && proof::was_tested(&p) {
            // Its work is done; it stood still while it was looked at.
            self.teams.put(lead, name, |p| {
                p.state = State::Works;
                p.note = None;
                p.told = false;
                p.rounds = 0;
                p.began = now();
            });
            self.mind_time(ctx, lead, name);
            self.prove(ctx, lead, name);
            self.team_news(ctx, lead);
            return Ok(());
        }
        let Some(worker) = p
            .chat
            .clone()
            .filter(|c| self.store.see(c, |_| ()).is_some())
        else {
            // It never had a session: it is begun anew.
            self.teams.put(lead, name, |p| {
                p.state = State::Waits;
                p.note = None;
                p.told = false;
            });
            self.team_news(ctx, lead);
            self.advance(ctx).await;
            return Ok(());
        };
        let say = Say {
            text: if text.trim().is_empty() {
                "Go on where you stopped.".to_owned()
            } else {
                text.to_owned()
            },
            ..Say::default()
        };
        let queued = self.store.with(&worker, |c, _| {
            if c.running {
                c.wait(&say, false);
            }
            c.running
        });
        if queued != Some(true) {
            self.take(ctx, &worker)?;
            self.teams.put(lead, name, |p| {
                p.state = State::Works;
                p.stage = Stage::Writes;
                p.rounds = 0;
                p.note = None;
                p.told = false;
                p.began = now();
            });
            self.go(ctx, worker.clone(), say);
            self.mind_time(ctx, lead, name);
        }
        self.team_news(ctx, lead);
        Ok(())
    }

    /// The person says to a part, or to all: stop.
    pub(crate) async fn team_stop(
        &self,
        ctx: &ModuleContext,
        q: &PartRef,
    ) -> Result<Value, PluginError> {
        let parts = self
            .teams
            .see(&q.chat, |s| s.parts.clone())
            .ok_or_else(|| fail("there is no swarm"))?;
        for p in parts {
            if q.part.as_ref().is_some_and(|n| *n != p.name) {
                continue;
            }
            match p.state {
                State::Works => self.halt(ctx, &q.chat, &p.name, None).await,
                State::Waits => self.teams.put(&q.chat, &p.name, |p| {
                    p.held = None;
                    p.state = State::Stopped;
                    p.told = true;
                }),
                _ => {}
            }
        }
        self.team_news(ctx, &q.chat);
        Ok(self.teams_shown())
    }

    /// The person goes on with a part that stands still.
    pub(crate) async fn team_go_on(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        q: &PartRef,
    ) -> Result<Value, PluginError> {
        let p = self.part_of(q)?;
        if p.state == State::Waits && p.held.is_some() {
            self.teams.put(&q.chat, &p.name, |p| p.anyway = true);
            self.advance(ctx).await;
            return Ok(self.teams_shown());
        }
        self.go_on(ctx, &q.chat, &p.name, q.text.as_deref().unwrap_or_default())
            .await?;
        Ok(self.teams_shown())
    }

    /// Merges what a part did into the branch the person is on.
    pub(crate) async fn team_bring(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        q: &PartRef,
    ) -> Result<Value, PluginError> {
        let _one = self.teams.turn.lock().await;
        let p = self.part_of(q)?;
        let works = p
            .chat
            .as_ref()
            .and_then(|c| self.store.see(c, |c| c.running));
        if works == Some(true) || matches!(p.state, State::Planned | State::Waits | State::Works) {
            return Err(fail("it is not done yet"));
        }
        let branch = p.branch.clone().ok_or_else(|| fail("it changed nothing"))?;
        // What the person changed in the copy goes along.
        self.keep_work(ctx, &p).await?;
        let r = ctx
            .invoke(
                "git.merge",
                json!({ "root": p.root, "branch": branch, "squash": q.uncommitted }),
            )
            .await?;
        if !r["blocked"].is_null() || r["confirm_required"] == true {
            let why = r["message"].as_str().unwrap_or("Git asks for more first");
            return Err(fail(format!("not merged: {why}")));
        }
        if r["stopped"] == true {
            // Its copy stays until the person is through with the conflicts.
            self.teams.put(&q.chat, &p.name, |p| {
                p.note = Some("Both changed the same lines: solve the conflicts in Changes, then put this part away".to_owned());
            });
            self.team_news(ctx, &q.chat);
            return Ok(r);
        }
        self.teams.put(&q.chat, &p.name, |p| {
            p.state = State::Brought;
            p.note = None;
        });
        self.put_copy_away(ctx, &q.chat, &p).await;
        self.trial_through(ctx, &q.chat, &p.root).await;
        self.team_news(ctx, &q.chat);
        Ok(r)
    }

    /// Puts a part away. Its branch stays, with all it did.
    pub(crate) async fn team_drop(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        q: &PartRef,
    ) -> Result<Value, PluginError> {
        let p = self.part_of(q)?;
        self.halt(ctx, &q.chat, &p.name, None).await;
        for c in [&p.chat, &p.reviewer].into_iter().flatten() {
            let _ = self.cancel(c);
            self.at_rest(c).await?;
        }
        let _one = self.teams.turn.lock().await;
        self.keep_work(ctx, &p).await?;
        self.teams.put(&q.chat, &p.name, |p| {
            p.state = State::Dropped;
            p.note = None;
        });
        self.put_copy_away(ctx, &q.chat, &p).await;
        self.trial_through(ctx, &q.chat, &p.root).await;
        self.team_news(ctx, &q.chat);
        Ok(self.teams_shown())
    }

    /// Waits until a session that was stopped has stopped.
    async fn at_rest(&self, chat: &str) -> Result<(), PluginError> {
        for _ in 0..200 {
            if self.store.see(chat, |c| c.running) != Some(true) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(fail("its agent does not stop; try again in a moment"))
    }

    /// Git removes the copy only when nothing in it would be lost.
    async fn put_copy_away(&self, ctx: &ModuleContext, chat: &str, p: &Part) {
        let Some(dir) = &p.dir else { return };
        let q = json!({ "root": p.root, "path": dir });
        match ctx.invoke("git.worktree.remove", q).await {
            Ok(_) => self.teams.put(chat, &p.name, |p| p.dir = None),
            Err(e) => {
                let why = format!("Its copy is still there: {e}");
                self.teams.put(chat, &p.name, |p| p.note = Some(why));
            }
        }
    }

    /// A session is deleted for good. A lead takes its team along; what the
    /// parts did stays on their branches.
    pub(crate) async fn team_forget(self: &Arc<Self>, ctx: &ModuleContext, chat: &str) {
        if let Some((lead, name)) = self.teams.of(chat) {
            self.teams.put(&lead, &name, |p| {
                if p.reviewer.as_deref() == Some(chat) {
                    p.reviewer = None;
                    if p.stage != Stage::Reviews {
                        return;
                    }
                } else {
                    p.chat = None;
                }
                if p.state == State::Works {
                    p.state = State::Stopped;
                    p.told = true;
                }
            });
            self.team_news(ctx, &lead);
        }
        let Some(parts) = self.teams.see(chat, |s| s.parts.clone()) else {
            return;
        };
        for p in parts {
            let q = PartRef {
                chat: chat.to_owned(),
                part: Some(p.name.clone()),
                ..PartRef::default()
            };
            if p.dir.is_some()
                && let Err(e) = self.team_drop(ctx, &q).await
            {
                tracing::warn!(error = %e, "a part of a swarm could not be put away");
            }
        }
        let q = PartRef {
            chat: chat.to_owned(),
            ..PartRef::default()
        };
        if let Err(e) = self.team_untry(ctx, &q).await {
            tracing::warn!(error = %e, "a copy with all parts of a swarm stays");
        }
        lock(&self.teams.all).remove(chat);
        self.teams.save(chat);
        self.team_news(ctx, chat);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    fn part(name: &str, after: &[&str], state: State) -> Part {
        Part {
            name: name.to_owned(),
            title: name.to_owned(),
            brief: String::new(),
            root: PathBuf::new(),
            after: after.iter().map(|s| (*s).to_owned()).collect(),
            agent: String::new(),
            want: Want::new(),
            size: Size::Usual,
            check: None,
            skills: Vec::new(),
            state,
            stage: Stage::Writes,
            chat: None,
            reviewer: None,
            checked: None,
            reviewed: None,
            rounds: 0,
            turn: 0,
            dir: None,
            branch: None,
            base: None,
            tries: 0,
            note: None,
            began: 0,
            told: false,
            held: None,
            anyway: false,
        }
    }

    #[test]
    fn a_plan_has_an_order() {
        let p = |n, a: &[&str]| part(n, a, State::Planned);
        assert!(sound(&[p("ui", &["api"]), p("api", &[])]).is_ok());
        assert!(
            sound(&[p("a", &["b"]), p("b", &["a"])])
                .unwrap_err()
                .contains("circle")
        );
        assert!(sound(&[p("a", &["x"])]).unwrap_err().contains("no part"));
        assert!(
            sound(&[p("a", &[]), p("a", &[])])
                .unwrap_err()
                .contains("two")
        );
    }

    #[test]
    fn a_part_begins_after_those_before_it() {
        let mut s = Swarm {
            chat: String::new(),
            goal: String::new(),
            created: 0,
            review: None,
            trials: Vec::new(),
            tried: 0,
            parts: vec![
                part("ui", &["api"], State::Waits),
                part("api", &[], State::Works),
            ],
        };
        assert!(s.ready(|_| true).is_none());
        s.parts[1].state = State::Failed;
        assert!(s.ready(|_| true).is_none());
        s.parts[1].state = State::Brought;
        assert_eq!(s.ready(|_| true).unwrap().name, "ui");
    }

    #[test]
    fn a_part_finds_its_repository() {
        let at = tempfile::tempdir().unwrap();
        let org = at.path().canonicalize().unwrap();
        for d in [
            "java/.git",
            "java/orders",
            "kotlin/.git",
            "java.worktrees/one/.git",
            "docs",
        ] {
            std::fs::create_dir_all(org.join(d)).unwrap();
        }
        let of = |roots: &[PathBuf], f: Option<&str>| repository(roots, f);
        let roots = [org.clone()];
        assert_eq!(of(&roots, Some("kotlin")).unwrap(), org.join("kotlin"));
        let whole = org.join("java");
        assert_eq!(of(&roots, whole.to_str()).unwrap(), whole);
        assert_eq!(of(&roots, Some("java/orders")).unwrap(), whole);
        let which = of(&roots, None).unwrap_err();
        assert!(
            which.contains("kotlin") && !which.contains("worktrees"),
            "{which}"
        );
        assert!(of(&roots, Some("docs")).unwrap_err().contains("kotlin"));
        assert!(of(&roots, Some("../..")).is_err());
        assert_eq!(of(std::slice::from_ref(&whole), None).unwrap(), whole);
        assert_eq!(
            of(&[whole.clone(), org.join("kotlin")], None).unwrap(),
            whole
        );
        assert!(of(&[org.join("docs")], None).unwrap_err().contains("Git"));
    }

    #[test]
    fn a_title_becomes_a_branch() {
        assert_eq!(
            slug("Add the tax: Kotlin & Java!"),
            "add-the-tax-kotlin-java"
        );
        assert_eq!(slug("税"), "part");
        assert!(slug(&"word ".repeat(30)).len() <= 32);
        assert_eq!(ticket("feature/ABC-12-add-tax"), Some("ABC-12"));
        assert_eq!(ticket("add-tax-2"), None);
    }
}
