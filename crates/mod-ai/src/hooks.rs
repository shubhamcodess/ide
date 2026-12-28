//! Hooks (ADR-0102): what the person has the IDE do or say when an agent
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

use crate::peer::fail;
use crate::session::{Store, below, own_dir, put_own};

/// Setting: the list of hooks.
pub(crate) const HOOKS: &str = "ai.hooks";
/// Seconds a program may take, unless the hook says otherwise.
const SECONDS: u64 = 60;
pub(crate) const MOST_SECONDS: u64 = 60 * 60;
/// Lines of its output that are told.
const LINES: usize = 60;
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
    text: String,
    /// Only for these accounts, or kinds as `kind:claude`.
    #[serde(default)]
    agents: Vec<String>,
    #[serde(default)]
    seconds: Option<u64>,
    #[serde(default)]
    off: bool,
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
}

impl Hook {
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
    fn about(&self, d: &Deed) -> bool {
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
        command.unwrap_or(false) || files || (!d.tool.is_empty() && self.fits(&d.tool))
    }
}

/// The hooks for one moment of an agent's session, in their order.
pub(crate) fn of(ctx: &ModuleContext, on: On, agent: &str) -> Vec<Hook> {
    let Some(Value::Array(list)) = ctx.setting(HOOKS) else {
        return Vec::new();
    };
    if list.is_empty() {
        return Vec::new();
    }
    let kind = crate::providers::kind_of(ctx, agent);
    list.into_iter()
        .filter_map(|v| match serde_json::from_value::<Hook>(v) {
            Ok(h) => Some(h),
            Err(e) => {
                tracing::warn!(error = %e, "ignoring a hook that cannot be read");
                None
            }
        })
        .filter(|h| h.on == on && !h.off)
        .filter(|h| plugin_sdk::reaches_agent(&h.agents, agent, kind))
        .collect()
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
    if bridge.is_empty() || of(ctx, On::Before, agent).is_empty() {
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
}

impl Verdict {
    fn of(says: Does, h: &Hook, why: &str) -> Self {
        Self {
            says: Some(says),
            hook: h.name.clone(),
            why: why.to_owned(),
        }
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

/// The strictest of the rules that fit: refuse, then ask, then allow.
pub(crate) fn rule(hooks: &[Hook], d: &Deed) -> Verdict {
    for does in [Does::Refuse, Does::Ask, Does::Allow] {
        if let Some(h) = hooks.iter().find(|h| h.does == does && h.about(d)) {
            return Verdict::of(does, h, &h.text);
        }
    }
    Verdict::default()
}

/// What is told to the program of a hook.
pub(crate) struct Told<'a> {
    pub(crate) chat: &'a str,
    pub(crate) on: On,
    pub(crate) root: &'a Path,
    pub(crate) data: Value,
}

impl On {
    fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Before => "before",
            Self::Edit => "edit",
            Self::End => "end",
            Self::Waits => "waits",
        }
    }
}

/// How a program of a hook ended.
#[derive(Debug, Default)]
pub(crate) struct Ran {
    /// None: it did not start, or took too long.
    pub(crate) code: Option<i32>,
    pub(crate) output: String,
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
        },
        Ok(r) => Ran {
            code: r.exit_code,
            output: r.output.join("\n"),
        },
        Err(e) => Ran {
            code: None,
            output: e.to_string(),
        },
    }
}

