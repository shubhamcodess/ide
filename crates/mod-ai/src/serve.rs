//! Lends the tools of the IDE to agents (ADR-0101): which there are for whom,
//! what is asked of the person first, and what is written down.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use plugin_sdk::calls::{self, Frame};
use plugin_sdk::{Attribution, ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::does::{At, Do, Log};
use crate::hooks::{self, Deed, Does, On};
use crate::logs::{Logs, May, One, Which};
use crate::module::Inner;
use crate::peer::{fail, lock, millis};
use crate::session::Store;
use crate::terms::TERMINALS;
use crate::tools::{self, Need, Tool};

/// The name of our server, as agents see it.
pub(crate) const SERVER: &str = "workbench";
/// Setting: agents get tools of the IDE at all.
pub(crate) const ENABLED: &str = "ai.tools.enabled";
/// Setting: agents that the IDE did not start get some, too.
const OUTSIDE: &str = "ai.tools.outside";
const GROUP: &str = "ai.tools.";
/// Setting: an agent sees few tools at once and looks for the others.
const ON_DEMAND: &str = "ai.tools.on_demand";
/// Finds tools, and uses one that was found.
pub(crate) const FIND: &str = "tool_find";
pub(crate) const USE: &str = "tool_use";
/// Those of them that an agent is to have in full from the start.
const NEAR: &[&str] = &[
    "search_text",
    "find_symbol",
    "find_files",
    "symbol",
    "spring_links",
];
/// Those that are seen at once: used in nearly every session, or named in
/// what we tell an agent. Those for a swarm are, too, where there is one.
const AT_ONCE: &[&str] = &[
    "projects",
    "search_text",
    "find_symbol",
    "symbol",
    "outline",
    "spring_links",
    "problems",
    "skills",
    "skill_read",
    "panel",
    "memory_note",
    "memory_find",
    crate::recall::TOOL,
];

/// What the person lets a group do unasked, in `ai.tools.<group>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    Ask,
    Look,
    Allow,
}

impl Mode {
    fn of(ctx: &ModuleContext, group: &str) -> Self {
        match ctx.setting(&format!("{GROUP}{group}")) {
            None => Self::Ask,
            Some(v) => match v.as_str() {
                Some("ask") => Self::Ask,
                Some("look") => Self::Look,
                Some("allow") => Self::Allow,
                // A word nobody knows does not open anything.
                _ => Self::Off,
            },
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ask => "ask",
            Self::Look => "look",
            Self::Allow => "allow",
        }
    }

    /// Whether nobody has to be asked.
    fn lets(self, need: Need) -> bool {
        match need {
            Need::Free => self != Self::Off,
            Need::Look => matches!(self, Self::Look | Self::Allow),
            Need::Act => self == Self::Allow,
            Need::Always => false,
        }
    }
}

/// A question of ours that waits.
struct Ask {
    chat: String,
    agent: String,
    call: Value,
    options: Vec<Value>,
    reply: oneshot::Sender<String>,
}

/// Questions about tools, and what was allowed for a session.
#[derive(Default)]
pub(crate) struct Asks {
    waiting: Mutex<BTreeMap<String, Ask>>,
    /// Session and what for.
    kept: Mutex<HashSet<(String, String)>>,
    /// Logs and terminals that a session reads, while the daemon runs.
    pub(crate) logs: Logs,
    /// Those of them that a session opened itself.
    opened: Mutex<BTreeMap<String, Vec<u64>>>,
}

impl Asks {
    pub(crate) fn list(&self, chat: Option<&str>) -> Vec<Value> {
        lock(&self.waiting)
            .iter()
            .filter(|(_, q)| chat.is_none_or(|c| q.chat == c))
            .map(|(id, q)| {
                json!({
                    "id": id, "chat": q.chat, "agent": q.agent,
                    "tool_call": q.call, "options": q.options,
                })
            })
            .collect()
    }

    pub(crate) fn has(&self, id: &str) -> bool {
        lock(&self.waiting).contains_key(id)
    }

    /// Puts a question of ours to the person and waits for their choice.
    pub(crate) async fn put(
        &self,
        ctx: &ModuleContext,
        store: &Arc<Store>,
        chat: &str,
        agent: &str,
        call: &Value,
        options: &[Value],
    ) -> Result<String, String> {
        let id = store.name("ask");
        let (reply, answer) = oneshot::channel();
        lock(&self.waiting).insert(
            id.clone(),
            Ask {
                chat: chat.to_owned(),
                agent: agent.to_owned(),
                call: call.clone(),
                options: options.to_vec(),
                reply,
            },
        );
        store.asked(chat, &id, call, options, None);
        let about = json!({ "question": call["title"] });
        hooks::tell(ctx, store, chat, On::Waits, about);
        answer
            .await
            .map_err(|_| "the question was withdrawn".to_owned())
    }

    /// The person's answer.
    pub(crate) async fn answer(
        &self,
        ctx: &ModuleContext,
        store: &Store,
        id: &str,
        option: &str,
    ) -> Result<Value, PluginError> {
        let (q, picked) = {
            let mut all = lock(&self.waiting);
            let gone = || fail(format!("no question `{id}` is waiting"));
            let q = all.get(id).ok_or_else(gone)?;
            let picked = q.options.iter().find(|o| o["optionId"] == option);
            let picked = picked
                .cloned()
                .ok_or_else(|| fail(format!("`{option}` is not one of this question's options")))?;
            (all.remove(id).ok_or_else(gone)?, picked)
        };
        store.answered(&q.chat, id, picked["name"].as_str(), "person");
        let data = json!({
            "chat": q.chat, "agent": q.agent, "title": q.call["title"],
            "option": option, "kind": picked["kind"], "by": "person",
        });
        // Written down before it is done.
        ctx.record("ai.agent.permission", None, data.clone())
            .await?;
        q.reply
            .send(option.to_owned())
            .map_err(|_| fail("the agent does not wait for this any more"))?;
        Ok(data)
    }

