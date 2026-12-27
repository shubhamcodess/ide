//! Several agents on one task (ADR-0115). There is no agent of ours: the
//! person's own agent leads and proposes parts, the person agrees, and plain
//! code does the rest. Each part gets a copy of the repository on a branch of
//! its own and a session below the one that leads. Nothing reaches the
//! person's branch without their word.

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
use crate::providers;
use crate::serve;
use crate::session::{Say, now, own_dir, put_own};
use crate::tools::TEAM;

/// Agents of a team that work at the same time.
const WORKERS: &str = "ai.team.workers";
const DEFAULT_WORKERS: u64 = 3;
/// Minutes after which a part is stopped; 0 is never.
const MINUTES: &str = "ai.team.minutes";
const DEFAULT_MINUTES: u64 = 60;
/// How often the lead may send a part back.
const TRIES: &str = "ai.team.tries";
const DEFAULT_TRIES: u64 = 3;
const MOST_PARTS: usize = 12;
const CHANGED: &str = "ai.team.changed";

/// Said to the lead once, before the person's next words.
pub(crate) const LEADS: &str = "The person switched on a team for this session: you may lead other agents. \
When the task has parts that can be done apart from each other, look at the code first, then call `propose_plan` \
with those parts; the person agrees to it or not. Each part is done by an agent in a copy of the repository of its \
own, so give parts that touch different files, and say in `after` what must be done before. A small task you do \
yourself. After the plan is agreed, end your turn: you are told when the parts are done, so do not wait or ask \
again and again. Then read what came of them, send a part back if something is missing, and tell the person in a \
few lines what is ready to bring in. Bringing it in is up to the person.";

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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Part {
    name: String,
    title: String,
    brief: String,
    /// The repository it is about.
    root: PathBuf,
    after: Vec<String>,
    agent: String,
    state: State,
    chat: Option<String>,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Swarm {
    /// The session that leads.
    chat: String,
    goal: String,
    created: u64,
    parts: Vec<Part>,
}

impl Swarm {
    fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// The first part whose turn it is.
    fn ready(&self) -> Option<&Part> {
        let there = |n: &String| {
            self.part(n)
                .is_none_or(|p| matches!(p.state, State::Done | State::Brought))
        };
        self.parts
            .iter()
            .find(|p| p.state == State::Waits && p.after.iter().all(there))
    }

    fn at_work(&self) -> usize {
        self.parts
            .iter()
            .filter(|p| p.state == State::Works)
            .count()
    }
}

/// The teams, by the session that leads.
#[derive(Debug, Default)]
pub(crate) struct Teams {
    dir: Mutex<Option<PathBuf>>,
    all: Mutex<BTreeMap<String, Swarm>>,
    /// Parts begin and end one after the other.
    turn: tokio::sync::Mutex<()>,
    /// The program is being closed: what works stands as it is.
    pub(crate) closing: std::sync::atomic::AtomicBool,
}

impl Teams {
    /// Reads what is kept. What worked when the program was closed stands
    /// still: going on costs money, so the person says when.
    pub(crate) fn begin(&self, dir: PathBuf) {
        if let Err(e) = own_dir(&dir) {
            tracing::warn!(error = %e, "teams of agents cannot be kept");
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
            tracing::warn!(error = %e, "a team of agents could not be kept");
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

    /// Whose part a session does: the lead's session and the part's name.
    fn of(&self, worker: &str) -> Option<(String, String)> {
        lock(&self.all).values().find_map(|s| {
            s.parts
                .iter()
                .find(|p| p.chat.as_deref() == Some(worker))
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
    agent: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PartRef {
    chat: String,
    #[serde(default)]
    part: Option<String>,
    /// For a part that is only planned: another agent does it.
    #[serde(default)]
    agent: Option<String>,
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

    /// All teams as the window shows them.
    pub(crate) fn teams_shown(&self) -> Value {
        let all: Vec<Swarm> = lock(&self.teams.all).values().cloned().collect();
        let shown: Vec<Value> = all
            .iter()
            .map(|s| {
                let parts: Vec<Value> = s.parts.iter().map(|p| self.part_shown(p)).collect();
                json!({ "chat": s.chat, "goal": s.goal, "created": s.created, "parts": parts })
            })
            .collect();
        json!({ "teams": shown })
    }

    fn part_shown(&self, p: &Part) -> Value {
        json!({
            "name": p.name, "title": p.title, "brief": p.brief, "root": p.root,
            "after": p.after, "agent": p.agent, "state": p.state, "chat": p.chat,
            "dir": p.dir, "branch": p.branch, "base": p.base, "note": p.note, "began": p.began,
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
            return Err(fail("teams of agents are switched off in Settings, Agents"));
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
                    State::Works => "works".to_owned(),
                    State::Done => "done".to_owned(),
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
            let root = match g.folder.as_deref().filter(|f| !f.trim().is_empty()) {
                None => roots.first().cloned(),
                Some(f) => roots
                    .iter()
                    .find(|r| r.as_path() == Path::new(f) || r.ends_with(f))
                    .cloned(),
            };
            let root = root.ok_or_else(|| {
                format!(
                    "`{}` is not a folder of this session",
                    g.folder.unwrap_or_default()
                )
            })?;
            let agent = g.agent.unwrap_or_else(|| lead.clone());
            let known = Self::agent_provider(ctx, &agent).map_err(|e| e.to_string())?;
            providers::check(ctx, &agent, known.vendor).map_err(|e| e.to_string())?;
            // Where an account may not work, its copies are no way around it.
            Self::check_place(ctx, &known, &root)
                .await
                .map_err(|e| e.to_string())?;
            parts.push(Part {
                name: g.name,
                title: g.title,
                brief: g.brief,
                root,
                after: g.after,
                agent,
                state: State::Planned,
                chat: None,
                dir: None,
                branch: None,
                base: None,
                tries: 0,
                note: None,
                began: 0,
                told: false,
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
                .map_err(|e| format!("{} cannot be worked on by a team: {e}", r.display()))?;
            loose += st["files"].as_array().map_or(0, Vec::len);
        }
        let count = parts.len();
        {
            let mut all = lock(&self.teams.all);
            let mut s = all.get(chat).cloned().unwrap_or_else(|| Swarm {
                chat: chat.to_owned(),
                goal: goal.to_owned(),
                created: now(),
                parts: Vec::new(),
            });
            // A plan that was never answered makes room for the new one.
            s.parts.retain(|p| p.state != State::Planned);
            s.parts.extend(parts);
            if s.parts.len() > MOST_PARTS {
                return Err(format!("a team has at most {MOST_PARTS} parts"));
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
        let p = self.part_of(&q)?;
        if p.state != State::Planned {
            return Err(fail("the plan is agreed already"));
        }
        if let Some(a) = &q.agent {
            let known = Self::agent_provider(ctx, a)?;
            providers::check(ctx, a, known.vendor)?;
            Self::check_place(ctx, &known, &p.root).await?;
            self.teams.put(&q.chat, &p.name, |p| p.agent.clone_from(a));
        }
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
                loop {
                    let next = self.teams.see(&chat, |s| {
                        (s.at_work() < most).then(|| s.ready().cloned()).flatten()
                    });
                    let Some(p) = next.flatten() else { break };
                    // The person's own sessions take room too; it is tried
                    // again when one of them rests.
                    if !self.room(ctx) {
                        break;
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
            .ok_or_else(|| fail("the team is gone"))?;
        let (dir, branch) = match (&p.dir, &p.branch) {
            (Some(d), Some(b)) if d.exists() => (d.clone(), b.clone()),
            _ => self.copy_for(ctx, lead, p, &before).await?,
        };
        let q = ChatStart {
            agent: Some(p.agent.clone()),
            root: dir.clone(),
            title: Some(p.title.clone()),
            parent: Some(lead.to_owned()),
            ..ChatStart::default()
        };
        let started = self.start_chat(ctx, q).await?;
        let worker = started["chat"].as_str().unwrap_or_default().to_owned();
        self.take(ctx, &worker)?;
        self.teams.put(lead, &p.name, |p| {
            p.state = State::Works;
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
        text.push_str("\n\nCheck your work. At the end say in a few lines what you did, what you checked and what is open.");
        self.go(
            ctx,
            worker.clone(),
            Say {
                text,
                ..Say::default()
            },
        );
        self.mind_time(ctx, lead, &p.name, &worker);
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
    fn mind_time(self: &Arc<Self>, ctx: &ModuleContext, lead: &str, name: &str, worker: &str) {
        let minutes = number(ctx, MINUTES, DEFAULT_MINUTES);
        if minutes == 0 {
            return;
        }
        let began = self.teams.see(lead, |s| s.part(name).map(|p| p.began));
        let (me, lead) = (Arc::downgrade(self), lead.to_owned());
        let (name, worker) = (name.to_owned(), worker.to_owned());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(minutes.saturating_mul(60))).await;
            let Some(me) = me.upgrade() else { return };
            let same = me.teams.see(&lead, |s| s.part(&name).map(|p| p.began)) == began;
            let works = me.teams.see(&lead, |s| s.part(&name).map(|p| p.state));
            if same && works == Some(Some(State::Works)) {
                me.teams.put(&lead, &name, |p| {
                    p.note = Some(format!("It took longer than {minutes} minutes."));
                });
                let _ = me.cancel(&worker);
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

    async fn part_over(&self, ctx: &ModuleContext, lead: &str, name: &str, worker: &str) {
        let Some(p) = self.teams.see(lead, |s| s.part(name).cloned()).flatten() else {
            return;
        };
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
            let busy = s.at_work() > 0 || s.ready().is_some();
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
                format!("- {} ({}) {how}{note}", p.name, p.title)
            })
            .collect();
        let say = Say {
            text: format!(
                "This is the IDE, not the person. News of your team:\n{}\n\nRead each with `get_result`. Send one back with `message_worker` if something is missing; else tell the person in a few lines what is ready to bring in and what is not.",
                lines.join("\n")
            ),
            ..Say::default()
        };
        let queued = self.store.with(chat, |c, _| {
            if c.running {
                c.queue.push(say.clone());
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
                c.queue.push(say.clone());
            }
            c.running
        });
        if queued != Some(true) {
            self.take(ctx, &worker)?;
            self.teams.put(lead, name, |p| {
                p.state = State::Works;
                p.note = None;
                p.told = false;
                p.began = now();
            });
            self.go(ctx, worker.clone(), say);
            self.mind_time(ctx, lead, name, &worker);
        }
        self.team_news(ctx, lead);
        Ok(())
    }

    /// The person says to a part, or to all: stop.
    pub(crate) fn team_stop(&self, ctx: &ModuleContext, q: &PartRef) -> Result<Value, PluginError> {
        let parts = self
            .teams
            .see(&q.chat, |s| s.parts.clone())
            .ok_or_else(|| fail("there is no team"))?;
        for p in parts {
            if q.part.as_ref().is_some_and(|n| *n != p.name) {
                continue;
            }
            match p.state {
                State::Works => {
                    if let Some(c) = &p.chat {
                        self.cancel(c)?;
                    }
                }
                State::Waits => self.teams.put(&q.chat, &p.name, |p| {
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
        if let Some(c) = &p.chat {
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
                p.chat = None;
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
                agent: None,
                leave_out: false,
                text: None,
                uncommitted: false,
            };
            if p.dir.is_some()
                && let Err(e) = self.team_drop(ctx, &q).await
            {
                tracing::warn!(error = %e, "a part of a team could not be put away");
            }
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
            state,
            chat: None,
            dir: None,
            branch: None,
            base: None,
            tries: 0,
            note: None,
            began: 0,
            told: false,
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
            parts: vec![
                part("ui", &["api"], State::Waits),
                part("api", &[], State::Works),
            ],
        };
        assert!(s.ready().is_none());
        s.parts[1].state = State::Failed;
        assert!(s.ready().is_none());
        s.parts[1].state = State::Brought;
        assert_eq!(s.ready().unwrap().name, "ui");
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
