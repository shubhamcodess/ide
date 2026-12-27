//! The parts that are ready, all together, before one of them reaches the
//! person's branch (ADR-0117): merged in a copy of its own, where their
//! checks are run once more. Each may be right alone and not with the others.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use plugin_sdk::{ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{DEFAULT_MINUTES, MINUTES, Part, PartRef, State, end_of, number, proof};
use crate::peer::{fail, lock};
use crate::{hooks, logs, module::Inner};

const LINES: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Stands {
    Checks,
    Done,
    /// The program was closed while the checks ran.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Tried {
    name: String,
    /// Which look at its work: it may have gone on since.
    turn: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Check {
    command: String,
    ok: bool,
    said: String,
}

/// The parts of one repository in one copy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Trial {
    id: String,
    root: PathBuf,
    dir: PathBuf,
    branch: String,
    /// The commit it began at, and the one with all parts.
    base: String,
    head: String,
    parts: Vec<Tried>,
    /// Those that changed the same lines as one before them: left out.
    clash: Vec<Tried>,
    pub(super) state: Stands,
    checks: Vec<Check>,
    note: Option<String>,
}

fn job_of(id: &str) -> String {
    format!("together-{id}")
}

/// What is ready, each after the parts it needs.
fn ready(parts: &[Part]) -> Vec<Part> {
    let mut left: Vec<&Part> = parts
        .iter()
        .filter(|p| p.state == State::Done && p.branch.is_some())
        .collect();
    let mut out = Vec::new();
    while !left.is_empty() {
        let at = left
            .iter()
            .position(|p| !left.iter().any(|o| p.after.contains(&o.name)));
        out.push(left.remove(at.unwrap_or_default()).clone());
    }
    out
}

fn tried(p: &Part) -> Tried {
    Tried {
        name: p.name.clone(),
        turn: p.turn,
    }
}

impl Trial {
    /// Whether the parts went on, or others are ready since.
    fn is_old(&self, parts: &[Part]) -> bool {
        let mut now: Vec<Tried> = ready(parts)
            .iter()
            .filter(|p| p.root == self.root)
            .map(tried)
            .collect();
        let mut then: Vec<Tried> = self.parts.iter().chain(&self.clash).cloned().collect();
        let by = |t: &Tried| t.name.clone();
        now.sort_by_key(by);
        then.sort_by_key(by);
        now != then
    }

    pub(super) fn shown(&self, parts: &[Part]) -> Value {
        let names = |l: &[Tried]| l.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        json!({
            "id": self.id, "root": self.root, "dir": self.dir, "branch": self.branch,
            "base": self.base, "head": self.head,
            "parts": names(&self.parts), "clash": names(&self.clash),
            "state": self.state, "checks": self.checks, "note": self.note,
            "old": self.is_old(parts),
        })
    }
}

impl Inner {
    fn put_trial(&self, chat: &str, id: &str, f: impl FnOnce(&mut Trial)) -> bool {
        let there = lock(&self.teams.all)
            .get_mut(chat)
            .and_then(|s| s.trials.iter_mut().find(|t| t.id == id))
            .map(f)
            .is_some();
        self.teams.save(chat);
        there
    }

    /// Merges what is ready in a copy for each repository and checks it there.
    pub(crate) async fn team_try(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        q: &PartRef,
    ) -> Result<Value, PluginError> {
        let _one = self.teams.turn.lock().await;
        let parts = self
            .teams
            .see(&q.chat, |s| ready(&s.parts))
            .ok_or_else(|| fail("there is no swarm"))?;
        let mut roots: Vec<PathBuf> = Vec::new();
        for p in &parts {
            if !roots.contains(&p.root) {
                roots.push(p.root.clone());
            }
        }
        if roots.is_empty() {
            return Err(fail("no part is ready yet"));
        }
        for root in roots {
            self.trial_away(ctx, &q.chat, &root).await?;
            let its: Vec<&Part> = parts.iter().filter(|p| p.root == root).collect();
            for p in &its {
                // What the person changed in its copy goes along.
                self.keep_work(ctx, p).await?;
            }
            let made = self.try_in(ctx, &q.chat, &root, &its).await;
            self.team_news(ctx, &q.chat);
            made?;
        }
        Ok(self.teams_shown())
    }