    /// The turn is over: nobody waits any more.
    pub(crate) fn end(&self, store: &Store, chat: &str) {
        let ids: Vec<String> = {
            let mut all = lock(&self.waiting);
            let ids: Vec<String> = all
                .iter()
                .filter(|(_, q)| q.chat == chat)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                all.remove(id);
            }
            ids
        };
        for id in ids {
            store.answered(chat, &id, None, "cancelled");
        }
    }

    /// The session is gone, and what it was allowed.
    pub(crate) fn forget(&self, store: &Store, chat: &str) {
        self.end(store, chat);
        lock(&self.kept).retain(|(c, _)| c != chat);
        self.logs.forget(chat);
    }

    /// The terminals that a session opened itself; it is gone.
    pub(crate) fn opened(&self, chat: &str) -> Vec<u64> {
        lock(&self.opened).remove(chat).unwrap_or_default()
    }
}

/// Who speaks: a session of ours, or somebody in a folder.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Speaker {
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    folder: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Call {
    #[serde(flatten)]
    who: Speaker,
    name: String,
    #[serde(default)]
    arguments: Value,
    /// How the agent names this step.
    #[serde(default)]
    step: Option<String>,
}

/// Where something new goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// The person's own, for every project.
    Everywhere,
    /// The person's own, in this project only.
    Here(PathBuf),
    /// A file of the project, shared with whoever has it.
    Project(PathBuf),
}

fn option(id: &str, name: &str) -> Value {
    json!({ "optionId": id, "name": name, "kind": id })
}

const REFUSED: &str = "The person refused this. Do not try it in another way; go on without it or ask them what they want.";

pub(crate) struct Who {
    /// It may lead others.
    leads: bool,
    pub(crate) chat: Option<String>,
    pub(crate) agent: String,
    pub(crate) roots: Vec<PathBuf>,
}

fn on(ctx: &ModuleContext, key: &str, usual: bool) -> bool {
    ctx.setting(key).and_then(|v| v.as_bool()).unwrap_or(usual)
}

fn who(ctx: &ModuleContext, store: &Store, s: &Speaker) -> Result<Who, String> {
    if !on(ctx, ENABLED, true) {
        return Err("the tools of the IDE are switched off".to_owned());
    }
    if let Some(chat) = &s.session {
        return store
            .see(chat, |c| {
                (!c.read_only).then(|| Who {
                    leads: c.about.team,
                    chat: Some(chat.clone()),
                    agent: c.about.agent.clone(),
                    roots: c.about.roots(),
                })
            })
            .flatten()
            .ok_or_else(|| "this session is not known to the IDE any more".to_owned());
    }
    if !on(ctx, OUTSIDE, false) {
        return Err("tools of the IDE for agents outside of it are switched off; the person can switch them on in Settings, Agents".to_owned());
    }
    let folder = s.folder.as_deref().and_then(|f| f.canonicalize().ok());
    let folder = folder.map(|f| PathBuf::from(core_lsp::strip_verbatim(&f.to_string_lossy())));
    Ok(Who {
        leads: false,
        chat: None,
        agent: "outside".to_owned(),
        // The whole disk is no project.
        roots: folder
            .filter(|f| f.parent().is_some())
            .into_iter()
            .collect(),
    })
}

/// Whether a group of tools is lent.
pub(crate) fn group_on(ctx: &ModuleContext, key: &str) -> bool {
    on(ctx, ENABLED, true) && Mode::of(ctx, key) != Mode::Off
}

/// Whether anything is lent at all.
pub(crate) fn lends(ctx: &ModuleContext) -> bool {
    on(ctx, ENABLED, true)
        && tools::GROUPS
            .iter()
            .any(|g| Mode::of(ctx, g.key) != Mode::Off)
}

/// The tools for one who asks, as MCP tells them.
pub(crate) fn list(ctx: &ModuleContext, store: &Store, s: &Speaker) -> Value {
    let Ok(w) = who(ctx, store, s) else {
        return json!({ "tools": [] });
    };
    let there = |t: &&Tool| {
        let mode = Mode::of(ctx, t.group);
        // Without a session there is nobody to ask.
        (t.group != tools::TEAM || w.leads)
            && mode != Mode::Off
            && (w.chat.is_some() || (t.group != crate::memory::GROUP && mode.lets(t.need)))
    };
    let all: Vec<&Tool> = tools::TOOLS.iter().filter(there).collect();
    if w.chat.is_none() || !on(ctx, ON_DEMAND, true) {
        let list: Vec<Value> = all.iter().map(|t| told(t)).collect();
        return json!({ "tools": list });
    }
    let (seen, rest): (Vec<&Tool>, Vec<&Tool>) = all
        .iter()
        .partition(|t| t.group == tools::TEAM || AT_ONCE.contains(&t.name));
    let mut list: Vec<Value> = seen.iter().map(|t| told(t)).collect();
    if !rest.is_empty() {
        list.extend(on_demand(&rest));
    }
    json!({ "tools": list })
}

/// Claude Code shows the names of tools only and looks each up before its
/// first use; those that take the place of `grep` have to be as near.
fn told(t: &Tool) -> Value {
    let mut v = t.told();
    if NEAR.contains(&t.name) {
        v["_meta"] = json!({ "anthropic/alwaysLoad": true });
    }
    v
}

