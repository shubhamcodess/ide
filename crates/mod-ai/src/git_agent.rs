//! The git agent (northstar §15.3, §15.6): it proposes a plan, waits for the
//! user to confirm it, then runs it one step at a time through the git
//! module. Every step runs as `agent:git` with the plan id as correlation
//! id, so the git module's own ledger events (rebased, pushed, …) carry the
//! agent; this module adds `ai.plan.*` events around them.
//!
//! Plans come from recipes over the repository's live state
//! ([`crate::git_goals`]), so what is shown is exactly what runs. A plan made for one HEAD
//! refuses to start once HEAD has moved. A step that stops (conflicts, a
//! push that would drop remote commits, a blocked identity) stops the plan;
//! the user resolves it and continues, or cancels, which aborts an
//! operation left half done.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use plugin_sdk::{Attribution, ModuleContext, PluginError};
use serde::Serialize;
use serde_json::{Value, json};

use crate::git_goals::{Before, Facts, Goal, Known, May, Step, named, recipe};
use crate::peer::{fail, lock};

/// The agent id in the ledger: `agent:git`.
pub const AGENT: &str = "git";

/// Where a plan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Shown, waiting for the user.
    Proposed,
    /// Confirmed; steps run on request.
    Confirmed,
    /// A step needs the user (conflicts, a confirmation, a block).
    Stopped,
    /// Every step ran.
    Done,
    /// The user cancelled it.
    Cancelled,
    /// A step failed.
    Failed,
}

/// A plan.
#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    /// Id, also the correlation id of every step.
    pub id: String,
    /// The worktree.
    pub root: String,
    /// The recipe.
    pub goal: String,
    /// One line for the user.
    pub summary: String,
    /// HEAD when planned.
    pub head: Option<String>,
    /// Branch when planned.
    pub branch: Option<String>,
    /// Steps in order.
    pub steps: Vec<Step>,
    /// State.
    pub state: State,
    /// Index of the next step to run.
    pub next: usize,
    /// Why it stopped: `{kind, ...}`.
    pub stop: Option<Value>,
    /// The account that understood the words, if one was asked.
    pub by: Option<String>,
    /// What one should know of it besides the steps.
    pub note: Option<String>,
    /// HEAD before the step that stopped.
    #[serde(skip)]
    stood: Option<String>,
    #[serde(skip)]
    busy: bool,
}