    async fn try_in(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        chat: &str,
        root: &Path,
        parts: &[&Part],
    ) -> Result<(), PluginError> {
        let n = {
            let mut all = lock(&self.teams.all);
            let s = all.get_mut(chat).ok_or_else(|| fail("the swarm is gone"))?;
            s.tried += 1;
            s.tried
        };
        let id: String = chat.chars().filter(char::is_ascii_digit).collect();
        let id = format!("{}-{n}", &id[id.len().saturating_sub(5)..]);
        let st = ctx.invoke("git.status", json!({ "root": root })).await?;
        let base = st["head"].as_str().unwrap_or_default().to_owned();
        let branch = format!("agents/together-{id}");
        let q = json!({ "root": root, "branch": branch, "from": base });
        let made = ctx.invoke("git.worktree.add", q).await?;
        let dir = PathBuf::from(made["path"].as_str().unwrap_or_default());
        let trial = Trial {
            id: id.clone(),
            root: root.to_owned(),
            dir: dir.clone(),
            branch,
            head: base.clone(),
            base,
            parts: Vec::new(),
            clash: Vec::new(),
            state: Stands::Checks,
            checks: Vec::new(),
            note: None,
        };
        // Kept at once: whatever happens next, it can be put away.
        if let Some(s) = lock(&self.teams.all).get_mut(chat) {
            s.trials.push(trial);
        }
        self.teams.save(chat);
        let mut commands: Vec<String> = Vec::new();
        let joined = async {
            for p in parts {
                let q = json!({ "root": dir, "branch": p.branch });
                let r = ctx.invoke("git.merge", q).await?;
                if !r["blocked"].is_null() || r["confirm_required"] == true {
                    let why = r["message"].as_str().unwrap_or("Git asks for more first");
                    return Err(fail(format!("not merged: {why}")));
                }
                let clash = r["stopped"] == true;
                if clash {
                    let q = json!({ "root": dir, "confirm": true });
                    ctx.invoke("git.abort", q).await?;
                } else if let Some(c) = p.check.as_ref().filter(|c| !commands.contains(c)) {
                    commands.push(c.clone());
                }
                self.put_trial(chat, &id, |t| {
                    if clash { &mut t.clash } else { &mut t.parts }.push(tried(p));
                });
            }
            let st = ctx.invoke("git.status", json!({ "root": dir })).await?;
            Ok(st["head"].as_str().unwrap_or_default().to_owned())
        }
        .await;
        let head = match joined {
            Ok(head) => head,
            Err(e) => {
                self.put_trial(chat, &id, |t| {
                    t.state = Stands::Done;
                    t.note = Some(e.to_string());
                });
                return Err(e);
            }
        };
        self.put_trial(chat, &id, |t| t.head = head);
        if !proof::may_check(ctx) {
            commands.clear();
        }
        let (me, ctx, chat) = (Arc::clone(self), ctx.clone(), chat.to_owned());
        tokio::spawn(async move { me.check_all(&ctx, &chat, &id, &dir, commands).await });
        Ok(())
    }

    /// Runs the checks one after the other; all of them, so that one sees
    /// everything that does not go together.
    async fn check_all(
        &self,
        ctx: &ModuleContext,
        chat: &str,
        id: &str,
        dir: &Path,
        commands: Vec<String>,
    ) {
        let minutes = match number(ctx, MINUTES, DEFAULT_MINUTES) {
            0 => 60,
            n => n.min(24 * 60),
        };
        let time = Duration::from_secs(minutes * 60);
        for command in commands {
            let ran = hooks::shell(ctx, &job_of(id), &command, dir, time, LINES).await;
            if self.teams.closing.load(Ordering::Relaxed) {
                return;
            }
            let check = Check {
                ok: ran.code == Some(0),
                said: end_of(&logs::hide(&ran.output), 6000),
                command,
            };
            // Put away meanwhile: nobody asks any more.
            if !self.put_trial(chat, id, |t| t.checks.push(check)) {
                return;
            }
            self.team_news(ctx, chat);
        }
        self.put_trial(chat, id, |t| t.state = Stands::Done);
        self.team_news(ctx, chat);
    }

    /// The person is through with it.
    pub(crate) async fn team_untry(
        &self,
        ctx: &ModuleContext,
        q: &PartRef,
    ) -> Result<Value, PluginError> {
        let _one = self.teams.turn.lock().await;
        let roots = self.teams.see(&q.chat, |s| {
            s.trials.iter().map(|t| t.root.clone()).collect::<Vec<_>>()
        });
        for root in roots.unwrap_or_default() {
            self.trial_away(ctx, &q.chat, &root).await?;
        }
        self.team_news(ctx, &q.chat);
        Ok(self.teams_shown())
    }

    /// Puts the copy of a repository away with its branch, which holds only
    /// merges. What the person changed or committed there is never lost: with
    /// changes the copy stays, with commits its branch does.
    pub(super) async fn trial_away(
        &self,
        ctx: &ModuleContext,
        chat: &str,
        root: &Path,
    ) -> Result<(), PluginError> {
        let its = |s: &super::Swarm| s.trials.iter().find(|t| t.root == root).cloned();
        let Some(t) = self.teams.see(chat, its).flatten() else {
            return Ok(());
        };
        let _ = ctx.stop_job(&job_of(&t.id)).await;
        if t.dir.exists() {
            let st = ctx.invoke("git.status", json!({ "root": t.dir })).await?;
            let q = json!({ "root": root, "path": t.dir });
            if let Err(e) = ctx.invoke("git.worktree.remove", q).await {
                let why = format!("the copy with all parts, {}: {e}", t.dir.display());
                self.put_trial(chat, &t.id, |t| {
                    if t.state == Stands::Checks {
                        t.state = Stands::Stopped;
                    }
                    t.note = Some(why.clone());
                });
                self.team_news(ctx, chat);
                return Err(fail(why));
            }
            if st["head"] == t.head.as_str() {
                let q = json!({ "root": root, "name": t.branch, "confirm": true });
                if let Err(e) = ctx.invoke("git.branch.delete", q).await {
                    tracing::warn!(error = %e, "the branch with all parts stays");
                }
            }
        }
        if let Some(s) = lock(&self.teams.all).get_mut(chat) {
            s.trials.retain(|o| o.id != t.id);
        }
        self.teams.save(chat);
        Ok(())
    }

    /// Once none of its parts is left to bring in, it has done its work.
    pub(super) async fn trial_through(&self, ctx: &ModuleContext, chat: &str, root: &Path) {
        let left = self
            .teams
            .see(chat, |s| ready(&s.parts).iter().any(|p| p.root == root));
        if left == Some(false) {
            // Why it stays, if it does, stands at it.
            let _ = self.trial_away(ctx, chat, root).await;
        }
    }
}
