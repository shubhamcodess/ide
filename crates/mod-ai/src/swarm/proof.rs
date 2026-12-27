//! What makes a part of a swarm more than its agent's word (ADR-0116): who
//! does it with which model, the check that the app runs itself, and the
//! review by another session. What they find goes back by itself, a few times.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use plugin_sdk::{ModuleContext, PluginError};
use serde_json::{Value, json};

use super::{
    DEFAULT_MINUTES, MINUTES, NOBODY, Part, Stage, State, USUAL_MODEL, Verdict, WHO, Want, Who,
    end_of, number,
};
use crate::module::{ChatStart, Inner, OptionsOf};
use crate::peer::{fail, lock};
use crate::session::Say;
use crate::{files, hooks, logs, providers};

/// How often a check or a review may send a part back.
const ROUNDS: &str = "ai.swarm.rounds";
const DEFAULT_ROUNDS: u64 = 2;
/// Whether the app runs the commands of a plan at all.
const CHECKS: &str = "ai.swarm.checks";
/// Lines of a check's output that are kept.
const LINES: usize = 120;
/// More changes than this the reviewer reads with Git.
const MOST_DIFF: usize = 60_000;
/// Said before what is not the person's word.
const NOT_THE_PERSON: &str = "This is the IDE, not the person.";

pub(super) fn may_check(ctx: &ModuleContext) -> bool {
    ctx.setting(CHECKS) != Some(Value::Bool(false))
}

/// What is known of a part that is done, for the one that leads.
pub(super) fn in_words(p: &Part) -> String {
    let mut out = String::new();
    if let Some(v) = &p.checked {
        out.push_str(if v.ok {
            "; its check passed"
        } else {
            "; its check fails"
        });
    }
    if let Some(v) = &p.reviewed {
        out.push_str(if v.ok {
            "; the review is fine with it"
        } else {
            "; the reviewer wants changes"
        });
    }
    out
}

/// It stands still, but not because its agent was not through.
pub(super) fn was_tested(p: &Part) -> bool {
    matches!(p.state, State::Stopped | State::Failed)
        && matches!(p.stage, Stage::Checks | Stage::Reviews)
}

/// Reads the last line that holds a verdict; `None` when there is none.
fn verdict(said: &str) -> Option<bool> {
    let line = said
        .lines()
        .rev()
        .find(|l| l.to_uppercase().contains("VERDICT:"))?;
    let word = line.to_lowercase();
    let word = word.rsplit("verdict:").next()?;
    let word = word.trim_matches(|c: char| !c.is_ascii_alphabetic());
    if word.starts_with("ok") || word.starts_with("approve") {
        Some(true)
    } else if word.starts_with("change") {
        Some(false)
    } else {
        None
    }
}

/// Changes as a patch, for reading.
fn patch(diff: &Value) -> String {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut out = String::new();
    for f in list(&diff["files"]) {
        let path = f["path"].as_str().unwrap_or_default();
        let status = f["status"].as_str().unwrap_or_default();
        out.push_str(&format!("--- {path} ({status})\n"));
        for h in list(&f["hunks"]) {
            out.push_str(&format!("@@ line {} @@\n", h["new_start"]));
            for l in list(&h["lines"]) {
                out.push_str(l["kind"].as_str().unwrap_or(" "));
                out.push_str(l["text"].as_str().unwrap_or_default());
                out.push('\n');
            }
        }
    }
    out
}

