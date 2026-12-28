//! Hooks that other tools on this computer have (ADR-0131): read from their
//! files, never written there, and put into our words so that every agent can
//! have them. Their programs are told and understood in the words of their
//! maker.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hooks::{On, Ran};

const LONGEST: u64 = 512 * 1024;

/// In whose words a program is told and answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Maker {
    Claude,
    Copilot,
}

/// Where each keeps them: below the home of the person, or in a project.
const HOME: &[(&str, &str, Maker)] = &[
    ("claude", ".claude/settings.json", Maker::Claude),
    ("copilot", ".copilot/settings.json", Maker::Copilot),
    ("copilot", ".copilot/hooks", Maker::Copilot),
    ("codex", ".codex/hooks.json", Maker::Claude),
    ("bob", ".bob/settings.json", Maker::Claude),
];
const PROJECT: &[(&str, &str, Maker)] = &[
    ("claude", ".claude/settings.json", Maker::Claude),
    ("claude", ".claude/settings.local.json", Maker::Claude),
    ("copilot", ".github/hooks", Maker::Copilot),
    ("copilot", ".github/copilot/settings.json", Maker::Copilot),
    ("codex", ".codex/hooks.json", Maker::Claude),
    ("bob", ".bob/settings.json", Maker::Claude),
];
const KINDS: &[&str] = &["claude", "copilot", "codex", "bob", "other"];
/// Tools that change files, as the makers name them.
const EDITS: &[&str] = &[
    "Edit",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "edit",
    "create",
    "apply_patch",
];

fn moment(event: &str) -> Option<On> {
    let plain: String = event.chars().filter(char::is_ascii_alphabetic).collect();
    Some(match plain.to_ascii_lowercase().as_str() {
        "sessionstart" => On::Start,
        "userpromptsubmit" | "userpromptsubmitted" => On::Sent,
        "pretooluse" => On::Before,
        "posttooluse" => On::After,
        "stop" | "agentstop" => On::End,
        "notification" => On::Waits,
        "subagentstart" => On::Helper,
        "subagentstop" => On::Helped,
        "precompact" => On::Compact,
        "postcompact" => On::Compacted,
        "sessionend" => On::Close,
        _ => return None,
    })
}

/// A matcher as our patterns; none when it says more than those can.
fn patterns(matcher: &str) -> Option<Vec<String>> {
    let m = matcher.trim();
    if m.is_empty() || m == "*" || m == ".*" {
        return Some(Vec::new());
    }
    m.split(['|', ','])
        .map(|p| {
            let p = p.trim().replace(".*", "*");
            let plain = |c: char| c.is_ascii_alphanumeric() || "_-* ".contains(c);
            (!p.is_empty() && p.chars().all(plain)).then_some(p)
        })
        .collect()
}

fn on_this_computer(url: &str) -> bool {
    crate::hooks::address(url).is_ok()
}

