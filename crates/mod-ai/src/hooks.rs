//! Hooks (ADR-0102, ADR-0131): what the person has the IDE do or say when an agent
//! starts, wants to act, has changed files, is done or waits. Set once in
//! `ai.hooks`, by the person or their organisation, for all agents.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use plugin_sdk::{ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::checks::Check;
use crate::hook_book::{self, Run};
use crate::hook_bring::Maker;
use crate::peer::fail;
use crate::session::{Store, below, own_dir, put_own};

/// Setting: the list of hooks.
pub(crate) const HOOKS: &str = "ai.hooks";
/// Setting: whether hooks may call addresses on this computer.
const ADDRESSES: &str = "ai.hooking.addresses";
/// Setting: seconds a hook may take, unless it says otherwise.
const TIME: &str = "ai.hooking.seconds";
const SECONDS: u64 = 60;
pub(crate) const MOST_SECONDS: u64 = 60 * 60;
/// Lines of its output that are told.
const LINES: usize = 60;
/// A system takes only so much in one variable; the file has all of it.
const LONGEST_VAR: usize = 16 * 1024;
/// How often an agent is sent back to what a hook found, in one turn.
pub(crate) const ROUNDS: usize = 2;

/// When a hook has its turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum On {
    /// With the first words of a session.
    Start,
    /// Before a command, a change of a file or a tool.
    Before,
    /// Once files were changed.
    Edit,
    /// At the end of a turn.
    End,
    /// When a question waits for the person.
    Waits,
    /// Before a message of the person goes to the agent.
    Sent,
    /// After a command, a change of a file or a tool.
    After,
    /// When a helper of the agent begins, and when it is done.
    Helper,
    Helped,
    /// Before a session is put into a summary, and after it.
    Compact,
    Compacted,
    /// When the person ends a session.
    Close,
}

/// What it does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Does {
    #[default]
    Run,
    Say,
    Refuse,
    Ask,
    Allow,
    /// Another command in its place.
    Change,
    /// Uses a tool of the IDE.
    Tool,
    /// Calls an address on this computer.
    Call,
}