/// Runs the program of a hook in the session's folder.
async fn run(ctx: &ModuleContext, h: &Hook, t: &Told<'_>) -> Ran {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut env = BTreeMap::new();
    let var = |k: &str| core_product::env_var(&format!("HOOK_{k}"));
    let mut data = t.data.clone();
    data["event"] = json!(t.on.word());
    data["session"] = json!(t.chat);
    data["folder"] = json!(t.root);
    for (k, v) in [
        ("EVENT", &data["event"]),
        ("SESSION", &data["session"]),
        ("FOLDER", &data["folder"]),
        ("AGENT", &data["agent"]),
        ("TITLE", &data["title"]),
        ("COMMAND", &data["command"]),
    ] {
        if let Some(v) = v.as_str() {
            env.insert(var(k), v.to_owned());
        }
    }
    if let Some(l) = data["files"].as_array() {
        let l: Vec<&str> = l.iter().filter_map(Value::as_str).collect();
        env.insert(var("FILES"), l.join("\n"));
    }
    // All of it in a file: a transcript is too long for a variable.
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = ctx.data_dir("agents").map(|d| {
        let dir = d.join("hooks");
        (dir.join(format!("{}-{n}.json", std::process::id())), dir)
    });
    if let Some((file, dir)) = &file {
        let kept = crate::session::own_dir(dir)
            .and_then(|()| crate::session::put_own(file, data.to_string().as_bytes()));
        if kept.is_ok() {
            env.insert(var("FILE"), file.to_string_lossy().into_owned());
        }
    }
    let time = Duration::from_secs(h.seconds.unwrap_or(SECONDS).clamp(1, MOST_SECONDS));
    let ran = shell_with(ctx, &format!("hook-{n}"), &h.run, t.root, time, LINES, env).await;
    if let Some((file, _)) = &file {
        let _ = std::fs::remove_file(file);
    }
    let event = json!({ "chat": t.chat, "hook": h.name, "on": t.on.word(), "exit_code": ran.code });
    if let Err(e) = ctx.record("ai.hook.ran", None, event).await {
        tracing::warn!(error = %e, "could not record a hook");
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
    let hooks = of(ctx, On::Before, &agent);
    let mut v = rule(&hooks, d);
    if v.says == Some(Does::Refuse) || !programs {
        return v;
    }
    for h in hooks.iter().filter(|h| h.does == Does::Run && h.about(d)) {
        let told = Told {
            chat,
            on: On::Before,
            root: &root,
            data: json!({ "agent": agent, "command": d.command, "files": d.files, "tool": d.tool }),
        };
        let r = run(ctx, h, &told).await;
        match r.code {
            Some(0) => {}
            Some(2) => return Verdict::of(Does::Refuse, h, &r.output),
            // Not able to say: then the person does.
            _ => v = Verdict::of(Does::Ask, h, &r.output),
        }
    }
    v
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
    let hooks = of(ctx, On::Start, &agent);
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
        if h.does == Does::Run && !h.run.trim().is_empty() {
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
    files: &[PathBuf],
) -> Option<String> {
    let (agent, root) = store.see(chat, |c| (c.about.agent.clone(), c.about.root.clone()))?;
    let names: Vec<String> = files.iter().map(|f| below(&root, f)).collect();
    let mut bad = Vec::new();
    for h in of(ctx, On::Edit, &agent) {
        let all = h.patterns().is_empty();
        let mine: Vec<&String> = names.iter().filter(|f| all || h.fits(f)).collect();
        if mine.is_empty() || h.run.trim().is_empty() {
            continue;
        }
        let call = store.name("hook");
        let name = if h.name.is_empty() { &h.run } else { &h.name };
        store.heard(
            chat,
            &json!({
                "sessionUpdate": "tool_call", "toolCallId": call, "title": name, "kind": "execute",
                "status": "in_progress", "rawInput": { "command": h.run },
            }),
        );
        let told = Told {
            chat,
            on: On::Edit,
            root: &root,
            data: json!({ "agent": agent, "files": mine }),
        };
        let r = run(ctx, &h, &told).await;
        let ok = r.code == Some(0);
        store.heard(
            chat,
            &json!({
                "sessionUpdate": "tool_call_update", "toolCallId": call,
                "status": if ok { "completed" } else { "failed" },
                "rawOutput": { "output": r.output },
            }),
        );
        if !ok {
            bad.push(format!(
                "After your changes the check \"{name}\" (`{}`) failed:\n\n{}",
                h.run, r.output
            ));
        }
    }
    (!bad.is_empty()).then(|| format!("{}\n\nPlease mend this.", bad.join("\n\n")))
}

/// Tells programs that a session is done, or waits. Nobody waits for them.
pub(crate) fn tell(ctx: &ModuleContext, store: &Arc<Store>, chat: &str, on: On, more: Value) {
    let seen = store.see(chat, |c| {
        (!c.read_only).then(|| {
            (
                c.about.agent.clone(),
                c.about.root.clone(),
                c.about.title.clone(),
            )
        })
    });
    let Some((agent, root, title)) = seen.flatten() else {
        return;
    };
    let hooks: Vec<Hook> = of(ctx, on, &agent)
        .into_iter()
        .filter(|h| !h.run.trim().is_empty())
        .collect();
    if hooks.is_empty() {
        return;
    }
    let (ctx, store, chat) = (ctx.clone(), Arc::clone(store), chat.to_owned());
    tokio::spawn(async move {
        let mut data = json!({ "agent": agent, "title": title });
        if on == On::End {
            data["transcript"] = json!(store.see(&chat, |c| c.transcript(usize::MAX)));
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
            let r = run(&ctx, h, &told).await;
            if r.code != Some(0) {
                tracing::info!(hook = %h.name, code = ?r.code, "a hook failed");
            }
        }
    });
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
    fn tickets_are_found_in_branches() {
        assert_eq!(ticket("feature/shop-12-fix"), Some("SHOP-12".to_owned()));
        assert_eq!(ticket("ABC-7"), Some("ABC-7".to_owned()));
        assert_eq!(ticket("fix-the-thing"), None);
        assert_eq!(ticket("release-"), None);
    }
}
