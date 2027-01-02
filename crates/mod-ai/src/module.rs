//! The `dev.core.ai` module: commands, settings and process lifetimes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::acp::{self, Agent, Start};
use crate::commit;
use crate::copilot::{self, CompleteParams};
use crate::files;
use crate::git_agent::{Plans, Wanted, facts};
use crate::git_goals::{self, Goal, May, Meant};
use crate::handover;
use crate::hooks::{self, On};
use crate::kinds::{self, Vendor};
use crate::line::{self, Line};
use crate::logs::{Attach, Named, Tell};
use crate::naming;
use crate::own;
use crate::own_agent::{self, For, Own, Plan};
use crate::past::{Asked, Past};
use crate::peer::{fail, lock, millis};
use crate::providers::{self, Kind, Provider};
use crate::quick;
use crate::reach;
use crate::ready::Said;
use crate::relay::Relay;
use crate::rules;
use crate::serve::{self, Asks};
use crate::session::{About, Chat, Picture, Piece, Place, Say, Store, now, title_of};
use crate::skills;
use crate::suggest;
use crate::usage;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "ai.providers",
    "ai.configure",
    "ai.instructions",
    "ai.copilot.status",
    "ai.copilot.sign_in",
    "ai.copilot.sign_in_finish",
    "ai.copilot.sign_out",
    "ai.copilot.stop",
    "ai.complete",
    "ai.complete.shown",
    "ai.complete.accepted",
    "ai.complete.close",
    "ai.agents",
    "ai.agent.stop",
    "ai.connections",
    "ai.connection.check",
    "ai.connection.key",
    "ai.connection.look",
    "ai.connection.test",
    "ai.connection.found",
    "ai.connection.used",
    "ai.connection.forget",
    "ai.accounts",
    "ai.account.check",
    "ai.account.get",
    "ai.account.forget",
    "ai.usage",
    "ai.options",
    "ai.tools",
    "ai.tools.list",
    "ai.tools.call",
    "ai.terminal.lend",
    "ai.terminal.lent",
    "ai.logs",
    "ai.logs.attach",
    "ai.hook",
    "ai.chat.authenticate",
    "ai.chat.start",
    "ai.chat.send",
    "ai.chat.watch",
    "ai.chat.option",
    "ai.chat.rename",
    "ai.chat.name",
    "ai.chat.group",
    "ai.chat.lasting",
    "ai.chat.memory",
    "ai.chat.folders",
    "ai.chat.unqueue",
    "ai.chat.now",
    "ai.chat.compact",
    "ai.chat.context",
    "ai.chat.changes",
    "ai.chat.keep",
    "ai.chat.undo",
    "ai.chat.back",
    "ai.chat.rewind",
    "ai.chat.branch",
    "ai.chat.picture",
    "ai.chat.transcript",
    "ai.chat.questions",
    "ai.chat.answer",
    "ai.chat.cancel",
    "ai.chat.end",
    "ai.chat.list",
    "ai.chat.find",
    "ai.chat.said",
    "ai.chat.handover",
    "ai.chat.rules",
    "ai.hooks.list",
    "ai.hooks.try",
    "ai.hooks.again",
    "ai.hooks.project",
    "ai.hooks.found",
    "ai.rules.list",
    "ai.rules.save",
    "ai.rules.remove",
    "ai.rules.line",
    "ai.plugins.fetch",
    "ai.plugins.list",
    "ai.plugins.read",
    "ai.plugins.take",
    "ai.plugins.set",
    "ai.plugins.remove",
    "ai.plugins.lists",
    "ai.plugins.check",
    "ai.plugins.found",
    "ai.plugins.make",
    "ai.skills.list",
    "ai.skills.look",
    "ai.skills.read",
    "ai.skills.save",
    "ai.skills.take",
    "ai.skills.give",
    "ai.skills.remove",
    "ai.skills.allow",
    "ai.skills.fetch",
    "ai.swarm.list",
    "ai.swarm.switch",
    "ai.swarm.change",
    "ai.swarm.go_on",
    "ai.swarm.stop",
    "ai.swarm.bring",
    "ai.swarm.drop",
    "ai.swarm.try",
    "ai.swarm.untry",
    "ai.commit.draft",
    "ai.commit.stop",
    "ai.git.plan",
    "ai.git.plans",
    "ai.git.show",
    "ai.git.confirm",
    "ai.git.step",
    "ai.git.run",
    "ai.git.continue",
    "ai.git.cancel",
    "ai.git.stop",
    "ai.pull.draft",
    "ai.terminal.ask",
    "ai.terminal.stop",
    "ai.terminal.ran",
    "ai.terminal.past",
    "ai.terminal.ways",
    "ai.suggest",
    "ai.suggest.ready",
    "ai.suggest.stop",
    "ai.suggest.taken",
    "ai.suggest.state",
];

/// Idle stop for AI processes (northstar §7.2): 15 minutes, 5 in economy
/// mode.
const DEFAULT_IDLE: Duration = Duration::from_secs(15 * 60);
const ECONOMY_IDLE: Duration = Duration::from_secs(5 * 60);
const DEFAULT_MEMORY_MB: u64 = 1536;
/// Setting: days that sessions are kept; 0 for ever.
const KEEP_DAYS: &str = "ai.sessions.days";
const DEFAULT_DAYS: u64 = 90;
/// Setting: write sessions to files at all.
const KEEP: &str = "ai.sessions.keep";
/// Setting: sessions that may work at the same time.
const AT_ONCE: &str = "ai.sessions.at_once";
const DEFAULT_AT_ONCE: u64 = 4;
/// Setting: the computer does not fall asleep while an agent works.
const AWAKE: &str = "ai.sessions.awake";
/// Setting: seconds that words wait before they go into the turn under way.
const STEER_AFTER: &str = "ai.sessions.steer_after";
const DEFAULT_STEER_AFTER: u64 = 6;
/// Setting: how full, in percent, a session is compacted by itself; 0 leaves it
/// to the agent, which does it when nothing fits any more.
const COMPACT_AT: &str = "ai.sessions.compact_at";
/// Setting: an agent gives its sessions their names.
const NAMES: &str = "ai.sessions.names";
/// As [`TERM_BY`], only the model.
const NAMES_BY: &str = "ai.sessions.names_by";
/// A session without a name is asked about with its first turns only.
const NAME_TURNS: u64 = 3;
/// The supervised program that sees to it.
const AWAKE_SERVICE: &str = "stay-awake";
/// Setting: the account for a new session.
const DEFAULT_AGENT: &str = "ai.agent";
/// Largest download of an agent.
const MAX_AGENT_BYTES: u64 = 400 * 1024 * 1024;
/// What `npm` may take to get an adapter.
const NPM_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Folders of one session, the first one included.
const FOLDERS: usize = 12;
/// What agents offer, kept for the next start.
const OFFERS: &str = "offers.json";
const MOST_OFFERS: usize = 60;
/// It is asked again after a day.
const OFFER_FRESH: u64 = 24 * 60 * 60 * 1000;
/// What an account said of its plan holds for so long.
const USAGE_FRESH: Duration = Duration::from_secs(15);
/// Setting: the account that writes commit messages; `rules` for none.
const COMMIT_AGENT: &str = "ai.commit.agent";
const NO_AGENT: &str = "rules";
/// Setting: its model for them, if it is not to be the usual one.
const COMMIT_MODEL: &str = "ai.commit.model";
/// Setting: lines below the title: `useful`, `always` or `never`.
const COMMIT_BODY: &str = "ai.commit.body";
/// Setting: how messages are to be written, in one's own words.
const COMMIT_WORDS: &str = "ai.commit.words";
/// Who turns words into a plan of the Git agent: an account, or `rules` for none.
const GIT_AGENT: &str = "ai.git.agent";
const GIT_MODEL: &str = "ai.git.model";
/// Whether a plan may push, and whether it may replace commits on a server.
const GIT_PUSH: &str = "ai.git.push";
const GIT_FORCE: &str = "ai.git.force";

/// What the settings let a plan do.
pub(crate) fn git_may(ctx: &ModuleContext) -> May {
    let yes = |key: &str| ctx.setting(key) != Some(json!(false));
    May {
        push: yes(GIT_PUSH),
        force: yes(GIT_FORCE),
    }
}
/// Who turns words in a terminal into a command: an account, or `rules` for none.
const TERM_AGENT: &str = "ai.terminal.agent";
/// For each account its `model` (nothing: the quickest, [`USUAL_MODEL`]: the
/// account's own choice) and its `words`, how it is to help.
const TERM_BY: &str = "ai.terminal.by";
const USUAL_MODEL: &str = "=usual";
/// Setting: who suggests code at the cursor; [`NO_AGENT`] for nobody.
const SUGGEST_AGENT: &str = "ai.suggest.agent";
/// Setting: `key` (only when asked) or `pause` (also by itself).
const SUGGEST_WHEN: &str = "ai.suggest.when";
/// Setting: endings of files in which nothing comes by itself.
const SUGGEST_NOT: &str = "ai.suggest.not_in";
/// As [`TERM_BY`].
const SUGGEST_BY: &str = "ai.suggest.by";
/// A session kept ready is given up after so long, in milliseconds.
const SPARE: u64 = 5 * 60 * 1000;
/// So many answers tell how fast an account is.
const TIMES: usize = 20;
/// A refusal that comes so soon is worth another try, in milliseconds.
const SOON: u64 = 20_000;
/// Whether the last output may go along when the person sends it.
const TERM_OUTPUT: &str = "ai.terminal.output";
/// Commits an agent sees when it plans, and the most of a change it reads.
const PLAN_LAST: usize = 20;
const PLAN_DIFF: usize = 2 * commit::DIFF_BUDGET;
/// Of a new file, this much is read.
const NEW_FILE: u64 = 2048;
/// A commit summary is a short question.
const SUMMARY_TIMEOUT: Duration = Duration::from_secs(120);

/// A program, and when it changed.
type Program = (PathBuf, Option<std::time::SystemTime>);

/// What is being asked, by repository, to stop it.
type Halts = HashMap<PathBuf, Arc<tokio::sync::Notify>>;

pub(crate) struct Inner {
    pub(crate) teams: crate::swarm::Teams,
    ctx: OnceLock<ModuleContext>,
    copilot: tokio::sync::Mutex<Option<Arc<copilot::Server>>>,
    agents: Mutex<HashMap<String, Arc<Agent>>>,
    agent_start: tokio::sync::Mutex<()>,
    pub(crate) store: Arc<Store>,
    /// Between agents and models of one's own (ADR-0148).
    pub(crate) relay: Relay,
    /// Versions of programs, by where they are and when they changed.
    versions: Mutex<HashMap<Program, (u32, u32, u32)>>,
    /// What was read of earlier sessions, for a while.
    pub(crate) recall: Arc<crate::recall::Recall>,
    getting: tokio::sync::Mutex<()>,
    /// Choices and commands of a new session, by account, folder and model.
    offers: Mutex<Option<std::collections::BTreeMap<String, Value>>>,
    /// Kept while the computer is held awake.
    awake: tokio::sync::Mutex<Option<plugin_sdk::ServiceIo>>,
    /// What each account said of its plan, and when.
    used: Mutex<HashMap<String, (Instant, Value)>>,
    asking: tokio::sync::Mutex<()>,
    pub(crate) plans: Plans,
    /// Questions about tools of the IDE.
    pub(crate) asks: Asks,
    /// Commit messages being written, by repository, to stop them.
    drafts: Mutex<Halts>,
    /// Plans being thought of, the same way.
    thinking: Mutex<Halts>,
    /// Texts of pull requests being written, the same way.
    texts: Mutex<Halts>,
    /// Words in terminals being turned into a command, by terminal.
    lines: Mutex<Halts>,
    /// What was asked there.
    past: Past,
    /// One session is made ready at a time.
    readying: tokio::sync::Mutex<()>,
    /// The suggestion that is waited for; a newer one takes its place.
    suggesting: Mutex<Option<(u64, Arc<tokio::sync::Notify>)>>,
    suggested: std::sync::atomic::AtomicU64,
    /// A session kept ready for the next suggestion.
    spare: Mutex<Option<Spare>>,
    /// How long each account took lately, and how much was shown and taken.
    paces: Mutex<HashMap<String, Pace>>,
    /// The program that lends them, where it is another than this one.
    bridge: Mutex<Option<Vec<String>>>,
    idle_override: Mutex<Option<Duration>>,
    reaper: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Looks after attached logs, while there are any.
    watcher: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Questions for names of sessions that are under way.
    names: Mutex<tokio::task::JoinSet<()>>,
    wake: tokio::sync::Notify,
}

/// The AI module.
pub struct AiModule {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for AiModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiModule").finish_non_exhaustive()
    }
}

impl Default for AiModule {
    fn default() -> Self {
        Self {
            inner: Arc::new(Inner {
                recall: Arc::default(),
                teams: crate::swarm::Teams::default(),
                ctx: OnceLock::new(),
                copilot: tokio::sync::Mutex::new(None),
                agents: Mutex::new(HashMap::new()),
                agent_start: tokio::sync::Mutex::new(()),
                store: Arc::default(),
                relay: Relay::default(),
                versions: Mutex::default(),
                getting: tokio::sync::Mutex::new(()),
                offers: Mutex::new(None),
                awake: tokio::sync::Mutex::new(None),
                used: Mutex::new(HashMap::new()),
                asking: tokio::sync::Mutex::new(()),
                plans: Plans::default(),
                asks: Asks::default(),
                thinking: Mutex::default(),
                texts: Mutex::default(),
                lines: Mutex::default(),
                past: Past::default(),
                readying: tokio::sync::Mutex::default(),
                suggesting: Mutex::default(),
                suggested: std::sync::atomic::AtomicU64::new(1),
                spare: Mutex::default(),
                paces: Mutex::default(),
                drafts: Mutex::new(HashMap::new()),
                bridge: Mutex::new(None),
                idle_override: Mutex::new(None),
                reaper: Mutex::new(None),
                watcher: Mutex::new(None),
                names: Mutex::default(),
                wake: tokio::sync::Notify::new(),
            }),
        }
    }
}

impl AiModule {
    /// The module, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::default())
    }
}

fn params<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, PluginError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

fn canonical(path: &Path) -> Result<PathBuf, PluginError> {
    path.canonicalize()
        .map(|p| PathBuf::from(core_lsp::strip_verbatim(&p.to_string_lossy())))
        .map_err(|e| fail(format!("cannot open {}: {e}", path.display())))
}

#[derive(Debug, Default, Deserialize)]
struct InstructionParams {
    /// As this account is told; without one, all that there is.
    #[serde(default)]
    agent: Option<String>,
    /// The other projects of a session.
    #[serde(default)]
    also: Vec<PathBuf>,
    #[serde(default)]
    repo: Option<PathBuf>,
    #[serde(default)]
    workspace: Option<PathBuf>,
    #[serde(default)]
    session: Option<String>,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: String,
}