/// A model by what the person called it.
fn find_model(options: &Value, name: &str) -> Result<String, Vec<String>> {
    let mut all: Vec<(String, String)> = Vec::new();
    let models = options.as_array().into_iter().flatten();
    for o in models.filter(|o| o["category"] == "model") {
        for m in o["options"].as_array().into_iter().flatten() {
            let group = m["options"].as_array().cloned();
            for m in group.unwrap_or_else(|| vec![m.clone()]) {
                let value = m["value"].as_str().unwrap_or_default().to_owned();
                all.push((m["name"].as_str().unwrap_or(&value).to_owned(), value));
            }
        }
    }
    let want = name.trim().to_lowercase();
    let same = |(n, v): &&(String, String)| n.to_lowercase() == want || v.to_lowercase() == want;
    all.iter()
        .find(same)
        .or_else(|| all.iter().find(|(n, _)| n.to_lowercase().contains(&want)))
        .map(|(_, v)| v.clone())
        .ok_or_else(|| all.into_iter().map(|(n, _)| n).collect())
}

impl Inner {
    /// Whether an account may do a part in this folder.
    pub(super) async fn may_work(
        ctx: &ModuleContext,
        agent: &str,
        root: &Path,
    ) -> Result<(), PluginError> {
        let known = Self::agent_provider(ctx, agent)?;
        providers::check(ctx, agent, known.vendor)?;
        Self::check_place(ctx, &known, root).await
    }

    /// Who does a part of a size, or the review: the account `agent`, else the
    /// one of the settings, else the one that leads. Its model is the one of the
    /// settings; without one, the quickest for what is small, and what the lead
    /// works with for the rest. `None`: nobody.
    pub(super) async fn who_for(
        &self,
        ctx: &ModuleContext,
        lead: &str,
        role: &str,
        root: &Path,
        agent: Option<&str>,
    ) -> Option<Who> {
        let set = |k: &str| {
            ctx.setting(&format!("{WHO}.{role}.{k}"))
                .and_then(|v| v.as_str().map(str::to_owned))
                .filter(|s| !s.is_empty())
        };
        let (leads, its) = self
            .store
            .see(lead, |c| (c.about.agent.clone(), c.about.options.clone()))?;
        let chosen = set("agent").filter(|a| agent.is_none_or(|b| a == b));
        if agent.is_none() && chosen.as_deref() == Some(NOBODY) {
            return None;
        }
        let mut id = agent.map(str::to_owned).or(chosen.clone());
        // An account that may not work here is no reason to have no plan.
        if let Some(a) = &id
            && Self::may_work(ctx, a, root).await.is_err()
        {
            id = None;
        }
        let id = id.unwrap_or_else(|| leads.clone());
        let mut want = Want::new();
        // A model belongs to the account it was chosen for.
        let of_this = set("agent").as_ref() == Some(&id);
        match set("model").filter(|m| of_this || m == USUAL_MODEL) {
            Some(m) if m == USUAL_MODEL => {}
            Some(m) => {
                want.insert("model".to_owned(), json!(m));
            }
            None if role == "small" => {
                let quick = self.quick_model(ctx, "ai.swarm.quick", &id, root).await;
                if let Some((m, _)) = quick {
                    want.insert("model".to_owned(), json!(m));
                }
            }
            None if id == leads => {
                for o in &its {
                    if let Some(k @ ("model" | "thought_level")) = o["category"].as_str()
                        && !o["currentValue"].is_null()
                    {
                        want.insert(k.to_owned(), o["currentValue"].clone());
                    }
                }
            }
            None => {}
        }
        Some(Who { agent: id, want })
    }

    pub(super) async fn model_named(
        &self,
        ctx: &ModuleContext,
        agent: &str,
        root: &Path,
        name: &str,
    ) -> Result<String, String> {
        for ask in [false, true] {
            let q = OptionsOf {
                agent: agent.to_owned(),
                root: root.to_owned(),
                want: Want::new(),
                ask,
            };
            let offer = self.options_of(ctx, q).await.map_err(|e| e.to_string())?;
            match find_model(&offer["options"], name) {
                Ok(m) => return Ok(m),
                Err(all) if ask => {
                    return Err(format!(
                        "there is no model `{name}`; {agent} has: {}",
                        all.join(", ")
                    ));
                }
                Err(_) => {}
            }
        }
        Err(format!("there is no model `{name}`"))
    }

