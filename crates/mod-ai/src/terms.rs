//! Commands of an agent in terminals of the app (ACP `terminal/*`, ADR-0107).
//!
//! An agent that asks its client to run a command gets a terminal of the
//! terminal module for it: the person sees what comes out as it comes, can
//! open it as any other terminal, and stop it. Nothing runs that the person,
//! a rule or a setting of theirs has not allowed: an agent that asked for the
//! very same command before is not asked again, every other one is.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_lsp::{Responder, ResponseError};
use plugin_sdk::Attribution;
use plugin_sdk::calls::{self, Frame};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::acp::{Reply, Shared, bad, inside_any};
use crate::hooks::{self, Deed, Does, On};
use crate::kinds::Vendor;
use crate::peer::lock;
use crate::session::MAX_OUT;

/// Setting: agents run their commands in terminals of the app, where they can.
pub(crate) const TERMINALS: &str = "ai.sessions.terminals";
/// Terminals an agent is done with that can still be looked at.
const LEFT: usize = 8;
/// Commands at once for one session.
const AT_ONCE: usize = 16;
/// Allowed commands remembered until they are run.
const GRANTS: usize = 64;
/// New output is told this often at most.
const PACE: Duration = Duration::from_millis(250);
/// The last output of a program may come a moment after its end.
const LAST: Duration = Duration::from_millis(80);
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "fish"];

/// One command.
#[derive(Debug, Clone)]
struct One {
    chat: String,
    /// The terminal's number in the terminal module.
    term: u64,
    /// Bytes of output that the agent wants at most.
    limit: usize,
    /// The agent stopped it, not the person.
    killed: bool,
    /// The agent is done with it.
    released: bool,
    /// It came to its end.
    ended: bool,
    /// The agent waits for its end.
    awaited: usize,
}

/// The commands that agents run here.
#[derive(Default)]
pub(crate) struct Terms {
    all: Mutex<BTreeMap<String, One>>,
    /// Commands that were allowed and not run yet, by session.
    granted: Mutex<HashMap<String, Vec<String>>>,
    /// Sessions that may run any command.
    free: Mutex<HashSet<String>>,
}

/// What an agent wants to run.
#[derive(Debug, PartialEq, Eq)]
struct Wish {
    program: String,
    args: Vec<String>,
    /// As the person reads it.
    line: String,
}

/// A word as a shell reads it back.
fn word(w: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_./:=@%+,~".contains(c);
    if !w.is_empty() && w.chars().all(plain) {
        w.to_owned()
    } else {
        format!("'{}'", w.replace('\'', "'\\''"))
    }
}

/// The command and its words. Some agents send a whole line as the command:
/// that one goes through a shell.
fn wish(command: &str, args: Vec<String>) -> Wish {
    let bare = Path::new(command)
        .file_name()
        .map(|n| n.to_string_lossy().trim_end_matches(".exe").to_owned())
        .unwrap_or_default();
    if args.is_empty() {
        let line = command.trim().to_owned();
        let odd = |c: char| c.is_whitespace() || "|&;<>()$`\"'*?[]{}#!~=".contains(c);
        if !line.contains(odd) || Path::new(command).is_file() {
            return Wish {
                program: line.clone(),
                args,
                line,
            };
        }
        let (program, flag) = if cfg!(windows) {
            ("cmd.exe", "/C")
        } else {
            ("/bin/sh", "-c")
        };
        return Wish {
            program: program.to_owned(),
            args: vec![flag.to_owned(), line.clone()],
            line,
        };
    }
    // `bash -lc "…"` is told as what it runs.
    let inner = match args.as_slice() {
        [flag, line]
            if SHELLS.contains(&bare.as_str()) && matches!(flag.as_str(), "-c" | "-lc") =>
        {
            Some(line.trim().to_owned())
        }
        _ => None,
    };
    let line = inner.unwrap_or_else(|| {
        std::iter::once(command)
            .chain(args.iter().map(String::as_str))
            .map(word)
            .collect::<Vec<_>>()
            .join(" ")
    });
    Wish {
        program: command.to_owned(),
        args,
        line,
    }
}

