//! The `dev.core.ai` module: commands, settings and process lifetimes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::acp::{self, Agent, Chats};
use crate::commit;
use crate::copilot::{self, CompleteParams};
use crate::git_agent::{Goal, Plans};
use crate::instructions;
use crate::peer::{fail, lock, millis};
use crate::providers::{self, Kind, Provider};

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
    "ai.chat.authenticate",
    "ai.chat.start",
    "ai.chat.send",
    "ai.chat.updates",
    "ai.chat.questions",
    "ai.chat.answer",
    "ai.chat.cancel",
    "ai.chat.end",
    "ai.chat.list",
    "ai.commit.draft",
    "ai.git.plan",
    "ai.git.plans",
    "ai.git.show",
    "ai.git.confirm",
    "ai.git.step",
    "ai.git.run",
    "ai.git.continue",
    "ai.git.cancel",
];

/// Idle stop for AI processes (northstar §7.2): 15 minutes, 5 in economy
/// mode.
const DEFAULT_IDLE: Duration = Duration::from_secs(15 * 60);
const ECONOMY_IDLE: Duration = Duration::from_secs(5 * 60);
const DEFAULT_MEMORY_MB: u64 = 1536;
/// A commit summary is a short question.
const SUMMARY_TIMEOUT: Duration = Duration::from_secs(120);