/// The two tools that stand for all the others, which are only named.
fn on_demand(rest: &[&Tool]) -> [Value; 2] {
    let mut names = String::new();
    for g in tools::GROUPS {
        let of: Vec<&str> = rest
            .iter()
            .filter(|t| t.group == g.key)
            .map(|t| t.name)
            .collect();
        if !of.is_empty() {
            names.push_str(&format!("\n- {}: {}", g.title, of.join(", ")));
        }
    }
    let about = format!(
        "More tools of the IDE, better than shell commands for the same. Gives what each does and \
         its arguments; then call them with `{USE}`. Ask for names of this list, or say in a few \
         words what you need.{names}"
    );
    [
        json!({
            "name": FIND, "title": "Find tools", "description": about,
            "inputSchema": { "type": "object", "required": ["what"], "properties": {
                "what": { "type": "string", "description": "Names with commas between, or words" },
            } },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false },
        }),
        json!({
            "name": USE, "title": "Use a tool",
            "description": format!("Uses a tool that `{FIND}` told about."),
            "inputSchema": { "type": "object", "required": ["name"], "properties": {
                "name": { "type": "string" },
                "arguments": { "type": "object", "additionalProperties": true },
            } },
        }),
    ]
}

/// What `tool_find` answers: the tools named, or those that fit the words best.
fn found(all: &[&'static Tool], what: &str) -> String {
    let what = what.to_lowercase();
    let words: Vec<&str> = what
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.len() > 1)
        .collect();
    let mut hits: Vec<(usize, &Tool)> = all
        .iter()
        .map(|t| {
            let group = tools::GROUPS.iter().find(|g| g.key == t.group);
            let title = group.map_or("", |g| g.title).to_lowercase();
            let about = t.about.to_lowercase();
            let of = |w: &&str| {
                let w = w.trim_end_matches('s');
                match t.name {
                    n if n.trim_end_matches('s') == w => 100,
                    n if n.contains(w) || t.group.contains(w) || title.contains(w) => 5,
                    _ if about.contains(w) => 1,
                    _ => 0,
                }
            };
            (words.iter().map(of).sum(), *t)
        })
        .filter(|(n, _)| *n > 0)
        .collect();
    hits.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    if hits.iter().any(|(n, _)| *n >= 100) {
        hits.retain(|(n, _)| *n >= 100);
    }
    if hits.is_empty() {
        return "No tool fits these words. The names are in the description of this tool."
            .to_owned();
    }
    let told = hits
        .iter()
        .take(12)
        .map(|(_, t)| format!("## {}\n{}\nArguments: {}", t.name, t.about, t.schema()));
    told.collect::<Vec<_>>().join("\n\n")
}

/// All groups with their tools and what is set, for Settings.
pub(crate) fn groups(ctx: &ModuleContext) -> Value {
    let list: Vec<Value> = tools::GROUPS
        .iter()
        .map(|g| {
            let of: Vec<Value> = tools::TOOLS
                .iter()
                .filter(|t| t.group == g.key)
                .map(|t| {
                    let need = match t.need {
                        Need::Free => "free",
                        Need::Look => "look",
                        Need::Act => "act",
                        Need::Always => "always",
                    };
                    json!({ "name": t.name, "title": t.title, "about": t.about, "need": need })
                })
                .collect();
            json!({
                "key": g.key, "title": g.title, "about": g.about,
                "mode": Mode::of(ctx, g.key).word(), "tools": of,
            })
        })
        .collect();
    json!({ "groups": list })
}

/// The host of an address, with its port.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    rest.rsplit_once('@').map_or(rest, |(_, h)| h)
}

fn is_look(method: &str) -> bool {
    matches!(method, "" | "GET" | "HEAD" | "OPTIONS")
}

/// What stands on the record of a call besides who and which.
#[derive(Default)]
struct Note {
    says: String,
    at: String,
    by: &'static str,
}

struct Lent<'a> {
    inner: &'a Arc<Inner>,
    ctx: &'a ModuleContext,
    store: &'a Arc<Store>,
    asks: &'a Asks,
    who: &'a Who,
}