    /// The person says who reviews the parts of a plan.
    pub(super) async fn change_review(
        &self,
        ctx: &ModuleContext,
        chat: &str,
        who: &Who,
    ) -> Result<Value, PluginError> {
        let (root, now) = self
            .teams
            .see(chat, |s| {
                (s.parts.first().map(|p| p.root.clone()), s.review.clone())
            })
            .ok_or_else(|| fail("there is no swarm"))?;
        let next = if who.agent.is_empty() {
            None
        } else {
            let root = root.unwrap_or_default();
            Self::may_work(ctx, &who.agent, &root).await?;
            let mut next = match now {
                Some(n) if n.agent == who.agent => n,
                _ => self
                    .who_for(ctx, chat, "review", &root, Some(&who.agent))
                    .await
                    .unwrap_or_default(),
            };
            next.want.extend(who.want.clone());
            Some(next)
        };
        if let Some(s) = lock(&self.teams.all).get_mut(chat) {
            s.review = next;
        }
        self.teams.save(chat);
        self.team_news(ctx, chat);
        Ok(self.teams_shown())
    }

    /// Whether a part is still at a step.
    fn is_at(&self, lead: &str, name: &str, stage: Stage) -> bool {
        !self
            .teams
            .closing
            .load(std::sync::atomic::Ordering::Relaxed)
            && self
                .teams
                .see(lead, |s| {
                    s.part(name)
                        .is_some_and(|p| p.state == State::Works && p.stage == stage)
                })
                .unwrap_or_default()
    }

    fn turn_of(&self, lead: &str, name: &str) -> Option<u64> {
        self.teams
            .see(lead, |s| s.part(name).map(|p| p.turn))
            .flatten()
    }

    /// Its agent is through: the check, then the review. Goes on by itself.
    pub(super) fn prove(self: &Arc<Self>, ctx: &ModuleContext, lead: &str, name: &str) {
        self.teams.put(lead, name, |p| {
            p.state = State::Works;
            p.stage = Stage::Checks;
            p.note = None;
            p.turn += 1;
        });
        let turn = self.turn_of(lead, name);
        let (me, ctx) = (Arc::clone(self), ctx.clone());
        let (lead, name) = (lead.to_owned(), name.to_owned());
        tokio::spawn(async move {
            if let Err(e) = me.proving(&ctx, &lead, &name, turn).await
                && !me.teams.closing.load(std::sync::atomic::Ordering::Relaxed)
            {
                me.teams.put(&lead, &name, |p| {
                    if p.state == State::Works {
                        p.state = State::Failed;
                        p.note = Some(e.to_string());
                        p.told = false;
                    }
                });
            }
            me.team_news(&ctx, &lead);
            me.advance(&ctx).await;
        });
    }