struct Inner {
    ctx: OnceLock<ModuleContext>,
    copilot: tokio::sync::Mutex<Option<Arc<copilot::Server>>>,
    agents: Mutex<HashMap<String, Arc<Agent>>>,
    agent_start: tokio::sync::Mutex<()>,
    chats: Chats,
    plans: Plans,
    idle_override: Mutex<Option<Duration>>,
    reaper: Mutex<Option<tokio::task::JoinHandle<()>>>,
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
                ctx: OnceLock::new(),
                copilot: tokio::sync::Mutex::new(None),
                agents: Mutex::new(HashMap::new()),
                agent_start: tokio::sync::Mutex::new(()),
                chats: Arc::new(Mutex::new(HashMap::new())),
                plans: Plans::default(),
                idle_override: Mutex::new(None),
                reaper: Mutex::new(None),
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

#[derive(Debug, Deserialize)]
struct ChatStart {
    #[serde(default)]
    agent: Option<String>,
    root: PathBuf,
    #[serde(default)]
    workspace: Option<PathBuf>,
    /// Session-layer instructions.
    #[serde(default)]
    instructions: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatSend {
    chat: String,
    text: String,
}

#[derive(Debug, Deserialize)]
struct ChatRef {
    chat: String,
    #[serde(default)]
    after: Option<usize>,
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
    /// Mark the commit as co-authored by that agent (if the rules allow).
    #[serde(default)]
    co_author: bool,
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
}

impl Inner {
    fn ctx(&self) -> Result<&ModuleContext, PluginError> {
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

    fn agent_provider(ctx: &ModuleContext, id: &str) -> Result<Provider, PluginError> {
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

    fn instructions(&self, ctx: &ModuleContext, p: &InstructionParams) -> instructions::Merged {
        let org = ctx
            .data_dir("settings")
            .map(|s| s.join("instructions").join("org"));
        let layers = instructions::load(
            org.as_deref(),
            p.workspace.as_deref(),
            p.repo.as_deref(),
            p.session.as_deref(),
        );
        instructions::merge(&layers)
    }

    /// The running Copilot server, started on first use.
    async fn copilot(&self, ctx: &ModuleContext) -> Result<Arc<copilot::Server>, PluginError> {
        providers::check(ctx, providers::COPILOT)?;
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
            copilot::Server::start(ctx, &provider.command, Self::memory(ctx), &config).await?,
        );
        *slot = Some(Arc::clone(&server));
        self.wake.notify_one();
        Ok(server)
    }

    /// The running agent, started on first use.
    async fn agent(&self, ctx: &ModuleContext, id: &str) -> Result<Arc<Agent>, PluginError> {
        providers::check(ctx, id)?;
        let _starting = self.agent_start.lock().await;
        let existing = lock(&self.agents).get(id).cloned();
        if let Some(a) = existing {
            if a.peer().alive(ctx) {
                return Ok(a);
            }
            self.drop_agent(ctx, id, false).await;
        }
        let provider = Self::agent_provider(ctx, id)?;
        let agent = Arc::new(
            Agent::start(ctx, &provider, Self::memory(ctx), Arc::clone(&self.chats)).await?,
        );
        lock(&self.agents).insert(id.to_owned(), Arc::clone(&agent));
        self.wake.notify_one();
        Ok(agent)
    }

    async fn drop_agent(&self, ctx: &ModuleContext, id: &str, polite: bool) -> bool {
        let Some(a) = lock(&self.agents).remove(id) else {
            return false;
        };
        a.forget_all();
        // ACP has no shutdown request; closing the pipes and the process
        // tree is the way out.
        let _ = polite;
        a.peer().stop(ctx, false).await;
        true
    }

    fn chat_agent(&self, chat: &str) -> Result<Arc<Agent>, PluginError> {
        let id = acp::agent_of(&self.chats, chat)
            .ok_or_else(|| fail(format!("unknown chat `{chat}`")))?;
        lock(&self.agents)
            .get(&id)
            .cloned()
            .ok_or_else(|| fail(format!("the agent of chat `{chat}` has stopped")))
    }

    async fn stop_idle(&self) {
        let Ok(ctx) = self.ctx() else { return };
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
        let idle: Vec<String> = lock(&self.agents)
            .iter()
            .filter(|(_, a)| a.peer().idle() >= limit || !a.peer().alive(ctx))
            .map(|(k, _)| k.clone())
            .collect();
        for id in idle {
            tracing::info!(agent = %id, "stopping an idle agent");
            self.drop_agent(ctx, &id, true).await;
        }
    }

    async fn stop_all(&self) {
        let Ok(ctx) = self.ctx() else { return };
        if let Some(s) = self.copilot.lock().await.take() {
            s.peer().stop(ctx, true).await;
        }
        let ids: Vec<String> = lock(&self.agents).keys().cloned().collect();
        for id in ids {
            self.drop_agent(ctx, &id, true).await;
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
                let mut v = p.describe(providers::allowed(policy.clone(), &p.id));
                v["running"] = json!(match p.kind {
                    Kind::Completion => running_copilot,
                    Kind::Agent => agents.get(&p.id).is_some_and(|a| a.peer().alive(ctx)),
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

    async fn draft(&self, ctx: &ModuleContext, d: Draft) -> Result<Value, PluginError> {
        let agent_id = d.agent.clone().or_else(|| {
            ctx.setting("ai.commit.agent")
                .and_then(|v| v.as_str().map(str::to_owned))
                .filter(|s| !s.is_empty())
        });
        let mut summary = d.summary.clone().filter(|s| !s.trim().is_empty());
        let mut source = if summary.is_some() { "given" } else { "rules" };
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
            match self
                .ask_summary(ctx, id, &d.root, &text, d.ticket_title.as_deref())
                .await
            {
                Ok(Some(s)) => {
                    summary = Some(s);
                    source = "agent";
                }
                Ok(None) => {
                    note = Some(format!(
                        "agent `{id}` gave no usable summary; the rules' fallback was used"
                    ))
                }
                Err(e) => {
                    note = Some(format!(
                        "agent `{id}` could not write a summary ({e}); the rules' fallback was used"
                    ))
                }
            }
        }
        let co = if d.co_author && source == "agent" {
            agent_id.as_deref()
        } else {
            None
        };
        let mut out = ctx
            .invoke(
                "git.commit_template",
                commit::template_params(&d.root, summary.as_deref(), d.ticket_title.as_deref(), co),
            )
            .await?;
        out["summary_source"] = json!(source);
        if source == "agent" {
            out["agent"] = json!(agent_id);
        }
        if let Some(n) = note {
            out["note"] = json!(n);
        }
        Ok(out)
    }

    async fn ask_summary(
        &self,
        ctx: &ModuleContext,
        agent_id: &str,
        root: &str,
        diff: &str,
        ticket_title: Option<&str>,
    ) -> Result<Option<String>, PluginError> {
        let agent = self.agent(ctx, agent_id).await?;
        let root = canonical(Path::new(root))?;
        let merged = self.instructions(
            ctx,
            &InstructionParams {
                repo: Some(root.clone()),
                ..InstructionParams::default()
            },
        );
        let chat = agent.new_chat(&root, merged.text(), true).await?;
        let answer = tokio::time::timeout(
            SUMMARY_TIMEOUT,
            agent.prompt(&chat, &commit::prompt(diff, ticket_title)),
        )
        .await;
        if answer.is_err() {
            let _ = agent.cancel(&chat);
        }
        agent.end(&chat);
        let answer = answer.map_err(|_| fail("no answer in time"))??;
        Ok(answer["reply"].as_str().and_then(commit::clean_summary))
    }
}

fn spawn_reaper(inner: &Arc<Inner>) -> tokio::task::JoinHandle<()> {
    let weak: Weak<Inner> = Arc::downgrade(inner);
    tokio::spawn(async move {
        loop {
            let Some(inner) = weak.upgrade() else { return };
            inner.stop_idle().await;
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
                // The language server and agents reach their own services;
                // this module itself makes no network calls.
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:write", "settings:read"]),
                process: true,
                commands: strings(&["git.*"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&[
                    "ai.agent.wrote",
                    "ai.agent.tool",
                    "ai.agent.permission",
                    "ai.chat.turn",
                    "ai.plan.*",
                ]),
            },
        }
    }

    async fn activate(&self, ctx: &ModuleContext) -> Result<(), PluginError> {
        ctx.check_process()?;
        let _ = self.inner.ctx.set(ctx.clone());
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
                Ok(json!({ "idle_ms": millis(inner.idle()) }))
            }
            "ai.instructions" => {
                let q: InstructionParams = params(p)?;
                let m = inner.instructions(ctx, &q);
                Ok(json!({
                    "text": m.text(),
                    "sections": m.sections,
                    "sources": m.sources.iter().map(|(l, p)| json!({ "level": l, "path": p })).collect::<Vec<_>>(),
                    "refused": m.refused,
                }))
            }
            "ai.copilot.status" => {
                let slot = inner.copilot.lock().await;
                Ok(match slot.as_ref() {
                    Some(s) => s.status(ctx),
                    None => json!({
                        "running": false,
                        "allowed": providers::allowed(ctx.setting(providers::ALLOWED), providers::COPILOT),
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
                Ok(json!({ "agents": list }))
            }
            "ai.agent.stop" => {
                let q: AgentParams = params(p)?;
                let stopped = inner.drop_agent(ctx, &q.agent, true).await;
                Ok(json!({ "stopped": stopped }))
            }
            "ai.chat.authenticate" => {
                let q: AgentParams = params(p)?;
                let method = q.method.ok_or_else(|| fail("`method` is required"))?;
                inner
                    .agent(ctx, &q.agent)
                    .await?
                    .authenticate(&method)
                    .await
            }
            "ai.chat.start" => {
                let q: ChatStart = params(p)?;
                let id = q.agent.unwrap_or_else(|| providers::COPILOT.to_owned());
                let root = canonical(&q.root)?;
                let merged = inner.instructions(
                    ctx,
                    &InstructionParams {
                        repo: Some(root.clone()),
                        workspace: q.workspace,
                        session: q.instructions,
                    },
                );
                let agent = inner.agent(ctx, &id).await?;
                let chat = agent.new_chat(&root, merged.text(), false).await?;
                Ok(json!({
                    "chat": chat,
                    "agent": id,
                    "root": root,
                    "instructions_refused": merged.refused,
                }))
            }
            "ai.chat.send" => {
                let q: ChatSend = params(p)?;
                inner.chat_agent(&q.chat)?.prompt(&q.chat, &q.text).await
            }
            "ai.chat.updates" => {
                let q: ChatRef = params(p)?;
                acp::updates(&inner.chats, &q.chat, q.after.unwrap_or(0))
            }
            "ai.chat.questions" => {
                let q: Questions = params(p)?;
                let agents: Vec<Arc<Agent>> = lock(&inner.agents).values().cloned().collect();
                let list: Vec<Value> = agents
                    .iter()
                    .flat_map(|a| a.questions(q.chat.as_deref()))
                    .collect();
                Ok(json!({ "questions": list }))
            }
            "ai.chat.answer" => {
                let q: Answer = params(p)?;
                let agent = lock(&inner.agents)
                    .values()
                    .find(|a| a.has_question(&q.id))
                    .cloned()
                    .ok_or_else(|| fail(format!("no question `{}` is waiting", q.id)))?;
                agent.answer(&q.id, &q.option).await
            }
            "ai.chat.cancel" => {
                let q: ChatRef = params(p)?;
                inner.chat_agent(&q.chat)?.cancel(&q.chat)?;
                Ok(json!({ "cancelled": true }))
            }
            "ai.chat.end" => {
                let q: ChatRef = params(p)?;
                let ended = inner
                    .chat_agent(&q.chat)
                    .map(|a| a.end(&q.chat))
                    .unwrap_or(false);
                Ok(json!({ "ended": ended }))
            }
            "ai.chat.list" => Ok(json!({ "chats": acp::list(&inner.chats) })),
            "ai.commit.draft" => {
                let d: Draft = params(p)?;
                inner.draft(ctx, d).await
            }
            "ai.git.plan" => {
                let g: Goal = params(p)?;
                inner.plans.propose(ctx, g).await
            }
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
        if let Some(r) = lock(&self.inner.reaper).take() {
            r.abort();
        }
        self.inner.stop_all().await;
    }
}