impl Lent<'_> {
    /// Asks the person. `true` when they allow it.
    /// The skill at an address. One the person did not write in this session
    /// is asked about first: an address can carry words away.
    async fn fetched(
        &self,
        tool: &Tool,
        args: &Map<String, Value>,
        step: Option<&str>,
    ) -> Result<crate::skills::Offered, String> {
        let word = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
        };
        let url = word("url");
        if !crate::skills::is_address(url) {
            return Err(format!("`{url}` is not the address of a Git repository"));
        }
        let given = self.who.chat.as_deref().is_some_and(|c| {
            !self.inner.hears_agents(c) && self.store.see(c, |c| c.person_wrote(url)) == Some(true)
        });
        if !given {
            let title = format!("Fetch {url} to look for a skill. You did not give this address.");
            if !self.ask(tool, args, step, &title, None, None).await? {
                return Err("The person does not want this address to be fetched.".to_owned());
            }
        }
        crate::skills::offered(self.ctx, url, word("name")).await
    }

    async fn ask(
        &self,
        tool: &Tool,
        args: &Map<String, Value>,
        step: Option<&str>,
        title: &str,
        keep: Option<(String, String)>,
        look: Option<(&str, Value)>,
    ) -> Result<bool, String> {
        let mut options = vec![option("allow_once", "Allow once")];
        if keep.is_some() {
            options.push(option("allow_always", "Allow for this session"));
        }
        let picked = self.ask_which(tool, args, step, title, options, look);
        match picked.await?.as_deref() {
            Some("allow_always") => {
                if let Some(k) = keep {
                    lock(&self.asks.kept).insert(k);
                }
                Ok(true)
            }
            Some(_) => Ok(true),
            None => Ok(false),
        }
    }

    /// Asks with answers of its own beside *Refuse*: the one picked, or none.
    async fn ask_which(
        &self,
        tool: &Tool,
        args: &Map<String, Value>,
        step: Option<&str>,
        title: &str,
        mut options: Vec<Value>,
        look: Option<(&str, Value)>,
    ) -> Result<Option<String>, String> {
        let nobody = || {
            Err(format!(
                "`{}` needs a yes of the person, and there is nobody to ask here",
                tool.name
            ))
        };
        let Some(chat) = &self.who.chat else {
            return nobody();
        };
        if self.store.see(chat, |c| c.running) != Some(true) {
            return nobody();
        }
        options.push(option("reject_once", "Refuse"));
        let mut call = json!({
            "toolCallId": step, "title": title, "kind": tool.step(), "rawInput": args, "ours": true,
        });
        if let Some((what, look)) = look {
            call[what] = look;
        }
        let picked = self
            .asks
            .put(self.ctx, self.store, chat, &self.who.agent, &call, &options)
            .await?;
        let agreed = options
            .iter()
            .any(|o| o["optionId"] == picked && o["kind"] != "reject_once");
        Ok(agreed.then_some(picked))
    }

    /// Asks where something new of the person goes (ADR-0130). What the agent
    /// named stands first; the person decides.
    async fn ask_where(
        &self,
        tool: &Tool,
        args: &Map<String, Value>,
        step: Option<&str>,
        title: &str,
        shared: Option<&str>,
        look: Option<(&str, Value)>,
    ) -> Result<Option<Place>, String> {
        let root = self.who.roots.first().cloned();
        let name = |r: &PathBuf| {
            r.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let one =
            |id: &str, name: &str| json!({ "optionId": id, "name": name, "kind": "allow_once" });
        let mut options = vec![one("everywhere", "For me, everywhere")];
        if let Some(r) = &root {
            options.push(one("here", &format!("For me, only in {}", name(r))));
            if let Some(words) = shared {
                let first = args.get("project") == Some(&Value::Bool(true));
                let at = if first { 0 } else { options.len() };
                options.insert(at, one("project", words));
            }
        }
        let picked = self
            .ask_which(tool, args, step, title, options, look)
            .await?;
        Ok(match (picked.as_deref(), root) {
            (Some("everywhere"), _) => Some(Place::Everywhere),
            (Some("here"), Some(r)) => Some(Place::Here(r)),
            (Some("project"), Some(r)) => Some(Place::Project(r)),
            _ => None,
        })
    }

    /// Lets a look go into a repository beside those of the session: another
    /// worktree of one is the same repository, others the person agrees to once.
    async fn reach(
        &self,
        tool: &Tool,
        work: &mut Do<'_>,
        args: &Map<String, Value>,
        step: Option<&str>,
    ) -> Result<(), String> {
        let plans = tool.name == "git_plan";
        if !(plans || (tool.need == Need::Free && matches!(tool.group, "git" | "code"))) {
            return Ok(());
        }
        let Some(o) = work.other().await else {
            return Ok(());
        };
        let path = o.path.display().to_string();
        let key = self.who.chat.clone().map(|c| (c, format!("read {path}")));
        // A plan is asked about in any case, with the name of its repository.
        if !o.worktree
            && !plans
            && !key
                .as_ref()
                .is_some_and(|k| lock(&self.asks.kept).contains(k))
        {
            let title = format!(
                "Read the repository {} as well, for the rest of this session. It is not one of its folders.\n{path}",
                o.name
            );
            if !self.ask(tool, args, step, &title, None, None).await? {
                return Err(format!("The person does not want `{}` to be read.", o.name));
            }
            if let Some(k) = key {
                lock(&self.asks.kept).insert(k);
            }
        }
        work.roots.push(o.path);
        Ok(())
    }

    /// A plan for Git: made, shown, and run to its end or to a stop.
    async fn git_plan(
        &self,
        tool: &Tool,
        args: &Map<String, Value>,
        work: &Do<'_>,
        step: Option<&str>,
    ) -> Result<String, String> {
        const NO: &str = "The person refused this. Do not try it in another way; go on without it or ask them what they want.";
        let said = |e: plugin_sdk::PluginError| match e {
            plugin_sdk::PluginError::Failed(m) => m,
            e => e.to_string(),
        };
        let (ctx, plans) = (self.ctx, &self.inner.plans);
        let root = work.root()?;
        let at = root.to_string_lossy().into_owned();
        let name = crate::does::name_of(&root);
        let waits = plans
            .list()
            .into_iter()
            .find(|p| p["root"] == at.as_str())
            .filter(|p| matches!(p["state"].as_str(), Some("stopped" | "failed")));
        let does = args.get("do").and_then(Value::as_str).unwrap_or("run");
        let mut plan = if does == "run" {
            if let Some(p) = &waits
                && p["state"] == "stopped"
            {
                return Err(format!(
                    "“{}” has stopped and waits: do continue or abort first",
                    crate::does::s(p, "summary")
                ));
            }
            let goals = args.get("steps").cloned().ok_or("`steps` is missing")?;
            let goals: Vec<crate::git_goals::Goal> =
                serde_json::from_value(goals).map_err(|e| format!("`steps`: {e}"))?;
            if goals.iter().any(|g| g.goal == "split") {
                return Err(
                    "make one `commit` step for each part, with its message and `paths`".to_owned(),
                );
            }
            let want = crate::git_agent::Wanted {
                root: at.clone(),
                goals,
                by: Some(self.who.agent.clone()),
                note: None,
                may: crate::module::git_may(ctx),
            };
            let mut p = plans.propose(ctx, want).await.map_err(said)?;
            let id = crate::does::s(&p, "id").to_owned();
            p["repository"] = json!(name);
            let title = format!("In {name}: {}", crate::git_tools::plan_says(&p));
            let yes = self
                .ask(tool, args, step, &title, None, Some(("git", p)))
                .await;
            if yes != Ok(true) {
                let _ = plans.cancel(ctx, &id, false).await;
                return Err(yes.err().unwrap_or_else(|| NO.to_owned()));
            }
            plans.confirm(ctx, &id).await.map_err(said)?;
            ran(plans.run(ctx, &id).await, plans, &id)?
        } else {
            let says = match does {
                "continue" => "Go on",
                "skip" => "Leave this commit out and go on",
                _ => "Give it up and go back to before",
            };
            let what = waits
                .as_ref()
                .map_or("what is half done", |p| crate::does::s(p, "summary"));
            let title = format!("In {name}: {what}\n{says}");
            if !self.ask(tool, args, step, &title, None, None).await? {
                return Err(NO.to_owned());
            }
            let id = waits.as_ref().map(|p| crate::does::s(p, "plan").to_owned());
            match (does, id) {
                ("continue", Some(id)) => ran(plans.resume(ctx, &id, false).await, plans, &id)?,
                ("abort", Some(id)) => {
                    plans.cancel(ctx, &id, true).await.map_err(said)?;
                    return Ok(
                        "It is given up; the repository is as before the step that stopped."
                            .to_owned(),
                    );
                }
                (_, id) => {
                    let command = format!("git.{does}");
                    let q = json!({ "root": at, "confirm": true });
                    let v = work.ask(&command, q).await?;
                    if v["stopped"] == true || id.is_none() {
                        return Ok(Do::told(v));
                    }
                    // The plan sees that its step is over, and goes on.
                    let id = id.unwrap_or_default();
                    ran(plans.resume(ctx, &id, false).await, plans, &id)?
                }
            }
        };
        loop {
            let id = crate::does::s(&plan, "id").to_owned();
            if plan["state"] == "confirmed" {
                plan = ran(plans.run(ctx, &id).await, plans, &id)?;
                continue;
            }
            // What the plan could not know is asked when it turns up.
            if plan["stop"]["kind"] == "confirm_required" {
                let title = format!("In {name}: {}", crate::git_tools::plan_asks(&plan["stop"]));
                let yes = self.ask(tool, args, step, &title, None, None).await;
                if yes != Ok(true) {
                    let _ = plans.cancel(ctx, &id, false).await;
                    return Err(yes
                        .err()
                        .unwrap_or_else(|| format!("{NO} The steps before it did run.")));
                }
                plan = ran(plans.resume(ctx, &id, true).await, plans, &id)?;
                continue;
            }
            return Ok(crate::git_tools::plan_told(&plan));
        }
    }

    async fn go(&self, q: Call, note: &mut Note) -> Result<String, String> {
        let tool = tools::find(&q.name).ok_or_else(|| format!("there is no tool `{}`", q.name))?;
        let mode = Mode::of(self.ctx, tool.group);
        if mode == Mode::Off {
            return Err(format!("the person has switched off `{}`", tool.group));
        }
        if self.who.roots.is_empty() {
            return Err("there is no folder to work in".to_owned());
        }
        let args = tool.take(q.arguments)?;
        note.says = tool.says(&args);
        if tool.group == tools::TEAM {
            let chat = self.who.chat.as_deref().filter(|_| self.who.leads);
            let chat = chat.ok_or("this session does not lead a team")?;
            return self
                .inner
                .team_tool(self.ctx, chat, tool.name, args, q.step)
                .await;
        }
        if tool.group == crate::panels::GROUP {
            let chat = self.who.chat.as_deref();
            let chat = chat.ok_or("only a session of the IDE can show a panel")?;
            let (title, parts) = crate::panels::read(&args)?;
            let id = args.get("id").and_then(Value::as_u64);
            let id = self.inner.store.panel(chat, id, title, parts)?;
            return Ok(format!(
                "The person sees it. To change it later, give `id`: {id}"
            ));
        }
        if tool.group == crate::skills::GROUP && tool.need == Need::Free {
            return crate::skills::tool(
                self.ctx,
                &self.who.agent,
                &self.who.roots,
                tool.name,
                &args,
            )
            .await;
        }
        if tool.group == crate::memory::GROUP {
            let chat = self.who.chat.as_deref();
            let chat = chat.ok_or("only a session of the IDE has memory")?;
            if tool.name == crate::recall::TOOL {
                let off = self.store.see(chat, |c| c.about.memory.is_off());
                if off != Some(false) {
                    return Err("the person wants no memory in this session".to_owned());
                }
                return crate::recall::tool(
                    self.ctx,
                    self.store,
                    &self.inner.recall,
                    chat,
                    &self.who.agent,
                    &self.who.roots,
                    &args,
                )
                .await;
            }
            return crate::memory::tool(
                self.ctx,
                self.store,
                self.who,
                self.inner.hears_agents(chat),
                tool.name,
                &args,
            )
            .await;
        }
        let mut attribution = Attribution::new(&self.who.agent, self.who.chat.as_deref());
        if !attribution.is_valid() {
            attribution.agent = "outside".to_owned();
        }
        let mut work = Do {
            ctx: self.ctx,
            who: attribution,
            roots: self.who.roots.clone(),
            args: args.clone(),
            terminals: self
                .who
                .chat
                .as_deref()
                .map_or_else(Vec::new, |c| self.asks.logs.terminals(c)),
            logs: &self.asks.logs,
        };
        self.reach(tool, &mut work, &args, q.step.as_deref())
            .await?;
        // A project that is none of the session is not first asked about.
        if args.get("project").is_some_and(Value::is_string) {
            work.root()?;
        }
        let at = work.at(tool.group).await?;
        let mut need = tool.need;
        note.at = at.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        if tool.name == "kube_sign_in" {
            // Checked before anybody is asked, who then sees what will be typed.
            let command = work.login_command(at.as_ref()).await?;
            note.says = format!("{}: {command}", tool.title);
            work.args.insert("command".to_owned(), json!(command));
        }
        if tool.name == "request_send" {
            let base = work.base().await?;
            let url = work.text("url");
            host(if base.is_empty() { url } else { &base }).clone_into(&mut note.at);
            if !is_look(work.text("method")) {
                need = Need::Act;
            }
        }
        let log = self.log_for(&work, tool.name).await?;
        if let Some((l, asks)) = &log {
            if tool.name == "log_attach" {
                note.says = format!("Read the log of {}", l.name);
            }
            if *asks {
                need = Need::Always;
            }
        }
        // So is what goes to others.
        if (tool.name == "build_run" && work.build_publishes())
            || (tool.name == "run_setting_write" && work.setting_runs_programs())
        {
            need = Need::Always;
        }
        // What changes production is asked each time.
        if need == Need::Act && at.as_ref().is_some_and(|a: &At| a.production) {
            need = Need::Always;
        }
        let deed = Deed {
            tool: tool.name.to_owned(),
            // A rule about a command holds wherever it is typed.
            command: matches!(tool.name, "terminal_run" | "kube_connect" | "kube_sign_in")
                .then(|| work.text("command").to_owned())
                .filter(|c| !c.is_empty()),
            ..Deed::default()
        };
        let rules = match &self.who.chat {
            Some(chat) => hooks::before(self.ctx, self.store, chat, &deed, true).await,
            None => {
                let all = hooks::of(self.ctx, On::Before, "outside", Some(&self.who.roots));
                let at = self.who.roots.first().map(PathBuf::as_path);
                hooks::from_outside(self.ctx, &all, at, &deed).await
            }
        }
        .unchanged();
        if rules.says == Some(Does::Refuse) {
            note.by = "rule";
            return Err(rules.refusal());
        }
        if matches!(tool.name, "skill_add" | "skill_write" | "instruction_write") {
            note.by = "person";
            return self
                .something_new(tool, &args, q.step.as_deref(), &note.says)
                .await;
        }
        if tool.name == "git_plan" {
            note.by = "person";
            return self.git_plan(tool, &args, &work, q.step.as_deref()).await;
        }
        let ready = if tool.name == "pull_request_act" {
            Some(work.pull_ready().await?)
        } else {
            None
        };
        // A look is allowed for a connection, an act for itself.
        let what = match need {
            Need::Look => format!("look {} {}", tool.group, note.at),
            _ => format!("act {} {}", tool.name, note.at),
        };
        let keep = self.who.chat.clone().map(|c| (c, what));
        let kept = keep
            .as_ref()
            .is_some_and(|k| lock(&self.asks.kept).contains(k));
        let mut asked = false;
        if rules.says != Some(Does::Ask) && mode.lets(need) {
            note.by = if need == Need::Free { "" } else { "setting" };
        } else if need != Need::Always && rules.says == Some(Does::Allow) {
            note.by = "rule";
        } else if need != Need::Always && rules.says != Some(Does::Ask) && kept {
            note.by = "earlier";
        } else {
            note.by = "person";
            let mut title = note.says.clone();
            if tool.name == "request_send" {
                title = format!("{title}\n{}", host_line(&note.at));
            }
            if let Some(at) = at.as_ref().filter(|a| a.production) {
                title = format!("{title}\n{} is production", at.name);
            }
            if let Some(whole) = tool.whole(&args) {
                title = format!("{title}\n\n{whole}");
            }
            if let Some(r) = &ready {
                title.clone_from(&r.shown);
            }
            let keep = keep.filter(|_| need != Need::Always && rules.says != Some(Does::Ask));
            if !self
                .ask(tool, &args, q.step.as_deref(), &title, keep, None)
                .await?
            {
                return Err(REFUSED.to_owned());
            }
            asked = true;
        }
        if let Some(r) = ready {
            return work.pull_do(r).await;
        }
        if matches!(tool.name, "terminal_run" | "kube_sign_in") {
            self.terminal_for(&mut work).await?;
        }
        if let (Some(chat), Some((l, _))) = (&self.who.chat, log)
            && !l.attached
        {
            self.asks.logs.add(chat, One::new(l.which, l.name, true))?;
            self.asks.logs.told(self.ctx);
        }
        if tool.group == crate::skills::GROUP {
            return crate::skills::tool(
                self.ctx,
                &self.who.agent,
                &self.who.roots,
                tool.name,
                &args,
            )
            .await;
        }
        work.run(tool.name, at.as_ref(), asked).await
    }

    /// A skill or an instruction an agent brings: the person sees all of it,
    /// and says where it goes.
    async fn something_new(
        &self,
        tool: &Tool,
        args: &Map<String, Value>,
        step: Option<&str>,
        says: &str,
    ) -> Result<String, String> {
        let word = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
        };
        let whole = tool.whole(args).unwrap_or_default();
        let root = self.who.roots.first();
        if tool.name == "instruction_write" {
            let n = crate::rules::New::of(word("title"), word("text"))?;
            // One of theirs is changed where it is.
            if crate::rules::has(self.ctx, &n) {
                let title = format!("It changes your instruction of this name.\n{says}\n\n{whole}");
                if !self.ask(tool, args, step, &title, None, None).await? {
                    return Err(REFUSED.to_owned());
                }
                return crate::rules::write(self.ctx, &n, &Place::Everywhere);
            }
            let (shared, warns) = crate::rules::in_file(root.map(PathBuf::as_path), &n);
            let title = format!("{says}{warns}\n\n{whole}");
            let place = if n.whole_file() {
                let Some(root) = root else {
                    return Err("this session has no project; name a `title`".to_owned());
                };
                let yes = vec![option("allow_once", &shared)];
                self.ask_which(tool, args, step, &title, yes, None)
                    .await?
                    .map(|_| Place::Project(root.clone()))
            } else {
                self.ask_where(tool, args, step, &title, Some(&shared), None)
                    .await?
            };
            return crate::rules::write(self.ctx, &n, &place.ok_or(REFUSED)?);
        }
        if tool.name == "skill_add" {
            // Fetched before the question, so that the person sees what it is.
            let o = self.fetched(tool, args, step).await?;
            let free = root.is_some_and(|r| crate::skills::free_in(r, o.name()));
            let shared = free.then_some("Into the project, shared");
            let look = Some(("skill", o.look()));
            let place = self
                .ask_where(tool, args, step, &o.shown, shared, look)
                .await?;
            return crate::skills::add(self.ctx, o, &place.ok_or(REFUSED)?).await;
        }
        let name = word("name");
        let mut place = Some(Place::Everywhere);
        if crate::skills::has(self.ctx, name) {
            let title = format!("It changes your skill of this name.\n{says}\n\n{whole}");
            if !self.ask(tool, args, step, &title, None, None).await? {
                place = None;
            }
        } else {
            let free = root.is_some_and(|r| crate::skills::free_in(r, name));
            let shared = free.then_some("Into the project, shared");
            let title = format!("{says}\n\n{whole}");
            place = self
                .ask_where(tool, args, step, &title, shared, None)
                .await?;
        }
        crate::skills::write(self.ctx, args, &place.ok_or(REFUSED)?)
    }

    /// The log that a tool is about, and whether the person is asked before
    /// this session may read it.
    async fn log_for(&self, work: &Do<'_>, tool: &str) -> Result<Option<(Log, bool)>, String> {
        let may = May::of(self.ctx);
        let log = match tool {
            "log_attach" if self.who.chat.is_none() => {
                return Err("only a session of the IDE has attached logs".to_owned());
            }
            "log_attach" => work.log_meant().await?,
            "run_logs" => work.run_meant().await?,
            // What an agent starts it may look at.
            "run_start" if may == May::Apps => work.run_meant().await?,
            _ => return Ok(None),
        };
        if log.attached {
            return Ok(Some((log, false)));
        }
        if matches!(log.which, Which::Terminal(_)) && Mode::of(self.ctx, "terminal") == Mode::Off {
            return Err("the person has switched off `terminal`".to_owned());
        }
        match may {
            May::Never => Err(format!(
                "the log of {} is not attached to this session, and only the person attaches logs: ask them to, with + below the conversation or in the window it runs in",
                log.name
            )),
            May::Ask if tool == "run_logs" => Err(format!(
                "the log of {} is not attached to this session; `log_attach` asks the person for it",
                log.name
            )),
            May::Ask => Ok(Some((log, true))),
            // A terminal may show anything; an application shows its log.
            May::Apps => {
                let asks = !log.app;
                Ok(Some((log, asks)))
            }
        }
    }

    /// A session without a terminal, or that wants another one, opens its own.
    async fn terminal_for(&self, work: &mut Do<'_>) -> Result<(), String> {
        let Some(chat) = &self.who.chat else {
            return Ok(());
        };
        let wants = work.args.get("new") == Some(&Value::Bool(true));
        let may = self.ctx.setting(TERMINALS) != Some(Value::Bool(false));
        if !may || !(wants || work.lent().await?.is_empty()) {
            return Ok(());
        }
        let id = work.terminal_open().await?;
        let name = work.first_root().and_then(|r| r.file_name()).map_or_else(
            || "Terminal".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let one = One::new(Which::Terminal(id), format!("{name} (agent)"), true);
        self.asks.logs.add(chat, one)?;
        self.asks.logs.told(self.ctx);
        lock(&self.asks.opened)
            .entry(chat.clone())
            .or_default()
            .push(id);
        work.terminals.push(id);
        // The window shows it at once, not only when the command has answered.
        let seen = json!({ "chat": chat, "terminal": id, "root": work.first_root() });
        if let Err(e) = self.ctx.emit("ai.agent.terminal", seen) {
            tracing::debug!("the terminal is not told: {e}");
        }
        work.args.insert("terminal".to_owned(), json!(id));
        Ok(())
    }
}

