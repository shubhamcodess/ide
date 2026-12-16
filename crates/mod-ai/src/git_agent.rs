//! The git agent (northstar §15.3, §15.6): it proposes a plan, waits for the
//! user to confirm it, then runs it one step at a time through the git
//! module. Every step runs as `agent:git` with the plan id as correlation
//! id, so the git module's own ledger events (rebased, pushed, …) carry the
//! agent; this module adds `ai.plan.*` events around them.
//!
//! Plans come from recipes over the repository's live state, not from free
//! text, so what is shown is exactly what runs. A plan made for one HEAD
//! refuses to start once HEAD has moved. A step that stops (conflicts, a
//! push that would drop remote commits, a blocked identity) stops the plan;
//! the user resolves it and continues, or cancels, which aborts an
//! operation left half done.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use plugin_sdk::{Attribution, ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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

/// One step: a git module command.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    /// What it does, in words.
    pub title: String,
    /// The git module command.
    pub command: String,
    /// Its parameters.
    pub params: Value,
    /// Rewrites history or the remote.
    pub destructive: bool,
    /// `pending`, `done`, `stopped`, `failed` or `skipped`.
    pub status: &'static str,
    /// The command's answer, once run.
    pub result: Option<Value>,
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
    #[serde(skip)]
    busy: bool,
}

/// `ai.git.plan` parameters.
#[derive(Debug, Clone, Deserialize)]
pub struct Goal {
    /// The worktree.
    pub root: String,
    /// `rebase`, `sync`, `push` or `merge`.
    pub goal: String,
    /// For `rebase`: the new base (`origin/main`, `main`, a sha).
    #[serde(default)]
    pub onto: Option<String>,
    /// For `merge`: the branch to merge in.
    #[serde(default)]
    pub branch: Option<String>,
    /// For `sync`: `rebase` (default when there are local commits), `ff`
    /// or `merge`.
    #[serde(default)]
    pub mode: Option<String>,
    /// Remote, default `origin`.
    #[serde(default)]
    pub remote: Option<String>,
}

/// What the recipes need to know about the repository.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// HEAD.
    pub head: Option<String>,
    /// Current branch.
    pub branch: Option<String>,
    /// Upstream, `origin/x`.
    pub upstream: Option<String>,
    /// Commits ahead of the upstream.
    pub ahead: u64,
    /// Commits behind the upstream.
    pub behind: u64,
    /// An operation in progress (`rebase`, `merge`, …).
    pub in_progress: Option<String>,
    /// Remote names.
    pub remotes: Vec<String>,
}

impl Facts {
    /// From `git.status` and `git.branches` answers.
    #[must_use]
    pub fn from(status: &Value, branches: &Value) -> Self {
        let s = |k: &str| status.get(k).and_then(Value::as_str).map(str::to_owned);
        let mut remotes: Vec<String> = branches
            .get("remote")
            .or_else(|| branches.get("remotes"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|b| {
                let name = b
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| b.as_str())?;
                name.split_once('/').map(|(r, _)| r.to_owned())
            })
            .collect();
        remotes.sort();
        remotes.dedup();
        Self {
            head: s("head"),
            branch: s("branch"),
            upstream: s("upstream"),
            ahead: status.get("ahead").and_then(Value::as_u64).unwrap_or(0),
            behind: status.get("behind").and_then(Value::as_u64).unwrap_or(0),
            in_progress: s("state"),
            remotes,
        }
    }
}

fn step(title: String, command: &str, params: Value, destructive: bool) -> Step {
    Step {
        title,
        command: command.to_owned(),
        params,
        destructive,
        status: "pending",
        result: None,
    }
}

fn valid_ref(r: &str) -> Result<(), PluginError> {
    if r.is_empty() || r.starts_with('-') || r.contains(char::is_whitespace) || r.contains("..") {
        return Err(fail(format!("`{r}` is not a usable ref")));
    }
    Ok(())
}