/// Classifies a step's answer: `None` when it finished, else the stop.
#[must_use]
pub fn stop_of(answer: &Value) -> Option<Value> {
    if answer.get("stopped").and_then(Value::as_bool) == Some(true) {
        return Some(json!({
            "kind": "conflicts",
            "conflicts": answer.get("conflicts"),
            "operation": answer.get("operation").or_else(|| answer.get("state")),
            "next": "resolve the files with git.resolve, then ai.git.continue (or ai.git.cancel)",
        }));
    }
    // A stash that clashes is brought back, and kept as well.
    if answer.get("applied").is_some()
        && answer["conflicts"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    {
        return Some(json!({
            "kind": "clashes",
            "conflicts": answer.get("conflicts"),
            "next": "solve the files, then ai.git.continue",
        }));
    }
    // A shelf that clashes is brought back with its marks, and kept as well.
    if answer.get("kept").is_some()
        && answer["conflicts"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    {
        return Some(json!({
            "kind": "clashes",
            "conflicts": answer.get("conflicts"),
            "next": "solve the files, then ai.git.continue",
        }));
    }
    if answer.get("rejected").and_then(Value::as_bool) == Some(true) {
        return Some(json!({
            "kind": "rejected",
            "message": answer.get("message"),
            "next": "ai.git.cancel, and a new plan; ai.git.continue tries it again",
        }));
    }
    if answer.get("confirm_required").and_then(Value::as_bool) == Some(true) {
        return Some(json!({
            "kind": "confirm_required",
            "details": answer,
            "next": "ai.git.continue with confirm: true runs it, ai.git.cancel drops the plan",
        }));
    }
    if let Some(b) = answer.get("blocked").filter(|b| !b.is_null()) {
        return Some(json!({
            "kind": "blocked",
            "blocked": b,
            "details": answer,
            "next": "fix it (see `fix`), then ai.git.continue retries the step",
        }));
    }
    None
}

/// Open plans.
#[derive(Debug, Default)]
pub struct Plans {
    map: Mutex<HashMap<String, Plan>>,
    next: AtomicU64,
}

fn attribution(plan: &str) -> Attribution {
    Attribution::new(AGENT, Some(plan))
}

/// The repository as it is.
///
/// # Errors
/// The git module refused to read.
pub async fn facts(ctx: &ModuleContext, root: &str) -> Result<Facts, PluginError> {
    let status = ctx.invoke("git.status", json!({ "root": root })).await?;
    let branches = ctx
        .invoke("git.branches", json!({ "root": root }))
        .await
        .unwrap_or(Value::Null);
    Ok(Facts::from(&status, &branches))
}

async fn head(ctx: &ModuleContext, root: &str) -> Option<String> {
    let s = ctx
        .invoke("git.status", json!({ "root": root }))
        .await
        .ok()?;
    s["head"].as_str().map(str::to_owned)
}

/// Looks the named commits up; one that is not there is left out.
async fn look_up(ctx: &ModuleContext, root: &str, goals: &[Goal], f: &mut Facts) {
    for rev in named(goals) {
        let ask = json!({ "root": root, "rev": rev, "limit": 1 });
        let Ok(log) = ctx.invoke("git.log", ask).await else {
            continue;
        };
        if let Some(k) = known(&log["commits"][0]) {
            f.commits.insert(rev, k);
        }
    }
    if goals.iter().any(|g| g.goal == "rework") {
        let ask = json!({ "root": root, "limit": LAST });
        let log = ctx.invoke("git.log", ask).await.unwrap_or(Value::Null);
        let all = log["commits"].as_array().into_iter().flatten();
        f.last = all.filter_map(known).collect();
    }
}

/// How far back commits can be reworked.
const LAST: usize = 100;

fn known(c: &Value) -> Option<Known> {
    Some(Known {
        sha: c["sha"].as_str()?.to_owned(),
        subject: c["subject"].as_str().unwrap_or_default().to_owned(),
        merge: c["parents"].as_array().is_some_and(|p| p.len() > 1),
    })
}

/// What to plan, and how it came about.
#[derive(Debug)]
pub struct Wanted {
    pub root: String,
    pub goals: Vec<Goal>,
    pub by: Option<String>,
    pub note: Option<String>,
    pub may: May,
}

/// Finished plans are kept to look at, but not without end.
const KEPT: usize = 40;

/// What a step runs: what comes before it, and the command itself.
type Work = (Vec<Before>, String, Value);

async fn work(ctx: &ModuleContext, id: &str, w: Work) -> Result<Value, PluginError> {
    let who = attribution(id);
    for (command, params) in w.0 {
        ctx.invoke_as(&who, &command, params).await?;
    }
    ctx.invoke_as(&who, &w.1, w.2).await
}

impl Plans {
    fn with<T>(
        &self,
        id: &str,
        f: impl FnOnce(&mut Plan) -> Result<T, PluginError>,
    ) -> Result<T, PluginError> {
        let mut map = lock(&self.map);
        let plan = map
            .get_mut(id)
            .ok_or_else(|| fail(format!("unknown plan `{id}`")))?;
        f(plan)
    }

    /// Reads the repository, builds a plan and records it as proposed.
    ///
    /// # Errors
    /// The goal does not fit, or the git module refused to read.
    pub async fn propose(&self, ctx: &ModuleContext, w: Wanted) -> Result<Value, PluginError> {
        let mut f = facts(ctx, &w.root).await?;
        look_up(ctx, &w.root, &w.goals, &mut f).await;
        let (summary, steps) = recipe(&w.root, &w.goals, &f, w.may)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let id = format!("plan-{stamp}-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let kinds: Vec<&str> = w.goals.iter().map(|g| g.goal.as_str()).collect();
        let plan = Plan {
            id: id.clone(),
            root: w.root,
            goal: kinds.join(", "),
            summary,
            head: f.head.clone(),
            branch: f.branch.clone(),
            steps,
            state: State::Proposed,
            next: 0,
            stop: None,
            by: w.by,
            note: w.note,
            stood: None,
            busy: false,
        };
        let shown = serde_json::to_value(&plan).map_err(|e| fail(e.to_string()))?;
        record(ctx, &id, true, "ai.plan.proposed", json!({
            "plan": id, "root": plan.root, "goal": plan.goal, "summary": plan.summary,
            "steps": plan.steps.iter().map(|s| json!({ "title": s.title, "command": s.command, "destructive": s.destructive })).collect::<Vec<_>>(),
        }))
        .await?;
        let mut map = lock(&self.map);
        let mut over: Vec<String> = map
            .values()
            .filter(|p| matches!(p.state, State::Done | State::Cancelled | State::Proposed))
            .map(|p| p.id.clone())
            .collect();
        over.sort();
        for old in over.iter().take(over.len().saturating_sub(KEPT)) {
            map.remove(old);
        }
        map.insert(id, plan);
        Ok(shown)
    }

    /// A plan as it stands.
    ///
    /// # Errors
    /// Unknown plan.
    pub fn get(&self, id: &str) -> Result<Value, PluginError> {
        self.with(id, |p| {
            serde_json::to_value(&*p).map_err(|e| fail(e.to_string()))
        })
    }

    /// Every plan, newest first.
    #[must_use]
    pub fn list(&self) -> Vec<Value> {
        let mut v: Vec<Value> = lock(&self.map)
            .values()
            .map(|p| json!({ "plan": p.id, "root": p.root, "summary": p.summary, "state": p.state, "next": p.next, "steps": p.steps.len() }))
            .collect();
        v.sort_by(|a, b| b["plan"].as_str().cmp(&a["plan"].as_str()));
        v
    }

    /// The user's confirmation.
    ///
    /// # Errors
    /// Unknown plan, not proposed, or HEAD moved since.
    pub async fn confirm(&self, ctx: &ModuleContext, id: &str) -> Result<Value, PluginError> {
        let (root, head, branch) = self.with(id, |p| {
            if p.state != State::Proposed {
                return Err(fail(format!(
                    "plan `{id}` is {:?}, not waiting for confirmation",
                    p.state
                )));
            }
            Ok((p.root.clone(), p.head.clone(), p.branch.clone()))
        })?;
        let now = facts(ctx, &root).await?;
        if now.head != head || now.branch != branch {
            self.with(id, |p| {
                p.state = State::Cancelled;
                Ok(())
            })?;
            return Err(fail(
                "the repository changed since this plan was made; make a new plan",
            ));
        }
        self.with(id, |p| {
            p.state = State::Confirmed;
            Ok(())
        })?;
        record(ctx, id, false, "ai.plan.confirmed", json!({ "plan": id })).await?;
        self.get(id)
    }

    /// Runs the next step. Returns the plan.
    ///
    /// # Errors
    /// Not confirmed, stopped, finished, already running, or the step
    /// failed (the plan is then `failed`).
    pub async fn step(&self, ctx: &ModuleContext, id: &str) -> Result<Value, PluginError> {
        let root = self.with(id, |p| Ok(p.root.clone()))?;
        let stood = head(ctx, &root).await;
        let (index, w) = self.with(id, |p| {
            match p.state {
                State::Confirmed => {}
                State::Proposed => return Err(fail("confirm the plan first (ai.git.confirm)")),
                State::Stopped => return Err(fail("the plan is stopped; continue or cancel it")),
                s => return Err(fail(format!("the plan is {s:?}"))),
            }
            if p.busy {
                return Err(fail("a step of this plan is already running"));
            }
            let s = p
                .steps
                .get_mut(p.next)
                .ok_or_else(|| fail("no steps left"))?;
            s.status = "running";
            p.busy = true;
            p.stood = stood;
            Ok((
                p.next,
                (s.before.clone(), s.command.clone(), s.params.clone()),
            ))
        })?;
        let answer = work(ctx, id, w).await;
        self.settle(ctx, id, index, answer).await
    }

    /// Records the outcome of step `index` and moves the plan on.
    async fn settle(
        &self,
        ctx: &ModuleContext,
        id: &str,
        index: usize,
        answer: Result<Value, PluginError>,
    ) -> Result<Value, PluginError> {
        let (event, data) = self.with(id, |p| {
            p.busy = false;
            let step = p.steps.get_mut(index).ok_or_else(|| fail("step vanished"))?;
            match &answer {
                Err(e) => {
                    step.status = "failed";
                    step.result = Some(json!({ "error": e.to_string() }));
                    p.state = State::Failed;
                    p.stop = Some(json!({ "kind": "failed", "message": e.to_string() }));
                    Ok(("ai.plan.failed", json!({ "plan": id, "step": index, "title": step.title, "error": e.to_string() })))
                }
                Ok(v) => {
                    step.result = Some(v.clone());
                    if let Some(stop) = stop_of(v) {
                        step.status = "stopped";
                        p.state = State::Stopped;
                        p.stop = Some(stop.clone());
                        Ok(("ai.plan.stopped", json!({ "plan": id, "step": index, "title": step.title, "kind": stop["kind"] })))
                    } else {
                        step.status = "done";
                        p.next = index + 1;
                        p.stop = None;
                        let title = step.title.clone();
                        if p.next >= p.steps.len() {
                            p.state = State::Done;
                        } else {
                            p.state = State::Confirmed;
                        }
                        Ok(("ai.plan.step", json!({ "plan": id, "step": index, "title": title, "done": p.state == State::Done })))
                    }
                }
            }
        })?;
        record(ctx, id, true, event, data).await?;
        if let Err(e) = answer {
            return Err(fail(format!(
                "plan `{id}` failed at step {}: {e}",
                index + 1
            )));
        }
        self.get(id)
    }

    /// Runs steps until the plan finishes or stops.
    ///
    /// # Errors
    /// As [`Plans::step`].
    pub async fn run(&self, ctx: &ModuleContext, id: &str) -> Result<Value, PluginError> {
        loop {
            let plan = self.step(ctx, id).await?;
            if plan["state"] != json!("confirmed") {
                return Ok(plan);
            }
        }
    }

    /// Continues a stopped plan: after conflicts, `git.continue`, unless the
    /// person finished it elsewhere; after a confirmation request, the same
    /// step with that yes (only when `confirm` is given); after a block or a
    /// failure, the same step again.
    ///
    /// # Errors
    /// Not stopped, or `confirm` missing for a confirmation.
    pub async fn resume(
        &self,
        ctx: &ModuleContext,
        id: &str,
        confirm: bool,
    ) -> Result<Value, PluginError> {
        let (root, kind, stood) = self.with(id, |p| {
            if !matches!(p.state, State::Stopped | State::Failed) || p.busy {
                return Err(fail("the plan is not stopped"));
            }
            let kind = p.stop.as_ref().and_then(|s| s["kind"].as_str());
            let kind = kind.unwrap_or_default().to_owned();
            Ok((p.root.clone(), kind, p.stood.clone()))
        })?;
        let mut finished = None;
        if kind == "conflicts" || kind == "clashes" {
            let now = facts(ctx, &root).await?;
            if now.files.iter().any(|f| f.conflicted) {
                return Err(fail("some files still clash; solve them first"));
            }
            if kind == "clashes" {
                finished = Some(json!({ "solved": true }));
            } else if now.in_progress.is_none() {
                // Gone on with, or aborted, where the person solved it.
                if now.head == stood {
                    return self.drop_rest(ctx, id, true).await;
                }
                finished = Some(json!({ "finished": "by the person", "after": now.head }));
            }
        }
        let (index, w) = self.with(id, |p| {
            if !matches!(p.state, State::Stopped | State::Failed) || p.busy {
                return Err(fail("the plan is not stopped"));
            }
            let s = p
                .steps
                .get_mut(p.next)
                .ok_or_else(|| fail("no step to continue"))?;
            let mut before = s.before.clone();
            let (command, params) = match kind.as_str() {
                "conflicts" | "clashes" => {
                    before.clear();
                    ("git.continue".to_owned(), json!({ "root": p.root }))
                }
                "confirm_required" => {
                    if !confirm {
                        return Err(fail(
                            "this step asks for confirmation: continue with confirm: true",
                        ));
                    }
                    // A yes to a protected branch is not one to losing commits.
                    let asked = p.stop.as_ref().map(|s| s["details"]["protected"].clone());
                    if asked.is_some_and(|a| !a.is_null()) {
                        s.params["protected_ok"] = json!(true);
                        (s.command.clone(), s.params.clone())
                    } else {
                        let mut q = s.params.clone();
                        q["confirm"] = json!(true);
                        (s.command.clone(), q)
                    }
                }
                _ => (s.command.clone(), s.params.clone()),
            };
            s.status = "running";
            p.busy = true;
            Ok((p.next, (before, command, params)))
        })?;
        let answer = match finished {
            Some(f) => Ok(f),
            None => work(ctx, id, w).await,
        };
        self.settle(ctx, id, index, answer).await
    }

    /// Cancels a plan; an operation it left half done is aborted. The abort
    /// drops the resolutions made so far, so without `confirm` it answers
    /// with what would be lost (the git module's `confirm_required`) and the
    /// plan stays stopped.
    ///
    /// # Errors
    /// Unknown plan, finished plan or a failed abort.
    pub async fn cancel(
        &self,
        ctx: &ModuleContext,
        id: &str,
        confirm: bool,
    ) -> Result<Value, PluginError> {
        let (root, abort) = self.with(id, |p| {
            if matches!(p.state, State::Done | State::Cancelled) || p.busy {
                return Err(fail(format!("the plan is {:?}", p.state)));
            }
            let abort = p.state == State::Stopped
                && p.stop.as_ref().and_then(|s| s.get("kind")) == Some(&json!("conflicts"));
            Ok((p.root.clone(), abort))
        })?;
        // Finished or aborted elsewhere: nothing is left to abort.
        let abort = abort && facts(ctx, &root).await?.in_progress.is_some();
        if abort {
            let answer = ctx
                .invoke_as(
                    &attribution(id),
                    "git.abort",
                    json!({ "root": root, "confirm": confirm }),
                )
                .await?;
            if answer.get("confirm_required").and_then(Value::as_bool) == Some(true) {
                return Ok(json!({
                    "plan": id,
                    "confirm_required": true,
                    "details": answer,
                    "next": "ai.git.cancel with confirm: true aborts the operation",
                }));
            }
        }
        self.drop_rest(ctx, id, abort).await
    }

    /// The steps that did not run are left out.
    async fn drop_rest(
        &self,
        ctx: &ModuleContext,
        id: &str,
        abort: bool,
    ) -> Result<Value, PluginError> {
        self.with(id, |p| {
            p.state = State::Cancelled;
            p.stop = None;
            for s in p.steps.iter_mut().skip(p.next) {
                if s.status != "failed" {
                    s.status = "skipped";
                }
            }
            Ok(())
        })?;
        record(
            ctx,
            id,
            false,
            "ai.plan.cancelled",
            json!({ "plan": id, "aborted": abort }),
        )
        .await?;
        self.get(id)
    }
}

/// Records a plan event, as the agent or as the module (the user's acts).
async fn record(
    ctx: &ModuleContext,
    plan: &str,
    as_agent: bool,
    event: &str,
    data: Value,
) -> Result<(), PluginError> {
    let ws = None;
    if as_agent {
        let frame = plugin_sdk::calls::Frame {
            attribution: Some(attribution(plan)),
            depth: 0,
        };
        plugin_sdk::calls::scope(frame, ctx.record(event, ws, data)).await?;
    } else {
        ctx.record(event, ws, data).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_are_classified() {
        assert_eq!(stop_of(&json!({"done": true})), None);
        assert_eq!(
            stop_of(&json!({"stopped": true, "conflicts": ["a"]})).unwrap()["kind"],
            "conflicts"
        );
        assert_eq!(
            stop_of(&json!({"confirm_required": true})).unwrap()["kind"],
            "confirm_required"
        );
        assert_eq!(
            stop_of(&json!({"blocked": "commit_rules"})).unwrap()["kind"],
            "blocked"
        );
        // A push the server refused is not a push that is done.
        assert_eq!(
            stop_of(&json!({"rejected": true})).unwrap()["kind"],
            "rejected"
        );
        assert_eq!(
            stop_of(&json!({"applied": "a", "conflicts": ["a"]})).unwrap()["kind"],
            "clashes"
        );
        assert_eq!(stop_of(&json!({"applied": "a", "conflicts": []})), None);
    }
}