/// A plan after it moved; one whose step failed is told as it stands.
fn ran(
    r: Result<Value, plugin_sdk::PluginError>,
    plans: &crate::git_agent::Plans,
    id: &str,
) -> Result<Value, String> {
    r.or_else(|e| {
        plans
            .get(id)
            .ok()
            .filter(|p| p["state"] == "failed")
            .ok_or_else(|| e.to_string())
    })
}

fn host_line(at: &str) -> String {
    format!("to {at}")
}

/// Does what an agent asks for. A failure is told to the agent, not thrown.
pub(crate) async fn call(inner: &Arc<Inner>, ctx: &ModuleContext, mut q: Call) -> Value {
    let (store, asks) = (&inner.store, &inner.asks);
    let told = |text: String, failed: bool| json!({ "text": text, "failed": failed });
    let who = match who(ctx, store, &q.who) {
        Ok(w) => w,
        Err(e) => return told(e, true),
    };
    if q.name == FIND {
        let there = |t: &&Tool| {
            Mode::of(ctx, t.group) != Mode::Off && (t.group != tools::TEAM || who.leads)
        };
        let all: Vec<&Tool> = tools::TOOLS.iter().filter(there).collect();
        let what = q.arguments["what"].as_str().unwrap_or_default();
        return told(found(&all, what), false);
    }
    if q.name == USE {
        // From here on it is as if that tool was called itself, with its own question.
        let name = q.arguments["name"].as_str().unwrap_or_default().to_owned();
        let args = q
            .arguments
            .as_object_mut()
            .and_then(|a| a.remove("arguments"));
        let mut args = args.unwrap_or(Value::Null);
        // Some give it as a text.
        if let Some(v) = args.as_str().and_then(|t| serde_json::from_str(t).ok()) {
            args = v;
        }
        (q.name, q.arguments) = (name, args);
    }
    let (name, began) = (q.name.clone(), Instant::now());
    let mut note = Note::default();
    let lent = Lent {
        inner,
        ctx,
        store,
        asks,
        who: &who,
    };
    let r = lent.go(q, &mut note).await;
    let agent = Attribution::new(&who.agent, who.chat.as_deref());
    let data = json!({
        "chat": who.chat, "tool": name, "about": note.says, "at": note.at, "allowed_by": note.by,
        "failed": r.is_err(), "ms": millis(began.elapsed()),
    });
    let frame = Frame {
        attribution: Some(agent),
        depth: 0,
    };
    if let Err(e) = calls::scope(frame, ctx.record("ai.tool.called", None, data)).await {
        tracing::warn!(error = %e, "could not record a tool");
    }
    match r {
        Ok(t) => told(t, false),
        Err(e) => told(e, true),
    }
}