fn plural(n: u64, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// Builds the steps for a goal. Pure: the caller reads the facts.
///
/// # Errors
/// The goal does not fit the repository's state.
pub fn recipe(goal: &Goal, f: &Facts) -> Result<(String, Vec<Step>), PluginError> {
    if let Some(op) = &f.in_progress {
        return Err(fail(format!(
            "a {op} is in progress; finish or abort it before planning"
        )));
    }
    let root = json!(goal.root);
    let remote = goal.remote.clone().unwrap_or_else(|| "origin".into());
    valid_ref(&remote)?;
    let branch = f.branch.clone();
    let on = branch.clone().unwrap_or_else(|| "a detached HEAD".into());
    let has_remote = |r: &str| f.remotes.iter().any(|x| x == r);
    match goal.goal.as_str() {
        "rebase" => {
            let onto = goal
                .onto
                .clone()
                .or_else(|| f.upstream.clone())
                .ok_or_else(|| fail("rebase needs `onto` (this branch has no upstream)"))?;
            valid_ref(&onto)?;
            if branch.is_none() {
                return Err(fail("rebase needs a branch; HEAD is detached"));
            }
            let mut steps = Vec::new();
            if let Some((r, _)) = onto.split_once('/')
                && has_remote(r)
            {
                steps.push(step(
                    format!("Fetch {r} so {onto} is current"),
                    "git.fetch",
                    json!({ "root": root, "remote": r }),
                    false,
                ));
            }
            steps.push(step(
                format!("Rebase {on} onto {onto} (local changes are stashed and restored)"),
                "git.rebase",
                json!({ "root": root, "onto": onto }),
                true,
            ));
            Ok((format!("Rebase {on} onto {onto}"), steps))
        }
        "sync" => {
            let b = branch.ok_or_else(|| fail("sync needs a branch; HEAD is detached"))?;
            let mode = goal
                .mode
                .clone()
                .unwrap_or_else(|| if f.ahead > 0 { "rebase" } else { "ff" }.into());
            if !matches!(mode.as_str(), "ff" | "rebase" | "merge") {
                return Err(fail(format!(
                    "unknown sync mode `{mode}` (ff, rebase, merge)"
                )));
            }
            let steps = vec![
                step(
                    format!("Fetch {remote}"),
                    "git.fetch",
                    json!({ "root": root, "remote": remote }),
                    false,
                ),
                step(
                    format!(
                        "Bring {b} up to date with {} ({mode}; {} ahead)",
                        f.upstream
                            .clone()
                            .unwrap_or_else(|| format!("{remote}/{b}")),
                        plural(f.ahead, "local commit"),
                    ),
                    "git.pull",
                    json!({ "root": root, "remote": remote, "mode": mode }),
                    mode == "rebase",
                ),
            ];
            Ok((format!("Sync {b} with {remote}"), steps))
        }
        "push" => {
            let b = branch.ok_or_else(|| fail("push needs a branch; HEAD is detached"))?;
            let diverged = f.upstream.is_some() && f.behind > 0 && f.ahead > 0;
            if f.upstream.is_some() && f.behind > 0 && f.ahead == 0 {
                return Err(fail(format!(
                    "{b} is {} behind its upstream with nothing to push; sync instead",
                    plural(f.behind, "commit")
                )));
            }
            let mut steps = vec![step(
                format!("Fetch {remote} to see what the remote has"),
                "git.fetch",
                json!({ "root": root, "remote": remote }),
                false,
            )];
            if diverged {
                steps.push(step(
                    format!(
                        "Push {b} with --force-with-lease, replacing {} on {remote} (asks again with the list first)",
                        plural(f.behind, "remote commit")
                    ),
                    "git.push",
                    json!({ "root": root, "remote": remote, "force": true }),
                    true,
                ));
            } else {
                steps.push(step(
                    format!("Push {b} to {remote} ({})", plural(f.ahead, "commit")),
                    "git.push",
                    json!({ "root": root, "remote": remote }),
                    false,
                ));
            }
            Ok((format!("Push {b} to {remote}"), steps))
        }
        "merge" => {
            let other = goal
                .branch
                .clone()
                .ok_or_else(|| fail("merge needs `branch`"))?;
            valid_ref(&other)?;
            let mut steps = Vec::new();
            if let Some((r, _)) = other.split_once('/')
                && has_remote(r)
            {
                steps.push(step(
                    format!("Fetch {r}"),
                    "git.fetch",
                    json!({ "root": root, "remote": r }),
                    false,
                ));
            }
            steps.push(step(
                format!("Merge {other} into {on}"),
                "git.merge",
                json!({ "root": root, "branch": other }),
                false,
            ));
            Ok((format!("Merge {other} into {on}"), steps))
        }
        other => Err(fail(format!(
            "unknown goal `{other}` (rebase, sync, push, merge)"
        ))),
    }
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
    if answer.get("confirm_required").and_then(Value::as_bool) == Some(true) {
        return Some(json!({
            "kind": "confirm_required",
            "details": answer,
            "next": "ai.git.continue with confirm: true runs it, ai.git.cancel drops the plan",
        }));
    }
    if let Some(b) = answer.get("blocked") {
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

async fn facts(ctx: &ModuleContext, root: &str) -> Result<Facts, PluginError> {
    let status = ctx.invoke("git.status", json!({ "root": root })).await?;
    let branches = ctx
        .invoke("git.branches", json!({ "root": root }))
        .await
        .unwrap_or(Value::Null);
    Ok(Facts::from(&status, &branches))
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
    pub async fn propose(&self, ctx: &ModuleContext, goal: Goal) -> Result<Value, PluginError> {
        let f = facts(ctx, &goal.root).await?;
        let (summary, steps) = recipe(&goal, &f)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let id = format!("plan-{stamp}-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let plan = Plan {
            id: id.clone(),
            root: goal.root.clone(),
            goal: goal.goal.clone(),
            summary,
            head: f.head.clone(),
            branch: f.branch.clone(),
            steps,
            state: State::Proposed,
            next: 0,
            stop: None,
            busy: false,
        };
        let shown = serde_json::to_value(&plan).map_err(|e| fail(e.to_string()))?;
        record(ctx, &id, true, "ai.plan.proposed", json!({
            "plan": id, "root": plan.root, "goal": plan.goal, "summary": plan.summary,
            "steps": plan.steps.iter().map(|s| json!({ "title": s.title, "command": s.command, "destructive": s.destructive })).collect::<Vec<_>>(),
        }))
        .await?;
        lock(&self.map).insert(id, plan);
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
            .map(|p| json!({ "plan": p.id, "summary": p.summary, "state": p.state, "next": p.next, "steps": p.steps.len() }))
            .collect();
        v.sort_by(|a, b| b["plan"].as_str().cmp(&a["plan"].as_str()));
        v
    }

    /// The user's confirmation.
    ///
    /// # Errors
    /// Unknown plan, not proposed, or HEAD moved since.
    pub async fn confirm(&self, ctx: &ModuleContext, id: &str) -> Result<Value, PluginError> {
        let (root, head) = self.with(id, |p| {
            if p.state != State::Proposed {
                return Err(fail(format!(
                    "plan `{id}` is {:?}, not waiting for confirmation",
                    p.state
                )));
            }
            Ok((p.root.clone(), p.head.clone()))
        })?;
        let now = facts(ctx, &root).await?;
        if now.head != head {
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
        let (index, command, params) = self.with(id, |p| {
            match p.state {
                State::Confirmed => {}
                State::Proposed => return Err(fail("confirm the plan first (ai.git.confirm)")),
                State::Stopped => return Err(fail("the plan is stopped; continue or cancel it")),
                s => return Err(fail(format!("the plan is {s:?}"))),
            }
            if p.busy {
                return Err(fail("a step of this plan is already running"));
            }
            let s = p.steps.get(p.next).ok_or_else(|| fail("no steps left"))?;
            p.busy = true;
            Ok((p.next, s.command.clone(), s.params.clone()))
        })?;
        let answer = ctx.invoke_as(&attribution(id), &command, params).await;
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

    /// Continues a stopped plan: after conflicts, `git.continue`; after a
    /// confirmation request, the same step with `confirm: true` (only when
    /// `confirm` is given); after a block, the same step again.
    ///
    /// # Errors
    /// Not stopped, or `confirm` missing for a confirmation.
    pub async fn resume(
        &self,
        ctx: &ModuleContext,
        id: &str,
        confirm: bool,
    ) -> Result<Value, PluginError> {
        let (index, command, params) = self.with(id, |p| {
            if p.state != State::Stopped || p.busy {
                return Err(fail("the plan is not stopped"));
            }
            let kind = p
                .stop
                .as_ref()
                .and_then(|s| s.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let s = p
                .steps
                .get(p.next)
                .ok_or_else(|| fail("no step to continue"))?;
            let (command, params) = match kind.as_str() {
                "conflicts" => ("git.continue".to_owned(), json!({ "root": p.root })),
                "confirm_required" => {
                    if !confirm {
                        return Err(fail(
                            "this step asks for confirmation: continue with confirm: true",
                        ));
                    }
                    let mut q = s.params.clone();
                    q["confirm"] = json!(true);
                    (s.command.clone(), q)
                }
                _ => (s.command.clone(), s.params.clone()),
            };
            p.busy = true;
            Ok((p.next, command, params))
        })?;
        let answer = ctx.invoke_as(&attribution(id), &command, params).await;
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
        self.with(id, |p| {
            p.state = State::Cancelled;
            for s in p.steps.iter_mut().skip(p.next) {
                if s.status == "pending" || s.status == "stopped" {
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

    fn facts() -> Facts {
        Facts {
            head: Some("abc".into()),
            branch: Some("feature/x".into()),
            upstream: Some("origin/feature/x".into()),
            ahead: 2,
            behind: 3,
            in_progress: None,
            remotes: vec!["origin".into()],
        }
    }

    fn goal(g: &str) -> Goal {
        Goal {
            root: "/r".into(),
            goal: g.into(),
            onto: None,
            branch: None,
            mode: None,
            remote: None,
        }
    }

    #[test]
    fn recipes_follow_the_repository() {
        let mut g = goal("rebase");
        g.onto = Some("origin/main".into());
        let (summary, steps) = recipe(&g, &facts()).unwrap();
        assert_eq!(summary, "Rebase feature/x onto origin/main");
        assert_eq!(
            steps.iter().map(|s| s.command.as_str()).collect::<Vec<_>>(),
            ["git.fetch", "git.rebase"]
        );
        assert!(steps[1].destructive);

        g.onto = Some("main".into());
        assert_eq!(recipe(&g, &facts()).unwrap().1.len(), 1);
        g.onto = Some("--exec=x".into());
        assert!(recipe(&g, &facts()).is_err());

        let (_, push) = recipe(&goal("push"), &facts()).unwrap();
        assert_eq!(push[1].params["force"], true);
        assert!(push[1].params.get("confirm").is_none());

        let (_, sync) = recipe(&goal("sync"), &facts()).unwrap();
        assert_eq!(sync[1].params["mode"], "rebase");

        let mut busy = facts();
        busy.in_progress = Some("rebase".into());
        assert!(recipe(&goal("sync"), &busy).is_err());
        assert!(recipe(&goal("dance"), &facts()).is_err());
    }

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
    }
}