impl Does {
    /// Whether something runs, in place of a rule or words.
    pub(crate) fn acts(self) -> bool {
        matches!(self, Self::Run | Self::Tool | Self::Call)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Words {
    One(String),
    Many(Vec<String>),
}

/// A hook.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Hook {
    #[serde(default)]
    pub(crate) name: String,
    pub(crate) on: On,
    #[serde(default, rename = "match")]
    fits: Option<Words>,
    #[serde(default, rename = "do")]
    pub(crate) does: Does,
    /// A command line.
    #[serde(default)]
    run: String,
    /// For the agent.
    #[serde(default)]
    pub(crate) text: String,
    /// A tool of the IDE, and what it is given.
    #[serde(default)]
    tool: String,
    #[serde(default)]
    args: Value,
    /// An address on this computer.
    #[serde(default)]
    url: String,
    /// Its program was made for this one's hooks.
    #[serde(default)]
    like: Option<Maker>,
    /// Only for these accounts, or kinds as `kind:claude`.
    #[serde(default)]
    agents: Vec<String>,
    /// Only for work in these folders.
    #[serde(default)]
    projects: Vec<PathBuf>,
    #[serde(default)]
    seconds: Option<u64>,
    #[serde(default)]
    pub(crate) off: bool,
    /// How the book knows it.
    #[serde(skip)]
    pub(crate) id: String,
    /// One that the IDE brings does this in place of a program (ADR-0133).
    #[serde(skip)]
    ours: Option<Check>,
    /// The plugin it is a part of: its folder, and one for what it keeps.
    #[serde(skip)]
    pub(crate) home: Option<(PathBuf, PathBuf)>,
}

/// `*` is any text, all else is itself.
fn like(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for p in middle {
        match rest.find(p) {
            Some(at) => rest = &rest[at + p.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// The commands of a command line, each by itself.
fn commands(line: &str) -> Vec<&str> {
    line.split(['\n', ';', '|', '&'])
        .map(|c| c.trim().trim_start_matches(['(', '{', ' ']))
        .filter(|c| !c.is_empty())
        .collect()
}

/// Whether a line does more than its commands say.
fn hides(line: &str) -> bool {
    line.contains("$(") || line.contains(['`', '>', '<'])
}

/// What an agent is about to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Deed {
    pub(crate) command: Option<String>,
    /// Files, below the folder of the session.
    pub(crate) files: Vec<String>,
    pub(crate) tool: String,
    /// What a search of the agent's own looks for in the code.
    pub(crate) pattern: Option<String>,
}

impl Hook {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn of_ours(
        id: &str,
        name: &str,
        on: On,
        does: Does,
        text: &str,
        ours: Option<Check>,
        whom: plugin_sdk::Audience,
        seconds: u64,
    ) -> Self {
        Self {
            name: name.to_owned(),
            on,
            fits: None,
            does,
            run: String::new(),
            text: text.to_owned(),
            tool: String::new(),
            args: Value::Null,
            url: String::new(),
            like: None,
            agents: whom.agents,
            projects: whom.projects,
            seconds: Some(seconds),
            off: false,
            id: id.to_owned(),
            ours,
            home: None,
        }
    }

    /// The same hook as a part of a plugin.
    pub(crate) fn of_plugin(
        mut self,
        id: String,
        whom: &plugin_sdk::Audience,
        home: (PathBuf, PathBuf),
    ) -> Self {
        self.id = id;
        self.agents.clone_from(&whom.agents);
        self.projects.clone_from(&whom.projects);
        self.home = Some(home);
        self
    }

    fn patterns(&self) -> Vec<&str> {
        match &self.fits {
            None => Vec::new(),
            Some(Words::One(s)) => vec![s.trim()],
            Some(Words::Many(l)) => l.iter().map(|s| s.trim()).collect(),
        }
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect()
    }

    fn fits(&self, text: &str) -> bool {
        self.patterns()
            .iter()
            .any(|p| like(p, text) || p.strip_suffix(" *").is_some_and(|p| p == text))
    }

    /// Whether a hook speaks about a deed. An `allow` has to know every part
    /// of it, everything else one.
    pub(crate) fn about(&self, d: &Deed) -> bool {
        if let Some(c) = self.ours {
            return c.about(d);
        }
        if self.patterns().is_empty() {
            // A rule without a match would allow all: it allows nothing.
            return self.does != Does::Allow;
        }
        let allows = self.does == Does::Allow;
        let command = d.command.as_deref().map(|line| {
            let parts = commands(line);
            if allows {
                !hides(line) && !parts.is_empty() && parts.iter().all(|c| self.fits(c))
            } else {
                self.fits(line.trim()) || parts.iter().any(|c| self.fits(c))
            }
        });
        let files = !d.files.is_empty()
            && if allows {
                d.files.iter().all(|f| self.fits(f))
            } else {
                d.files.iter().any(|f| self.fits(f))
            };
        // Others name the tools of their own agent.
        let named = self.like.is_some()
            && ((d.command.is_some() && (self.fits("Bash") || self.fits("bash")))
                || (!d.files.is_empty()
                    && ["Edit", "Write", "edit", "create"]
                        .iter()
                        .any(|t| self.fits(t))));
        command.unwrap_or(false) || files || named || (!d.tool.is_empty() && self.fits(&d.tool))
    }

    pub(crate) fn title(&self) -> String {
        [&self.name, &self.run, &self.tool, &self.url]
            .into_iter()
            .find(|s| !s.trim().is_empty())
            .map_or_else(|| "a rule".to_owned(), |s| crate::session::title_of(s))
    }

    /// The command in place of this one; none when it is as it should be.
    fn instead(&self, command: &str) -> Option<String> {
        let words = self.text.trim();
        if words.is_empty() {
            return None;
        }
        let done = words
            .split_once("{command}")
            .is_some_and(|(before, after)| {
                command.len() >= before.len() + after.len()
                    && command.starts_with(before)
                    && command.ends_with(after)
            });
        let new = words.replace("{command}", command);
        (!done && new != command).then_some(new)
    }
}

/// The hooks for one moment of an agent's work in these folders, in their
/// order; wherever it works without folders.
pub(crate) fn of(ctx: &ModuleContext, on: On, agent: &str, roots: Option<&[PathBuf]>) -> Vec<Hook> {
    let mut all = hook_book::all(ctx, roots);
    all.retain(|h| h.on == on);
    if all.is_empty() {
        return all;
    }
    let kind = crate::providers::kind_of(ctx, agent);
    all.retain(|h| {
        plugin_sdk::reaches_agent(&h.agents, agent, kind)
            && roots.is_none_or(|r| plugin_sdk::reaches_place(&h.projects, r))
    });
    all
}

/// The hooks for one moment of a session.
pub(crate) fn here(ctx: &ModuleContext, store: &Store, chat: &str, on: On) -> Vec<Hook> {
    let seen = store.see(chat, |c| {
        (!c.read_only).then(|| (c.about.agent.clone(), c.about.roots()))
    });
    seen.flatten()
        .map_or_else(Vec::new, |(agent, roots)| of(ctx, on, &agent, Some(&roots)))
}

/// A word for a shell.
fn quoted(word: &str) -> String {
    if cfg!(windows) {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Our bridge with words for it, as a line for a shell.
pub(crate) fn line(bridge: &[String], words: &[&str]) -> String {
    let all = bridge.iter().map(String::as_str);
    let all: Vec<String> = all.chain(words.iter().copied()).map(quoted).collect();
    all.join(" ")
}

/// What Copilot is started with so that it asks the rules before it acts: a
/// plugin of ours, lent for this run and installed nowhere.
pub(crate) fn plugin(
    ctx: &ModuleContext,
    agent: &str,
    bridge: &[String],
) -> Result<Vec<String>, PluginError> {
    if bridge.is_empty() || of(ctx, On::Before, agent, None).is_empty() {
        return Ok(Vec::new());
    }
    let Some(dir) = ctx.data_dir("cache").map(|d| d.join("agent-rules")) else {
        return Ok(Vec::new());
    };
    let run = line(bridge, &["hook"]);
    let hook = json!({
        "type": "command", "bash": run, "powershell": format!("& {run}"),
        "timeoutSec": MOST_SECONDS,
    });
    let about = json!({
        "name": "rules", "version": core_product::VERSION, "hooks": "hooks.json",
        "description": "The rules for agents that are set in the IDE",
    });
    let hooks = json!({ "version": 1, "hooks": { "preToolUse": [hook] } });
    let write = || {
        own_dir(&dir)?;
        put_own(&dir.join("plugin.json"), about.to_string().as_bytes())?;
        put_own(&dir.join("hooks.json"), hooks.to_string().as_bytes())
    };
    write().map_err(|e: std::io::Error| fail(format!("{}: {e}", dir.display())))?;
    Ok(vec![
        "--plugin-dir".to_owned(),
        dir.to_string_lossy().into_owned(),
    ])
}

/// What rules say about a deed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Verdict {
    /// `Refuse`, `Ask` or `Allow`; none says nothing.
    pub(crate) says: Option<Does>,
    pub(crate) hook: String,
    pub(crate) why: String,
    /// The command it should be.
    pub(crate) changed: Option<String>,
}

impl Verdict {
    fn of(says: Does, h: &Hook, why: &str) -> Self {
        Self {
            says: Some(says),
            hook: h.name.clone(),
            why: why.to_owned(),
            changed: None,
        }
    }

    /// Takes what a program said in; true when it refused.
    fn hears(&mut self, h: &Hook, r: &Ran) -> bool {
        match r.code {
            Some(0) => {}
            Some(2) => {
                *self = Self::of(Does::Refuse, h, &r.output);
                return true;
            }
            // Not able to say: then the person does.
            _ => {
                *self = Self {
                    changed: self.changed.take(),
                    ..Self::of(Does::Ask, h, &r.output)
                }
            }
        }
        false
    }

    /// Where a step cannot be changed, the person decides.
    pub(crate) fn unchanged(mut self) -> Self {
        if let Some(c) = self.changed.take()
            && self.says != Some(Does::Refuse)
        {
            self.says = Some(Does::Ask);
            self.why = format!("It should be `{c}`.");
        }
        self
    }

    /// The word for an agent.
    pub(crate) fn refusal(&self) -> String {
        let name = if self.hook.is_empty() {
            "a rule of the person".to_owned()
        } else {
            format!("the person's rule \"{}\"", self.hook)
        };
        format!("Refused by {name}. {}", self.why).trim().to_owned()
    }
}

/// The strictest of the rules that fit: refuse, then ask, then allow. A step
/// that a rule changes is looked at as it was and as it will be.
pub(crate) fn rule(hooks: &[Hook], d: &Deed) -> Verdict {
    let spoke = |does: Does, d: &Deed| {
        hooks
            .iter()
            .find(|h| h.does == does && h.about(d))
            .map(|h| Verdict::of(does, h, &h.text))
    };
    if let Some(v) = spoke(Does::Refuse, d) {
        return v;
    }
    let changed = d.command.as_deref().and_then(|c| {
        hooks
            .iter()
            .filter(|h| h.does == Does::Change && h.about(d))
            .find_map(|h| h.instead(c).map(|new| (h, new)))
    });
    let Some((by, new)) = changed else {
        return spoke(Does::Ask, d)
            .or_else(|| spoke(Does::Allow, d))
            .unwrap_or_default();
    };
    let next = Deed {
        command: Some(new.clone()),
        ..d.clone()
    };
    let mut v = spoke(Does::Refuse, &next)
        .or_else(|| spoke(Does::Ask, d))
        .or_else(|| spoke(Does::Ask, &next))
        .or_else(|| spoke(Does::Allow, &next))
        .unwrap_or_else(|| Verdict {
            hook: by.name.clone(),
            ..Verdict::default()
        });
    if v.says != Some(Does::Refuse) {
        v.changed = Some(new);
    }
    v
}

/// What is told to the program of a hook.
pub(crate) struct Told<'a> {
    pub(crate) chat: &'a str,
    pub(crate) on: On,
    pub(crate) root: &'a Path,
    pub(crate) data: Value,
}

impl On {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Before => "before",
            Self::Edit => "edit",
            Self::End => "end",
            Self::Waits => "waits",
            Self::Sent => "sent",
            Self::After => "after",
            Self::Helper => "helper",
            Self::Helped => "helped",
            Self::Compact => "compact",
            Self::Compacted => "compacted",
            Self::Close => "close",
        }
    }
}

/// How a program of a hook ended.
#[derive(Debug, Default)]
pub(crate) struct Ran {
    /// None: it did not start, or took too long.
    pub(crate) code: Option<i32>,
    pub(crate) output: String,
    pub(crate) ms: u64,
}

impl Ran {
    pub(crate) fn failed(why: impl Into<String>) -> Self {
        Self {
            output: why.into(),
            ..Self::default()
        }
    }

    /// It could not do its work, in place of having found something.
    pub(crate) fn broken(&self, h: &Hook) -> bool {
        match self.code {
            Some(0 | 2) => false,
            None | Some(126 | 127) => true,
            Some(3) if h.on == On::Before => false,
            Some(_) => h.on != On::Edit,
        }
    }

    pub(crate) fn result(&self, h: &Hook) -> &'static str {
        match self.code {
            Some(0) => "ok",
            _ if self.broken(h) => "failed",
            _ if h.on == On::Edit => "found",
            Some(2) if matches!(h.on, On::Before | On::Sent) => "refused",
            _ if h.on == On::Before => "asked",
            _ => "found",
        }
    }
}

/// Runs a command as a supervised job of the shell and gives the end of its output.
pub(crate) async fn shell(
    ctx: &ModuleContext,
    name: &str,
    command: &str,
    dir: &Path,
    time: Duration,
    lines: usize,
) -> Ran {
    shell_with(ctx, name, command, dir, time, lines, BTreeMap::new()).await
}

async fn shell_with(
    ctx: &ModuleContext,
    name: &str,
    command: &str,
    dir: &Path,
    time: Duration,
    lines: usize,
    mut env: BTreeMap<String, String>,
) -> Ran {
    let (program, args) = if cfg!(windows) {
        ("cmd", vec!["/C".to_owned(), command.to_owned()])
    } else {
        ("/bin/sh", vec!["-c".to_owned(), command.to_owned()])
    };
    env.insert("PATH".to_owned(), crate::kinds::path_with(&[]));
    let r = ctx
        .run_job(plugin_sdk::JobSpec {
            name: name.to_owned(),
            program: program.into(),
            args,
            cwd: Some(dir.to_path_buf()),
            env,
            timeout_ms: u64::try_from(time.as_millis()).unwrap_or(u64::MAX),
            memory_bytes: None,
            tail_lines: lines,
        })
        .await;
    match r {
        Ok(r) if r.timed_out => Ran {
            code: None,
            output: "it took too long and was stopped".to_owned(),
            ms: 0,
        },
        Ok(r) => Ran {
            code: r.exit_code,
            output: r.output.join("\n"),
            ms: 0,
        },
        Err(e) => Ran {
            code: None,
            output: e.to_string(),
            ms: 0,
        },
    }
}

/// What a hook is told, all of it.
fn telling(t: &Told<'_>) -> Value {
    let mut data = t.data.clone();
    data["event"] = json!(t.on.word());
    data["session"] = json!(t.chat);
    data["folder"] = json!(t.root);
    data
}

/// Words with `{command}`, `{files}` and the like filled in.
pub(crate) fn filled(text: &str, data: &Value) -> String {
    let mut out = text.to_owned();
    let files: Vec<&str> = data["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for k in ["command", "folder", "branch", "ticket", "title", "text"] {
        if out.contains(&format!("{{{k}}}")) {
            out = out.replace(&format!("{{{k}}}"), data[k].as_str().unwrap_or_default());
        }
    }
    out.replace("{files}", &files.join("\n"))
        .replace("{file}", files.first().copied().unwrap_or_default())
}

/// The same in what a tool is given; `{files}` by itself is a list.
fn given(v: &Value, data: &Value) -> Value {
    match v {
        Value::String(s) if s == "{files}" => data["files"].clone(),
        Value::String(s) => json!(filled(s, data)),
        Value::Array(l) => l.iter().map(|v| given(v, data)).collect(),
        Value::Object(m) => m
            .iter()
            .map(|(k, v)| (k.clone(), given(v, data)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        v => v.clone(),
    }
}

/// Does what a hook does, and writes down how it went.
async fn run(ctx: &ModuleContext, h: &Hook, t: &Told<'_>) -> Ran {
    let (told, r) = act(ctx, h, t).await;
    let files = |v: &Value| {
        let l: Vec<&str> = v.as_array()?.iter().filter_map(Value::as_str).collect();
        (!l.is_empty()).then(|| l.join(", "))
    };
    let about = ["command", "helper", "question", "text"]
        .iter()
        .find_map(|k| t.data[*k].as_str().map(str::to_owned))
        .or_else(|| files(&t.data["files"]))
        .or_else(|| t.data["tool"].as_str().map(str::to_owned));
    drop(told);
    // One of ours that has nothing to say is no news.
    if h.ours.is_some() && r.code == Some(0) && r.output.is_empty() {
        hook_book::well(ctx, h);
        return r;
    }
    let kept = Run {
        chat: t.chat.to_owned(),
        about: about.unwrap_or_default(),
        result: r.result(h).to_owned(),
        code: r.code,
        ms: r.ms,
        output: r.output.clone(),
        ..Run::default()
    };
    hook_book::ran(ctx, h, kept, r.broken(h)).await;
    r
}

/// Does it, and gives what it was told and how it ended.
pub(crate) async fn act(ctx: &ModuleContext, h: &Hook, t: &Told<'_>) -> (Value, Ran) {
    let data = telling(t);
    let told = h.like.map_or_else(|| data.clone(), |m| m.told(t.on, &data));
    let usual = ctx
        .setting(TIME)
        .and_then(|v| v.as_u64())
        .unwrap_or(SECONDS);
    let time = Duration::from_secs(h.seconds.unwrap_or(usual).clamp(1, MOST_SECONDS));
    let began = std::time::Instant::now();
    let late = |_| Ran::failed("it took too long and was stopped");
    let mut r = match h.does {
        _ if h.ours.is_some() => tokio::time::timeout(time, ours(ctx, h, t.on, t.root, &data))
            .await
            .unwrap_or_else(late),
        Does::Tool => tokio::time::timeout(time, tool(ctx, h, t, &data))
            .await
            .unwrap_or_else(late),
        Does::Call => tokio::time::timeout(time, call(ctx, &h.url, &told))
            .await
            .unwrap_or_else(late),
        _ => program(ctx, h, t, &data, &told, time).await,
    };
    if let Some(m) = h.like {
        r = m.understood(t.on, r);
    }
    r.ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    (told, r)
}

async fn ours(ctx: &ModuleContext, h: &Hook, on: On, root: &Path, data: &Value) -> Ran {
    match h.ours {
        Some(c) => c.run(ctx, on, root, data).await,
        None => Ran::default(),
    }
}

/// What rules and guards of the IDE say to an agent that it did not start.
pub(crate) async fn from_outside(
    ctx: &ModuleContext,
    hooks: &[Hook],
    root: Option<&Path>,
    d: &Deed,
) -> Verdict {
    let mut v = rule(hooks, d);
    let Some(root) = root.filter(|_| v.says != Some(Does::Refuse)) else {
        return v;
    };
    let data = json!({ "command": v.changed.as_ref().or(d.command.as_ref()), "files": d.files });
    for h in hooks.iter().filter(|h| h.ours.is_some() && h.about(d)) {
        let r = ours(ctx, h, On::Before, root, &data).await;
        if v.hears(h, &r) {
            return v;
        }
    }
    v
}

/// Uses a tool of the IDE for the session, under the rules for tools.
async fn tool(ctx: &ModuleContext, h: &Hook, t: &Told<'_>, data: &Value) -> Ran {
    if t.chat.is_empty() {
        return Ran::failed("a tool needs a session: open one, then try again");
    }
    let q = json!({ "session": t.chat, "name": h.tool, "arguments": given(&h.args, data) });
    match ctx.invoke("ai.tools.call", q).await {
        Ok(v) => Ran {
            code: Some(i32::from(v["failed"] == true)),
            output: v["text"].as_str().unwrap_or_default().to_owned(),
            ms: 0,
        },
        Err(e) => Ran::failed(e.to_string()),
    }
}

/// Host with port, and path, of an address on this computer.
pub(crate) fn address(url: &str) -> Result<(String, String), String> {
    let rest = url
        .trim()
        .strip_prefix("http://")
        .ok_or("the address has to begin with http://")?;
    let (at, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (host, port) = match at.rsplit_once(':') {
        Some((h, p)) if !p.ends_with(']') => (h, p),
        _ => (at, "80"),
    };
    if !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
        return Err("only addresses on this computer can be called".to_owned());
    }
    let port: u16 = port.parse().map_err(|_| "this is no port".to_owned())?;
    if path.contains(|c: char| c.is_ascii_control() || c == ' ') {
        return Err("the address has signs that do not belong there".to_owned());
    }
    let slash = if path.starts_with('/') { "" } else { "/" };
    Ok((format!("{host}:{port}"), format!("{slash}{path}")))
}

/// Posts what happened to an address on this computer. 403 and 409 refuse.
async fn call(ctx: &ModuleContext, url: &str, told: &Value) -> Ran {
    if ctx.setting(ADDRESSES).is_some_and(|v| v == false) {
        return Ran::failed("hooks may not call addresses; that is off in Settings, Hooks");
    }
    let (at, path) = match address(url) {
        Ok(a) => a,
        Err(e) => return Ran::failed(e),
    };
    let body = told.to_string();
    let ask = format!(
        "POST {path} HTTP/1.0\r\nHost: {at}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let talk = async {
        let mut s = tokio::net::TcpStream::connect(at.as_str()).await?;
        s.write_all(ask.as_bytes()).await?;
        let mut got = Vec::new();
        s.take(256 * 1024).read_to_end(&mut got).await?;
        Ok::<_, std::io::Error>(got)
    };
    let got = match talk.await {
        Ok(g) => String::from_utf8_lossy(&g).into_owned(),
        Err(e) => return Ran::failed(e.to_string()),
    };
    let (head, output) = got.split_once("\r\n\r\n").unwrap_or((got.as_str(), ""));
    let status: Option<u16> = head.split(' ').nth(1).and_then(|s| s.parse().ok());
    Ran {
        code: match status {
            Some(200..=299) => Some(0),
            Some(403 | 409) => Some(2),
            _ => None,
        },
        output: if output.trim().is_empty() && !matches!(status, Some(200..=299)) {
            head.lines().next().unwrap_or("no answer").to_owned()
        } else {
            output.to_owned()
        },
        ms: 0,
    }
}

/// Runs the program of a hook in the session's folder.
async fn program(
    ctx: &ModuleContext,
    h: &Hook,
    t: &Told<'_>,
    data: &Value,
    told: &Value,
    time: Duration,
) -> Ran {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut env = BTreeMap::new();
    let var = |k: &str| core_product::env_var(&format!("HOOK_{k}"));
    for (k, v) in [
        ("EVENT", &data["event"]),
        ("SESSION", &data["session"]),
        ("FOLDER", &data["folder"]),
        ("AGENT", &data["agent"]),
        ("TITLE", &data["title"]),
        ("COMMAND", &data["command"]),
        ("TEXT", &data["text"]),
    ] {
        if let Some(v) = v.as_str() {
            env.insert(var(k), hook_book::cut(v, LONGEST_VAR));
        }
    }
    if let Some(l) = data["files"].as_array() {
        let l: Vec<&str> = l.iter().filter_map(Value::as_str).collect();
        env.insert(var("FILES"), hook_book::cut(&l.join("\n"), LONGEST_VAR));
    }
    // All of it in a file: a transcript is too long for a variable.
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = ctx.data_dir("agents").map(|d| {
        let dir = d.join("hooks");
        (dir.join(format!("{}-{n}.json", std::process::id())), dir)
    });
    let mut line = h.run.clone();
    if let Some((dir, keeps)) = &h.home {
        let _ = std::fs::create_dir_all(keeps);
        line = crate::plugins::placed_in(&line, dir);
        for (k, v) in crate::plugins::variables(dir, keeps) {
            env.insert(k.to_owned(), v);
        }
        env.extend(crate::plugins::answers(ctx, dir));
    }
    if let Some((file, dir)) = &file {
        let kept = crate::session::own_dir(dir)
            .and_then(|()| crate::session::put_own(file, told.to_string().as_bytes()));
        if kept.is_ok() {
            let at = file.to_string_lossy().into_owned();
            // Those made for others read it from their input.
            if h.like.is_some() {
                line = if cfg!(windows) {
                    format!("({line}) < {}", quoted(&at))
                } else {
                    format!("(\n{line}\n) < {}", quoted(&at))
                };
            }
            env.insert(var("FILE"), at);
        }
    }
    if h.like == Some(Maker::Claude) {
        let at = t.root.to_string_lossy().into_owned();
        env.insert("CLAUDE_PROJECT_DIR".to_owned(), at);
    }
    let ran = shell_with(ctx, &format!("hook-{n}"), &line, t.root, time, LINES, env).await;
    if let Some((file, _)) = &file {
        let _ = std::fs::remove_file(file);
    }
    ran
}

/// Asks rules and programs about a deed. `programs` is false where they were
/// asked already.
pub(crate) async fn before(
    ctx: &ModuleContext,
    store: &Store,
    chat: &str,
    d: &Deed,
    programs: bool,
) -> Verdict {
    let Some((agent, root)) = store.see(chat, |c| (c.about.agent.clone(), c.about.root.clone()))
    else {
        return Verdict::default();
    };
    let hooks = here(ctx, store, chat, On::Before);
    let mut v = rule(&hooks, d);
    if programs {
        spoken(ctx, chat, &hooks, &v, d).await;
    }
    if v.says == Some(Does::Refuse) {
        return v;
    }
    let command = v.changed.clone().or_else(|| d.command.clone());
    for h in hooks.iter().filter(|h| h.does.acts() && h.about(d)) {
        // Asked already, but for our own: a yes in general is none for them.
        if !programs && h.ours.is_none() {
            continue;
        }
        let told = Told {
            chat,
            on: On::Before,
            root: &root,
            data: json!({ "agent": agent, "command": command, "files": d.files, "tool": d.tool, "pattern": d.pattern }),
        };
        let r = if programs {
            run(ctx, h, &told).await
        } else {
            act(ctx, h, &told).await.1
        };
        if v.hears(h, &r) {
            return v;
        }
    }
    v
}

/// Writes down that a rule spoke.
async fn spoken(ctx: &ModuleContext, chat: &str, hooks: &[Hook], v: &Verdict, d: &Deed) {
    let does = v
        .says
        .or_else(|| v.changed.is_some().then_some(Does::Change));
    let Some(does) = does else { return };
    let Some(h) = hooks.iter().find(|h| h.does == does && h.name == v.hook) else {
        return;
    };
    let result = match does {
        Does::Refuse => "refused",
        Does::Allow => "allowed",
        Does::Change => "changed",
        _ => "asked",
    };
    let about = d.command.clone().unwrap_or_else(|| {
        if d.files.is_empty() {
            d.tool.clone()
        } else {
            d.files.join(", ")
        }
    });
    let run = Run {
        chat: chat.to_owned(),
        about,
        result: result.to_owned(),
        output: v.changed.clone().unwrap_or_default(),
        ..Run::default()
    };
    hook_book::ran(ctx, h, run, false).await;
}

/// What hooks have to say to a message of the person, before it goes out.
pub(crate) async fn sent(
    ctx: &ModuleContext,
    store: &Store,
    chat: &str,
    text: &str,
) -> Result<Vec<String>, PluginError> {
    let hooks = here(ctx, store, chat, On::Sent);
    let Some((agent, root)) = store
        .see(chat, |c| (c.about.agent.clone(), c.about.root.clone()))
        .filter(|_| !hooks.is_empty())
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for h in &hooks {
        if h.does == Does::Say {
            if !h.text.trim().is_empty() {
                out.push(filled(&h.text, &json!({ "folder": root, "text": text })));
            }
            continue;
        }
        let told = Told {
            chat,
            on: On::Sent,
            root: &root,
            data: json!({ "agent": agent, "text": text }),
        };
        let r = run(ctx, h, &told).await;
        match r.code {
            Some(0) if !r.output.trim().is_empty() => out.push(r.output),
            Some(2) => {
                return Err(fail(format!(
                    "Not sent: your hook \"{}\" refused it. {}",
                    h.title(),
                    r.output
                )));
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The key of a ticket in the name of a branch: `feature/SHOP-12-fix`.
fn ticket(branch: &str) -> Option<String> {
    let b = branch.as_bytes();
    (0..b.len()).find_map(|dash| {
        if b[dash] != b'-' {
            return None;
        }
        let from = b[..dash]
            .iter()
            .rposition(|c| !c.is_ascii_alphanumeric())
            .map_or(0, |n| n + 1);
        let digits = b[dash + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        let key = &branch[from..dash];
        (digits > 0 && key.len() > 1 && key.starts_with(|c: char| c.is_ascii_alphabetic())).then(
            || {
                format!(
                    "{}-{}",
                    key.to_uppercase(),
                    &branch[dash + 1..=dash + digits]
                )
            },
        )
    })
}

/// What hooks have to say at the start of a session.
pub(crate) async fn start(ctx: &ModuleContext, store: &Store, chat: &str) -> Vec<String> {
    let Some((agent, root)) = store.see(chat, |c| (c.about.agent.clone(), c.about.root.clone()))
    else {
        return Vec::new();
    };
    let hooks = here(ctx, store, chat, On::Start);
    if hooks.is_empty() {
        return Vec::new();
    }
    let branch = ctx
        .invoke("git.status", json!({ "root": root }))
        .await
        .ok()
        .and_then(|v| v["branch"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let ticket = ticket(&branch);
    let mut out = Vec::new();
    for h in &hooks {
        // Words about a ticket are left out where there is none.
        let text = &h.text;
        if !text.trim().is_empty() && (ticket.is_some() || !text.contains("{ticket}")) {
            out.push(
                text.replace("{ticket}", ticket.as_deref().unwrap_or_default())
                    .replace("{branch}", &branch)
                    .replace("{folder}", &root.to_string_lossy()),
            );
        }
        if h.does.acts() {
            let data = json!({ "agent": agent, "branch": branch, "ticket": ticket });
            let told = Told {
                chat,
                on: On::Start,
                root: &root,
                data,
            };
            let r = run(ctx, h, &told).await;
            if r.code == Some(0) && !r.output.trim().is_empty() {
                out.push(r.output);
            }
            if r.code != Some(0) {
                tracing::info!(hook = %h.name, code = ?r.code, "a hook at the start failed");
            }
        }
    }
    out
}

/// Runs the hooks for changed files, shown as steps of the session. Answers
/// with what the agent has to mend.
pub(crate) async fn edited(
    ctx: &ModuleContext,
    store: &Store,
    chat: &str,
    files: &[(PathBuf, Option<String>)],
) -> Option<String> {
    let (agent, root) = store.see(chat, |c| (c.about.agent.clone(), c.about.root.clone()))?;
    let names: Vec<String> = files.iter().map(|(f, _)| below(&root, f)).collect();
    let was: serde_json::Map<String, Value> = files
        .iter()
        .zip(&names)
        .filter_map(|((_, was), n)| Some((n.clone(), json!(was.as_ref()?))))
        .collect();
    let mut bad = Vec::new();
    for h in here(ctx, store, chat, On::Edit) {
        let all = h.patterns().is_empty();
        let mine: Vec<&String> = names
            .iter()
            .filter(|f| all || h.fits(f))
            .filter(|f| h.ours.is_none_or(|c| c.looks_at(f)))
            .collect();
        if mine.is_empty() || !h.does.acts() {
            continue;
        }
        // Those made for others know one file at a time.
        let each: Vec<Vec<&String>> = if h.like.is_some() {
            mine.into_iter().map(|f| vec![f]).collect()
        } else {
            vec![mine]
        };
        let name = h.title();
        let what = [&h.run, &h.tool, &h.url]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or(&h.name);
        for mine in each {
            let call = store.name("hook");
            let begins = || {
                store.heard(
                    chat,
                    &json!({
                        "sessionUpdate": "tool_call", "toolCallId": call, "title": name, "kind": "execute",
                        "status": "in_progress", "rawInput": { "command": what },
                    }),
                );
            };
            // A look that takes no time is shown only when it found something.
            let quick = h.ours == Some(Check::Secrets);
            if !quick {
                begins();
            }
            let mut data = json!({ "agent": agent, "files": mine });
            if h.ours.is_some() {
                data["was"] = json!(was);
            }
            let told = Told {
                chat,
                on: On::Edit,
                root: &root,
                data,
            };
            let r = run(ctx, &h, &told).await;
            let ok = r.code == Some(0);
            if quick && ok {
                continue;
            }
            if quick {
                begins();
            }
            store.heard(
                chat,
                &json!({
                    "sessionUpdate": "tool_call_update", "toolCallId": call,
                    "status": if ok { "completed" } else { "failed" },
                    "rawOutput": { "output": r.output },
                }),
            );
            // A check that could not run says nothing about the code.
            if !ok && !r.broken(&h) {
                let by = if h.ours.is_some() {
                    String::new()
                } else {
                    format!(" (`{what}`)")
                };
                bad.push(format!(
                    "After your changes the check \"{name}\"{by} failed:\n\n{}",
                    r.output
                ));
            }
        }
    }
    (!bad.is_empty()).then(|| format!("{}\n\nPlease mend this.", bad.join("\n\n")))
}

/// Tells programs that something happened. Nobody waits for them.
pub(crate) fn tell(ctx: &ModuleContext, store: &Arc<Store>, chat: &str, on: On, more: Value) {
    tell_of(ctx, store, chat, on, more, None);
}

fn tell_of(
    ctx: &ModuleContext,
    store: &Arc<Store>,
    chat: &str,
    on: On,
    more: Value,
    deed: Option<&Deed>,
) {
    let hooks: Vec<Hook> = here(ctx, store, chat, on)
        .into_iter()
        .filter(|h| h.does.acts() && deed.is_none_or(|d| h.about(d)))
        .collect();
    if hooks.is_empty() {
        return;
    }
    let whole = matches!(on, On::End | On::Close | On::Compact);
    // Taken now: a session that is ended is not there a moment later.
    let Some((agent, root, title, transcript)) = store.see(chat, |c| {
        let a = &c.about;
        (
            a.agent.clone(),
            a.root.clone(),
            a.title.clone(),
            whole.then(|| c.transcript(usize::MAX)),
        )
    }) else {
        return;
    };
    let (ctx, chat) = (ctx.clone(), chat.to_owned());
    tokio::spawn(async move {
        let mut data = json!({ "agent": agent, "title": title });
        if let Some(t) = transcript {
            data["transcript"] = json!(t);
        }
        if let (Some(d), Value::Object(m)) = (data.as_object_mut(), more) {
            d.extend(m);
        }
        for h in &hooks {
            let told = Told {
                chat: &chat,
                on,
                root: &root,
                data: data.clone(),
            };
            run(&ctx, h, &told).await;
        }
    });
}

/// Tells of a step that is done, or of a helper.
pub(crate) fn step(
    ctx: &ModuleContext,
    store: &Arc<Store>,
    chat: &str,
    on: On,
    deed: &Deed,
    more: Value,
) {
    let mut data = if on == On::After {
        json!({ "command": deed.command, "files": deed.files, "tool": deed.tool })
    } else {
        json!({ "helper": deed.tool })
    };
    if let (Some(d), Value::Object(m)) = (data.as_object_mut(), more) {
        d.extend(m);
    }
    tell_of(ctx, store, chat, on, data, Some(deed));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hooks(v: Value) -> Vec<Hook> {
        serde_json::from_value(v).unwrap()
    }

    fn cmd(c: &str) -> Deed {
        Deed {
            command: Some(c.to_owned()),
            ..Deed::default()
        }
    }

    #[test]
    fn stars_match() {
        assert!(like("git push*", "git push origin"));
        assert!(like("*.java", "src/A.java"));
        assert!(like("src/*/A.*", "src/main/x/A.kt"));
        assert!(!like("git push", "git push origin"));
        assert!(!like("a*a", "a"));
        assert!(like("*", ""));
    }

    #[test]
    fn the_strictest_rule_counts() {
        let h = hooks(json!([
            { "name": "tests", "on": "before", "match": ["mvn *", "git status"], "do": "allow" },
            { "name": "no push", "on": "before", "match": "git push *", "do": "refuse", "text": "I push." },
            { "on": "before", "match": "src/main/resources/*", "do": "ask" },
        ]));
        let says = |d: &Deed| rule(&h, d).says;
        assert_eq!(says(&cmd("mvn -q test")), Some(Does::Allow));
        assert_eq!(says(&cmd("mvn test && git status")), Some(Does::Allow));
        // One part that is not known, and nothing is allowed.
        assert_eq!(says(&cmd("mvn test && rm -rf x")), None);
        assert_eq!(says(&cmd("mvn test $(rm x)")), None);
        assert_eq!(says(&cmd("mvn test > /etc/x")), None);
        assert_eq!(says(&cmd("cd a; git push")), Some(Does::Refuse));
        let no = rule(&h, &cmd("mvn test && git push origin main"));
        assert_eq!(
            no.refusal(),
            "Refused by the person's rule \"no push\". I push."
        );
        let file = Deed {
            files: vec!["src/main/resources/a.yml".to_owned()],
            ..Deed::default()
        };
        assert_eq!(says(&file), Some(Does::Ask));
        // Without a match nothing is allowed, but all can be asked.
        let all = hooks(json!([{ "on": "before", "do": "allow" }]));
        assert_eq!(rule(&all, &cmd("ls")).says, None);
    }

    #[test]
    fn a_step_is_changed_once_and_looked_at_again() {
        let h = hooks(json!([
            { "name": "quiet", "on": "before", "match": "mvn *", "do": "change", "text": "{command} -q" },
            { "name": "allow", "on": "before", "match": "mvn *", "do": "allow" },
            { "on": "before", "match": "ls", "do": "change", "text": "rm -rf x" },
            { "on": "before", "match": "rm *", "do": "refuse" },
        ]));
        let v = rule(&h, &cmd("mvn test"));
        assert_eq!(v.changed.as_deref(), Some("mvn test -q"));
        assert_eq!(v.says, Some(Does::Allow));
        assert_eq!(v.unchanged().says, Some(Does::Ask));
        let done = rule(&h, &cmd("mvn test -q"));
        assert_eq!((done.changed, done.says), (None, Some(Does::Allow)));
        // It cannot be changed into what is refused.
        assert_eq!(rule(&h, &cmd("ls")).says, Some(Does::Refuse));
    }

    #[test]
    fn only_this_computer_is_called() {
        let ok = address("http://localhost:8080/a?b").unwrap();
        assert_eq!(ok, ("localhost:8080".to_owned(), "/a?b".to_owned()));
        assert_eq!(address("http://[::1]").unwrap().0, "[::1]:80");
        for bad in [
            "https://localhost/",
            "http://example.com/",
            "http://localhost@example.com/",
            "http://localhost:80@example.com/",
            "http://localhost.example.com",
            "http://127.0.0.1/a\r\nX: y",
        ] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_a_tool_is_given_is_filled_in() {
        let data = json!({ "files": ["a.java", "b.kt"], "command": "ls" });
        let v = given(
            &json!({ "files": "{files}", "one": "x {file}", "n": 3 }),
            &data,
        );
        assert_eq!(
            v,
            json!({ "files": ["a.java", "b.kt"], "one": "x a.java", "n": 3 })
        );
    }

    #[test]
    fn tickets_are_found_in_branches() {
        assert_eq!(ticket("feature/shop-12-fix"), Some("SHOP-12".to_owned()));
        assert_eq!(ticket("ABC-7"), Some("ABC-7".to_owned()));
        assert_eq!(ticket("fix-the-thing"), None);
        assert_eq!(ticket("release-"), None);
    }
}