    async fn proving(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        name: &str,
        turn: Option<u64>,
    ) -> Result<(), PluginError> {
        let seen = self
            .teams
            .see(lead, |s| (s.part(name).cloned(), s.review.clone()));
        let Some((Some(p), review)) = seen else {
            return Ok(());
        };
        let Some(dir) = p.dir.clone().filter(|d| d.exists()) else {
            return self.proven(lead, name);
        };
        let st = ctx.invoke("git.status", json!({ "root": dir })).await?;
        let head = st["head"].as_str().unwrap_or_default().to_owned();
        if p.base.as_deref() == Some(head.as_str()) {
            // It changed nothing: there is nothing to look at.
            return self.proven(lead, name);
        }
        let known = |v: &Option<Verdict>| v.as_ref().is_some_and(|v| v.at == head);
        if let Some(command) = p.check.as_ref().filter(|_| may_check(ctx))
            && !(known(&p.checked) && p.checked.as_ref().is_some_and(|v| v.ok))
        {
            self.team_news(ctx, lead);
            let ran = self.run_check(ctx, &p, &dir, command).await;
            // Stopped, or begun anew after more was said to its agent.
            if !self.is_at(lead, name, Stage::Checks) || self.turn_of(lead, name) != turn {
                return Ok(());
            }
            let ok = ran.code == Some(0);
            let said = logs::hide(&ran.output);
            self.teams.put(lead, name, |p| {
                p.checked = Some(Verdict {
                    ok,
                    said: said.clone(),
                    at: head.clone(),
                });
            });
            if !ok {
                let how = ran
                    .code
                    .map_or("did not end".to_owned(), |c| format!("ended with {c}"));
                let text = format!(
                    "{NOT_THE_PERSON} The check of your part failed.\n\n`{command}` {how}. The end of its output:\n\n{}\n\nFind out why and mend it, in your part. If the cause is not in your part, say so instead.",
                    end_of(&said, 6000)
                );
                let note = format!("Its check fails: {command}");
                return self
                    .send_back(ctx, lead, name, text, State::Failed, note)
                    .await;
            }
        }
        match review {
            Some(who) if !known(&p.reviewed) => {
                self.begin_review(ctx, lead, &p, &who, &dir, &head).await
            }
            _ => self.proven(lead, name),
        }
    }

    /// Runs the check as a job of its own in the copy.
    async fn run_check(
        &self,
        ctx: &ModuleContext,
        p: &Part,
        dir: &Path,
        command: &str,
    ) -> hooks::Ran {
        let minutes = match number(ctx, MINUTES, DEFAULT_MINUTES) {
            0 => 60,
            n => n.min(24 * 60),
        };
        let time = Duration::from_secs(minutes * 60);
        hooks::shell(ctx, &job_of(p), command, dir, time, LINES).await
    }

    fn proven(&self, lead: &str, name: &str) -> Result<(), PluginError> {
        self.teams.put(lead, name, |p| {
            if p.state == State::Works {
                p.state = State::Done;
                p.told = false;
            }
        });
        Ok(())
    }

    /// The part goes back to its agent, or ends as `end` after enough tries.
    async fn send_back(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        name: &str,
        text: String,
        end: State,
        note: String,
    ) -> Result<(), PluginError> {
        let p = self.teams.see(lead, |s| s.part(name).cloned()).flatten();
        let Some(p) = p else { return Ok(()) };
        let worker = p.chat.filter(|c| self.store.see(c, |_| ()).is_some());
        let (Some(worker), true) = (worker, p.rounds < number(ctx, ROUNDS, DEFAULT_ROUNDS)) else {
            self.teams.put(lead, name, |p| {
                p.state = end;
                p.note = Some(note);
                p.told = false;
            });
            return Ok(());
        };
        self.teams.put(lead, name, |p| {
            p.stage = Stage::Mends;
            p.rounds += 1;
        });
        self.team_news(ctx, lead);
        let say = Say {
            text,
            ..Say::default()
        };
        self.go_when_free(ctx, lead, name, Stage::Mends, &worker, say)
            .await;
        Ok(())
    }