/// The same command, however it is spaced or marked.
fn same(line: &str) -> String {
    let line = line.trim().trim_matches('`');
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The end of `text`, at most `most` bytes, and whether something is missing.
pub(crate) fn end_of(text: &str, most: usize) -> (&str, bool) {
    if text.len() <= most {
        return (text, false);
    }
    let mut from = text.len() - most;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    (&text[from..], true)
}

/// How it ended, as ACP has it.
fn status(v: &Value, one: &One) -> Value {
    let by_person = v["stopped"] == true && !one.killed;
    let signal = (v["stopped"] == true).then_some("SIGTERM");
    json!({
        "exitCode": if signal.is_some() { Value::Null } else { v["exit_code"].clone() },
        "signal": signal,
        "_meta": { "stoppedByPerson": by_person },
    })
}

impl Terms {
    /// Whether a command of this session still runs.
    pub(crate) fn runs_for(&self, chat: &str) -> bool {
        lock(&self.all).values().any(|o| o.chat == chat && !o.ended)
    }

    /// The person, a rule or a setting allowed this command.
    pub(crate) fn grant(&self, chat: &str, line: &str) {
        let mut all = lock(&self.granted);
        let of = all.entry(chat.to_owned()).or_default();
        of.push(same(line));
        if of.len() > GRANTS {
            of.remove(0);
        }
    }

    /// Uses up what was allowed.
    fn take(&self, chat: &str, line: &str) -> bool {
        let line = same(line);
        let mut all = lock(&self.granted);
        let Some(of) = all.get_mut(chat) else {
            return false;
        };
        let at = of.iter().position(|g| *g == line);
        at.map(|i| of.remove(i)).is_some()
    }

    /// A new turn: what was allowed in the one before is no more.
    pub(crate) fn turn(&self, chat: &str) {
        lock(&self.granted).remove(chat);
    }

    fn of(&self, chat: &str, id: &str) -> Result<One, ResponseError> {
        let all = lock(&self.all);
        let one = all.get(id).filter(|o| o.chat == chat && !o.released);
        one.cloned()
            .ok_or_else(|| bad(&format!("unknown terminal `{id}`")))
    }

    fn change(&self, id: &str, f: impl FnOnce(&mut One)) {
        if let Some(o) = lock(&self.all).get_mut(id) {
            f(o);
        }
    }

    /// Those of a session, or all; they are forgotten.
    fn drain(&self, chat: Option<&str>) -> Vec<u64> {
        let mut out = Vec::new();
        lock(&self.all).retain(|_, o| {
            let of = chat.is_none_or(|c| o.chat == c);
            if of {
                out.push(o.term);
            }
            !of
        });
        out
    }

    /// The oldest that agents are done with, beyond those that are kept.
    fn too_many(&self) -> Vec<u64> {
        let mut all = lock(&self.all);
        let mut done: Vec<(u64, String)> = all
            .iter()
            .filter(|(_, o)| o.released)
            .map(|(k, o)| (o.term, k.clone()))
            .collect();
        done.sort_unstable();
        let over = done.len().saturating_sub(LEFT);
        done.truncate(over);
        for (_, k) in &done {
            all.remove(k);
        }
        done.into_iter().map(|(t, _)| t).collect()
    }
}

impl Shared {
    fn may(&self) -> bool {
        self.ctx.setting(TERMINALS) != Some(Value::Bool(false))
    }

    /// A command of the terminal module, as the agent.
    async fn term(&self, chat: &str, command: &str, p: Value) -> Result<Value, ResponseError> {
        let who = Attribution::new(&self.agent, Some(chat));
        let r = self.ctx.invoke_as(&who, command, p).await;
        r.map_err(|e| bad(&e.to_string()))
    }

    /// A request about a terminal; answers when it can.
    pub(crate) fn terminal(self: &Arc<Self>, method: &str, params: Value, reply: Responder) {
        let me = Arc::clone(self);
        let method = method.to_owned();
        tokio::spawn(async move {
            let answer = match method.as_str() {
                "terminal/create" => me.create(&params).await,
                _ => me.about(&method, &params).await,
            };
            let _ = reply.send(answer);
        });
    }

    async fn create(self: &Arc<Self>, p: &Value) -> Result<Value, ResponseError> {
        let chat = self.chat_of(p).ok_or_else(|| bad("unknown session"))?;
        if self.read_only(&chat) || !self.may() {
            return Err(bad("this session may not run commands in terminals"));
        }
        let roots = self.roots_of(&chat).ok_or_else(|| bad("unknown session"))?;
        let command = p["command"].as_str().unwrap_or_default();
        if command.trim().is_empty() {
            return Err(bad("`command` is required"));
        }
        let words = p["args"].as_array().into_iter().flatten();
        let words = words.filter_map(Value::as_str).map(str::to_owned);
        let wish = wish(command, words.collect());
        let cwd = match p["cwd"].as_str() {
            Some(c) => inside_any(&roots, Path::new(c), true).map_err(|m| bad(&m))?,
            None => roots.first().cloned().unwrap_or_else(PathBuf::new),
        };
        let mine = |o: &&One| o.chat == chat && !o.ended;
        if lock(&self.terms.all).values().filter(mine).count() >= AT_ONCE {
            return Err(bad("too many commands run in this session"));
        }
        self.allowed_to_run(p, &chat, &wish.line).await?;

        let mut env = serde_json::Map::new();
        // Nobody turns pages for an agent.
        for k in ["PAGER", "GIT_PAGER"] {
            env.insert(k.to_owned(), json!("cat"));
        }
        for e in p["env"].as_array().into_iter().flatten() {
            if let (Some(k), Some(v)) = (e["name"].as_str(), e["value"].as_str()) {
                env.insert(k.to_owned(), json!(v));
            }
        }
        let title = crate::session::title_of(&wish.line);
        let open = json!({
            "cwd": cwd, "program": wish.program, "args": wish.args, "env": env, "title": title,
        });
        let info = self.term(&chat, "terminal.open", open).await?;
        let term = info["id"].as_u64().ok_or_else(|| bad("no terminal"))?;
        let id = format!("cmd-{term}");
        let limit = p["outputByteLimit"].as_u64();
        lock(&self.terms.all).insert(
            id.clone(),
            One {
                chat: chat.clone(),
                term,
                limit: limit.map_or(usize::MAX, |l| usize::try_from(l).unwrap_or(usize::MAX)),
                killed: false,
                released: false,
                ended: false,
                awaited: 0,
            },
        );
        self.record(
            &chat,
            "ai.agent.ran",
            json!({ "chat": chat, "command": wish.line, "folder": cwd, "terminal": term }),
        );
        self.store.term(
            &chat,
            &id,
            &json!({ "term": term, "text": "", "title": title }),
        );
        let me = Arc::clone(self);
        let (c, i) = (chat, id.clone());
        let frame = Frame {
            attribution: Some(Attribution::new(&self.agent, Some(&c))),
            depth: 0,
        };
        tokio::spawn(calls::scope(frame, async move {
            me.follow(&c, &i, term).await;
        }));
        Ok(json!({ "terminalId": id }))
    }

    /// Whether the command may run; asks the person when nothing else says so.
    async fn allowed_to_run(
        self: &Arc<Self>,
        p: &Value,
        chat: &str,
        line: &str,
    ) -> Result<(), ResponseError> {
        // The question for this very command was answered with yes.
        if self.terms.take(chat, line) {
            return Ok(());
        }
        let deed = Deed {
            command: Some(line.to_owned()),
            tool: "execute".to_owned(),
            ..Deed::default()
        };
        let rule = if hooks::here(&self.ctx, &self.store, chat, On::Before).is_empty() {
            hooks::Verdict::default()
        } else {
            let programs = self.vendor != Vendor::Claude;
            hooks::before(&self.ctx, &self.store, chat, &deed, programs)
                .await
                .unchanged()
        };
        match rule.says {
            Some(Does::Refuse) => return Err(bad(&rule.refusal())),
            Some(Does::Allow) => return Ok(()),
            None | Some(Does::Run | Does::Say) if lock(&self.terms.free).contains(chat) => {
                return Ok(());
            }
            _ => {}
        }
        let option = |id: &str, name: &str| json!({ "optionId": id, "name": name, "kind": id });
        let ask = json!({
            "sessionId": p["sessionId"],
            "toolCall": { "title": line, "kind": "execute", "rawInput": { "command": line } },
            "options": [
                option("allow_once", "Allow once"),
                option("allow_always", "Allow all commands in this session"),
                option("reject_once", "Refuse"),
            ],
        });
        let (tx, rx) = oneshot::channel();
        self.ask_person(ask, Reply::Ours(tx), rule);
        match rx.await.ok().flatten().as_deref() {
            Some("allow_once") => Ok(()),
            Some("allow_always") => {
                lock(&self.terms.free).insert(chat.to_owned());
                Ok(())
            }
            _ => Err(bad("the person refused this command")),
        }
    }

    /// Everything about a terminal that is there.
    async fn about(&self, method: &str, p: &Value) -> Result<Value, ResponseError> {
        let chat = self.chat_of(p).ok_or_else(|| bad("unknown session"))?;
        let id = p["terminalId"]
            .as_str()
            .ok_or_else(|| bad("`terminalId` is required"))?;
        let one = self.terms.of(&chat, id)?;
        match method {
            "terminal/output" => {
                let v = self
                    .term(&chat, "terminal.said", json!({ "id": one.term }))
                    .await?;
                let text = v["text"].as_str().unwrap_or_default();
                let (text, cut) = end_of(text, one.limit);
                let mut out = json!({ "output": text, "truncated": cut || v["dropped"] == true });
                if v["ended"] == true {
                    out["exitStatus"] = status(&v, &one);
                }
                Ok(out)
            }
            "terminal/wait_for_exit" => {
                self.terms.change(id, |o| o.awaited += 1);
                let r = self.to_its_end(&chat, one.term).await;
                self.terms.change(id, |o| o.awaited -= 1);
                let now = self.terms.of(&chat, id).unwrap_or(one);
                r.map(|v| status(&v, &now))
            }
            "terminal/kill" => {
                self.terms.change(id, |o| o.killed = true);
                self.term(&chat, "terminal.stop", json!({ "id": one.term }))
                    .await?;
                Ok(json!({}))
            }
            "terminal/release" => {
                let ask = json!({ "id": one.term, "since": u64::MAX });
                let runs = self.term(&chat, "terminal.read", ask).await;
                let runs = runs.is_ok_and(|v| v["running"] == true);
                self.terms.change(id, |o| {
                    o.killed |= runs;
                    o.released = true;
                });
                if runs {
                    self.term(&chat, "terminal.stop", json!({ "id": one.term }))
                        .await?;
                }
                for old in self.terms.too_many() {
                    let _ = self
                        .term(&chat, "terminal.close", json!({ "id": old }))
                        .await;
                }
                Ok(json!({}))
            }
            other => Err(ResponseError {
                code: core_lsp::METHOD_NOT_FOUND,
                message: format!("`{other}` is not offered by this client"),
            }),
        }
    }

    async fn to_its_end(&self, chat: &str, term: u64) -> Result<Value, ResponseError> {
        let mut since = 0;
        loop {
            let ask = json!({ "id": term, "since": since, "wait_ms": 10_000 });
            let v = self.term(chat, "terminal.read", ask).await?;
            if v["running"] == false {
                // Its last output is there as well when the agent asks for it.
                tokio::time::sleep(LAST).await;
                return Ok(v);
            }
            since = v["next"].as_u64().unwrap_or(since);
        }
    }

    /// Tells the session what comes out, until it ends.
    async fn follow(&self, chat: &str, id: &str, term: u64) {
        let mut since = 0;
        loop {
            let ask = json!({ "id": term, "since": since, "wait_ms": 10_000 });
            let Ok(new) = self.term(chat, "terminal.read", ask).await else {
                break;
            };
            // Windows' console waits for this answer before it shows anything.
            if cfg!(windows)
                && new["data"]
                    .as_str()
                    .is_some_and(|d| d.contains("\u{1b}[6n"))
            {
                let word = json!({ "id": term, "data": "\u{1b}[1;1R" });
                let _ = self.term(chat, "terminal.write", word).await;
            }
            let over = new["running"] == false;
            if over {
                tokio::time::sleep(LAST).await;
            }
            let end = new["next"].as_u64().unwrap_or(since);
            // Codes for colours take room as well.
            let from = end.saturating_sub(3 * MAX_OUT as u64);
            let ask = json!({ "id": term, "from": from });
            let Ok(all) = self.term(chat, "terminal.said", ask).await else {
                break;
            };
            since = all["next"].as_u64().unwrap_or(end);
            let text = all["text"].as_str().unwrap_or_default();
            // It may begin in the middle of a line.
            let text = if from > 0 {
                text.split_once('\n').map_or(text, |(_, t)| t)
            } else {
                text
            };
            let mut say = json!({ "text": text, "less": from > 0 });
            if over {
                let by_person = all["stopped"] == true && {
                    let list = lock(&self.terms.all);
                    list.get(id).is_some_and(|o| !o.killed)
                };
                say["ended"] = json!(true);
                say["exit"] = all["exit_code"].clone();
                say["stopped"] = all["stopped"].clone();
                say["by_person"] = json!(by_person);
            }
            if over {
                self.terms.change(id, |o| o.ended = true);
            }
            self.store.term(chat, id, &say);
            if over {
                return;
            }
            tokio::time::sleep(PACE).await;
        }
        // Closed under it.
        self.terms.change(id, |o| o.ended = true);
        let say = json!({ "ended": true, "stopped": true });
        self.store.term(chat, id, &say);
    }

    /// The turn was stopped: so is every command that the agent waits for.
    pub(crate) fn stop_awaited(&self, chat: &str) {
        let list: Vec<u64> = lock(&self.terms.all)
            .values()
            .filter(|o| o.chat == chat && o.awaited > 0)
            .map(|o| o.term)
            .collect();
        self.close(list, &["terminal.stop"]);
    }

    /// A session, or all, are gone, and what they run.
    pub(crate) fn drop_terminals(&self, chat: Option<&str>) {
        let list = self.terms.drain(chat);
        if let Some(chat) = chat {
            self.terms.turn(chat);
            lock(&self.terms.free).remove(chat);
        }
        self.close(list, &["terminal.stop", "terminal.close"]);
    }

    fn close(&self, list: Vec<u64>, how: &'static [&'static str]) {
        if list.is_empty() {
            return;
        }
        let ctx = self.ctx.clone();
        tokio::spawn(async move {
            for id in list {
                for command in how {
                    let _ = ctx.invoke(command, json!({ "id": id })).await;
                }
            }
        });
    }

    /// Whether something of it still runs for a session.
    pub(crate) fn runs_commands(&self) -> bool {
        lock(&self.terms.all).values().any(|o| !o.ended)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_whole_line_goes_through_a_shell_and_words_do_not() {
        let w = wish("mvn", vec!["-q".into(), "my test".into()]);
        assert_eq!(
            (w.program.as_str(), w.line.as_str()),
            ("mvn", "mvn -q 'my test'")
        );
        assert_eq!(wish("ls", vec![]).program, "ls");
        let w = wish("cd a && ./gradlew test", vec![]);
        assert_eq!(w.args.last().unwrap(), "cd a && ./gradlew test");
        assert_eq!(w.line, "cd a && ./gradlew test");
        let w = wish("/bin/bash", vec!["-lc".into(), "npm run dev".into()]);
        assert_eq!(
            (w.program.as_str(), w.line.as_str()),
            ("/bin/bash", "npm run dev")
        );
    }

    #[test]
    fn what_was_allowed_counts_once_and_only_for_the_same_command() {
        let t = Terms::default();
        t.grant("a", "`npm  test`");
        assert!(!t.take("a", "npm test && rm -rf x"));
        assert!(!t.take("b", "npm test"));
        assert!(t.take("a", "npm test"));
        assert!(!t.take("a", "npm test"));
        t.grant("a", "ls");
        t.turn("a");
        assert!(!t.take("a", "ls"));
    }

    #[test]
    fn the_end_of_a_text_is_cut_between_letters() {
        assert_eq!(end_of("abc", 3), ("abc", false));
        assert_eq!(end_of("aéé", 3), ("é", true));
    }
}