/// One program of theirs as a hook of ours, or why not.
fn ours(maker: Maker, kind: &str, event: &str, matcher: &str, h: &Value) -> Result<Value, String> {
    let on = moment(event).ok_or("this moment is not known here")?;
    let text = |k: &str| h[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let mut fits =
        patterns(matcher).ok_or("what it is for is a pattern that cannot be told here")?;
    let edits = !fits.is_empty() && fits.iter().all(|p| EDITS.contains(&p.as_str()));
    // After a change of files ours say what they found to the agent.
    let on = if on == On::After && edits {
        fits.clear();
        On::Edit
    } else {
        on
    };
    // "Bash(git push *)": only for commands like this.
    if let Some(when) = text("if") {
        let tool = ["Bash", "bash"].iter().any(|t| fits.iter().any(|p| p == t));
        let command = when
            .strip_prefix("Bash(")
            .and_then(|w| w.strip_suffix(')'))
            .filter(|_| matches!(on, On::Before | On::After) && (fits.is_empty() || tool))
            .ok_or("its condition cannot be told here")?;
        fits = vec![command.replace(":*", "*")];
    }
    for k in ["cwd", "env", "exec", "args"] {
        if !h[k].is_null() && h[k] != json!({}) && h[k] != json!([]) {
            return Err(format!("it uses `{k}`, which is not known here"));
        }
    }
    let agents: Vec<String> = KINDS
        .iter()
        .filter(|k| **k != kind)
        .map(|k| format!("kind:{k}"))
        .collect();
    let mut out = json!({ "on": on.word(), "agents": agents });
    match h["type"].as_str().unwrap_or("command") {
        "command" => {
            let own = if cfg!(windows) { "powershell" } else { "bash" };
            let run = text("command")
                .or_else(|| text(own))
                .ok_or("it has no command for this computer")?;
            let run = if cfg!(windows) && text("command").is_none() {
                format!(
                    "powershell -NoProfile -Command \"{}\"",
                    run.replace('"', "\\\"")
                )
            } else {
                run.to_owned()
            };
            let first = run.split_whitespace().next().unwrap_or_default();
            let first = first.trim_matches(['"', '\'']);
            let short = first.rsplit(['/', '\\']).next().unwrap_or(first);
            out["name"] = json!(short);
            out["do"] = json!("run");
            out["run"] = json!(run);
            out["like"] = json!(maker);
        }
        "http" => {
            let url = text("url").ok_or("it has no address")?;
            if !on_this_computer(url) {
                return Err("it calls an address that is not on this computer".to_owned());
            }
            out["name"] = json!(url);
            out["do"] = json!("call");
            out["url"] = json!(url);
            out["like"] = json!(maker);
        }
        other => return Err(format!("it is a `{other}`, not a program")),
    }
    if !fits.is_empty() {
        out["match"] = json!(fits);
    }
    let time = ["timeout", "timeoutSec"]
        .iter()
        .find_map(|k| h[*k].as_u64());
    if let Some(s) = time {
        out["seconds"] = json!(s);
    }
    Ok(out)
}

/// All in one file: those that can be had, and those that cannot, with why.
pub(crate) fn in_file(maker: Maker, kind: &str, v: &Value) -> (Vec<Value>, Vec<Value>) {
    let (mut hooks, mut left) = (Vec::new(), Vec::new());
    let Some(events) = v["hooks"].as_object() else {
        return (hooks, left);
    };
    for (event, groups) in events {
        for g in groups.as_array().into_iter().flatten() {
            let matcher = g["matcher"].as_str().unwrap_or_default();
            // Claude Code groups them below what they are for; Copilot does not.
            let each = g["hooks"].as_array().cloned();
            for h in each.unwrap_or_else(|| vec![g.clone()]) {
                match ours(maker, kind, event, matcher, &h) {
                    Ok(h) => hooks.push(h),
                    Err(why) => {
                        let what = ["command", "bash", "powershell", "url"]
                            .iter()
                            .find_map(|k| h[*k].as_str());
                        left.push(json!({ "event": event, "what": what, "why": why }));
                    }
                }
            }
        }
    }
    (hooks, left)
}

/// A hook of ours in the words of Claude Code, which others read too: the
/// moment, and what stands below it.
pub(crate) fn theirs(v: &Value) -> Result<(&'static str, Vec<Value>), String> {
    let on: On = serde_json::from_value(v["on"].clone()).map_err(|e| e.to_string())?;
    let mut h = match v["do"].as_str().unwrap_or("run") {
        "run" => json!({ "type": "command", "command": v["run"] }),
        "call" => json!({ "type": "http", "url": v["url"] }),
        _ => return Err("what it does only this app can do".to_owned()),
    };
    if v["seconds"].is_u64() {
        h["timeout"] = v["seconds"].clone();
    }
    let fits: Vec<&str> = match &v["match"] {
        Value::String(s) => vec![s.trim()],
        Value::Array(l) => l.iter().filter_map(|s| s.as_str().map(str::trim)).collect(),
        _ => Vec::new(),
    };
    let fits: Vec<&str> = fits.into_iter().filter(|f| !f.is_empty()).collect();
    let event = Maker::Claude.event(on);
    let one = |matcher: &str, h: Value| json!({ "matcher": matcher, "hooks": [h] });
    let out = match on {
        On::Edit if fits.is_empty() => vec![one("Edit|Write|MultiEdit|NotebookEdit", h)],
        On::Edit => return Err("it is for some files only, which others do not know".to_owned()),
        _ if fits.is_empty() => vec![json!({ "hooks": [h] })],
        On::Before | On::After => {
            // Names of tools begin with a capital letter or say whose they are;
            // all else is a command.
            let tool = |f: &&str| {
                f.starts_with("mcp__")
                    || (f.starts_with(|c: char| c.is_ascii_uppercase())
                        && f.chars().all(|c| c.is_ascii_alphanumeric()))
            };
            let (tools, commands): (Vec<&str>, Vec<&str>) = fits.iter().partition(|f| tool(f));
            let mut out = Vec::new();
            if !tools.is_empty() {
                out.push(one(&tools.join("|").replace('*', ".*"), h.clone()));
            }
            for c in commands {
                let mut h = h.clone();
                h["if"] = json!(format!("Bash({c})"));
                out.push(one("Bash", h));
            }
            out
        }
        _ => return Err("others do not know what it is limited to".to_owned()),
    };
    Ok((event, out))
}

fn look(base: &Path, all: &[(&str, &str, Maker)], out: &mut Vec<Value>) {
    for (kind, at, maker) in all {
        let at = base.join(at);
        let mut files: Vec<PathBuf> = match std::fs::read_dir(&at) {
            Ok(d) => d
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect(),
            Err(_) => vec![at],
        };
        files.sort();
        for f in files {
            let small = std::fs::metadata(&f).is_ok_and(|m| m.is_file() && m.len() <= LONGEST);
            if !small {
                continue;
            }
            let read = std::fs::read(&f).map_err(|e| e.to_string());
            let read =
                read.and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
            match read {
                Ok(v) => {
                    let (hooks, left) = in_file(*maker, kind, &v);
                    if !hooks.is_empty() || !left.is_empty() {
                        out.push(json!({ "kind": kind, "path": f, "hooks": hooks, "left": left }));
                    }
                }
                Err(e) => out.push(json!({ "kind": kind, "path": f, "problem": e })),
            }
        }
    }
}

/// What other tools have, for the person and in these projects.
pub(crate) fn found(roots: &[PathBuf]) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(home) = crate::reach::user_home() {
        look(&home, HOME, &mut out);
    }
    for r in roots {
        look(r, PROJECT, &mut out);
    }
    out
}