    /// Begins a turn of a session as soon as one more may work, unless the
    /// part is stopped meanwhile.
    async fn go_when_free(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        name: &str,
        stage: Stage,
        chat: &str,
        say: Say,
    ) {
        while self.is_at(lead, name, stage) {
            if self.take(ctx, chat).is_ok() {
                self.go(ctx, chat.to_owned(), say);
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn begin_review(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        p: &Part,
        who: &Who,
        dir: &Path,
        head: &str,
    ) -> Result<(), PluginError> {
        if !self.is_at(lead, &p.name, Stage::Checks) {
            return Ok(());
        }
        let base = p.base.clone().unwrap_or_default();
        let q = json!({ "root": dir, "from": base, "to": head });
        let changes = patch(&ctx.invoke("git.diff", q).await?);
        let changes = if changes.len() > MOST_DIFF {
            format!("They are long; read them with `git diff {base}..{head}`.")
        } else {
            format!("```diff\n{changes}```")
        };
        let checked = self.teams.see(lead, |s| {
            let v = s.part(&p.name)?.checked.clone()?;
            v.ok.then(|| p.check.clone()).flatten()
        });
        let checked = checked.flatten().map_or(String::new(), |c| {
            format!("\n\nThis was run and passed: `{c}`")
        });
        // The one that looked before knows what it asked for.
        let before = p
            .reviewer
            .clone()
            .filter(|c| self.store.see(c, |_| ()).is_some());
        let end = "End with one line of its own: `VERDICT: ok` if it can be brought in, or `VERDICT: changes` if something has to change first.";
        let (chat, text) = if let Some(c) = before {
            let text = format!(
                "{NOT_THE_PERSON} The agent worked on what you found. See whether it is right now, and whether something new is wrong. The whole part again:\n\n{changes}{checked}\n\n{end}"
            );
            (c, text)
        } else {
            let start = ChatStart {
                agent: Some(who.agent.clone()),
                root: dir.to_owned(),
                title: Some(format!("Review: {}", p.title)),
                parent: Some(lead.to_owned()),
                options: who.want.clone(),
                ..ChatStart::default()
            };
            let c = self.start_chat(ctx, start).await?;
            let c = c["chat"].as_str().unwrap_or_default().to_owned();
            let goal = self.teams.see(lead, |s| s.goal.clone()).unwrap_or_default();
            let text = format!(
                "{NOT_THE_PERSON} You review the work of another agent, in its copy of the repository: {} . Change no files and commit nothing.\n\nThe whole task: {goal}\n\nIts part: {}\n\n{}\n\nWhat it changed:\n\n{changes}{checked}\n\n\
                 Read the code around the changes where you need it. Look for what matters: whether it does what the part asks, bugs, lost data, unsafe or slow code, broken callers, missing tests for new behaviour. Leave matters of taste out. \
                 List what has to change, the worst first, each with file and line, what goes wrong and when. Say nothing about what is fine.\n\n{end}",
                dir.display(),
                p.title,
                p.brief
            );
            (c, text)
        };
        self.teams.put(lead, &p.name, |p| {
            p.reviewer = Some(chat.clone());
            p.stage = Stage::Reviews;
        });
        self.team_news(ctx, lead);
        let say = Say {
            text,
            ..Say::default()
        };
        self.go_when_free(ctx, lead, &p.name, Stage::Reviews, &chat, say)
            .await;
        Ok(())
    }

    /// The reviewer rests: what it said counts.
    pub(super) async fn review_over(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        lead: &str,
        p: &Part,
        chat: &str,
    ) {
        if !self.is_at(lead, &p.name, Stage::Reviews) {
            // The person talks with it; that changes nothing.
            return;
        }
        let (ended, error, said) = self
            .store
            .see(chat, |c| {
                (c.about.ended.clone(), c.about.error.clone(), c.answer().0)
            })
            .unwrap_or_default();
        // It was told to change nothing. What it did all the same goes back.
        if let Err(e) = files::undo(&self.store, chat, None, None) {
            tracing::info!(error = %e, "a reviewer's changes could not be undone");
        }
        let dir = p.dir.clone().unwrap_or_default();
        let st = ctx.invoke("git.status", json!({ "root": dir })).await;
        let st = st.unwrap_or_default();
        let left = st["files"].as_array().map_or(0, Vec::len);
        let at = st["head"].as_str().unwrap_or_default().to_owned();
        let open = |note: String| {
            self.teams.put(lead, &p.name, |p| {
                p.state = State::Done;
                p.note = Some(note);
                p.told = false;
            });
        };
        if ended.as_deref() != Some("end_turn") {
            let why = error.unwrap_or_else(|| "it was stopped".to_owned());
            return open(format!("Not reviewed: {why}"));
        }
        let ok = verdict(&said);
        self.teams.put(lead, &p.name, |p| {
            p.reviewed = Some(Verdict {
                ok: ok == Some(true),
                said: said.clone(),
                at,
            });
        });
        match ok {
            None => open("The review came to no clear end; read it".to_owned()),
            Some(true) if left > 0 => {
                open("The reviewer left changes in the copy; look at them first".to_owned());
            }
            Some(true) => {
                let _ = self.proven(lead, &p.name);
            }
            Some(false) => {
                let text = format!(
                    "{NOT_THE_PERSON} Another agent reviewed your part and asks for changes.\n\n{}\n\nMake those that are right. Where one is wrong, leave it and say why. Then check your work again.",
                    end_of(&said, 12_000)
                );
                let note = "The reviewer still wants changes".to_owned();
                let (me, ctx) = (Arc::clone(self), ctx.clone());
                let (lead, name) = (lead.to_owned(), p.name.clone());
                // It may wait for room, and this session has to rest meanwhile.
                tokio::spawn(async move {
                    let _ = me
                        .send_back(&ctx, &lead, &name, text, State::Done, note)
                        .await;
                    me.team_news(&ctx, &lead);
                    me.advance(&ctx).await;
                });
            }
        }
    }

    /// Ends the check or the review of a part, without a result.
    pub(super) async fn leave_proof(&self, ctx: &ModuleContext, lead: &str, p: &Part) {
        self.teams.put(lead, &p.name, |p| p.stage = Stage::Writes);
        self.end_proof(ctx, p).await;
    }

    async fn end_proof(&self, ctx: &ModuleContext, p: &Part) {
        let _ = ctx.stop_job(&job_of(p)).await;
        if let Some(c) = &p.reviewer
            && self.store.see(c, |c| c.running) == Some(true)
        {
            let _ = self.cancel(c);
        }
    }

    /// Stops a part that works, wherever it is.
    pub(super) async fn halt(
        &self,
        ctx: &ModuleContext,
        lead: &str,
        name: &str,
        note: Option<String>,
    ) {
        let p = self.teams.see(lead, |s| s.part(name).cloned()).flatten();
        let Some(p) = p.filter(|p| p.state == State::Works) else {
            return;
        };
        let writing = |c: &String| self.store.see(c, |c| c.running) == Some(true);
        if let Some(c) = p.chat.as_ref().filter(|c| writing(c)) {
            // What it did so far is kept once it rests.
            self.teams.put(lead, name, |p| p.note = note);
            let _ = self.cancel(c);
            return;
        }
        self.teams.put(lead, name, |p| {
            p.state = State::Stopped;
            p.told = note.is_none();
            p.note = note;
        });
        self.end_proof(ctx, &p).await;
    }
}

/// The name of a part's check among the jobs.
fn job_of(p: &Part) -> String {
    format!("check-{}", p.chat.as_deref().unwrap_or("part"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_last_verdict_counts() {
        assert_eq!(verdict("Fine.\n**VERDICT: ok**"), Some(true));
        assert_eq!(
            verdict("VERDICT: ok\nNo:\n`Verdict: changes`\n"),
            Some(false)
        );
        assert_eq!(verdict("VERDICT: ok or changes?\nVERDICT: maybe"), None);
        assert_eq!(verdict("All is well."), None);
    }

    #[test]
    fn a_model_is_found_by_its_name() {
        let o = json!([{ "category": "model", "options": [
            { "value": "m-1", "name": "Haiku 4" },
            { "name": "More", "options": [{ "value": "m-2", "name": "Opus 5" }] },
        ] }]);
        assert_eq!(find_model(&o, "opus").unwrap(), "m-2");
        assert_eq!(find_model(&o, "M-1").unwrap(), "m-1");
        assert_eq!(find_model(&o, "x").unwrap_err(), ["Haiku 4", "Opus 5"]);
    }
}