/// Our server for a session, as ACP hands it over.
pub(crate) fn handed(bridge: &[String], chat: &str) -> Value {
    let Some((program, args)) = bridge.split_first() else {
        return json!([]);
    };
    let mut args = args.to_vec();
    args.extend(["mcp", "--session", chat].map(str::to_owned));
    json!([{ "name": SERVER, "command": program, "args": args, "env": [] }])
}

/// Servers of others for a session (ADR-0104): each under its own name, all
/// through our program, so that every agent can use every kind of them.
pub(crate) fn others(
    bridge: &[String],
    chat: &str,
    agent: &str,
    names: &[String],
    short: bool,
) -> Vec<Value> {
    let Some((program, first)) = bridge.split_first() else {
        return Vec::new();
    };
    names
        .iter()
        .map(|n| {
            let mut args = first.to_vec();
            args.extend(
                ["mcp", "--session", chat, "--agent", agent, "--server", n].map(str::to_owned),
            );
            if short {
                args.push("--short".to_owned());
            }
            json!({ "name": n, "command": program, "args": args, "env": [] })
        })
        .collect()
}

/// Whether tools are told in short, the whole of one when it is wanted.
pub(crate) fn in_short(ctx: &ModuleContext) -> bool {
    on(ctx, ON_DEMAND, true)
}