#[derive(Debug, Deserialize)]
struct AcceptParams {
    id: String,
    #[serde(default)]
    length: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct PathParams {
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct AgentParams {
    agent: String,
    #[serde(default)]
    method: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChatStart {
    #[serde(default)]
    pub(crate) agent: Option<String>,
    pub(crate) root: PathBuf,
    /// It may lead other agents.
    #[serde(default)]
    pub(crate) team: bool,
    /// The person's own group of sessions that it begins in.
    #[serde(default)]
    pub(crate) group: Option<String>,
    /// Skills that are on or off for all of it.
    #[serde(default)]
    pub(crate) lasting: std::collections::BTreeMap<String, bool>,
    /// `false` for a session without memory.
    #[serde(default)]
    pub(crate) memory: Option<bool>,
    /// Folders it works in besides `root`.
    #[serde(default)]
    pub(crate) also: Vec<PathBuf>,
    #[serde(default)]
    pub(crate) workspace: Option<PathBuf>,
    /// Session-layer instructions.
    #[serde(default)]
    pub(crate) instructions: Option<String>,
    #[serde(default)]
    pub(crate) title: Option<String>,
    /// The session that starts this one.
    #[serde(default)]
    pub(crate) parent: Option<String>,
    /// The lines it is about.
    #[serde(default)]
    pub(crate) at: Option<Place>,
    /// Choices, by id or category.
    #[serde(default)]
    pub(crate) options: std::collections::BTreeMap<String, Value>,
    /// The first words. With them the call returns at once and everything
    /// else, errors too, is told by `ai.chat.watch`.
    #[serde(default)]
    pub(crate) text: Option<String>,
    #[serde(default)]
    pub(crate) pieces: Vec<Piece>,
    #[serde(default)]
    pub(crate) pictures: Vec<Picture>,
    /// Logs it may read from its first words on.
    #[serde(default)]
    pub(crate) logs: Vec<Named>,
}

/// A session that another account is to go on with.
#[derive(Debug, Deserialize)]
struct Handover {
    chat: String,
    /// The account.
    to: String,
}
/// Words that were said in some session.
#[derive(Debug, Deserialize)]
struct FindTalks {
    words: String,
    /// Only those that work in one of these folders.
    #[serde(default)]
    roots: Vec<PathBuf>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct TeamSwitch {
    chat: String,
    on: bool,
}

#[derive(Debug, Deserialize)]
struct ChatSend {
    chat: String,
    #[serde(flatten)]
    say: Say,
    /// Wait for the end of the turn and answer with the reply (the default).
    /// Without, a session that works takes it as the next thing to do.
    #[serde(default = "yes")]
    wait: bool,
    /// Heard after this turn, also where the agent could take it in now.
    #[serde(default)]
    later: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct ChatRef {
    chat: String,
}

#[derive(Debug, Deserialize)]
struct AskFills {
    chat: String,
    /// The person did not ask: nothing is started for it.
    #[serde(default)]
    quiet: bool,
}

#[derive(Debug, Default, Deserialize)]
struct Watch {
    #[serde(default)]
    rev: u64,
    /// Sessions whose steps are wanted, each since a revision.
    #[serde(default)]
    after: std::collections::BTreeMap<String, u64>,
}

#[derive(Debug, Deserialize)]
struct SetOption {
    chat: String,
    id: String,
    value: Value,
}

#[derive(Debug, Deserialize)]
struct Folders {
    chat: String,
    /// Where it works from now on, if that is another folder than before.
    #[serde(default)]
    root: Option<PathBuf>,
    also: Vec<PathBuf>,
}

/// Words of the person in a session, by the number of their step.
#[derive(Debug, Deserialize)]
struct StepRef {
    chat: String,
    n: u64,
    /// The files go back as well.
    #[serde(default)]
    files: bool,
}

#[derive(Debug, Deserialize)]
struct PictureRef {
    chat: String,
    file: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct OptionsOf {
    pub(crate) agent: String,
    pub(crate) root: PathBuf,
    #[serde(default)]
    pub(crate) want: std::collections::BTreeMap<String, Value>,
    /// The program may be started to find out.
    #[serde(default)]
    pub(crate) ask: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct UsageOf {
    pub(crate) agent: String,
    /// A program may be started to find out. Without, only what is known or
    /// can be asked of one that runs.
    #[serde(default)]
    pub(crate) ask: bool,
}

#[derive(Debug, Deserialize)]
struct HasMemory {
    chat: String,
    on: bool,
}

#[derive(Debug, Deserialize)]
struct Last {
    chat: String,
    name: String,
    on: bool,
}

#[derive(Debug, Deserialize)]
struct ToName {
    chat: String,
}

#[derive(Debug, Deserialize)]
struct Rename {
    chat: String,
    title: String,
}

#[derive(Debug, Deserialize)]
struct Group {
    chats: Vec<String>,
    /// None takes them out of theirs.
    group: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Unqueue {
    chat: String,
    id: u64,
}

/// A file of a session, or all of them.
#[derive(Debug, Deserialize)]
struct FileRef {
    chat: String,
    #[serde(default)]
    path: Option<String>,
    /// Keep: the text that later changes are measured against. Undo: the
    /// text the person saw.
    #[serde(default)]
    text: Option<String>,
    /// The person's own typing, not a decision about the agent's lines.
    #[serde(default)]
    own: bool,
}

#[derive(Debug, Deserialize)]
struct Get {
    agent: String,
    #[serde(default)]
    confirm: bool,
}

/// What an agent is about to do, as its own program tells it.
#[derive(Debug, Deserialize)]
struct Before {
    session: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    files: Vec<PathBuf>,
    #[serde(default)]
    tool: String,
    #[serde(default)]
    pattern: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Questions {
    #[serde(default)]
    chat: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Answer {
    id: String,
    option: String,
}

#[derive(Debug, Deserialize)]
struct Draft {
    root: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    ticket_title: Option<String>,
    /// Agent that writes the summary; default `ai.commit.agent`, else none.
    #[serde(default)]
    agent: Option<String>,
    /// The person's own beginning, for the agent to go on from.
    #[serde(default)]
    begun: Option<String>,
    /// Mark the commit as co-authored by that agent (if the rules allow).
    #[serde(default)]
    co_author: bool,
}

#[derive(Debug, Deserialize)]
struct CommitRef {
    root: PathBuf,
}

/// `ai.git.plan`: words, goals, or one goal beside the root.
#[derive(Debug, Deserialize)]
struct ReadyIn {
    root: PathBuf,
    #[serde(default)]
    agent: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StateIn {
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Taken {
    agent: String,
    #[serde(default)]
    model: Option<String>,
    path: String,
    lines: u32,
    /// Copilot's own name for it, and how much of it when not all was taken.
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    length: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct LineRan {
    ask: String,
    line: String,
}

#[derive(Debug, Deserialize)]
struct TermRef {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct PlanAsk {
    root: String,
    #[serde(default)]
    say: Option<String>,
    #[serde(default)]
    goals: Option<Vec<Goal>>,
    /// Who reads the words and writes messages; default `ai.git.agent`, else none.
    #[serde(default)]
    agent: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PullText {
    root: String,
    /// The branch it goes into, as this repository knows it, and the one it comes from.
    base: String,
    branch: String,
    agent: String,
    #[serde(default)]
    template: String,
    /// What the person wrote so far.
    #[serde(default)]
    begun: String,
}

#[derive(Debug, Deserialize)]
struct PlanRef {
    plan: String,
    #[serde(default)]
    confirm: bool,
}

#[derive(Debug, Default, Deserialize)]
struct Configure {
    #[serde(default)]
    idle_ms: Option<u64>,
    /// The command that speaks MCP for the tools of the IDE.
    #[serde(default)]
    bridge: Option<Vec<String>>,
}

impl Inner {
    pub(crate) fn ctx(&self) -> Result<&ModuleContext, PluginError> {
        self.ctx
            .get()
            .ok_or_else(|| fail("the AI module is not active"))
    }

    fn idle(&self) -> Duration {
        if let Some(d) = *lock(&self.idle_override) {
            return d;
        }
        let setting = |k: &str| self.ctx.get().and_then(|c| c.setting(k));
        let idle = setting("ai.idle_minutes")
            .and_then(|v| v.as_u64())
            .map_or(DEFAULT_IDLE, |m| Duration::from_secs(m.saturating_mul(60)));
        if setting("resources.economy").and_then(|v| v.as_bool()) == Some(true) {
            idle.min(ECONOMY_IDLE)
        } else {
            idle
        }
    }

    fn memory(ctx: &ModuleContext) -> Option<u64> {
        let mb = ctx
            .setting("ai.memory_mb")
            .and_then(|v| v.as_u64())
            .unwrap_or(DEFAULT_MEMORY_MB);
        (mb > 0).then(|| mb.saturating_mul(1024 * 1024))
    }

    pub(crate) fn agent_provider(ctx: &ModuleContext, id: &str) -> Result<Provider, PluginError> {
        providers::agents(|k| ctx.setting(k))
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| {
                fail(format!(
                    "no agent `{id}`; add it to `{}`",
                    providers::AGENTS
                ))
            })
    }

    /// The running Copilot server, started on first use.
    async fn copilot(&self, ctx: &ModuleContext) -> Result<Arc<copilot::Server>, PluginError> {
        providers::check(ctx, providers::COPILOT, Vendor::Copilot)?;
        let mut slot = self.copilot.lock().await;
        if let Some(s) = slot.as_ref() {
            if s.peer().alive(ctx) {
                return Ok(Arc::clone(s));
            }
            s.peer().stop(ctx, false).await;
            *slot = None;
        }
        let provider = providers::completion(|k| ctx.setting(k));
        let config = copilot::Config {
            proxy: ctx
                .setting("ai.copilot.proxy")
                .and_then(|v| v.as_str().map(str::to_owned)),
            proxy_strict_ssl: ctx
                .setting("ai.copilot.proxy_strict_ssl")
                .and_then(|v| v.as_bool()),
            enterprise_uri: ctx
                .setting("ai.copilot.enterprise_uri")
                .and_then(|v| v.as_str().map(str::to_owned)),
        };
        let server = Arc::new(
            copilot::Server::start(
                ctx,
                &provider
                    .command
                    .ok_or_else(|| fail("Copilot has no command"))?,
                Self::memory(ctx),
                &config,
            )
            .await?,
        );
        *slot = Some(Arc::clone(&server));
        self.wake.notify_one();
        Ok(server)
    }

    /// The running agent, started on first use. Over a connection of one's own
    /// each session has one for itself.
    async fn agent(
        &self,
        ctx: &ModuleContext,
        id: &str,
        of: For<'_>,
    ) -> Result<Arc<Agent>, PluginError> {
        let provider = Self::agent_provider(ctx, id)?;
        provider.check(ctx)?;
        let plan = match &provider.connection {
            Some(c) => Some(Plan::of(ctx, c, of, Self::must_stay(ctx, of.roots).await)?),
            None => None,
        };
        let place = plan.as_ref().map_or_else(|| id.to_owned(), |p| p.place(id));
        let _starting = self.agent_start.lock().await;
        let agents = ctx.data_dir("agents");
        let tools = ctx.data_dir("toolchains");
        let mut command = provider.start(agents.as_deref(), tools.as_deref())?;
        if plan.is_some() && provider.command.is_none() {
            self.new_enough(ctx, Path::new(&command.program), tools.as_deref())
                .await?;
        }
        let bridge = lock(&self.bridge).clone();
        let bridge = bridge.unwrap_or_else(|| serve::bridge(ctx));
        if provider.vendor == Vendor::Copilot && provider.command.is_none() {
            command.args.extend(hooks::plugin(ctx, id, &bridge)?);
        }
        // Two memories that disagree are worse than one (ADR-0144).
        if provider.vendor == Vendor::Claude
            && ctx.setting("memory.on") != Some(json!(false))
            && ctx.setting("memory.others") != Some(json!(true))
        {
            command
                .env
                .entry("CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_owned())
                .or_insert_with(|| "1".to_owned());
        }
        let existing = lock(&self.agents).get(&place).cloned();
        if let Some(a) = existing {
            // Its account was changed: the process still has the sign-in and
            // the program of before. One at work is left to finish.
            let as_set = match (a.own(), &plan) {
                (Some(o), Some(p)) => o.same(&command, p),
                (None, None) => *a.command() == command,
                _ => false,
            };
            let same = (as_set && a.up_to_date()) || a.peer().at_work() || a.runs_commands();
            if same && a.peer().alive(ctx) {
                return Ok(a);
            }
            self.drop_one(ctx, &place).await;
        }
        let home = provider.home(agents.as_deref());
        if let Some((_, dir)) = &home {
            crate::session::own_dir(dir).map_err(|e| fail(format!("{}: {e}", dir.display())))?;
        }
        let (own, command) = match (plan, home) {
            (Some(plan), Some((_, home))) => {
                let model = plan.begins_with(&provider, of).map_err(fail)?;
                let (relay, store) = (&self.relay, &self.store);
                let (own, command) =
                    Own::ready(ctx, relay, store, plan, model, command, &home).await?;
                (Some(own), command)
            }
            (Some(_), None) => return Err(fail("there is no folder for accounts")),
            (None, _) => (None, command),
        };
        let agent = Arc::new(
            Agent::start(
                ctx,
                Arc::clone(&self.store),
                Start {
                    id: id.to_owned(),
                    place: place.clone(),
                    vendor: provider.vendor,
                    command,
                    memory_bytes: Self::memory(ctx),
                    bridge,
                    own,
                },
            )
            .await?,
        );
        lock(&self.agents).insert(place, Arc::clone(&agent));
        self.wake.notify_one();
        Ok(agent)
    }

    /// Refuses a Copilot that does not know models of one's own yet.
    async fn new_enough(
        &self,
        ctx: &ModuleContext,
        program: &Path,
        toolchains: Option<&Path>,
    ) -> Result<(), PluginError> {
        // One that we got is of the version we chose.
        if toolchains.is_some_and(|t| program.starts_with(t)) {
            return Ok(());
        }
        let changed = std::fs::metadata(program).and_then(|m| m.modified()).ok();
        let key = (program.to_path_buf(), changed);
        let known = lock(&self.versions).get(&key).copied();
        let version = match known {
            Some(v) => v,
            None => {
                let r = ctx
                    .run_job(plugin_sdk::JobSpec {
                        name: "agent-version".to_owned(),
                        args: vec!["--version".to_owned()],
                        cwd: None,
                        env: [("PATH".to_owned(), kinds::path_with(&[program]))].into(),
                        program: program.to_path_buf(),
                        timeout_ms: 20_000,
                        memory_bytes: None,
                        tail_lines: 20,
                    })
                    .await?;
                // One that does not say is tried.
                let Some(v) = kinds::version(&r.output.join("\n")) else {
                    return Ok(());
                };
                lock(&self.versions).insert(key, v);
                v
            }
        };
        if version >= kinds::COPILOT_AT_LEAST {
            return Ok(());
        }
        let said = |v: (u32, u32, u32)| format!("{}.{}.{}", v.0, v.1, v.2);
        Err(fail(format!(
            "Your GitHub Copilot program is version {}. Own keys and models need {} or later: run `copilot update` in a terminal.",
            said(version),
            said(kinds::COPILOT_AT_LEAST)
        )))
    }

    /// Ends every program of an account.
    pub(crate) async fn drop_agent(&self, ctx: &ModuleContext, id: &str) -> bool {
        let below = format!("{id}/");
        let all: Vec<String> = lock(&self.agents)
            .keys()
            .filter(|k| *k == id || k.starts_with(&below))
            .cloned()
            .collect();
        let mut any = false;
        for place in all {
            any |= self.drop_one(ctx, &place).await;
        }
        any
    }

    async fn drop_one(&self, ctx: &ModuleContext, place: &str) -> bool {
        let Some(a) = lock(&self.agents).remove(place) else {
            return false;
        };
        a.gone();
        // ACP has no shutdown request; closing the pipes and the process
        // tree is the way out.
        a.peer().stop(ctx, false).await;
        let who = match a.own().and_then(|o| o.plan.chat()) {
            Some(chat) => json!({ "session": chat }),
            None => json!({ "agent": place.split('/').next() }),
        };
        serve::left(ctx, who).await;
        true
    }

    /// The process that holds a session, if it runs.
    pub(crate) fn chat_agent(&self, chat: &str) -> Result<Option<Arc<Agent>>, PluginError> {
        let id = self.store.need(chat, |c| c.about.agent.clone())?;
        let all = lock(&self.agents);
        Ok(all
            .get(&format!("{id}/{chat}"))
            .or_else(|| all.get(&id))
            .cloned())
    }

    /// Whose a folder is, as its repository on the web says.
    async fn owner(ctx: &ModuleContext, root: &Path) -> Option<String> {
        let web = ctx.invoke("git.web", json!({ "root": root })).await.ok()?;
        let owner = web["repo"].as_str()?.split('/').next()?;
        Some(owner.to_owned())
    }

    /// Whether the work in any of these folders has to stay on this computer.
    pub(crate) async fn must_stay(ctx: &ModuleContext, roots: &[PathBuf]) -> bool {
        let set = ctx.setting(own::HERE_ONLY);
        let places = matches!(set, Some(Value::Array(_) | Value::String(_)));
        for root in roots {
            let owner = if places {
                Self::owner(ctx, root).await
            } else {
                None
            };
            let home = crate::swarm::home_of(root);
            let at = home.as_deref().unwrap_or(root);
            if own::must_stay(set.as_ref(), at, owner.as_deref()) {
                return true;
            }
        }
        false
    }

    /// Refuses an account outside of the places it is meant for, and one that
    /// sends words elsewhere where they have to stay.
    pub(crate) async fn check_place(
        ctx: &ModuleContext,
        provider: &Provider,
        root: &Path,
    ) -> Result<(), PluginError> {
        Self::check_trust(ctx, root)?;
        let own = match &provider.connection {
            Some(c) => Some(own::usable(ctx, c).map_err(fail)?.0),
            None => None,
        };
        let mut only: Vec<(&str, &[String])> = vec![(&provider.name, &provider.only_in)];
        only.extend(own.iter().map(|c| (c.name.as_str(), c.only_in.as_slice())));
        only.retain(|(_, l)| !l.is_empty());
        if !only.is_empty() {
            let owner = Self::owner(ctx, root).await;
            // A copy of a repository is where its repository is.
            let home = crate::swarm::home_of(root);
            let at = home.as_deref().unwrap_or(root);
            for (name, places) in only {
                if !providers::fits(places, at, owner.as_deref()) {
                    return Err(fail(format!("{name} is only for {}", places.join(", "))));
                }
            }
        }
        let here = match &own {
            Some(c) => c.here(),
            None => Self::says_it_stays(ctx, &provider.id),
        };
        if !here && Self::must_stay(ctx, &[root.to_path_buf()]).await {
            return Err(fail(format!(
                "What is said about this project stays on this computer, and {} sends it elsewhere. Choose an account with a model on this computer.",
                provider.name
            )));
        }
        Ok(())
    }

    /// An agent of another kind whose owner says that it stays here. Where the
    /// organisation wants that, its own word counts, not the person's.
    fn says_it_stays(ctx: &ModuleContext, id: &str) -> bool {
        let mark = format!("{}.{id}.local", providers::AGENTS);
        ctx.setting(&mark) == Some(json!(true))
            && (!ctx.setting_locked(own::HERE_ONLY) || ctx.setting_locked(&mark))
    }

    /// The same for GitHub's own server of suggestions.
    async fn check_github(ctx: &ModuleContext, root: &Path) -> Result<(), PluginError> {
        if Self::must_stay(ctx, &[root.to_path_buf()]).await {
            return Err(fail(
                "What is said about this project stays on this computer, and GitHub Copilot sends it elsewhere.",
            ));
        }
        Ok(())
    }

    /// Agents read the settings that lie in a folder, and those can start
    /// programs unasked (ADR-0147): only where the person trusts it.
    fn check_trust(ctx: &ModuleContext, root: &Path) -> Result<(), PluginError> {
        if mod_toolchains::trust::trusted(ctx.setting("trust.folders").as_ref(), root) {
            return Ok(());
        }
        Err(fail(format!(
            "`{}` is not trusted yet, and an agent can start programs its files name: trust the folder first",
            root.display()
        )))
    }

    /// The other folders of a session: each once, none below another.
    fn others(root: &Path, list: &[PathBuf]) -> Result<Vec<PathBuf>, PluginError> {
        let mut out: Vec<PathBuf> = Vec::new();
        for f in list {
            let f = canonical(f)?;
            if !f.is_dir() {
                return Err(fail(format!("`{}` is not a folder", f.display())));
            }
            if f.starts_with(root) || out.iter().any(|o| f.starts_with(o)) {
                continue;
            }
            out.retain(|o| !o.starts_with(&f));
            out.push(f);
        }
        if out.len() >= FOLDERS {
            return Err(fail(format!("at most {FOLDERS} folders in one session")));
        }
        Ok(out)
    }

    /// Other folders for a session at rest; its next turn works in them.
    async fn folders(&self, ctx: &ModuleContext, q: Folders) -> Result<Value, PluginError> {
        let (id, old) = self
            .store
            .need(&q.chat, |c| (c.about.agent.clone(), c.about.root.clone()))?;
        let provider = Self::agent_provider(ctx, &id)?;
        let root = match &q.root {
            Some(r) => canonical(r)?,
            None => old.clone(),
        };
        if !root.is_dir() {
            return Err(fail(format!("`{}` is not a folder", root.display())));
        }
        let moves = root != old;
        if moves && self.in_swarm(&q.chat) {
            return Err(fail(
                "its swarm works from this folder; bring its parts in or put them away first",
            ));
        }
        let also = Self::others(&root, &q.also)?;
        for r in std::iter::once(&root).filter(|_| moves).chain(&also) {
            Self::check_place(ctx, &provider, r).await?;
        }
        self.store
            .with(&q.chat, |c, _| {
                if c.running {
                    return Err(fail("it works; its folders can be changed once it is done"));
                }
                c.about.also.clone_from(&also);
                if moves {
                    // An agent keeps a session by its folder: it begins anew
                    // there and is told what was said.
                    c.about.root.clone_from(&root);
                    c.about.session = None;
                    c.about.fork = None;
                }
                Ok(())
            })
            .ok_or_else(|| fail(format!("unknown chat `{}`", q.chat)))??;
        if let Some(a) = self.chat_agent(&q.chat)? {
            if moves {
                a.leave(&q.chat);
            } else {
                a.reopen(&q.chat);
            }
        }
        self.store.save(&q.chat);
        Ok(json!({ "root": root, "also": also }))
    }

    /// How much of an account's plan is used.
    pub(crate) async fn usage(
        &self,
        ctx: &ModuleContext,
        q: UsageOf,
    ) -> Result<Value, PluginError> {
        let known = |u: &HashMap<String, (Instant, Value)>| u.get(&q.agent).cloned();
        let provider = Self::agent_provider(ctx, &q.agent)?;
        provider.check(ctx)?;
        if let Some(c) = &provider.connection {
            return self.own_usage(ctx, &q.agent, c);
        }
        let _one = self.asking.lock().await;
        let before = known(&lock(&self.used));
        if let Some((at, v)) = &before
            && at.elapsed() < USAGE_FRESH
        {
            return Ok(v.clone());
        }
        let runs = lock(&self.agents)
            .get(&q.agent)
            .cloned()
            .filter(|a| a.peer().alive(ctx));
        if !q.ask && (runs.is_none() || provider.vendor == Vendor::Copilot) {
            return Ok(before.map_or(Value::Null, |(_, v)| v));
        }
        let pools = if provider.vendor == Vendor::Copilot {
            let agents = ctx.data_dir("agents");
            let command =
                provider.start(agents.as_deref(), ctx.data_dir("toolchains").as_deref())?;
            Some(usage::of_copilot(
                &usage::ask_copilot(ctx, &q.agent, command).await?,
            ))
        } else {
            let agent = match runs {
                Some(a) => a,
                None => self.agent(ctx, &q.agent, For::app(&[])).await?,
            };
            agent.usage().await?.map(|v| usage::of_acp(&v))
        };
        let v = json!({
            "agent": q.agent,
            "at": now(),
            "says": pools.is_some(),
            "pools": pools.unwrap_or_default(),
        });
        lock(&self.used).insert(q.agent, (Instant::now(), v.clone()));
        Ok(v)
    }

    // --- before a session ----------------------------------------------------

    fn offers<T>(
        &self,
        ctx: &ModuleContext,
        f: impl FnOnce(&mut std::collections::BTreeMap<String, Value>) -> T,
    ) -> T {
        let mut slot = lock(&self.offers);
        let all = slot.get_or_insert_with(|| {
            ctx.data_dir("agents")
                .and_then(|d| std::fs::read(d.join(OFFERS)).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        });
        f(all)
    }

    fn offer_key(agent: &str, root: &Path, model: Option<&Value>, own: &str) -> String {
        let model = model.and_then(Value::as_str).unwrap_or_default();
        format!("{agent}\n{}\n{model}{own}", root.display())
    }

    /// What tells one state of a connection from another among the offers, so
    /// that models that were taken out are not offered any more.
    async fn own_mark(
        ctx: &ModuleContext,
        provider: &Provider,
        roots: &[PathBuf],
    ) -> Result<String, PluginError> {
        let Some(c) = &provider.connection else {
            return Ok(String::new());
        };
        let plan = Plan::of(ctx, c, For::app(roots), Self::must_stay(ctx, roots).await)?;
        Ok(format!("\n{}", plan.mark()))
    }

    fn learn(
        &self,
        ctx: &ModuleContext,
        key: String,
        options: &[Value],
        commands: &[Value],
    ) -> Value {
        let v = json!({ "at": now(), "options": options, "commands": commands });
        let bytes = self.offers(ctx, |all| {
            all.insert(key, v.clone());
            while all.len() > MOST_OFFERS {
                let old = all
                    .iter()
                    .min_by_key(|(_, v)| v["at"].as_u64())
                    .map(|(k, _)| k.clone());
                match old {
                    Some(k) => all.remove(&k),
                    None => break,
                };
            }
            serde_json::to_vec(all).unwrap_or_default()
        });
        if let Some(d) = ctx.data_dir("agents")
            && let Err(e) =
                crate::session::own_dir(&d).and_then(|()| std::fs::write(d.join(OFFERS), bytes))
        {
            tracing::debug!(error = %e, "what agents offer was not kept");
        }
        v
    }

    /// What a new session with an account offers: its models, modes and
    /// commands. From what is known, or, with `ask`, from the agent itself.
    pub(crate) async fn options_of(
        &self,
        ctx: &ModuleContext,
        q: OptionsOf,
    ) -> Result<Value, PluginError> {
        let provider = Self::agent_provider(ctx, &q.agent)?;
        provider.check(ctx)?;
        let root = canonical(&q.root)?;
        let mut want = provider.options.clone();
        want.extend(q.want);
        let mark = Self::own_mark(ctx, &provider, std::slice::from_ref(&root)).await?;
        let key = Self::offer_key(&q.agent, &root, want.get("model"), &mark);
        let dress = |mut v: Value, exact: bool| {
            if let Some(list) = v["options"].as_array_mut() {
                for (id, value) in &want {
                    acp::choose_known(list, id, value);
                }
            }
            v["fresh"] = json!(
                exact
                    && v["at"]
                        .as_u64()
                        .is_some_and(|t| now().saturating_sub(t) < OFFER_FRESH)
            );
            v
        };
        if !q.ask {
            // Of another folder or model is better than nothing.
            let like = format!("{}\n", q.agent);
            return Ok(self.offers(ctx, |all| {
                if let Some(v) = all.get(&key) {
                    return dress(v.clone(), true);
                }
                let mut near: Vec<_> = all
                    .iter()
                    .filter(|(k, _)| k.starts_with(&like) && k.ends_with(&mark))
                    .collect();
                near.sort_by_key(|(_, v)| v["at"].as_u64());
                near.last()
                    .map_or(Value::Null, |(_, v)| dress((*v).clone(), false))
            }));
        }
        Self::check_place(ctx, &provider, &root).await?;
        let _one = self.asking.lock().await;
        let known = self.offers(ctx, |all| all.get(&key).cloned());
        if let Some(v) = known.map(|v| dress(v, true)).filter(|v| v["fresh"] == true) {
            return Ok(v);
        }
        let agent = self
            .agent(ctx, &q.agent, For::app(std::slice::from_ref(&root)))
            .await?;
        let (options, commands) = agent.offer(&root, &want).await?;
        Ok(dress(self.learn(ctx, key, &options, &commands), true))
    }

    /// Keeps the computer awake while an agent works, and only then. One that
    /// waits for the person does not count.
    async fn stay_awake(&self) {
        let Some(ctx) = self.ctx.get() else { return };
        let wanted = self.store.at_work() && ctx.setting(AWAKE) != Some(Value::Bool(false));
        let mut held = self.awake.lock().await;
        if held.is_some() && !ctx.service_alive(AWAKE_SERVICE) {
            *held = None;
        }
        if wanted == held.is_some() {
            return;
        }
        if !wanted {
            *held = None;
            let _ = ctx.stop_service(AWAKE_SERVICE, 0).await;
            return;
        }
        let Some((program, args)) = awake_command() else {
            return;
        };
        let spec = plugin_sdk::ServiceSpec {
            name: AWAKE_SERVICE.to_owned(),
            program: program.into(),
            args,
            cwd: None,
            env: std::collections::BTreeMap::new(),
            memory_bytes: None,
            log_lines: 10,
        };
        match ctx.spawn_service(spec).await {
            Ok(io) => *held = Some(io),
            Err(e) => tracing::info!(error = %e, "the computer cannot be kept awake"),
        }
    }

    /// Goes back to before words of the person: they and all after them
    /// leave the session, and the files too when `files` says so.
    async fn rewind(&self, ctx: &ModuleContext, q: StepRef) -> Result<Value, PluginError> {
        self.store.load(&q.chat);
        if self.store.need(&q.chat, |c| c.running)? {
            return Err(fail("it works; stop it first"));
        }
        let files = if q.files {
            files::back(&self.store, &q.chat, q.n)?
        } else {
            Vec::new()
        };
        let said = self.store.rewind(&q.chat, q.n)?;
        if let Some(a) = self.chat_agent(&q.chat)? {
            a.leave(&q.chat);
        }
        if !files.is_empty() {
            ctx.record(
                "ai.agent.undone",
                None,
                json!({ "chat": q.chat, "files": files }),
            )
            .await?;
        }
        Ok(json!({ "said": said, "files": files }))
    }

    /// What another account needs to go on with a session. Nothing is sent:
    /// the person reads it first.
    async fn handover(&self, ctx: &ModuleContext, q: &Handover) -> Result<Value, PluginError> {
        let (from, roots) = self
            .store
            .need(&q.chat, |c| (c.about.agent.clone(), c.about.roots()))?;
        let to = Self::agent_provider(ctx, &q.to)?;
        to.check(ctx)?;
        for r in &roots {
            Self::check_place(ctx, &to, r).await?;
        }
        // It may read on in the session only where its memory reaches.
        let may = crate::recall::for_agent(ctx, &self.store, "", &q.to, &roots).await;
        let more = may.is_ok_and(|all| all.iter().any(|m| m.id == q.chat));
        // One whose account was taken out has only its id.
        let name = Self::agent_provider(ctx, &from).map_or_else(|_| from.clone(), |p| p.name);
        let (store, chat) = (Arc::clone(&self.store), q.chat.clone());
        let text = tokio::task::spawn_blocking(move || {
            store.load(&chat);
            store.need(&chat, |c| handover::note(c, &name, more))
        })
        .await
        .map_err(|e| fail(e.to_string()))??;
        let text = text.ok_or_else(|| fail("nothing was said in this session yet"))?;
        let here = |a: &str| crate::memory::on_device(ctx, a);
        Ok(json!({ "text": text, "leaves": here(&from) && !here(&q.to) }))
    }

    pub(crate) async fn start_chat(
        &self,
        ctx: &ModuleContext,
        q: ChatStart,
    ) -> Result<Value, PluginError> {
        let id = q
            .agent
            .or_else(|| {
                ctx.setting(DEFAULT_AGENT)
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| providers::COPILOT.to_owned());
        let provider = Self::agent_provider(ctx, &id)?;
        provider.check(ctx)?;
        let root = canonical(&q.root)?;
        let also = Self::others(&root, &q.also)?;
        for r in std::iter::once(&root).chain(&also) {
            Self::check_place(ctx, &provider, r).await?;
        }
        if let Some(p) = &q.parent {
            self.store.need(p, |_| ())?;
        }
        let mut roots = vec![root.clone()];
        roots.extend(also.iter().cloned());
        let refused = rules::merged(
            ctx,
            &id,
            &roots,
            q.workspace.as_deref(),
            None,
            &Said::default(),
        )
        .refused;
        let mut want = provider.options.clone();
        want.extend(q.options);
        let chat = self.store.name("chat");
        let named = q.title.as_deref().is_some_and(|t| !t.trim().is_empty());
        self.store.add(Chat {
            about: About {
                id: chat.clone(),
                agent: id.clone(),
                root: root.clone(),
                also,
                workspace: q.workspace,
                title: q.title.map(|t| title_of(&t)).unwrap_or_default(),
                named,
                created: now(),
                used: now(),
                parent: q.parent,
                team: q.team && serve::group_on(ctx, crate::tools::TEAM),
                lasting: q.lasting,
                memory: crate::memory::Memory::of(q.memory),
                group: q.group.map(|g| title_of(&g)).filter(|g| !g.is_empty()),
                at: q.at,
                want,
                rules: q.instructions.unwrap_or_default(),
                ..About::default()
            },
            ..Chat::default()
        });
        Ok(json!({
            "chat": chat,
            "agent": id,
            "root": root,
            "instructions_refused": refused,
        }))
    }

    /// Whether one more session may work now.
    pub(crate) fn room(&self, ctx: &ModuleContext) -> bool {
        let most = ctx.setting(AT_ONCE).and_then(|v| v.as_u64());
        let most = most.filter(|n| *n > 0).unwrap_or(DEFAULT_AT_ONCE);
        (self.store.running() as u64) < most
    }

    /// Takes a session for a turn; an old one is made ready first.
    pub(crate) fn take(&self, ctx: &ModuleContext, chat: &str) -> Result<(), PluginError> {
        let most = ctx
            .setting(AT_ONCE)
            .and_then(|v| v.as_u64())
            .filter(|n| *n > 0)
            .unwrap_or(DEFAULT_AT_ONCE);
        self.store.load(chat);
        let working = self.store.running();
        self.store
            .with(chat, |c, _| {
                if c.running {
                    return Err(fail("this chat is still answering; wait or cancel it"));
                }
                if working as u64 >= most && !c.read_only {
                    return Err(fail(format!(
                        "{working} sessions work already; more at once is a setting"
                    )));
                }
                c.running = true;
                c.stop = false;
                Ok(())
            })
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?
    }

    /// One turn of a session that was taken with [`Self::take`].
    async fn turn(&self, ctx: &ModuleContext, chat: &str, say: &Say) -> Result<Value, PluginError> {
        self.store.said(chat, say);
        self.wake.notify_one();
        let done = self.talk(ctx, chat, say).await;
        self.asks.end(&self.store, chat);
        let _look = Look(&self.wake);
        // It may have been deleted meanwhile.
        let (reply, tools) = self.store.see(chat, Chat::answer).unwrap_or_default();
        match done {
            Ok((agent, stop)) => {
                self.store
                    .ended(chat, stop.as_str().unwrap_or("end_turn"), None);
                if let Some(a) = agent {
                    a.turn_done(chat, &stop, tools);
                }
                self.over(ctx, chat);
                Ok(json!({ "chat": chat, "stop_reason": stop, "reply": reply }))
            }
            Err(e) => {
                let text = match &e {
                    PluginError::Failed(m) => m.clone(),
                    other => other.to_string(),
                };
                let stopped = self.store.see(chat, |c| c.stop) == Some(true);
                let (reason, text) = if stopped {
                    ("cancelled", None)
                } else if text.starts_with(acp::SIGN_IN) {
                    ("sign_in", Some(text))
                } else {
                    ("failed", Some(text))
                };
                self.store.ended(chat, reason, text);
                self.over(ctx, chat);
                Err(e)
            }
        }
    }

    /// Tells the hooks that a turn is over.
    fn over(&self, ctx: &ModuleContext, chat: &str) {
        let Some((n, seconds, title, ended, error)) = self.store.see(chat, |c| {
            let a = &c.about;
            let (n, seconds) = (c.asked_last(), c.took());
            (
                n,
                seconds,
                a.title.clone(),
                a.ended.clone(),
                a.error.clone(),
            )
        }) else {
            return;
        };
        if hooks::here(ctx, &self.store, chat, On::End).is_empty() {
            return;
        }
        let changed = files::since(&self.store, chat, n);
        let changed: Vec<PathBuf> = changed.into_iter().map(|(f, _)| f).collect();
        let more = json!({ "ended": ended, "error": error, "files": changed, "seconds": seconds, "title": title });
        hooks::tell(ctx, &self.store, chat, On::End, more);
    }

    /// Hooks for changed files; what they find goes back to the agent, a few
    /// times at most.
    async fn mended(
        &self,
        ctx: &ModuleContext,
        agent: &Agent,
        chat: &str,
        mut stop: Value,
    ) -> Result<Value, PluginError> {
        if hooks::here(ctx, &self.store, chat, On::Edit).is_empty() {
            return Ok(stop);
        }
        for round in 0..=hooks::ROUNDS {
            let n = self.store.see(chat, Chat::asked_last).unwrap_or(0);
            let changed = files::since(&self.store, chat, n);
            let halted = self.store.see(chat, |c| c.stop) != Some(false);
            if stop != "end_turn" || halted || changed.is_empty() {
                break;
            }
            let Some(text) = hooks::edited(ctx, &self.store, chat, &changed).await else {
                agent.looked(chat).await;
                break;
            };
            agent.looked(chat).await;
            if round == hooks::ROUNDS || self.store.see(chat, |c| c.stop) != Some(false) {
                break;
            }
            let say = Say {
                text,
                by_hook: true,
                ..Say::default()
            };
            stop = agent.prompt(chat, &say).await?;
            agent.looked(chat).await;
        }
        Ok(stop)
    }

    /// Whether words could go into the turn under way.
    fn steers(&self, chat: &str, say: &Say) -> Result<bool, PluginError> {
        let works = self
            .store
            .need(chat, |c| c.running && !c.stop && c.aside.is_none())?;
        // A command of the agent is for a turn of its own.
        let words = !say.text.trim_start().starts_with('/');
        Ok(works && words && self.chat_agent(chat)?.is_some_and(|a| a.steers()))
    }

    /// Says what waits into the turn under way, which goes on with its work.
    /// Where that is not to be, the words are given back and still wait, unless
    /// somebody took them meanwhile.
    async fn say_in(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        chat: &str,
        id: u64,
    ) -> Result<(bool, Option<Say>), PluginError> {
        let Some((i, say)) = self.store.with(chat, |c, _| c.no_wait(id)).flatten() else {
            return Ok((false, None));
        };
        let heard = match self.chat_agent(chat)? {
            Some(a) if self.steers(chat, &say)? => a.steer(chat, &say).await,
            _ => Ok(false),
        };
        if let Ok(true) = heard {
            self.store.said(chat, &say);
            return Ok((true, None));
        }
        self.store.with(chat, |c, _| {
            let mut say = say.clone();
            say.soon = false;
            c.queue.insert(i.min(c.queue.len()), say);
        });
        // The turn may have ended while it was asked.
        self.next_said(ctx, chat);
        heard.map(|_| (false, Some(say)))
    }

    /// The same by itself, after a moment in which it can be taken back.
    fn say_soon(self: &Arc<Self>, ctx: &ModuleContext, chat: String, id: u64) {
        let after = ctx.setting(STEER_AFTER).and_then(|v| v.as_u64());
        let after = Duration::from_secs(after.unwrap_or(DEFAULT_STEER_AFTER).min(600));
        let (me, ctx) = (Arc::clone(self), ctx.clone());
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            if let Err(e) = me.say_in(&ctx, &chat, id).await {
                tracing::info!(error = %e, "words wait for the end of the turn");
            }
        });
    }

    /// Whether the person wants a session as full as this one compacted.
    fn too_full(&self, ctx: &ModuleContext, chat: &str) -> bool {
        let at = ctx
            .setting(COMPACT_AT)
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        at > 0
            && self.store.see(chat, |c| {
                let u = &c.about.usage;
                let (used, size) = (u["used"].as_u64(), u["size"].as_u64());
                c.about.ended.as_deref() == Some("end_turn")
                    && c.persons_words().last() != Some("/compact")
                    && size.is_some_and(|s| s > 0 && used.unwrap_or(0) * 100 >= at.min(95) * s)
                    && c.knows("compact")
            }) == Some(true)
    }

    /// Takes a session for a command that the app gives, not the person.
    async fn aside(
        &self,
        ctx: &ModuleContext,
        chat: &str,
        name: &str,
        hidden: bool,
    ) -> Result<String, PluginError> {
        let (id, roots) = self
            .store
            .need(chat, |c| (c.about.agent.clone(), c.about.roots()))?;
        let provider = Self::agent_provider(ctx, &id)?;
        for root in &roots {
            Self::check_place(ctx, &provider, root).await?;
        }
        self.store
            .with(chat, |c, _| {
                if c.running {
                    return Err(fail("the agent is at work; try again when it is done"));
                }
                if c.about.session.is_none() {
                    return Err(fail("nothing was said in this session yet"));
                }
                if !c.knows(name) {
                    return Err(fail(format!("this agent has no command /{name}")));
                }
                c.running = true;
                c.stop = false;
                c.aside = hidden.then(String::new);
                Ok(())
            })
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))??;
        self.wake.notify_one();
        let before = self
            .store
            .see(chat, |c| c.about.usage["used"].as_u64().unwrap_or(0));
        let done = async {
            let agent = self.chat_runs(ctx, &id, chat, &roots).await?;
            let _busy = agent.peer().busy();
            agent.open(chat).await?;
            agent.give(chat, &format!("/{name}")).await
        }
        .await;
        let told = self
            .store
            .see(chat, |c| c.aside.clone())
            .flatten()
            .unwrap_or_default();
        let reason = match &done {
            Ok(r) if !hidden => r.as_str().unwrap_or("end_turn").to_owned(),
            _ => "end_turn".to_owned(),
        };
        self.store.rest(chat, &reason);
        if done.is_ok() && name == "compact" && self.store.holds_less(chat, before.unwrap_or(0)) {
            hooks::tell(ctx, &self.store, chat, On::Compacted, json!({}));
        }
        self.wake.notify_one();
        done.map(|_| told)
    }

    /// Has the agent put a session into a summary.
    async fn compact(&self, ctx: &ModuleContext, chat: &str) -> Result<(), PluginError> {
        hooks::tell(ctx, &self.store, chat, On::Compact, json!({}));
        self.aside(ctx, chat, "compact", false).await.map(|_| ())
    }

    /// What was said meanwhile goes on now.
    fn next_said(self: &Arc<Self>, ctx: &ModuleContext, chat: &str) {
        let next = self.store.with(chat, |c, _| {
            (!c.running && !c.queue.is_empty()).then(|| {
                c.running = true;
                c.queue.remove(0)
            })
        });
        if let Some(say) = next.flatten() {
            self.go(ctx, chat.to_owned(), say);
        }
    }

    /// Asks the agent what fills its memory of a session.
    async fn fills(&self, ctx: &ModuleContext, chat: &str) -> Result<Value, PluginError> {
        self.store.load(chat);
        let text = self.aside(ctx, chat, "context", true).await?;
        let text = text.trim();
        if text.is_empty() {
            return Err(fail("the agent did not tell what fills its memory"));
        }
        let groups = crate::fills::read(text);
        let fills = self.store.with(chat, |c, _| {
            // The words are only needed where they could not be read.
            let words = if groups.is_empty() { text } else { "" };
            c.about.fills = json!({
                "at": now(), "used": c.about.usage["used"], "groups": groups, "text": words,
            });
            c.about.fills.clone()
        });
        self.store.save(chat);
        Ok(fills.unwrap_or(Value::Null))
    }

    /// The program that a session talks to.
    async fn chat_runs(
        &self,
        ctx: &ModuleContext,
        id: &str,
        chat: &str,
        roots: &[PathBuf],
    ) -> Result<Arc<Agent>, PluginError> {
        let model = self
            .store
            .see(chat, |c| c.about.want.get("model").cloned())
            .flatten();
        let of = For {
            chat: Some(chat),
            roots,
            model: model.as_ref(),
        };
        self.agent(ctx, id, of).await
    }

    async fn talk(
        &self,
        ctx: &ModuleContext,
        chat: &str,
        say: &Say,
    ) -> Result<(Option<Arc<Agent>>, Value), PluginError> {
        let (id, roots) = self
            .store
            .need(chat, |c| (c.about.agent.clone(), c.about.roots()))?;
        let provider = Self::agent_provider(ctx, &id)?;
        for root in &roots {
            Self::check_place(ctx, &provider, root).await?;
        }
        let agent = self.chat_runs(ctx, &id, chat, &roots).await?;
        // From here on the idle clock does not stop it.
        let _busy = agent.peer().busy();
        agent.open(chat).await?;
        files::begin(ctx, &self.store, chat, &roots).await;
        if self.store.see(chat, |c| c.stop) == Some(true) {
            return Ok((None, json!("cancelled")));
        }
        // What one agent tells another is no word of the person.
        let from_agents = self.hears_agents(chat);
        if !say.by_hook && !from_agents {
            crate::memory::hear(ctx, &self.store, chat, &say.text, self.in_swarm(chat)).await;
        }
        let stop = match self.asks.logs.along(chat, Tell::of(ctx)) {
            // Only the agent reads it; the conversation shows what was said.
            Some(text) => {
                let mut say = say.clone();
                say.pieces.push(Piece {
                    title: crate::session::LOGS.to_owned(),
                    text,
                    at: None,
                });
                agent.prompt(chat, &say).await
            }
            None => agent.prompt(chat, say).await,
        };
        agent.looked(chat).await;
        crate::memory::after(ctx, &self.store, chat, self.in_swarm(chat)).await;
        let stop = match stop {
            Ok(s) => self.mended(ctx, &agent, chat, s).await,
            e => e,
        };
        let mark = Self::own_mark(ctx, &provider, &roots[..1])
            .await
            .unwrap_or_default();
        let offered = self.store.see(chat, |c| {
            let model = c.about.want.get("model");
            (
                Self::offer_key(&id, &c.about.root, model, &mark),
                c.about.options.clone(),
                c.about.commands.clone(),
            )
        });
        if let Some((key, options, commands)) = offered.filter(|(_, o, _)| !o.is_empty()) {
            self.learn(ctx, key, &options, &commands);
        }
        Ok((Some(agent), stop?))
    }

    /// Turns that nobody waits for: this one and those that queue behind it.
    pub(crate) fn go(self: &Arc<Self>, ctx: &ModuleContext, chat: String, say: Say) {
        let (me, ctx) = (Arc::clone(self), ctx.clone());
        tokio::spawn(async move {
            let mut next = Some(say);
            while let Some(say) = next.take() {
                me.name_beside(&ctx, &chat);
                if let Err(e) = me.turn(&ctx, &chat, &say).await {
                    tracing::info!(error = %e, "a turn of an agent failed");
                    break;
                }
                if me.too_full(&ctx, &chat)
                    && let Err(e) = me.compact(&ctx, &chat).await
                {
                    tracing::info!(error = %e, "a session was not compacted");
                }
                next = me
                    .store
                    .with(&chat, |c, _| {
                        let halted = c.about.ended.as_deref() != Some("end_turn");
                        if c.running || halted || c.queue.is_empty() {
                            return None;
                        }
                        c.running = true;
                        Some(c.queue.remove(0))
                    })
                    .flatten();
            }
            me.rested(&ctx, &chat).await;
            me.learn_later(&ctx, &chat);
        });
    }

    /// Gives a new session its name while the first turn goes on. Claude Code
    /// names its sessions itself.
    fn name_beside(self: &Arc<Self>, ctx: &ModuleContext, chat: &str) {
        let without = self.store.see(chat, |c| {
            let a = &c.about;
            !a.named && !a.titled && !c.read_only && a.parent.is_none() && a.turns < NAME_TURNS
        });
        if without != Some(true) || ctx.setting(NAMES) == Some(json!(false)) {
            return;
        }
        let (me, ctx, chat) = (Arc::clone(self), ctx.clone(), chat.to_owned());
        let mut names = lock(&self.names);
        while names.try_join_next().is_some() {}
        names.spawn(async move {
            // The turn goes first: only once it is answered a second question is asked.
            let mut begun = false;
            for _ in 0..400 {
                match me.store.see(&chat, |c| (c.answered(), c.running)) {
                    Some((true, _)) => {
                        begun = true;
                        break;
                    }
                    Some((false, true)) => tokio::time::sleep(Duration::from_millis(300)).await,
                    _ => return,
                }
            }
            if !begun {
                return;
            }
            let tells = |c: &Chat| {
                let said: Vec<String> = c.persons_words().map(str::to_owned).collect();
                (c.about.agent.clone(), naming::tells(&said))
            };
            let Some((agent, true)) = me.store.see(&chat, tells) else {
                return;
            };
            if Self::agent_provider(&ctx, &agent).is_ok_and(|p| p.vendor == Vendor::Claude) {
                return;
            }
            if let Err(e) = me.name(&ctx, &chat, false).await {
                tracing::info!(error = %e, "a session keeps its first words as its name");
            }
        });
    }

    /// Asks the agent of a session for a name. One that the person or the
    /// agent gave meanwhile stays, unless the person `wished` for a new one.
    async fn name(
        &self,
        ctx: &ModuleContext,
        chat: &str,
        wished: bool,
    ) -> Result<Value, PluginError> {
        self.store.load(chat);
        let (agent, root, said) = self.store.need(chat, |c| {
            let said: Vec<String> = c.persons_words().map(str::to_owned).collect();
            (c.about.agent.clone(), c.about.root.clone(), said)
        })?;
        if said.is_empty() {
            return Err(fail("nothing was said in this session yet"));
        }
        let ask = naming::question(&said);
        // Nobody stops this one: it ends by itself in time.
        let halt = tokio::sync::Notify::new();
        let at = now();
        let model = self.quick_model(ctx, NAMES_BY, &agent, &root).await;
        let quick = model.map(|m| json!(m.0));
        let again = quick.is_some();
        let mut answer = self
            .ask_once(ctx, &agent, root.clone(), quick, ask.clone(), &halt)
            .await;
        if answer.is_err() && again && now().saturating_sub(at) < SOON {
            answer = self.ask_once(ctx, &agent, root, None, ask, &halt).await;
        }
        let Some(name) = answer?.as_deref().and_then(naming::meant) else {
            return Err(fail("the agent gave no name"));
        };
        let title = self
            .store
            .with(chat, |c, _| {
                if wished || !(c.about.named || c.about.titled) {
                    c.about.title.clone_from(&name);
                    c.about.titled = true;
                    c.about.named = wished;
                }
                c.about.title.clone()
            })
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
        self.store.save(chat);
        Ok(json!({ "title": title }))
    }

    /// Looks after attached logs as long as there are any.
    fn watch_logs(self: &Arc<Self>, ctx: &ModuleContext) {
        const PACE: std::time::Duration = std::time::Duration::from_secs(2);
        if !self.asks.logs.to_watch() {
            return;
        }
        let (me, ctx) = (Arc::clone(self), ctx.clone());
        let work = tokio::spawn(async move {
            let logs = &me.asks.logs;
            while logs.look(&ctx).await {
                if Tell::of(&ctx) == Tell::Itself {
                    for (chat, text) in logs.to_tell() {
                        let free = me.take(&ctx, &chat).is_ok();
                        logs.went(&chat, free);
                        if free {
                            let say = Say {
                                text,
                                ..Say::default()
                            };
                            me.go(&ctx, chat, say);
                        }
                    }
                }
                tokio::time::sleep(PACE).await;
            }
        });
        *lock(&self.watcher) = Some(work);
    }

    pub(crate) fn cancel(&self, chat: &str) -> Result<Value, PluginError> {
        let back: Vec<Say> = self
            .store
            .with(chat, |c, _| {
                c.stop = c.running;
                std::mem::take(&mut c.queue)
            })
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
        self.asks.end(&self.store, chat);
        if let Some(a) = self.chat_agent(chat)? {
            a.cancel(chat)?;
        }
        // What waited is given back, not lost and not sent.
        Ok(json!({ "cancelled": true, "waiting": back }))
    }

    // --- accounts ------------------------------------------------------------

    fn accounts(&self, ctx: &ModuleContext) -> Value {
        let policy = ctx.setting(providers::ALLOWED);
        let (agents, tools) = (ctx.data_dir("agents"), ctx.data_dir("toolchains"));
        let running = lock(&self.agents).clone();
        let list: Vec<Value> = providers::agents(|k| ctx.setting(k))
            .iter()
            .map(|p| {
                let program = p.program(tools.as_deref());
                let tool = p.tool(tools.as_deref());
                let programs: Vec<&Path> =
                    program.iter().chain(&tool).map(PathBuf::as_path).collect();
                let run = tool
                    .as_deref()
                    .filter(|_| p.connection.is_none())
                    .map(|t| format!("{} {}", kinds::in_shell(t), p.vendor.sign_in()));
                let below = format!("{}/", p.id);
                let live = running.get(&p.id).or_else(|| {
                    let of_it = |(k, a): &(&String, &Arc<Agent>)| {
                        k.starts_with(&below) && a.peer().alive(ctx)
                    };
                    running.iter().find(of_it).map(|(_, a)| a)
                });
                json!({
                    "id": p.id,
                    "vendor": p.vendor,
                    "vendor_title": p.vendor.title(),
                    "name": p.name,
                    "own_sign_in": p.own_sign_in,
                    // Whether there can be another sign-in beside this one.
                    "several": p.vendor.home().is_some(),
                    "only_in": p.only_in,
                    "options": p.options,
                    "allowed": p.allowed(policy.clone()),
                    "connection": p.connection.as_deref().map(|c| own_agent::describe(ctx, c)),
                    "program": program,
                    "needs": p.vendor.speaks(),
                    "tool": tool,
                    "needs_tool": p.vendor.tool(),
                    "offer": p.command.is_none().then(|| p.vendor.offer(
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                    )).flatten(),
                    "sign_in": run.map(|run| json!({
                        "run": run,
                        "env": p.environment(agents.as_deref(), &programs),
                    })),
                    "running": live.is_some_and(|a| a.peer().alive(ctx)),
                    "methods": live.map(|a| a.status(ctx)["auth_methods"].clone()),
                })
            })
            .collect();
        json!({ "accounts": list, "default": ctx.setting(DEFAULT_AGENT) })
    }

    /// Asks the vendor's program who is signed in.
    async fn check_account(&self, ctx: &ModuleContext, id: &str) -> Result<Value, PluginError> {
        let p = Self::agent_provider(ctx, id)?;
        p.check(ctx)?;
        if let Some(c) = &p.connection {
            // There is no account; a key is there or it is not.
            let (c, _) = own::usable(ctx, c).map_err(fail)?;
            let has = crate::own_book::has_key(ctx, c.id.clone()).await;
            return Ok(json!({
                "signed_in": if c.kind.needs_key() { has } else { Some(true) }, "key": has,
            }));
        }
        let tools = ctx.data_dir("toolchains");
        let (Some(words), Some(tool)) = (p.vendor.signed(), p.tool(tools.as_deref())) else {
            return Ok(json!({ "signed_in": null }));
        };
        let env = p.environment(ctx.data_dir("agents").as_deref(), &[&tool]);
        // Set by a file, it also decides whose sign-in counts.
        let address = reach::address(p.vendor, &env, None).filter(|a| a.from.is_some());
        let r = ctx
            .run_job(plugin_sdk::JobSpec {
                name: format!("agent-who-{id}"),
                args: words.iter().map(|w| (*w).to_owned()).collect(),
                cwd: None,
                env,
                program: tool,
                timeout_ms: 20_000,
                memory_bytes: Self::memory(ctx),
                tail_lines: 60,
            })
            .await?;
        if r.timed_out {
            return Ok(json!({ "signed_in": null }));
        }
        let mut who = kinds::who(p.vendor, r.success(), &r.output);
        who["address"] = json!(address);
        Ok(who)
    }

    /// Gets an agent's program after the person said yes.
    async fn get_agent(&self, ctx: &ModuleContext, q: &Get) -> Result<Value, PluginError> {
        let p = Self::agent_provider(ctx, &q.agent)?;
        p.check(ctx)?;
        let offer = p
            .vendor
            .offer(std::env::consts::OS, std::env::consts::ARCH)
            .ok_or_else(|| fail(format!("{} cannot be got for this system", p.name)))?;
        if !q.confirm {
            return Ok(json!({ "got": false, "offer": offer }));
        }
        let _one = self.getting.lock().await;
        let tc = ctx
            .data_dir("toolchains")
            .ok_or_else(|| fail("there is no folder for programs"))?;
        let dest = kinds::dest(&tc, p.vendor, offer.version);
        if kinds::got(&tc, p.vendor).is_some() {
            return Ok(json!({ "got": true, "offer": offer }));
        }
        if offer.sha256.is_empty() {
            self.get_by_npm(ctx, p.vendor, &offer.file, &dest).await?;
        } else {
            let format = core_fetch::Format::of(&offer.file)
                .ok_or_else(|| fail(format!("{} is no archive", offer.file)))?;
            let archive = tc.join(".downloads").join(&offer.file);
            let allow = only_from_github(&offer.url);
            let (url, sha, to) = (offer.url.clone(), offer.sha256, dest.clone());
            mod_toolchains::blocking(move || {
                let r = core_fetch::Fetcher::new(&mod_toolchains::user_agent())
                    .download(&url, &archive, sha, MAX_AGENT_BYTES, &allow)
                    .and_then(|_| {
                        core_fetch::install(&archive, format, &to, core_fetch::Limits::default())
                    });
                let _ = std::fs::remove_file(&archive);
                r
            })
            .await?;
        }
        if kinds::got(&tc, p.vendor).is_none() {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(fail(format!(
                "{} did not contain the program; nothing was installed",
                offer.file
            )));
        }
        ctx.record(
            "ai.agent.got",
            None,
            json!({ "vendor": p.vendor, "version": offer.version, "file": offer.file, "sha256": offer.sha256 }),
        )
        .await?;
        Ok(json!({ "got": true, "offer": offer }))
    }

    async fn get_by_npm(
        &self,
        ctx: &ModuleContext,
        vendor: kinds::Vendor,
        package: &str,
        dest: &Path,
    ) -> Result<(), PluginError> {
        let npm = kinds::find("npm").ok_or_else(|| {
            fail("npm is needed to get this and is not on this computer; install Node.js first")
        })?;
        // A Codex that is here already is used; it is large.
        let mut own = false;
        if let Some(codex) = kinds::find("codex").filter(|_| vendor == kinds::Vendor::Codex) {
            let r = ctx
                .run_job(plugin_sdk::JobSpec {
                    name: "agent-version".to_owned(),
                    args: vec!["--version".to_owned()],
                    cwd: None,
                    env: [("PATH".to_owned(), kinds::path_with(&[&codex]))].into(),
                    program: codex,
                    timeout_ms: 20_000,
                    memory_bytes: None,
                    tail_lines: 20,
                })
                .await?;
            own = r.success()
                && kinds::version(&r.output.join("\n")).is_some_and(|v| v >= kinds::CODEX_AT_LEAST);
        }
        std::fs::create_dir_all(dest).map_err(|e| fail(format!("{}: {e}", dest.display())))?;
        let mut args: Vec<String> = ["install", "--prefix"].map(str::to_owned).into();
        args.push(dest.to_string_lossy().into_owned());
        args.extend(
            ["--ignore-scripts", "--no-audit", "--no-fund", "--no-save"].map(str::to_owned),
        );
        if own {
            args.push("--omit=optional".to_owned());
        }
        args.push(package.to_owned());
        let r = ctx
            .run_job(plugin_sdk::JobSpec {
                name: "agent-get".to_owned(),
                args,
                cwd: Some(dest.to_path_buf()),
                env: [("PATH".to_owned(), kinds::path_with(&[&npm]))].into(),
                program: npm,
                timeout_ms: millis(NPM_TIMEOUT),
                memory_bytes: None,
                tail_lines: 30,
            })
            .await?;
        if r.success() {
            return Ok(());
        }
        let _ = std::fs::remove_dir_all(dest);
        Err(fail(format!(
            "npm could not get {package}:\n{}",
            r.output.join("\n")
        )))
    }

    /// Deletes the sign-in of an account that has its own.
    async fn forget_account(&self, ctx: &ModuleContext, id: &str) -> Result<Value, PluginError> {
        if !providers::valid_id(id) {
            return Err(fail(format!("`{id}` is no account")));
        }
        self.drop_agent(ctx, id).await;
        let dir = ctx
            .data_dir("agents")
            .ok_or_else(|| fail("there is no folder for accounts"))?
            .join("accounts")
            .join(id);
        let there = dir.exists();
        if there {
            std::fs::remove_dir_all(&dir).map_err(|e| fail(format!("{}: {e}", dir.display())))?;
        }
        Ok(json!({ "forgotten": there }))
    }

    async fn stop_idle(&self) {
        let Ok(ctx) = self.ctx() else { return };
        let old = lock(&self.spare).take_if(|s| now().saturating_sub(s.at) >= SPARE);
        self.give_up(old);
        let limit = self.idle();
        let copilot_idle = {
            let slot = self.copilot.lock().await;
            slot.as_ref()
                .is_some_and(|s| s.peer().idle() >= limit || !s.peer().alive(ctx))
        };
        if copilot_idle && let Some(s) = self.copilot.lock().await.take() {
            tracing::info!("stopping the idle Copilot language server");
            s.peer().stop(ctx, true).await;
        }
        let all: Vec<(String, Arc<Agent>)> = lock(&self.agents)
            .iter()
            .map(|(k, a)| (k.clone(), Arc::clone(a)))
            .collect();
        // Looked up once, and only when one could go.
        let mut programs = None;
        for (id, a) in all {
            let gone = !a.peer().alive(ctx);
            let idle = a.peer().idle() >= limit && !a.runs_commands();
            let unused = if gone { Vec::new() } else { a.unused(limit) };
            if !gone && !idle && unused.is_empty() {
                continue;
            }
            if programs.is_none() {
                programs = Some(crate::rest::programs().await);
            }
            let known = programs.as_ref().and_then(Option::as_ref);
            // It may have been given something to do while we looked.
            if gone
                || (a.peer().idle() >= limit && idle && !known.is_some_and(|p| a.busy_behind(p)))
            {
                tracing::info!(agent = %id, "stopping an idle agent");
                self.drop_one(ctx, &id).await;
                continue;
            }
            let (Some(known), Some(top)) = (known, a.peer().pid) else {
                continue;
            };
            for (chat, session) in unused {
                if !crate::rest::works(known, top, &session)
                    && a.put_to_rest(&chat, &session, limit).await
                {
                    tracing::info!(agent = %id, chat, "a session that nobody uses is at rest");
                }
            }
        }
    }

    async fn stop_all(&self) {
        // Nobody waits for the name of a session when the app ends.
        lock(&self.names).abort_all();
        let Ok(ctx) = self.ctx() else { return };
        if let Some(s) = self.copilot.lock().await.take() {
            s.peer().stop(ctx, true).await;
        }
        let ids: Vec<String> = lock(&self.agents).keys().cloned().collect();
        for id in ids {
            self.drop_one(ctx, &id).await;
        }
    }

    async fn providers(&self, ctx: &ModuleContext) -> Value {
        let policy = ctx.setting(providers::ALLOWED);
        let mut list = vec![providers::completion(|k| ctx.setting(k))];
        list.extend(providers::agents(|k| ctx.setting(k)));
        let running_copilot = self
            .copilot
            .lock()
            .await
            .as_ref()
            .is_some_and(|s| s.peer().alive(ctx));
        let agents = lock(&self.agents).clone();
        let out: Vec<Value> = list
            .iter()
            .map(|p| {
                let mut v = p.describe(p.allowed(policy.clone()));
                v["running"] = json!(match p.kind {
                    Kind::Completion => running_copilot,
                    Kind::Agent => agents.iter().any(|(k, a)| {
                        k.split('/').next() == Some(p.id.as_str()) && a.peer().alive(ctx)
                    }),
                });
                v
            })
            .collect();
        json!({
            "providers": out,
            "policy": policy,
            "policy_locked": ctx.setting_locked(providers::ALLOWED),
        })
    }

    /// The account that does something for Git, if one is to.
    fn chosen_agent(
        ctx: &ModuleContext,
        key: &str,
        what: &str,
        asked: Option<&str>,
    ) -> Result<Option<String>, PluginError> {
        let set = ctx
            .setting(key)
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|s| !s.is_empty());
        if let (Some(set), Some(asked)) = (&set, asked)
            && set != asked
            && ctx.setting_locked(key)
        {
            return Err(fail(if set == NO_AGENT {
                format!("your organisation lets no agent {what}")
            } else {
                format!("your organisation has `{set}` {what}")
            }));
        }
        Ok(asked.map(str::to_owned).or(set).filter(|a| a != NO_AGENT))
    }

    /// Marks a repository as asked about, until the answer is dropped.
    fn begin<'a>(
        halts: &'a Mutex<Halts>,
        root: &Path,
        busy: &str,
    ) -> Result<(Arc<tokio::sync::Notify>, Going<'a>), PluginError> {
        let halt = Arc::new(tokio::sync::Notify::new());
        let mut all = lock(halts);
        if all.contains_key(root) {
            return Err(fail(busy));
        }
        all.insert(root.to_owned(), Arc::clone(&halt));
        drop(all);
        Ok((halt, Going(halts, root.to_owned())))
    }

    async fn draft(&self, ctx: &ModuleContext, d: Draft) -> Result<Value, PluginError> {
        let agent_id = Self::chosen_agent(
            ctx,
            COMMIT_AGENT,
            "write commit messages",
            d.agent.as_deref(),
        )?;
        let mut summary = d.summary.clone().filter(|s| !s.trim().is_empty());
        let mut source = if summary.is_some() { "given" } else { "rules" };
        let mut bullets = Vec::new();
        let mut note = None;
        if summary.is_none()
            && let Some(id) = &agent_id
        {
            let diff = ctx
                .invoke(
                    "git.diff",
                    json!({ "root": d.root, "staged": true, "context": 2 }),
                )
                .await?;
            let text = commit::render_diff(&diff, commit::DIFF_BUDGET);
            if text.trim().is_empty() {
                return Err(fail("nothing is staged"));
            }
            let root = canonical(Path::new(&d.root))?;
            let (halt, _going) = Self::begin(
                &self.drafts,
                &root,
                "a message for this repository is being written",
            )?;
            let wish = Self::wish(ctx, &d).await;
            match self
                .ask_once(
                    ctx,
                    id,
                    root,
                    ctx.setting(COMMIT_MODEL),
                    commit::prompt(&text, &wish),
                    &halt,
                )
                .await
            {
                Ok(None) => return Ok(json!({ "stopped": true })),
                Ok(Some(said)) => match commit::written(&said, wish.body) {
                    Some(w) => {
                        summary = Some(w.title);
                        bullets = w.bullets;
                        source = "agent";
                    }
                    None => {
                        note = Some(format!(
                            "agent `{id}` gave no usable summary; the rules' fallback was used"
                        ));
                    }
                },
                Err(e) => {
                    note = Some(format!(
                        "agent `{id}` could not write a summary ({e}); the rules' fallback was used"
                    ));
                }
            }
        }
        let co = if d.co_author && source == "agent" {
            agent_id.as_deref()
        } else {
            None
        };
        let ask = commit::template_params(
            &d.root,
            summary.as_deref(),
            &bullets,
            d.ticket_title.as_deref(),
            co,
        );
        let mut out = ctx.invoke("git.commit_template", ask).await?;
        commit::put_body(&mut out, &bullets);
        out["summary_source"] = json!(source);
        if source == "agent" {
            out["agent"] = json!(agent_id);
        }
        if let Some(n) = note {
            out["note"] = json!(n);
        }
        Ok(out)
    }

    /// What the agent is told besides the change. What cannot be read is left out.
    async fn wish(ctx: &ModuleContext, d: &Draft) -> commit::Wish {
        let rules = ctx.invoke("git.commit_rules", json!({ "root": d.root }));
        let log = ctx.invoke("git.log", json!({ "root": d.root, "limit": commit::LAST }));
        let (rules, log) = tokio::join!(rules, log);
        let status = ctx.invoke("git.status", json!({ "root": d.root })).await;
        let words = ctx
            .setting(COMMIT_WORDS)
            .and_then(|v| v.as_str().map(|s| s.trim().to_owned()));
        commit::Wish {
            ticket_title: d.ticket_title.clone(),
            branch: status
                .ok()
                .and_then(|s| s["branch"].as_str().map(str::to_owned)),
            ruled: rules.is_ok_and(|r| r["rules"]["active"] == true),
            last: log
                .ok()
                .and_then(|l| l["commits"].as_array().cloned())
                .into_iter()
                .flatten()
                .filter_map(|c| c["subject"].as_str().map(str::to_owned))
                .collect(),
            begun: d.begun.clone().filter(|b| !b.trim().is_empty()),
            body: commit::Body::of(ctx.setting(COMMIT_BODY).as_ref()),
            words: words.filter(|w| !w.is_empty()),
        }
    }

    /// Asks an agent one question in a session that only reads and is
    /// forgotten. `None` when the person did not want to wait.
    pub(crate) async fn ask_once(
        &self,
        ctx: &ModuleContext,
        agent_id: &str,
        root: PathBuf,
        model: Option<Value>,
        question: String,
        halt: &tokio::sync::Notify,
    ) -> Result<Option<String>, PluginError> {
        let provider = Self::agent_provider(ctx, agent_id)?;
        Self::check_place(ctx, &provider, &root).await?;
        // Its program is not dropped half started: a stop is seen right after.
        let roots = [root];
        let agent = self.agent(ctx, agent_id, For::app(&roots)).await?;
        let [root] = roots;
        let mut want = provider.options.clone();
        if let Some(m) = model.filter(|m| m.as_str().is_some_and(|m| !m.is_empty())) {
            want.insert("model".to_owned(), m);
        }
        let chat = self.store.name("chat");
        self.store.add(Chat {
            about: About {
                id: chat.clone(),
                agent: agent_id.to_owned(),
                root,
                want,
                ..About::default()
            },
            read_only: true,
            running: true,
            ..Chat::default()
        });
        let say = Say {
            text: question,
            ..Say::default()
        };
        let work = tokio::time::timeout(SUMMARY_TIMEOUT, async {
            agent.open(&chat).await?;
            agent.prompt(&chat, &say).await
        });
        let answer = tokio::select! {
            a = work => Some(a),
            () = halt.notified() => None,
        };
        let reply = self.store.see(&chat, Chat::answer).unwrap_or_default().0;
        agent.end(&chat);
        self.store.forget(&chat);
        let Some(answer) = answer else {
            return Ok(None);
        };
        answer.map_err(|_| fail("no answer in time"))??;
        Ok(Some(reply))
    }

    /// Words in a terminal become one command to look at (ADR-0109).
    async fn line(&self, ctx: &ModuleContext, q: line::Ask) -> Result<Value, PluginError> {
        if q.say.trim().is_empty() {
            return Err(fail("say what the command is to do"));
        }
        if q.output.is_some() && ctx.setting(TERM_OUTPUT) == Some(json!(false)) {
            return Err(fail("the output of terminals is not to be sent to agents"));
        }
        let Some(id) =
            Self::chosen_agent(ctx, TERM_AGENT, "help in terminals", q.agent.as_deref())?
        else {
            return Err(fail("no agent is chosen for terminals"));
        };
        let root = canonical(Path::new(&q.root))?;
        let (halt, _going) = Self::begin(&self.lines, &terminal(q.id), "it is thinking already")?;
        let at = now();
        let mut model = tokio::select! {
            m = self.quick_model(ctx, TERM_BY, &id, &root) => m,
            () = halt.notified() => return Ok(json!({ "stopped": true })),
        };
        let words = ctx
            .setting(&format!("{TERM_BY}.{id}.words"))
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|w| !w.trim().is_empty())
            .unwrap_or_else(|| line::WORDS.to_owned());
        let ask = line::question(&q, &words, &root);
        let mut said = self
            .ask_once(
                ctx,
                &id,
                root.clone(),
                model.as_ref().map(|m| json!(m.0)),
                ask.clone(),
                &halt,
            )
            .await;
        // The one we chose may not be in the person's plan: then their usual one.
        let ours = ctx
            .setting(&format!("{TERM_BY}.{id}.model"))
            .is_none_or(|m| m == "");
        if said.is_err() && ours && model.is_some() && now().saturating_sub(at) < SOON {
            model = None;
            said = self
                .ask_once(ctx, &id, root.clone(), None, ask, &halt)
                .await;
        }
        let mut kept = Asked {
            ask: self.store.name("ask"),
            at,
            ms: now().saturating_sub(at),
            agent: id.clone(),
            model: model.map(|m| m.1).unwrap_or_default(),
            root: root.to_string_lossy().into_owned(),
            say: q.say.trim().to_owned(),
            output: q.output.is_some(),
            ..Asked::default()
        };
        let answer = match said {
            Ok(None) => {
                kept.stopped = true;
                Ok(json!({ "stopped": true }))
            }
            Ok(Some(said)) => match line::meant(&said) {
                Some(Line::Command { command, about }) => {
                    kept.command.clone_from(&command);
                    kept.about.clone_from(&about);
                    Ok(json!({ "command": command, "about": about, "by": id }))
                }
                Some(Line::Says(t)) => {
                    kept.says.clone_from(&t);
                    Ok(json!({ "says": t, "by": id }))
                }
                None => Err(fail(format!(
                    "`{id}` gave no command that can be used; try other words"
                ))),
            },
            Err(e) => Err(e),
        };
        if let Err(e) = &answer {
            kept.failed = true;
            kept.says = e.to_string();
        }
        // The ledger is for ever: it gets no words of the person and no command.
        let told = json!({
            "agent": kept.agent, "model": kept.model, "ms": kept.ms, "output": kept.output,
            "failed": kept.failed, "stopped": kept.stopped,
        });
        let ask = kept.ask.clone();
        self.past.add(kept);
        if let Err(e) = ctx.record("ai.terminal.asked", None, told).await {
            tracing::warn!("a question in a terminal is not in the ledger: {e}");
        }
        answer.map(|mut a| {
            a["ask"] = json!(ask);
            a
        })
    }

    /// The model for small questions: the value and its name. What the
    /// person or the organisation chose, else the quickest the account offers;
    /// `None` for the account's own choice.
    pub(crate) async fn quick_model(
        &self,
        ctx: &ModuleContext,
        by: &str,
        id: &str,
        root: &Path,
    ) -> Option<(String, String)> {
        let set = ctx
            .setting(&format!("{by}.{id}.model"))
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        if set == USUAL_MODEL {
            return None;
        }
        let ask = |ask| OptionsOf {
            agent: id.to_owned(),
            root: root.to_owned(),
            want: serde_json::Map::new().into_iter().collect(),
            ask,
        };
        let mut offer = self.options_of(ctx, ask(false)).await.unwrap_or_default();
        if !set.is_empty() {
            let name = named(&offer["options"], &set).unwrap_or_else(|| set.clone());
            return Some((set, name));
        }
        // Of one's own models the person chose one; another is not taken by itself.
        if Self::agent_provider(ctx, id).is_ok_and(|p| p.connection.is_some()) {
            return None;
        }
        // Never heard what it offers: asked once, then it is known.
        if offer.is_null() {
            offer = self.options_of(ctx, ask(true)).await.unwrap_or_default();
        }
        quick::quickest(offer["options"].as_array().map_or(&[], Vec::as_slice))
    }

    /// Whether GitHub's own program suggests for an account: one that asks a
    /// connection of one's own never does so.
    fn by_github(ctx: &ModuleContext, id: &str) -> Result<bool, PluginError> {
        let p = Self::agent_provider(ctx, id)?;
        Ok(p.vendor == Vendor::Copilot && p.connection.is_none() && has_copilot_ls(ctx))
    }

    /// Who suggests code in a folder, if anybody.
    fn suggester(ctx: &ModuleContext, asked: Option<&str>) -> Result<Option<String>, PluginError> {
        Self::chosen_agent(ctx, SUGGEST_AGENT, "suggest code", asked)
    }

    /// Code for the place of the cursor (ADR-0111). A newer question ends an older one.
    async fn suggest(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        q: suggest::Ask,
    ) -> Result<Value, PluginError> {
        let nothing = |why: &str| Ok(json!({ "text": null, "why": why }));
        let Some(id) = Self::suggester(ctx, q.agent.as_deref())? else {
            return nothing("off");
        };
        // Copilot has a program of its own for this, made to be asked while one types.
        let own = Self::by_github(ctx, &id)?;
        // Switched on for this file by the person, where the organisation leaves it to them.
        let wished = q.wished && !ctx.setting_locked(SUGGEST_WHEN);
        if !q.invoked && !wished && !by_itself(ctx, &q.path, own) {
            return nothing("off");
        }
        if suggest::secret(&q.path) {
            return nothing("secret");
        }
        let at = suggest::offset(&q.text, q.line, q.character)
            .ok_or_else(|| fail("the cursor is not in the text"))?;
        let halt = Arc::new(tokio::sync::Notify::new());
        let mine = self
            .suggested
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some((_, older)) = lock(&self.suggesting).replace((mine, Arc::clone(&halt))) {
            older.notify_one();
        }
        let root = canonical(&q.root)?;
        if own {
            Self::check_github(ctx, &root).await?;
            return self.by_copilot(ctx, &id, &root, q).await;
        }
        let begun = now();
        let work = async {
            let spare = self.spare_for(ctx, &id, &root).await?;
            let agent = Arc::clone(&spare.agent);
            self.store.with(&spare.chat, |c, _| c.running = true);
            let ask = Say {
                text: suggest::question(&q, at),
                ..Say::default()
            };
            let said = tokio::time::timeout(SUMMARY_TIMEOUT, agent.prompt(&spare.chat, &ask)).await;
            let answer = self
                .store
                .see(&spare.chat, Chat::answer)
                .unwrap_or_default()
                .0;
            said.map_err(|_| fail("no answer in time"))??;
            Ok::<_, PluginError>((answer, spare.model.clone()))
        };
        let done = tokio::select! {
            r = work => Some(r),
            () = halt.notified() => None,
        };
        lock(&self.suggesting).take_if(|(n, _)| *n == mine);
        let Some(done) = done else {
            return Ok(json!({ "text": null, "superseded": true }));
        };
        let (answer, model) = done?;
        let ms = now().saturating_sub(begun);
        let text = suggest::meant(&answer, &q.text, at);
        self.paced(&id, ms, text.is_some());
        // The next one finds its session open.
        let (inner, to, by, at_root) = (Arc::clone(self), ctx.clone(), id.clone(), root);
        tokio::spawn(async move {
            if let Err(e) = inner.make_ready(&to, &by, &at_root).await {
                tracing::debug!(error = %e, "no session is ready for the next suggestion");
            }
        });
        Ok(
            json!({ "text": text, "why": text.is_none().then_some("nothing"), "by": id, "model": model, "ms": ms }),
        )
    }

    fn paced(&self, id: &str, ms: u64, shown: bool) {
        let mut all = lock(&self.paces);
        let p = all.entry(id.to_owned()).or_default();
        p.times.push_back(ms);
        if p.times.len() > TIMES {
            p.times.pop_front();
        }
        p.shown += u64::from(shown);
    }

    /// From Copilot's language server; it drops an older question itself.
    async fn by_copilot(
        &self,
        ctx: &ModuleContext,
        id: &str,
        root: &Path,
        q: suggest::Ask,
    ) -> Result<Value, PluginError> {
        let begun = now();
        let ask = json!({
            "path": root.join(&q.path), "text": q.text, "line": q.line, "character": q.character,
            "invoked": q.invoked, "tab_size": q.tab_size, "insert_spaces": q.insert_spaces,
        });
        let r = self.copilot(ctx).await?.complete(params(ask)?).await?;
        if r["superseded"] == true {
            return Ok(json!({ "text": null, "superseded": true }));
        }
        let ms = now().saturating_sub(begun);
        // The first that was not shown here yet. It may begin before the cursor.
        let here = suggest::offset(&q.text, q.line, q.character).unwrap_or_default();
        let found = r["items"].as_array().into_iter().flatten().find_map(|i| {
            let start = &i["range"]["start"];
            let at = |k: &str| start[k].as_u64().and_then(|n| u32::try_from(n).ok());
            let from = match (at("line"), at("character")) {
                (Some(l), Some(c)) => suggest::offset(&q.text, l, c)?,
                _ => here,
            };
            let said = i["text"].as_str()?;
            let new = said.strip_prefix(q.text.get(from..here)?)?;
            let new = new.trim_end();
            (!new.trim().is_empty() && !q.not.iter().any(|n| n == new))
                .then(|| (new.to_owned(), i["id"].clone(), i["range"].clone()))
        });
        self.paced(id, ms, found.is_some());
        let Some((text, item, range)) = found else {
            return Ok(json!({ "text": null, "why": "nothing", "by": id, "ms": ms }));
        };
        // What it replaces behind the cursor, in units of the line.
        let end = &range["end"];
        let behind = if end["line"].as_u64() == Some(u64::from(q.line)) {
            end["character"]
                .as_u64()
                .unwrap_or_default()
                .saturating_sub(u64::from(q.character))
        } else {
            0
        };
        if let Some(item) = item.as_str() {
            self.copilot(ctx).await?.shown(item)?;
        }
        Ok(json!({ "text": text, "behind": behind, "item": item, "by": id, "ms": ms }))
    }

    /// The session that waits, if it is of this account, folder and model;
    /// else a new one. It is used for one question only.
    async fn spare_for(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        id: &str,
        root: &Path,
    ) -> Result<Used, PluginError> {
        let model = self.quick_model(ctx, SUGGEST_BY, id, root).await;
        let words = suggest_words(ctx, id);
        let roots = [root.to_owned()];
        let agent = self.agent(ctx, id, For::app(&roots)).await?;
        let kept = lock(&self.spare).take();
        if let Some(s) = kept {
            let used = Used {
                inner: Arc::clone(self),
                agent: s.agent,
                chat: s.chat,
                model: s.model,
            };
            if s.id == id
                && s.root == root
                && used.model == model.as_ref().map(|m| m.1.clone())
                && s.words == words
                && Arc::ptr_eq(&used.agent, &agent)
                && used.agent.holds(&used.chat)
            {
                return Ok(used);
            }
        }
        let provider = Self::agent_provider(ctx, id)?;
        Self::check_place(ctx, &provider, root).await?;
        let mut want = provider.options.clone();
        if let Some(m) = &model {
            want.insert("model".to_owned(), json!(m.0));
        }
        let chat = self.store.name("chat");
        self.store.add(Chat {
            about: About {
                id: chat.clone(),
                agent: id.to_owned(),
                root: root.to_owned(),
                want,
                ..About::default()
            },
            read_only: true,
            bare: Some(words),
            ..Chat::default()
        });
        let used = Used {
            inner: Arc::clone(self),
            agent,
            chat,
            model: model.map(|m| m.1),
        };
        used.agent.open(&used.chat).await?;
        Ok(used)
    }

    /// Opens a session for the next suggestion, where there is none yet.
    async fn make_ready(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        id: &str,
        root: &Path,
    ) -> Result<(), PluginError> {
        let _one = self.readying.lock().await;
        let used = self.spare_for(ctx, id, root).await?;
        let spare = Spare {
            id: id.to_owned(),
            root: root.to_owned(),
            model: used.model.clone(),
            words: suggest_words(ctx, id),
            at: now(),
            agent: Arc::clone(&used.agent),
            chat: used.chat.clone(),
        };
        used.keep();
        let old = lock(&self.spare).replace(spare);
        self.give_up(old);
        Ok(())
    }

    fn give_up(&self, spare: Option<Spare>) {
        if let Some(s) = spare {
            s.agent.end(&s.chat);
            self.store.forget(&s.chat);
        }
    }

    /// Words or goals become a plan to confirm (ADR-0106).
    async fn plan(&self, ctx: &ModuleContext, p: Value) -> Result<Value, PluginError> {
        let q: PlanAsk = params(p.clone())?;
        let agent = Self::chosen_agent(ctx, GIT_AGENT, "plan for Git", q.agent.as_deref())?;
        let root = canonical(Path::new(&q.root))?;
        let (halt, _going) = Self::begin(
            &self.thinking,
            &root,
            "a plan for this repository is being made",
        )?;
        let mut want = Wanted {
            root: q.root.clone(),
            goals: Vec::new(),
            by: None,
            note: None,
            may: git_may(ctx),
        };
        let now = facts(ctx, &q.root).await?;
        if let Some(op) = &now.in_progress {
            return Err(fail(format!(
                "a {op} is in progress; finish or abort it before planning"
            )));
        }
        let say = q.say.as_deref().map(str::trim).unwrap_or_default();
        want.goals = if let Some(goals) = q.goals {
            goals
        } else if q.say.is_none() {
            vec![params(p)?]
        } else if say.is_empty() {
            return Err(fail("say what Git is to do"));
        } else if let Some(goals) = git_goals::plain(say, &now) {
            goals
        } else {
            let Some(id) = &agent else {
                return Ok(
                    json!({ "says": "Without an agent only plain words are understood, such as “rebase onto main” or “sync and push”." }),
                );
            };
            let last = Self::last(ctx, &q.root, PLAN_LAST).await;
            let ask = git_goals::question(say, &now, &last);
            let Some(said) = self
                .ask_once(ctx, id, root.clone(), ctx.setting(GIT_MODEL), ask, &halt)
                .await?
            else {
                return Ok(json!({ "stopped": true }));
            };
            want.by = Some(id.clone());
            match git_goals::meant(&said) {
                Some(Meant::Goals(g)) => g,
                Some(Meant::Says(t)) => return Ok(json!({ "says": t, "by": id })),
                None => {
                    return Err(fail(format!(
                        "`{id}` gave no answer that can be used; try other words"
                    )));
                }
            }
        };
        // Messages that are missing are written now, so they are seen before the yes.
        let mut goals = Vec::new();
        for g in std::mem::take(&mut want.goals) {
            let empty = g.message.as_ref().is_none_or(|m| m.trim().is_empty());
            if g.goal == "split" || (g.goal == "commit" && empty) {
                let Some(id) = &agent else {
                    return Err(fail(
                        "writing commits from what changed needs an agent; choose one in Settings, Agents",
                    ));
                };
                let Some((commits, note)) = self
                    .commits(ctx, id, &q.root, &root, &g, &now, &halt)
                    .await?
                else {
                    return Ok(json!({ "stopped": true }));
                };
                want.by = Some(id.clone());
                want.note = note.or(want.note);
                goals.extend(commits);
            } else if g.goal == "squash" && empty {
                let n = g.count.unwrap_or(2).clamp(2, 20) as usize;
                let mut subjects: Vec<String> = Self::last(ctx, &q.root, n)
                    .await
                    .into_iter()
                    .map(|c| c.1)
                    .collect();
                // The first of them names it, the others are told below.
                let title = subjects.pop().unwrap_or_default();
                subjects.reverse();
                let mut message = title;
                if !subjects.is_empty() {
                    message.push_str("\n\n- ");
                    message.push_str(&subjects.join("\n- "));
                }
                goals.push(Goal {
                    message: Some(message),
                    ..g
                });
            } else {
                goals.push(g);
            }
        }
        want.goals = goals;
        self.plans.propose(ctx, want).await
    }

    /// The last commits, newest first: id and title.
    async fn last(ctx: &ModuleContext, root: &str, most: usize) -> Vec<(String, String)> {
        let log = ctx
            .invoke("git.log", json!({ "root": root, "limit": most }))
            .await
            .unwrap_or_default();
        log["commits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                Some((
                    c["sha"].as_str()?.to_owned(),
                    c["subject"].as_str()?.to_owned(),
                ))
            })
            .collect()
    }

    /// Commits by an agent from what changed: one with all of it, or several by
    /// topic. With them, what one should know: files that are in none.
    #[allow(clippy::too_many_arguments)]
    async fn commits(
        &self,
        ctx: &ModuleContext,
        id: &str,
        at: &str,
        root: &Path,
        g: &Goal,
        now: &git_goals::Facts,
        halt: &tokio::sync::Notify,
    ) -> Result<Option<(Vec<Goal>, Option<String>)>, PluginError> {
        let one = g.goal == "commit";
        let files: Vec<git_goals::File> = now
            .files
            .iter()
            .filter(|f| g.paths.as_ref().is_none_or(|p| p.contains(&f.path)))
            .cloned()
            .collect();
        if files.is_empty() {
            return Err(fail("nothing changed, so there is nothing to commit"));
        }
        let mut diff = ctx
            .invoke(
                "git.diff",
                json!({ "root": at, "from": "HEAD", "context": 1 }),
            )
            .await?;
        if let Some(all) = diff["files"].as_array_mut() {
            all.retain(|d| files.iter().any(|f| d["path"] == json!(f.path)));
        }
        let mut change = commit::render_diff(&diff, PLAN_DIFF);
        for f in files.iter().filter(|f| f.untracked) {
            if change.len() >= PLAN_DIFF {
                break;
            }
            change.push_str(&format!("--- new: {}\n", f.path));
            if commit::only_name(&f.path) {
                change.push_str("(not shown)\n");
            } else if let Some(t) = beginning(root, &f.path) {
                change.push_str(&t);
                change.push('\n');
            }
        }
        let last: Vec<String> = Self::last(ctx, at, commit::LAST)
            .await
            .into_iter()
            .map(|c| c.1)
            .collect();
        let words = ctx.setting(COMMIT_WORDS);
        let words = words.as_ref().and_then(Value::as_str).unwrap_or_default();
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        let ask = git_goals::split_question(one, &paths, &change, &last, words.trim());
        let Some(said) = self
            .ask_once(ctx, id, root.to_owned(), ctx.setting(GIT_MODEL), ask, halt)
            .await?
        else {
            return Ok(None);
        };
        let (parts, left) = git_goals::parts(&said, one, &files).ok_or_else(|| {
            fail(format!(
                "`{id}` gave no commits that can be used; try again"
            ))
        })?;
        let body = commit::Body::of(ctx.setting(COMMIT_BODY).as_ref());
        let mut goals = Vec::new();
        for p in parts {
            let lines = if body == commit::Body::Never {
                Vec::new()
            } else {
                p.lines
            };
            // Ticket, type and trailers come from the rules, as in every commit.
            let ask = commit::template_params(at, Some(&p.title), &lines, None, None);
            let mut d = ctx.invoke("git.commit_template", ask).await?;
            commit::put_body(&mut d, &lines);
            goals.push(Goal {
                message: d["message"].as_str().map(str::to_owned),
                paths: Some(p.files),
                ..Goal::new("commit")
            });
        }
        let note = (!left.is_empty()).then(|| {
            let more = left.len().saturating_sub(5);
            let names = left.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
            if more > 0 {
                format!("Left out: {names} and {more} more.")
            } else {
                format!("Left out: {names}.")
            }
        });
        Ok(Some((goals, note)))
    }

    /// Title and text of a pull request, from its commits and what they change.
    async fn pull_text(&self, ctx: &ModuleContext, q: PullText) -> Result<Value, PluginError> {
        let agent = Self::chosen_agent(ctx, GIT_AGENT, "write for Git", Some(&q.agent))?
            .ok_or_else(|| fail("no agent is chosen for this"))?;
        let root = canonical(Path::new(&q.root))?;
        let (halt, _going) = Self::begin(
            &self.texts,
            &root,
            "a text for this repository is being written",
        )?;
        let range = format!("{}..{}", q.base, q.branch);
        let log = ctx.invoke(
            "git.log",
            json!({ "root": q.root, "rev": range, "limit": 100 }),
        );
        let diff = ctx.invoke(
            "git.diff",
            json!({ "root": q.root, "from": q.base, "to": q.branch, "merge_base": true, "context": 1 }),
        );
        let (log, diff) = tokio::try_join!(log, diff)?;
        let titles: Vec<&str> = log["commits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["subject"].as_str())
            .collect();
        if titles.is_empty() {
            return Err(fail("there is nothing in it yet"));
        }
        let ask = commit::pull_question(
            &q.branch,
            &titles,
            &commit::render_diff(&diff, PLAN_DIFF),
            &q.template,
            &q.begun,
        );
        let Some(said) = self
            .ask_once(ctx, &agent, root, ctx.setting(GIT_MODEL), ask, &halt)
            .await?
        else {
            return Ok(json!({ "stopped": true }));
        };
        let (title, body) = commit::pull_written(&said).ok_or_else(|| {
            fail(format!(
                "`{agent}` gave no text that can be used; try again"
            ))
        })?;
        Ok(json!({ "title": title, "body": body, "by": agent }))
    }
}

/// The first lines of a new file inside the repository, where it is text.
fn beginning(root: &Path, path: &str) -> Option<String> {
    use std::io::Read as _;
    let at = canonical(&root.join(path)).ok()?;
    if !at.starts_with(root) || !at.is_file() {
        return None;
    }
    let mut some = Vec::new();
    std::fs::File::open(at)
        .ok()?
        .take(NEW_FILE)
        .read_to_end(&mut some)
        .ok()?;
    if some.contains(&0) {
        return Some("(binary)".to_owned());
    }
    Some(String::from_utf8_lossy(&some).into_owned())
}

/// A session that waits for the next suggestion.
struct Spare {
    id: String,
    root: PathBuf,
    /// Its name; `None` for the usual one.
    model: Option<String>,
    words: String,
    at: u64,
    agent: Arc<Agent>,
    chat: String,
}

/// One that is being used: it ends however the question ends.
struct Used {
    inner: Arc<Inner>,
    agent: Arc<Agent>,
    chat: String,
    model: Option<String>,
}

impl Used {
    /// It is kept for later instead.
    fn keep(mut self) {
        self.chat.clear();
    }
}

impl Drop for Used {
    fn drop(&mut self) {
        if !self.chat.is_empty() {
            self.agent.end(&self.chat);
            self.inner.store.forget(&self.chat);
        }
    }
}

#[derive(Debug, Default)]
struct Pace {
    times: std::collections::VecDeque<u64>,
    shown: u64,
    taken: u64,
}

fn suggest_words(ctx: &ModuleContext, id: &str) -> String {
    let own = ctx
        .setting(&format!("{SUGGEST_BY}.{id}.words"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|w| !w.trim().is_empty());
    let words = own.as_deref().unwrap_or(suggest::WORDS).trim();
    format!("{}\n{words}", suggest::FORM)
}

/// Where programs of agents come from. What this module may ask otherwise, such
/// as the address of a model, is no place for a download.
fn only_from_github(url: &str) -> impl Fn(&str) -> bool + Send + 'static {
    let first = core_fetch::target_of(url).map(|(t, _)| t).ok();
    move |t: &str| {
        first.as_deref() == Some(t)
            || ["github.com:443", "*.githubusercontent.com:443"]
                .iter()
                .any(|p| plugin_sdk::glob_match(p, t))
    }
}

/// Whether Copilot's language server is on this computer.
fn has_copilot_ls(ctx: &ModuleContext) -> bool {
    let c = providers::completion(|k| ctx.setting(k)).command;
    c.is_some_and(|c| {
        let p = Path::new(&c.program);
        if p.is_absolute() {
            p.is_file()
        } else {
            kinds::find(&c.program).is_some()
        }
    })
}

/// Whether suggestions come without being asked for in such a file.
fn by_itself(ctx: &ModuleContext, path: &str, own: bool) -> bool {
    let not = ctx.setting(SUGGEST_NOT);
    let ending = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase());
    let off = not.as_ref().and_then(Value::as_array).is_some_and(|l| {
        l.iter()
            .filter_map(Value::as_str)
            .any(|n| Some(n.trim_start_matches('.').to_lowercase()) == ending)
    });
    let when = ctx.setting(SUGGEST_WHEN);
    !off && match when.as_ref().and_then(Value::as_str) {
        Some("pause") => true,
        Some("key") => false,
        _ => own,
    }
}

/// What a model of a list of choices is called.
fn named(options: &Value, value: &str) -> Option<String> {
    let models = options
        .as_array()?
        .iter()
        .find(|o| o["category"] == "model")?;
    let list = models["options"].as_array()?;
    list.iter()
        .chain(
            list.iter()
                .filter_map(|g| g["options"].as_array())
                .flatten(),
        )
        .find(|m| m["value"] == value)
        .and_then(|m| m["name"].as_str().map(str::to_owned))
}

/// The mark of a terminal among what is being asked.
fn terminal(id: u64) -> PathBuf {
    PathBuf::from(format!("terminal/{id}"))
}

/// A repository an agent is asked about, until this goes.
struct Going<'a>(&'a Mutex<Halts>, PathBuf);

impl Drop for Going<'_> {
    fn drop(&mut self) {
        lock(self.0).remove(&self.1);
    }
}

/// Holds the system awake, not the screen, and ends with this program.
fn awake_command() -> Option<(String, Vec<String>)> {
    if cfg!(target_os = "macos") {
        let me = std::process::id().to_string();
        return Some((
            "/usr/bin/caffeinate".to_owned(),
            vec!["-i".to_owned(), "-w".to_owned(), me],
        ));
    }
    cfg!(target_os = "linux").then(|| {
        let words = [
            "--what=idle",
            "--mode=block",
            "--why=An agent works",
            "sleep",
            "infinity",
        ];
        (
            "systemd-inhibit".to_owned(),
            words.map(str::to_owned).to_vec(),
        )
    })
}

/// Lets the reaper look again once a turn is told to be over.
struct Look<'a>(&'a tokio::sync::Notify);

impl Drop for Look<'_> {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

fn spawn_reaper(inner: &Arc<Inner>) -> tokio::task::JoinHandle<()> {
    let weak: Weak<Inner> = Arc::downgrade(inner);
    tokio::spawn(async move {
        loop {
            let Some(inner) = weak.upgrade() else { return };
            inner.stop_idle().await;
            inner.stay_awake().await;
            let tick = (inner.idle() / 4).clamp(Duration::from_millis(50), Duration::from_secs(30));
            tokio::select! {
                () = tokio::time::sleep(tick) => {}
                () = inner.wake.notified() => {}
            }
        }
    })
}

#[async_trait]
impl Module for AiModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.ai".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(5),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:ai.*"]),
            },
            permissions: plugin_sdk::Permissions {
                // The language server and agents reach their own services.
                // Only to get an agent's program, after a yes.
                // And the servers of one's own models, wherever they are (ADR-0148).
                network: strings(&["*"]),
                // Values that a plugin asks the person for (ADR-0136), and keys.
                secrets: strings(&["ai-plugin/*", "ai-key/*"]),
                fs: strings(&[
                    "worktrees:write",
                    "settings:read",
                    "agents:write",
                    "toolchains:write",
                ]),
                process: true,
                // The tools of the IDE for agents (ADR-0101) ask all of these.
                commands: strings(&[
                    "git.*",
                    "pulls.*",
                    "search.*",
                    "doc.*",
                    "lsp.*",
                    "debug.*",
                    "build.*",
                    "jdk.*",
                    "test.*",
                    "spring.*",
                    "run.*",
                    "requests.*",
                    "kafka.*",
                    "containers.*",
                    "db.*",
                    "kube.*",
                    "history.*",
                    "localhistory.deleted",
                    "localhistory.timeline",
                    "localhistory.version",
                    // Only to bring a version of the local history back.
                    "file.write",
                    "terminal.*",
                    // Servers of others (ADR-0104).
                    "mcp.handed",
                    "mcp.left",
                    // Those of a plugin (ADR-0135).
                    "mcp.list",
                    "mcp.read",
                    "mcp.save",
                    "mcp.remove",
                    // Notes of the person (ADR-0144).
                    "memory.*",
                ]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&[
                    "ai.agent.wrote",
                    "ai.agent.ran",
                    "ai.agent.terminal",
                    "ai.logs.changed",
                    "ai.agent.tool",
                    "ai.agent.permission",
                    "ai.agent.kept",
                    "ai.agent.undone",
                    "ai.agent.got",
                    "ai.chat.turn",
                    "ai.tool.called",
                    "ai.hook.ran",
                    "ai.plan.*",
                    "ai.terminal.asked",
                    "ai.suggest.taken",
                    "ai.swarm.changed",
                    "ai.hooks.changed",
                    crate::checks::LONG_DONE,
                    "ai.rules.changed",
                    "ai.skills.changed",
                    "ai.plugins.changed",
                    "ai.connection.changed",
                ]),
            },
        }
    }

    async fn activate(&self, ctx: &ModuleContext) -> Result<(), PluginError> {
        ctx.check_process()?;
        let _ = self.inner.ctx.set(ctx.clone());
        if let Some(dir) = ctx.data_dir("agents") {
            own_agent::sweep(&dir);
            self.inner.relay.uses.begin(dir);
        }
        self.inner
            .teams
            .closing
            .store(false, std::sync::atomic::Ordering::Relaxed);
        if ctx.setting(KEEP) != Some(Value::Bool(false))
            && let Some(dir) = ctx.data_dir("agents")
        {
            let days = ctx.setting(KEEP_DAYS).and_then(|v| v.as_u64());
            self.inner
                .store
                .begin(dir.join("sessions"), days.unwrap_or(DEFAULT_DAYS));
            self.inner.teams.begin(dir.join("teams"));
            self.inner
                .past
                .begin(dir, days.unwrap_or(DEFAULT_DAYS), now());
        }
        let mut reaper = lock(&self.inner.reaper);
        if reaper.is_none() {
            *reaper = Some(spawn_reaper(&self.inner));
        }
        Ok(())
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        let _ = self.inner.ctx.set(ctx.clone());
        let inner = &self.inner;
        match command {
            "ai.providers" => Ok(inner.providers(ctx).await),
            "ai.configure" => {
                let c: Configure = params(p)?;
                if let Some(ms) = c.idle_ms {
                    *lock(&inner.idle_override) = Some(Duration::from_millis(ms));
                    inner.wake.notify_one();
                }
                if c.bridge.is_some() {
                    *lock(&inner.bridge) = c.bridge;
                }
                Ok(json!({ "idle_ms": millis(inner.idle()) }))
            }
            "ai.instructions" => {
                let q: InstructionParams = params(p)?;
                let mut roots: Vec<PathBuf> = q.repo.into_iter().collect();
                roots.extend(q.also);
                let agent = q.agent.unwrap_or_default();
                let place = q.workspace.as_deref();
                let ready = crate::ready::said(ctx, &roots).await;
                let m = rules::merged(ctx, &agent, &roots, place, q.session.as_deref(), &ready);
                Ok(json!({
                    "text": m.text(),
                    "sections": m.sections,
                    "sources": m.sources.iter().map(|(l, p)| json!({ "level": l, "path": p })).collect::<Vec<_>>(),
                    "refused": m.refused,
                    "replaced": m.replaced,
                }))
            }
            "ai.copilot.status" => {
                let slot = inner.copilot.lock().await;
                Ok(match slot.as_ref() {
                    Some(s) => s.status(ctx),
                    None => json!({
                        "running": false,
                        "allowed": providers::allowed(ctx.setting(providers::ALLOWED), providers::COPILOT, Vendor::Copilot),
                    }),
                })
            }
            "ai.copilot.sign_in" => inner.copilot(ctx).await?.sign_in().await,
            "ai.copilot.sign_in_finish" => inner.copilot(ctx).await?.sign_in_finish().await,
            "ai.copilot.sign_out" => inner.copilot(ctx).await?.sign_out().await,
            "ai.copilot.stop" => {
                let s = inner.copilot.lock().await.take();
                let stopped = s.is_some();
                if let Some(s) = s {
                    s.peer().stop(ctx, true).await;
                }
                Ok(json!({ "stopped": stopped }))
            }
            "ai.complete" => {
                let q: CompleteParams = params(p)?;
                if let Some(folder) = q.path.parent() {
                    Inner::check_github(ctx, folder).await?;
                }
                inner.copilot(ctx).await?.complete(q).await
            }
            "ai.complete.shown" => {
                let q: IdParams = params(p)?;
                inner.copilot(ctx).await?.shown(&q.id)?;
                Ok(json!({ "ok": true }))
            }
            "ai.complete.accepted" => {
                let q: AcceptParams = params(p)?;
                inner.copilot(ctx).await?.accepted(&q.id, q.length).await?;
                Ok(json!({ "ok": true }))
            }
            "ai.complete.close" => {
                let q: PathParams = params(p)?;
                let slot = inner.copilot.lock().await;
                let closed = slot.as_ref().is_some_and(|s| s.close(&q.path));
                Ok(json!({ "closed": closed }))
            }
            "ai.agents" => {
                let list: Vec<Value> = lock(&inner.agents)
                    .values()
                    .map(|a| a.status(ctx))
                    .collect();
                let awake = inner.awake.lock().await.is_some();
                Ok(json!({ "agents": list, "awake": awake }))
            }
            "ai.agent.stop" => {
                let q: AgentParams = params(p)?;
                let stopped = inner.drop_agent(ctx, &q.agent).await;
                Ok(json!({ "stopped": stopped }))
            }
            "ai.chat.authenticate" => {
                let q: AgentParams = params(p)?;
                let method = q.method.ok_or_else(|| fail("`method` is required"))?;
                if Inner::agent_provider(ctx, &q.agent)?.connection.is_some() {
                    return Err(fail("this account has a key, not a sign-in"));
                }
                inner
                    .agent(ctx, &q.agent, For::app(&[]))
                    .await?
                    .authenticate(&method)
                    .await
            }
            "ai.tools" => Ok(serve::groups(ctx)),
            "ai.tools.list" => Ok(serve::list(ctx, &inner.store, &params(p)?)),
            // A terminal by its number is attached as any other log.
            "ai.logs.attach" | "ai.terminal.lend" => {
                let a: Attach = params(p)?;
                if inner.store.see(&a.chat, |_| ()).is_none() {
                    return Err(fail(format!("no session `{}`", a.chat)));
                }
                let logs = &inner.asks.logs;
                if a.on {
                    logs.add(&a.chat, a.log.one()).map_err(fail)?;
                } else {
                    logs.drop(&a.chat, &a.log.which);
                }
                logs.told(ctx);
                inner.watch_logs(ctx);
                Ok(if command == "ai.logs.attach" {
                    json!({ "logs": logs.all() })
                } else {
                    logs.lent()
                })
            }
            "ai.logs" => Ok(json!({ "logs": inner.asks.logs.all() })),
            "ai.terminal.lent" => Ok(inner.asks.logs.lent()),
            "ai.tools.call" => {
                let was = inner.asks.logs.all();
                let v = serve::call(inner, ctx, params(p)?).await;
                // What it has read is not new any more.
                if inner.asks.logs.all() != was {
                    inner.asks.logs.told(ctx);
                }
                inner.watch_logs(ctx);
                Ok(v)
            }
            "ai.hook" => {
                let mut q: Before = params(p)?;
                if let Some(ours) = inner.store.known(&q.session) {
                    q.session = ours;
                }
                let deed = hooks::Deed {
                    command: q.command,
                    files: inner
                        .store
                        .need(&q.session, |c| c.about.roots())?
                        .first()
                        .map(|r| {
                            q.files
                                .iter()
                                .map(|f| crate::session::below(r, f))
                                .collect()
                        })
                        .unwrap_or_default(),
                    tool: q.tool,
                    pattern: q.pattern,
                };
                let v = hooks::before(ctx, &inner.store, &q.session, &deed, true).await;
                let says = v.says.map(|d| match d {
                    hooks::Does::Refuse => "refuse",
                    hooks::Does::Allow => "allow",
                    _ => "ask",
                });
                Ok(json!({ "says": says, "why": v.refusal(), "command": v.changed }))
            }
            "ai.accounts" => Ok(inner.accounts(ctx)),
            "ai.account.check" => {
                let q: AgentParams = params(p)?;
                inner.check_account(ctx, &q.agent).await
            }
            "ai.account.get" => {
                let q: Get = params(p)?;
                inner.get_agent(ctx, &q).await
            }
            "ai.account.forget" => {
                let q: AgentParams = params(p)?;
                inner.forget_account(ctx, &q.agent).await
            }
            "ai.usage" => {
                let q: UsageOf = params(p)?;
                inner.usage(ctx, q).await
            }
            "ai.options" => {
                let q: OptionsOf = params(p)?;
                inner.options_of(ctx, q).await
            }
            "ai.chat.back" => {
                let q: StepRef = params(p)?;
                let root = inner.store.need(&q.chat, |c| c.about.root.clone())?;
                let list: Vec<String> = files::since(&inner.store, &q.chat, q.n)
                    .iter()
                    .map(|(f, _)| crate::session::below(&root, f))
                    .collect();
                Ok(json!({ "files": list }))
            }
            "ai.chat.rewind" => {
                let q: StepRef = params(p)?;
                inner.rewind(ctx, q).await
            }
            "ai.chat.branch" => {
                let q: StepRef = params(p)?;
                Ok(json!({ "chat": inner.store.branch(&q.chat, q.n)? }))
            }
            "ai.chat.picture" => {
                let q: PictureRef = params(p)?;
                inner.store.load(&q.chat);
                let shot = inner.store.shot(&q.chat, &q.file);
                let picture = shot.and_then(|s| inner.store.picture(&q.chat, &s));
                serde_json::to_value(picture).map_err(|e| fail(e.to_string()))
            }
            "ai.chat.start" => {
                let mut q: ChatStart = params(p)?;
                let text = q.text.take().filter(|t| !t.trim().is_empty());
                let mut pieces = std::mem::take(&mut q.pieces);
                let mut roots = vec![q.root.clone()];
                roots.extend(q.also.iter().cloned());
                skills::fill(ctx, roots, &mut pieces).await?;
                let pictures = std::mem::take(&mut q.pictures);
                let logs = std::mem::take(&mut q.logs);
                let started = inner.start_chat(ctx, q).await?;
                let chat = started["chat"].as_str().unwrap_or_default().to_owned();
                if !logs.is_empty() {
                    for l in logs {
                        // More than a session may have are left out.
                        let _ = inner.asks.logs.add(&chat, l.one());
                    }
                    inner.asks.logs.told(ctx);
                    inner.watch_logs(ctx);
                }
                if let Some(text) = text {
                    if let Err(e) = inner.take(ctx, &chat) {
                        inner.store.forget(&chat);
                        return Err(e);
                    }
                    inner.go(
                        ctx,
                        chat,
                        Say {
                            text,
                            pieces,
                            pictures,
                            ..Say::default()
                        },
                    );
                }
                Ok(started)
            }
            "ai.chat.send" => {
                let mut q: ChatSend = params(p)?;
                let roots = inner.store.see(&q.chat, |c| c.about.roots());
                let roots = roots.unwrap_or_default();
                for r in &roots {
                    Inner::check_trust(ctx, r)?;
                }
                skills::fill(ctx, roots, &mut q.say.pieces).await?;
                inner.asks.logs.spoke(&q.chat);
                if !q.wait {
                    let soon = !q.later && inner.steers(&q.chat, &q.say)?;
                    let waits = inner
                        .store
                        .with(&q.chat, |c, _| {
                            let soon = soon && !c.stop;
                            c.running.then(|| (c.wait(&q.say, soon), soon))
                        })
                        .ok_or_else(|| fail(format!("unknown chat `{}`", q.chat)))?;
                    let queued = waits.is_some();
                    match waits {
                        None => {
                            inner.take(ctx, &q.chat)?;
                            inner.go(ctx, q.chat, q.say);
                        }
                        Some((id, true)) => inner.say_soon(ctx, q.chat, id),
                        Some(_) => {}
                    }
                    return Ok(json!({ "queued": queued, "soon": soon && queued }));
                }
                inner.take(ctx, &q.chat)?;
                let r = inner.turn(ctx, &q.chat, &q.say).await;
                inner.rested(ctx, &q.chat).await;
                inner.learn_later(ctx, &q.chat);
                r
            }
            "ai.chat.watch" => {
                let q: Watch = params(p)?;
                Ok(inner.store.watch(q.rev, &q.after).await)
            }
            "ai.chat.option" => {
                let q: SetOption = params(p)?;
                let agent = inner.chat_agent(&q.chat)?.filter(|a| a.holds(&q.chat));
                if let Some(a) = agent {
                    a.set(&q.chat, &q.id, &q.value).await?;
                }
                inner.store.with(&q.chat, |c, _| {
                    acp::choose(&mut c.about.options, &q.id, &q.value);
                    c.about.want.insert(q.id.clone(), q.value.clone());
                });
                inner.store.save(&q.chat);
                Ok(json!({ "ok": true }))
            }
            "ai.chat.group" => {
                let q: Group = params(p)?;
                let group = q.group.map(|g| title_of(&g)).filter(|g| !g.is_empty());
                for chat in &q.chats {
                    inner
                        .store
                        .with(chat, |c, _| c.about.group.clone_from(&group))
                        .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
                    inner.store.save(chat);
                }
                Ok(json!({ "group": group }))
            }
            "ai.chat.lasting" => {
                let q: Last = params(p)?;
                inner.store.load(&q.chat);
                inner
                    .store
                    .with(&q.chat, |c, _| c.about.lasting.insert(q.name.clone(), q.on))
                    .ok_or_else(|| fail(format!("unknown chat `{}`", q.chat)))?;
                inner.store.save(&q.chat);
                Ok(json!({ "on": q.on }))
            }
            "ai.chat.memory" => {
                let q: HasMemory = params(p)?;
                inner.store.load(&q.chat);
                inner
                    .store
                    .with(&q.chat, |c, _| c.about.memory.off = !q.on)
                    .ok_or_else(|| fail(format!("unknown chat `{}`", q.chat)))?;
                inner.store.save(&q.chat);
                Ok(json!({ "on": q.on }))
            }
            "ai.chat.rename" => {
                let q: Rename = params(p)?;
                let title = title_of(&q.title);
                inner
                    .store
                    .with(&q.chat, |c, _| {
                        c.about.title.clone_from(&title);
                        c.about.named = true;
                    })
                    .ok_or_else(|| fail(format!("unknown chat `{}`", q.chat)))?;
                inner.store.save(&q.chat);
                Ok(json!({ "title": title }))
            }
            "ai.chat.name" => {
                let q: ToName = params(p)?;
                inner.name(ctx, &q.chat, true).await
            }
            "ai.chat.folders" => {
                let q: Folders = params(p)?;
                inner.folders(ctx, q).await
            }
            "ai.chat.now" => {
                let q: Unqueue = params(p)?;
                let (steered, said) = inner.say_in(ctx, &q.chat, q.id).await?;
                Ok(json!({ "steered": steered, "said": said }))
            }
            "ai.chat.compact" => {
                let q: ChatRef = params(p)?;
                inner.store.load(&q.chat);
                // It may take a minute; the session tells how it stands.
                let (me, of) = (Arc::clone(inner), ctx.clone());
                if !inner.store.need(&q.chat, |c| c.knows("compact"))? {
                    return Err(fail("this agent has no command /compact"));
                }
                if inner.store.need(&q.chat, |c| c.running)? {
                    return Err(fail("the agent is at work; try again when it is done"));
                }
                tokio::spawn(async move {
                    if let Err(e) = me.compact(&of, &q.chat).await {
                        me.store.not_compacted(&q.chat, &e.to_string());
                    }
                    me.next_said(&of, &q.chat);
                });
                Ok(json!({ "ok": true }))
            }
            "ai.chat.context" => {
                let q: AskFills = params(p)?;
                if q.quiet {
                    let runs = inner
                        .chat_agent(&q.chat)?
                        .is_some_and(|a| a.peer().alive(ctx) && a.holds(&q.chat));
                    if !runs || inner.store.need(&q.chat, |c| c.running)? {
                        return Ok(Value::Null);
                    }
                }
                let told = inner.fills(ctx, &q.chat).await;
                inner.next_said(ctx, &q.chat);
                told
            }
            "ai.chat.unqueue" => {
                let q: Unqueue = params(p)?;
                let say = inner.store.with(&q.chat, |c, _| c.no_wait(q.id));
                Ok(json!({ "said": say.flatten().map(|s| s.1) }))
            }
            "ai.chat.changes" => {
                let q: ChatRef = params(p)?;
                files::changes(&inner.store, &q.chat)
            }
            "ai.chat.keep" | "ai.chat.undo" => {
                let q: FileRef = params(p)?;
                let (path, text) = (q.path.as_deref(), q.text.as_deref());
                let (event, done) = if command == "ai.chat.keep" {
                    (
                        "ai.agent.kept",
                        files::keep(&inner.store, &q.chat, path, text)?,
                    )
                } else {
                    (
                        "ai.agent.undone",
                        files::undo(&inner.store, &q.chat, path, text)?,
                    )
                };
                if !q.own {
                    if event == "ai.agent.undone" {
                        crate::memory::undone(&inner.store, &q.chat, &done);
                        inner.learn_later(ctx, &q.chat);
                    }
                    ctx.record(event, None, json!({ "chat": q.chat, "files": done }))
                        .await?;
                }
                Ok(json!({ "files": done }))
            }
            "ai.chat.transcript" => {
                let q: ChatRef = params(p)?;
                inner.store.load(&q.chat);
                inner.store.need(
                    &q.chat,
                    |c| json!({ "title": c.about.title, "text": c.transcript(usize::MAX) }),
                )
            }
            "ai.chat.questions" => {
                let q: Questions = params(p)?;
                let agents: Vec<Arc<Agent>> = lock(&inner.agents).values().cloned().collect();
                let list: Vec<Value> = agents
                    .iter()
                    .flat_map(|a| a.questions(q.chat.as_deref()))
                    .chain(inner.asks.list(q.chat.as_deref()))
                    .collect();
                Ok(json!({ "questions": list }))
            }
            "ai.chat.answer" => {
                let q: Answer = params(p)?;
                if inner.asks.has(&q.id) {
                    return inner.asks.answer(ctx, &inner.store, &q.id, &q.option).await;
                }
                let agent = lock(&inner.agents)
                    .values()
                    .find(|a| a.has_question(&q.id))
                    .cloned()
                    .ok_or_else(|| fail(format!("no question `{}` is waiting", q.id)))?;
                agent.answer(&q.id, &q.option).await
            }
            "ai.chat.cancel" => {
                let q: ChatRef = params(p)?;
                inner.cancel(&q.chat)
            }
            "ai.chat.end" => {
                let q: ChatRef = params(p)?;
                if let Ok(Some(a)) = inner.chat_agent(&q.chat) {
                    a.end(&q.chat);
                    // The program of this session alone.
                    if a.own().and_then(|o| o.plan.chat()) == Some(&q.chat) {
                        let id = inner.store.need(&q.chat, |c| c.about.agent.clone())?;
                        inner.drop_one(ctx, &format!("{id}/{}", q.chat)).await;
                    }
                }
                hooks::tell(ctx, &inner.store, &q.chat, On::Close, json!({}));
                inner.team_forget(ctx, &q.chat).await;
                inner.asks.forget(&inner.store, &q.chat);
                for id in inner.asks.opened(&q.chat) {
                    let _ = ctx.invoke("terminal.close", json!({ "id": id })).await;
                }
                // With its transcript, for good.
                Ok(json!({ "ended": inner.store.forget(&q.chat) }))
            }
            "ai.chat.list" => Ok(json!({ "chats": inner.store.list() })),
            "ai.chat.find" => {
                let q: FindTalks = params(p)?;
                let mut of = inner.store.metas();
                of.retain(|m| q.roots.is_empty() || m.roots.iter().any(|r| q.roots.contains(r)));
                let most = q.limit.unwrap_or(20).clamp(1, 100);
                let found =
                    crate::recall::find(&inner.store, &inner.recall, of, q.words, most).await?;
                Ok(json!({ "found": found }))
            }
            "ai.chat.said" => {
                let q: StepRef = params(p)?;
                let of = inner.store.metas().into_iter().find(|m| m.id == q.chat);
                let of = of.ok_or_else(|| fail(format!("unknown chat `{}`", q.chat)))?;
                let (store, recall) = (Arc::clone(&inner.store), Arc::clone(&inner.recall));
                let text = tokio::task::spawn_blocking(move || recall.read(&store, &of, q.n));
                let text = text.await.map_err(|e| fail(e.to_string()))?;
                Ok(json!({ "text": text }))
            }
            "ai.chat.handover" => {
                let q: Handover = params(p)?;
                inner.handover(ctx, &q).await
            }
            "ai.chat.rules" => {
                let q: ChatRef = params(p)?;
                let told = |c: &Chat| (c.about.rules_told.clone(), c.about.agent.clone());
                let (text, agent) = inner.store.need(&q.chat, told)?;
                Ok(json!({ "text": text, "agent": agent }))
            }
            "ai.connections" => inner.connections(ctx, params(p)?).await,
            c if c.starts_with("ai.connection.") => inner.connection(ctx, c, p).await,
            c if c.starts_with("ai.rules.") => rules::command(ctx, c, p).await,
            c if c.starts_with("ai.hooks.") => {
                crate::hook_book::command(ctx, &inner.store, c, p).await
            }
            c if c.starts_with("ai.plugins.") => crate::plugins::command(ctx, c, p).await,
            c if c.starts_with("ai.skills.") => skills::command(ctx, c, p).await,
            "ai.swarm.list" => Ok(inner.teams_shown()),
            "ai.swarm.switch" => {
                let q: TeamSwitch = params(p)?;
                inner.team_switch(ctx, &q.chat, q.on)
            }
            "ai.swarm.change" => inner.team_change(ctx, params(p)?).await,
            "ai.swarm.go_on" => inner.team_go_on(ctx, &params(p)?).await,
            "ai.swarm.stop" => inner.team_stop(ctx, &params(p)?).await,
            "ai.swarm.bring" => inner.team_bring(ctx, &params(p)?).await,
            "ai.swarm.try" => inner.team_try(ctx, &params(p)?).await,
            "ai.swarm.untry" => inner.team_untry(ctx, &params(p)?).await,
            "ai.swarm.drop" => inner.team_drop(ctx, &params(p)?).await,
            "ai.commit.draft" => {
                let d: Draft = params(p)?;
                inner.draft(ctx, d).await
            }
            "ai.commit.stop" | "ai.git.stop" => {
                let q: CommitRef = params(p)?;
                let root = canonical(&q.root)?;
                let all: &[&Mutex<Halts>] = if command == "ai.commit.stop" {
                    &[&inner.drafts]
                } else {
                    &[&inner.thinking, &inner.texts]
                };
                let mut stopped = false;
                for halts in all {
                    if let Some(n) = lock(halts).get(&root) {
                        n.notify_one();
                        stopped = true;
                    }
                }
                Ok(json!({ "stopped": stopped }))
            }
            "ai.pull.draft" => {
                let q: PullText = params(p)?;
                inner.pull_text(ctx, q).await
            }
            "ai.terminal.ask" => inner.line(ctx, params(p)?).await,
            "ai.terminal.ran" => {
                let q: LineRan = params(p)?;
                Ok(json!({ "known": inner.past.ran(&q.ask, q.line.trim()) }))
            }
            "ai.terminal.past" => Ok(json!({ "asked": inner.past.list() })),
            "ai.terminal.ways" => {
                // What "the quickest" is now, as far as it is known; no program is started.
                let mut quick = serde_json::Map::new();
                let known: Vec<(String, Value)> = inner.offers(ctx, |all| {
                    let mut l: Vec<_> = all.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    l.sort_by_key(|(_, v)| v["at"].as_u64());
                    l
                });
                for (k, v) in known {
                    let id = k.split('\n').next().unwrap_or_default().to_owned();
                    let m = quick::quickest(v["options"].as_array().map_or(&[], Vec::as_slice));
                    quick.insert(id, json!(m.map(|m| m.1)));
                }
                Ok(json!({ "words": line::WORDS, "form": line::FORM, "quick": quick }))
            }
            "ai.suggest" => inner.suggest(ctx, params(p)?).await,
            "ai.suggest.ready" => {
                let q: ReadyIn = params(p)?;
                if let Some(id) = Inner::suggester(ctx, q.agent.as_deref())? {
                    let root = canonical(&q.root)?;
                    if Inner::by_github(ctx, &id)? {
                        Inner::check_github(ctx, &root).await?;
                        inner.copilot(ctx).await?;
                    } else if lock(&inner.spare).is_none() {
                        inner.make_ready(ctx, &id, &root).await?;
                    }
                }
                Ok(json!({ "ok": true }))
            }
            "ai.suggest.stop" => {
                let older = lock(&inner.suggesting).take();
                if let Some((_, h)) = &older {
                    h.notify_one();
                }
                Ok(json!({ "stopped": older.is_some() }))
            }
            "ai.suggest.taken" => {
                let q: Taken = params(p)?;
                if let Some(item) = &q.item {
                    inner.copilot(ctx).await?.accepted(item, q.length).await?;
                }
                if let Some(p) = lock(&inner.paces).get_mut(&q.agent) {
                    p.taken += 1;
                }
                // How much, never what: the ledger is for ever.
                let told =
                    json!({ "agent": q.agent, "model": q.model, "lines": q.lines, "path": q.path });
                ctx.record("ai.suggest.taken", None, told).await?;
                Ok(json!({ "ok": true }))
            }
            "ai.suggest.state" => {
                let paces: serde_json::Map<String, Value> = lock(&inner.paces)
                    .iter()
                    .map(|(id, p)| {
                        let mut t: Vec<u64> = p.times.iter().copied().collect();
                        t.sort_unstable();
                        let ms = t.get(t.len() / 2);
                        (
                            id.clone(),
                            json!({ "ms": ms, "shown": p.shown, "taken": p.taken }),
                        )
                    })
                    .collect();
                let q: StateIn = params(p)?;
                // For a file: who it would be, and whether it comes by itself there.
                let here = match &q.path {
                    Some(path) => match Inner::suggester(ctx, q.agent.as_deref()) {
                        Ok(Some(id)) => {
                            let own = Inner::by_github(ctx, &id).unwrap_or(false);
                            let secret = suggest::secret(path);
                            let itself = by_itself(ctx, path, own) && !secret;
                            let may = !secret && !ctx.setting_locked(SUGGEST_WHEN);
                            json!({ "agent": id, "itself": itself, "may": may })
                        }
                        _ => Value::Null,
                    },
                    None => Value::Null,
                };
                Ok(json!({
                    "here": here, "words": suggest::WORDS, "form": suggest::FORM, "paces": paces,
                    "copilot": has_copilot_ls(ctx),
                }))
            }
            "ai.terminal.stop" => {
                let q: TermRef = params(p)?;
                let halt = lock(&inner.lines).get(&terminal(q.id)).cloned();
                if let Some(h) = &halt {
                    h.notify_one();
                }
                Ok(json!({ "stopped": halt.is_some() }))
            }
            "ai.git.plan" => inner.plan(ctx, p).await,
            "ai.git.plans" => Ok(json!({ "plans": inner.plans.list() })),
            "ai.git.show" => {
                let q: PlanRef = params(p)?;
                inner.plans.get(&q.plan)
            }
            "ai.git.confirm" => {
                let q: PlanRef = params(p)?;
                inner.plans.confirm(ctx, &q.plan).await
            }
            "ai.git.step" => {
                let q: PlanRef = params(p)?;
                inner.plans.step(ctx, &q.plan).await
            }
            "ai.git.run" => {
                let q: PlanRef = params(p)?;
                inner.plans.run(ctx, &q.plan).await
            }
            "ai.git.continue" => {
                let q: PlanRef = params(p)?;
                inner.plans.resume(ctx, &q.plan, q.confirm).await
            }
            "ai.git.cancel" => {
                let q: PlanRef = params(p)?;
                inner.plans.cancel(ctx, &q.plan, q.confirm).await
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn deactivate(&self) {
        self.inner
            .teams
            .closing
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(r) = lock(&self.inner.reaper).take() {
            r.abort();
        }
        if let Some(w) = lock(&self.inner.watcher).take() {
            w.abort();
            self.inner.asks.logs.unwatched();
        }
        self.inner.stop_all().await;
    }
}