impl Maker {
    /// The name of a moment.
    fn event(self, on: On) -> &'static str {
        let copilot = self == Self::Copilot;
        match on {
            On::Start => "SessionStart",
            On::Sent => "UserPromptSubmit",
            On::Before => "PreToolUse",
            On::After | On::Edit => "PostToolUse",
            On::End if copilot => "agentStop",
            On::End => "Stop",
            On::Waits => "Notification",
            On::Helper => "SubagentStart",
            On::Helped => "SubagentStop",
            On::Compact => "PreCompact",
            On::Compacted => "PostCompact",
            On::Close => "SessionEnd",
        }
    }

    /// What we tell, in its words.
    pub(crate) fn told(self, on: On, ours: &Value) -> Value {
        let file = ours["files"][0].as_str();
        let command = ours["command"].as_str();
        let folder = ours["folder"].as_str().unwrap_or_default();
        let input = match (command, file) {
            (Some(c), _) => json!({ "command": c }),
            (_, Some(f)) => json!({ "file_path": Path::new(folder).join(f) }),
            _ => json!({}),
        };
        let tool = match (command, file, ours["tool"].as_str()) {
            (Some(_), ..) => "Bash",
            (_, Some(_), None | Some("edit" | "delete" | "move")) => "Edit",
            (.., t) => t.unwrap_or_default(),
        };
        let steps = matches!(on, On::Before | On::After | On::Edit);
        if self == Self::Copilot {
            // As Copilot tells hooks with its own names of moments.
            let mut v = json!({
                "sessionId": ours["session"], "timestamp": crate::session::now(), "cwd": folder,
            });
            if steps {
                let name = match tool {
                    "Bash" => "bash",
                    "Edit" => "edit",
                    t => t,
                };
                v["toolName"] = json!(name);
                v["toolArgs"] = match file {
                    Some(f) => json!({ "path": Path::new(folder).join(f) }),
                    None => input,
                };
            }
            if on == On::Sent {
                v["prompt"] = ours["text"].clone();
            }
            return v;
        }
        let mut v = json!({
            "session_id": ours["session"], "cwd": folder, "hook_event_name": self.event(on),
            "permission_mode": "default", "transcript_path": "",
        });
        if steps {
            v["tool_name"] = json!(tool);
            v["tool_input"] = input;
        }
        if matches!(on, On::After | On::Edit) {
            v["tool_response"] = json!(ours["output"].as_str().unwrap_or_default());
        }
        match on {
            On::Sent => v["prompt"] = ours["text"].clone(),
            On::Start => v["source"] = json!("startup"),
            On::End | On::Helped => v["stop_hook_active"] = json!(false),
            On::Waits => v["message"] = ours["question"].clone(),
            _ => {}
        }
        if matches!(on, On::Helper | On::Helped) {
            v["agent_type"] = ours["helper"].clone();
        }
        v
    }

    /// What a program answered, put into ours: 0 has no objection, 2 refuses,
    /// 3 wants the person asked.
    pub(crate) fn understood(self, on: On, mut r: Ran) -> Ran {
        let whole = serde_json::from_str::<Value>(r.output.trim()).ok();
        let said = whole.filter(Value::is_object).or_else(|| {
            r.output
                .lines()
                .rev()
                .find(|l| l.trim_start().starts_with('{'))
                .and_then(|l| serde_json::from_str(l.trim()).ok())
        });
        if let Some(v) = said.filter(|_| r.code != Some(2)) {
            let of = &v["hookSpecificOutput"];
            let word = |k: &str| of[k].as_str().or_else(|| v[k].as_str());
            let says = word("permissionDecision").or_else(|| v["decision"].as_str());
            let why = word("permissionDecisionReason").or_else(|| word("reason"));
            r.code = Some(match says {
                Some("deny" | "block") => 2,
                Some("ask") => 3,
                _ if v["continue"] == false => 2,
                _ => 0,
            });
            let more = word("additionalContext").or_else(|| v["stopReason"].as_str());
            r.output = why.or(more).unwrap_or_default().to_owned();
            return r;
        }
        // Whatever else goes wrong: Claude Code goes on, Copilot refuses.
        if on == On::Before && r.code.is_some_and(|c| c != 0 && c != 2) {
            r.code = Some(if self == Self::Copilot { 2 } else { 0 });
        }
        r
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn files_of_others_are_put_into_our_words() {
        let v = json!({ "hooks": {
            "PreToolUse": [
                { "matcher": "Bash|mcp__db.*", "hooks": [{ "type": "command", "command": "/a/guard.sh x", "timeout": 5 }] },
                { "matcher": "^Bash$", "hooks": [{ "type": "command", "command": "a" }] },
            ],
            "PostToolUse": [{ "matcher": "Edit|Write", "hooks": [{ "type": "command", "command": "fmt" }] }],
            "ConfigChange": [{ "hooks": [{ "type": "command", "command": "x" }] }],
            "Stop": [{ "hooks": [{ "type": "http", "url": "https://example.com/x" }, { "type": "prompt", "prompt": "x" }] }],
        } });
        let (hooks, left) = in_file(Maker::Claude, "claude", &v);
        assert_eq!(hooks.len(), 2, "{hooks:?}");
        let edit = hooks.iter().find(|h| h["on"] == "edit").unwrap();
        assert_eq!(edit["match"], Value::Null);
        let before = hooks.iter().find(|h| h["on"] == "before").unwrap();
        assert_eq!(before["match"], json!(["Bash", "mcp__db*"]));
        assert_eq!(before["name"], "guard.sh");
        assert_eq!(before["seconds"], 5);
        // Claude Code runs its own already.
        assert!(!before["agents"].to_string().contains("claude"));
        assert_eq!(left.len(), 4, "{left:?}");
        let flat = json!({ "version": 1, "hooks": { "preToolUse": [{ "type": "command", "bash": "g", "powershell": "g", "timeoutSec": 9 }] } });
        let (hooks, left) = in_file(Maker::Copilot, "copilot", &flat);
        assert_eq!((hooks.len(), left.len()), (1, 0));
        assert_eq!(hooks[0]["like"], "copilot");
    }

    #[test]
    fn a_condition_for_commands_is_a_pattern_of_ours() {
        let one = |matcher: &str, when: &str| {
            let h = json!({ "type": "command", "command": "x", "if": when });
            let v = json!({ "hooks": { "PreToolUse": [{ "matcher": matcher, "hooks": [h] }] } });
            in_file(Maker::Claude, "", &v)
        };
        let (hooks, _) = one("Bash", "Bash(git push:*)");
        assert_eq!(hooks[0]["match"], json!(["git push*"]));
        for (m, w) in [("Edit", "Bash(git *)"), ("Bash", "PowerShell(git *)")] {
            let (hooks, left) = one(m, w);
            assert!(hooks.is_empty() && left.len() == 1, "{m} {w}");
        }
    }

    #[test]
    fn ours_come_back_from_the_words_of_others() {
        for v in [
            json!({ "on": "before", "do": "run", "run": "x", "match": ["git push*"], "seconds": 9 }),
            json!({ "on": "after", "do": "run", "run": "x", "match": ["Bash"] }),
            json!({ "on": "edit", "do": "run", "run": "x" }),
            json!({ "on": "end", "do": "run", "run": "x" }),
        ] {
            let (event, groups) = theirs(&v).unwrap();
            let (hooks, left) = in_file(Maker::Claude, "", &json!({ "hooks": { event: groups } }));
            assert!(left.is_empty(), "{left:?}");
            for k in ["on", "do", "run", "match", "seconds"] {
                assert_eq!(hooks[0][k], v[k], "{k} of {v}");
            }
        }
        let tell = json!({ "on": "start", "do": "say", "text": "x" });
        let files = json!({ "on": "edit", "run": "x", "match": ["*.java"] });
        assert!(theirs(&tell).is_err() && theirs(&files).is_err());
    }

    #[test]
    fn answers_are_understood() {
        let r = |code, output: &str| Ran {
            code: Some(code),
            output: output.to_owned(),
            ..Ran::default()
        };
        let deny = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"no"}}"#;
        let got = Maker::Claude.understood(On::Before, r(0, deny));
        assert_eq!((got.code, got.output.as_str()), (Some(2), "no"));
        let ask = "a word\n{\"permissionDecision\":\"ask\"}";
        assert_eq!(
            Maker::Copilot.understood(On::Before, r(0, ask)).code,
            Some(3)
        );
        assert_eq!(
            Maker::Claude.understood(On::Before, r(1, "x")).code,
            Some(0)
        );
        assert_eq!(
            Maker::Copilot.understood(On::Before, r(1, "x")).code,
            Some(2)
        );
        assert_eq!(
            Maker::Claude.understood(On::Edit, r(2, "bad")).code,
            Some(2)
        );
    }

    #[test]
    fn they_are_told_in_their_words() {
        let ours = json!({ "session": "c", "folder": "/p", "files": ["a/B.kt"], "tool": "edit" });
        let v = Maker::Claude.told(On::Edit, &ours);
        assert_eq!(v["hook_event_name"], "PostToolUse");
        assert_eq!(v["tool_name"], "Edit");
        assert!(
            v["tool_input"]["file_path"]
                .as_str()
                .unwrap()
                .ends_with("B.kt")
        );
        let ours = json!({ "session": "c", "folder": "/p", "command": "ls", "tool": "execute" });
        let v = Maker::Copilot.told(On::Before, &ours);
        assert_eq!(
            (&v["toolName"], &v["toolArgs"]["command"]),
            (&json!("bash"), &json!("ls"))
        );
    }
}