/// Which of them a session gets.
pub(crate) async fn wanted(ctx: &ModuleContext, agent: &str, roots: &[PathBuf]) -> Vec<String> {
    let kind = crate::providers::kind_of(ctx, agent);
    let ask = json!({ "agent": agent, "kind": kind, "roots": roots });
    match ctx.invoke("mcp.handed", ask).await {
        Ok(v) => {
            let mut all: Vec<String> =
                serde_json::from_value(v["servers"].clone()).unwrap_or_default();
            if let Some(of) = v["of"].as_object().filter(|o| !o.is_empty()) {
                let live = crate::plugins::live(ctx);
                all.retain(|s| {
                    of.get(s).and_then(Value::as_str).is_none_or(|p| {
                        live.iter()
                            .any(|l| l.name == p && l.whom.reaches(agent, kind, roots))
                    })
                });
            }
            all
        }
        Err(e) => {
            tracing::debug!(error = %e, "no MCP servers of others for this session");
            Vec::new()
        }
    }
}

/// Tells that a session, or an agent, uses them no more: some agents end our
/// program without a word.
pub(crate) async fn left(ctx: &ModuleContext, who: Value) {
    if let Err(e) = ctx.invoke("mcp.left", who).await {
        tracing::debug!(error = %e, "nobody keeps MCP servers");
    }
}

/// The program that speaks MCP for us, and how it finds this daemon.
pub(crate) fn bridge(ctx: &ModuleContext) -> Vec<String> {
    let Ok(me) = std::env::current_exe() else {
        return Vec::new();
    };
    if me.file_stem().is_none_or(|n| n != "daemon") {
        return Vec::new();
    }
    let mut out = vec![me.to_string_lossy().into_owned()];
    // Settings lie in the home of this daemon.
    if let Some(home) = ctx.data_dir("settings").as_deref().and_then(Path::parent) {
        out.extend(["--home".to_owned(), home.to_string_lossy().into_owned()]);
    }
    out
}

/// The tool of ours that an agent's own name for it means.
pub(crate) fn ours(name: &str) -> Option<&'static Tool> {
    let at = name.find(SERVER)?;
    // `mcp__workbench__runs`, `workbench-runs`, `workbench/runs`, `runs (workbench MCP Server)`.
    let rest = name[at + SERVER.len()..].trim_start_matches(['_', '-', '/', '.', ':', ' ']);
    let word = |s: &str| -> String {
        s.chars()
            .take_while(|c| c.is_ascii_lowercase() || *c == '_')
            .collect()
    };
    tools::find(&word(rest)).or_else(|| tools::find(&word(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_of_others_go_through_our_program() {
        let bridge = ["/opt/ide/daemon", "--home", "/h"].map(str::to_owned);
        let names = ["jira".to_owned()];
        assert_eq!(
            others(&bridge, "c1", "claude", &names, false),
            [json!({
                "name": "jira", "command": "/opt/ide/daemon", "env": [],
                "args": ["--home", "/h", "mcp", "--session", "c1", "--agent", "claude", "--server", "jira"],
            })]
        );
        assert!(others(&[], "c1", "claude", &names, false).is_empty());
    }

    #[test]
    fn a_setting_lets_no_more_than_it_says() {
        use Need::{Act, Always, Free, Look};
        let of = |m: Mode| [Free, Look, Act, Always].map(|n| m.lets(n));
        assert_eq!(of(Mode::Off), [false; 4]);
        assert_eq!(of(Mode::Ask), [true, false, false, false]);
        assert_eq!(of(Mode::Look), [true, true, false, false]);
        assert_eq!(of(Mode::Allow), [true, true, true, false]);
    }

    #[test]
    fn hosts_and_names() {
        assert_eq!(
            host("https://me:x@shop.example:8443/a?b"),
            "shop.example:8443"
        );
        assert_eq!(host("localhost:80"), "localhost:80");
        for n in [
            "mcp__workbench__kafka_send",
            "workbench-kafka_send",
            "kafka_send (workbench MCP Server)",
        ] {
            assert_eq!(ours(n).unwrap().name, "kafka_send");
        }
        assert!(ours("mcp__other__kafka_send").is_none());
        assert!(ours("open the workbench").is_none());
    }
}
