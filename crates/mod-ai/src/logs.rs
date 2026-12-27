//! Logs of what runs here, attached to a session (ADR-0112): runs, debugged
//! or not, and terminals. The person attaches them, or the agent finds them by
//! name, command, service or port. The agent reads parts of them on request;
//! new errors are counted here, so that nobody copies logs into a chat.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use plugin_sdk::ModuleContext;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::peer::lock;

/// Setting: whether an agent attaches a log by itself.
pub(crate) const ATTACH: &str = "ai.logs.attach";
/// Setting: whether an agent hears of new errors without asking.
pub(crate) const TELL: &str = "ai.logs.tell";
/// Setting: passwords, tokens and keys are taken out of what an agent reads.
pub(crate) const HIDE: &str = "ai.logs.hide";
/// Logs of one session at most.
const MOST: usize = 12;
/// Of an error, so much is shown and told.
const SHOWN: usize = 240;

/// Which log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Which {
    /// A run setting, by its key: it stays the same when it starts again.
    Run(String),
    Terminal(u64),
}

/// A log that a session reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct One {
    #[serde(flatten)]
    pub(crate) which: Which,
    pub(crate) name: String,
    /// The agent attached it, not the person.
    pub(crate) by_agent: bool,
    /// `running`, `starting`, `idle` for a shell that waits, or how it ended.
    pub(crate) state: String,
    /// New errors since the agent looked last.
    pub(crate) errors: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) last_error: String,
    /// The agent has read up to here.
    #[serde(skip)]
    pub(crate) read: u64,
    /// Errors are counted up to here.
    #[serde(skip)]
    counted: u64,
    /// The agent was told of so many of them.
    #[serde(skip)]
    told: u64,
    /// The agent knows that it is attached.
    #[serde(skip)]
    known: bool,
    /// So many looks in a row found more errors.
    #[serde(skip)]
    still: u8,
}

impl One {
    pub(crate) fn new(which: Which, name: String, by_agent: bool) -> Self {
        Self {
            which,
            name,
            by_agent,
            state: String::new(),
            errors: 0,
            last_error: String::new(),
            read: 0,
            counted: 0,
            told: 0,
            // Who attached it needs no word of it.
            known: by_agent,
            still: 0,
        }
    }

    /// How the agent reads it.
    fn how(&self) -> String {
        match &self.which {
            Which::Run(_) => format!("`run_logs` with name \"{}\"", self.name),
            Which::Terminal(n) => format!("`terminal_read` with terminal {n}"),
        }
    }
}

/// Whether an agent may attach a log that the person has not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum May {
    /// Applications of its projects by itself; any other terminal is asked for.
    Apps,
    Ask,
    Never,
}

impl May {
    pub(crate) fn of(ctx: &ModuleContext) -> Self {
        match ctx.setting(ATTACH).as_ref().and_then(Value::as_str) {
            Some("ask") => Self::Ask,
            Some("never") => Self::Never,
            _ => Self::Apps,
        }
    }
}

/// When an agent hears of new errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tell {
    /// Only when it looks.
    No,
    /// With what the person says next.
    Next,
    /// At once, one time until the person says something.
    Itself,
}

impl Tell {
    pub(crate) fn of(ctx: &ModuleContext) -> Self {
        match ctx.setting(TELL).as_ref().and_then(Value::as_str) {
            Some("next") => Self::Next,
            Some("itself") => Self::Itself,
            _ => Self::No,
        }
    }
}

/// The logs of all sessions, while the daemon runs.
#[derive(Default)]
pub(crate) struct Logs {
    all: Mutex<BTreeMap<String, Vec<One>>>,
    watched: AtomicBool,
    /// Sessions that were told of errors since the person spoke.
    spoken: Mutex<std::collections::HashSet<String>>,
}

impl Logs {
    /// Attaches a log. One that is there stays as it is.
    pub(crate) fn add(&self, chat: &str, one: One) -> Result<(), String> {
        let mut all = lock(&self.all);
        let of = all.entry(chat.to_owned()).or_default();
        if of.iter().any(|o| o.which == one.which) {
            return Ok(());
        }
        if of.len() >= MOST {
            return Err(format!(
                "{MOST} logs are attached to this session; take one off first"
            ));
        }
        of.push(one);
        Ok(())
    }

    pub(crate) fn drop(&self, chat: &str, which: &Which) {
        let mut all = lock(&self.all);
        if let Some(of) = all.get_mut(chat) {
            of.retain(|o| o.which != *which);
        }
        all.retain(|_, of| !of.is_empty());
    }

    pub(crate) fn forget(&self, chat: &str) {
        lock(&self.all).remove(chat);
        lock(&self.spoken).remove(chat);
    }

    pub(crate) fn of(&self, chat: &str) -> Vec<One> {
        lock(&self.all).get(chat).cloned().unwrap_or_default()
    }

    pub(crate) fn all(&self) -> Value {
        json!(*lock(&self.all))
    }

    pub(crate) fn terminals(&self, chat: &str) -> Vec<u64> {
        let mut out: Vec<u64> = self
            .of(chat)
            .iter()
            .filter_map(|o| match o.which {
                Which::Terminal(n) => Some(n),
                Which::Run(_) => None,
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// Which sessions read which terminals.
    pub(crate) fn lent(&self) -> Value {
        let chats: Vec<String> = lock(&self.all).keys().cloned().collect();
        let of = chats.into_iter().map(|c| {
            let t = self.terminals(&c);
            (c, t)
        });
        json!(
            of.filter(|(_, t)| !t.is_empty())
                .collect::<BTreeMap<_, _>>()
        )
    }

    fn change(&self, chat: &str, which: &Which, f: impl FnOnce(&mut One)) {
        if let Some(o) = lock(&self.all)
            .get_mut(chat)
            .and_then(|of| of.iter_mut().find(|o| o.which == *which))
        {
            f(o);
        }
    }

    /// The agent has read a log up to `to`: what was new is not any more.
    pub(crate) fn seen(&self, chat: &str, which: &Which, to: u64) {
        self.change(chat, which, |o| {
            o.read = to;
            o.counted = o.counted.max(to);
            o.errors = 0;
            o.told = 0;
            o.last_error.clear();
            o.known = true;
        });
    }

    /// Somebody has to look after them; `true` for the one that is to do it.
    pub(crate) fn to_watch(&self) -> bool {
        !lock(&self.all).is_empty() && !self.watched.swap(true, Ordering::AcqRel)
    }

    /// Nobody looks after them any more.
    pub(crate) fn unwatched(&self) {
        self.watched.store(false, Ordering::Release);
    }

    /// The person speaks: they may be told of errors again.
    pub(crate) fn spoke(&self, chat: &str) {
        lock(&self.spoken).remove(chat);
    }

    /// Reads what is new in all of them. `false` when there is none to watch.
    pub(crate) async fn look(&self, ctx: &ModuleContext) -> bool {
        let list: Vec<(String, One)> = {
            let all = lock(&self.all);
            if all.is_empty() {
                // Under the lock, so that one attached now finds nobody at it.
                self.watched.store(false, Ordering::Release);
                return false;
            }
            let each = all.iter();
            each.flat_map(|(c, of)| of.iter().map(|o| (c.clone(), o.clone())))
                .collect()
        };
        let mut changed = false;
        for (chat, one) in list {
            let Some(now) = news(ctx, &one).await else {
                // A closed terminal does not come back.
                if matches!(one.which, Which::Terminal(_)) {
                    self.drop(&chat, &one.which);
                    changed = true;
                }
                continue;
            };
            self.change(&chat, &one.which, |o| {
                changed |= o.state != now.state || now.errors > 0;
                o.state = now.state;
                // The agent may have read on meanwhile.
                if o.counted == one.counted {
                    o.counted = now.to;
                    o.errors += now.errors;
                    o.still = if now.errors > 0 {
                        o.still.saturating_add(1)
                    } else {
                        0
                    };
                    if let Some(e) = now.last {
                        o.last_error = e;
                    }
                }
            });
        }
        if changed {
            self.told(ctx);
        }
        true
    }

    /// Tells the windows.
    pub(crate) fn told(&self, ctx: &ModuleContext) {
        if let Err(e) = ctx.emit("ai.logs.changed", self.all()) {
            tracing::debug!("the logs are not told: {e}");
        }
    }

    /// What the agent hears along with the person's words: logs that are new
    /// to it, and errors when that is wished.
    pub(crate) fn along(&self, chat: &str, tell: Tell) -> Option<String> {
        let mut out = Vec::new();
        for o in lock(&self.all).get_mut(chat)? {
            let new = tell != Tell::No && o.errors > o.told;
            if o.known && !new {
                continue;
            }
            let mut line = format!("- {}: read it with {}", o.name, o.how());
            if new {
                line.push_str(&format!(
                    "; new errors: {}, the last: {}",
                    o.errors, o.last_error
                ));
                o.told = o.errors;
            }
            o.known = true;
            out.push(line);
        }
        (!out.is_empty()).then(|| {
            format!(
                "Logs of running applications attached to this session. Look there when it helps; do not ask the user to paste them:\n{}",
                out.join("\n")
            )
        })
    }

    /// Sessions that are to be told of errors now, with the words.
    pub(crate) fn to_tell(&self) -> Vec<(String, String)> {
        let mut spoken = lock(&self.spoken);
        let mut out = Vec::new();
        for (chat, of) in lock(&self.all).iter() {
            let new: Vec<&One> = of.iter().filter(|o| o.errors > o.told).collect();
            // One failure writes several: they are waited for, but not for ever.
            let writes = new.iter().any(|o| (1..5).contains(&o.still));
            if new.is_empty() || writes || spoken.contains(chat) {
                continue;
            }
            spoken.insert(chat.clone());
            let list: Vec<String> = new
                .iter()
                .map(|o| format!("{} ({}): {}", o.name, o.errors, o.last_error))
                .collect();
            out.push((
                chat.clone(),
                format!(
                    "New errors in a running application. Read its log, find the cause and tell me; change nothing yet.\n\n{}",
                    list.join("\n")
                ),
            ));
        }
        out
    }

    /// It has been told of them, or could not be now.
    pub(crate) fn went(&self, chat: &str, well: bool) {
        if !well {
            return self.spoke(chat);
        }
        for o in lock(&self.all).get_mut(chat).into_iter().flatten() {
            o.told = o.errors;
        }
    }
}

struct News {
    state: String,
    to: u64,
    errors: u64,
    last: Option<String>,
}

/// What came since it was counted. `None` when it is not there.
async fn news(ctx: &ModuleContext, one: &One) -> Option<News> {
    match &one.which {
        Which::Run(key) => {
            let p = json!({ "run": key, "after": one.counted, "limit": 2000, "next": true });
            let Ok(v) = ctx.invoke("run.logs", p).await else {
                return Some(News {
                    state: "stopped".to_owned(),
                    to: one.counted,
                    errors: 0,
                    last: None,
                });
            };
            let rows = v["lines"].as_array().map(Vec::as_slice).unwrap_or_default();
            // What a start before this one wrote is not new.
            let began = v["began"].as_u64().unwrap_or(0);
            let bad: Vec<&str> = rows
                .iter()
                .filter(|l| l["n"].as_u64().is_none_or(|n| n > began))
                .filter(|l| {
                    let json = l["message"].is_string() && l["level"] == "ERROR";
                    json || is_error(l["text"].as_str().unwrap_or_default())
                })
                .map(|l| l["message"].as_str().or(l["text"].as_str()).unwrap_or(""))
                .collect();
            Some(News {
                state: v["status"].as_str().unwrap_or("stopped").to_owned(),
                to: rows
                    .last()
                    .and_then(|l| l["n"].as_u64())
                    .unwrap_or(one.counted),
                errors: bad.len() as u64,
                last: bad.last().map(|l| brief(l)),
            })
        }
        Which::Terminal(n) => {
            let p = json!({ "id": n, "from": one.counted });
            let v = ctx.invoke("terminal.said", p).await.ok()?;
            let text = v["text"].as_str().unwrap_or_default();
            let bad: Vec<&str> = text.lines().filter(|l| is_error(l)).collect();
            let state = match (v["ended"] == true, v["busy"] == true) {
                (true, _) => "ended",
                (_, true) => "running",
                _ => "idle",
            };
            Some(News {
                state: state.to_owned(),
                to: v["next"].as_u64().unwrap_or(one.counted),
                errors: bad.len() as u64,
                last: bad.last().map(|l| brief(l)),
            })
        }
    }
}

/// The first line of an error in a log: one that carries the level, or the
/// head of what ended a thread. The lines of its trace are not counted.
pub(crate) fn is_error(line: &str) -> bool {
    if line.starts_with(char::is_whitespace) || line.starts_with("Caused by:") {
        return false;
    }
    line.starts_with("Exception in thread ")
        || line
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|w| !w.is_empty())
            .take(14)
            .any(|w| matches!(w, "ERROR" | "FATAL" | "SEVERE"))
}

fn brief(line: &str) -> String {
    let line = hide(line.trim());
    if line.chars().count() <= SHOWN {
        return line;
    }
    let short: String = line.chars().take(SHOWN).collect();
    format!("{short}…")
}

/// Built once. Every pattern is a constant that the tests build too.
static SECRETS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    const GONE: &str = "${1}[hidden]";
    [
        // password=…, "client_secret": "…", api-key: …
        (
            r#"(?i)([\w.-]*(?:passw(?:or)?d|passwd|pwd|secret|api[_-]?key|access[_-]?key|private[_-]?key|credentials?|[a-z]+[_.-]token)["']?\s*[:=]\s*)(?:"[^"]*"|'[^']*'|[^\s,;&"'})\]]+)"#,
            GONE,
        ),
        (r#"(?i)\b(token["']?\s*=\s*)(?:"[^"]*"|'[^']*'|[^\s,;&"'})\]]+)"#, GONE),
        (r#"(?i)(["']token["']\s*:\s*)(?:"[^"]*"|'[^']*')"#, GONE),
        (r"(?i)\b(set-cookie:\s*|cookie:\s*)\S.*", GONE),
        (r"(?i)\b((?:bearer|basic)\s+)[A-Za-z0-9._~+/=-]{8,}", GONE),
        // user:password@host
        (r"(://[^\s/:@]+:)[^\s/@]+(?:@)", "${1}[hidden]@"),
        // The person's generated password of Spring Security.
        (r"(?i)(generated security password:\s*)\S+", GONE),
        // Tokens that are known by their look.
        (r"()\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]*)?", GONE),
        (r"()\b(?:gh[opsur]_|github_pat_|glpat-|xox[abprs]-|sk-|AKIA|ASIA)[A-Za-z0-9_-]{12,}", GONE),
    ]
    .into_iter()
    .filter_map(|(p, to)| Regex::new(p).ok().map(|r| (r, to)))
    .collect()
});

/// The text without passwords, tokens and keys, as far as they are told by
/// their name or their look.
pub(crate) fn hide(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut key = false;
    for line in text.split_inclusive('\n') {
        if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY") {
            key = true;
            out.push_str("[hidden key]\n");
        }
        if key {
            key = !line.contains("-----END ");
            continue;
        }
        let mut one = std::borrow::Cow::Borrowed(line);
        for (r, to) in SECRETS.iter() {
            if r.is_match(&one) {
                one = r.replace_all(&one, *to).into_owned().into();
            }
        }
        out.push_str(&one);
    }
    out
}

/// What an agent may read of a log.
pub(crate) fn clean(ctx: &ModuleContext, text: String) -> String {
    if ctx.setting(HIDE) == Some(Value::Bool(false)) {
        text
    } else {
        hide(&text)
    }
}

/// Attaches a log to a session, or takes it off.
#[derive(Debug, Deserialize)]
pub(crate) struct Attach {
    pub(crate) chat: String,
    #[serde(flatten)]
    pub(crate) log: Named,
    #[serde(default = "yes")]
    pub(crate) on: bool,
}

/// A log the person names.
#[derive(Debug, Deserialize)]
pub(crate) struct Named {
    #[serde(flatten)]
    pub(crate) which: Which,
    #[serde(default)]
    name: String,
}
impl Named {
    pub(crate) fn one(self) -> One {
        let name = match (self.name.trim(), &self.which) {
            ("", Which::Run(key)) => key
                .split_once('/')
                .map_or(key.as_str(), |(_, n)| n)
                .to_owned(),
            ("", Which::Terminal(n)) => format!("Terminal {n}"),
            (name, _) => name.chars().take(80).collect(),
        };
        One::new(self.which, name, false)
    }
}
fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn secrets_go_and_the_rest_stays() {
        assert_eq!(SECRETS.len(), 9, "every pattern is one");
        for (line, gone) in [
            ("spring.datasource.password=made-up-1", "made-up-1"),
            (
                r#"{"user":"ann","password":"made up 2","n":1}"#,
                "made up 2",
            ),
            ("client_secret: made-up-3, next", "made-up-3"),
            ("Authorization: Bearer made.up.token-4", "made.up.token-4"),
            ("postgres://ann:made-up-5@db:5432/shop", "made-up-5"),
            ("url?access_token=made-up-6&x=1", "made-up-6"),
            ("Using generated security password: made-up-7", "made-up-7"),
            ("Set-Cookie: JSESSIONID=made-up-8; Path=/", "made-up-8"),
        ] {
            let out = hide(line);
            assert!(!out.contains(gone) && out.contains("[hidden]"), "{out}");
        }
        let out = hide(r#"{"user":"ann","password":"made up 2","n":1}"#);
        assert_eq!(out, r#"{"user":"ann","password":[hidden],"n":1}"#);
        assert!(hide("postgres://ann:made-up-5@db:5432/shop").ends_with("@db:5432/shop"));
        let key = "a\n-----BEGIN PRIVATE KEY-----\nmadeup\n-----END PRIVATE KEY-----\nb\n";
        assert_eq!(hide(key), "a\n[hidden key]\nb\n");
        for same in [
            "Tomcat started on port 8080 (http) with context path '/'",
            "error: unexpected token: }",
            "at shop.PasswordService.check(PasswordService.java:12)",
            "User ann changed the password",
            "http://localhost:8080/owners/1\n",
            "",
        ] {
            assert_eq!(hide(same), same);
        }
    }

    #[test]
    fn an_error_is_one_whatever_its_trace() {
        let log = "2026-01-01 10:00:00.1 ERROR 1 --- [main] shop.Pay : no\n\
                   java.lang.IllegalStateException: no\n\
                   \tat shop.Pay.run(Pay.java:4)\n\
                   Caused by: java.io.IOException: ERROR\n\
                   Exception in thread \"main\" java.lang.Error\n\
                   INFO all well, no errors, ErrorPage made\n";
        assert_eq!(log.lines().filter(|l| is_error(l)).count(), 2);
    }

    #[test]
    fn what_is_attached_is_told_once_and_errors_as_wished() {
        let l = Logs::default();
        let pay = Which::Run("w/pay".to_owned());
        l.add("c", One::new(pay.clone(), "pay".to_owned(), false))
            .unwrap();
        l.add("c", One::new(Which::Terminal(3), "sh".to_owned(), true))
            .unwrap();
        l.add("c", One::new(pay.clone(), "again".to_owned(), true))
            .unwrap();
        assert_eq!(l.of("c").len(), 2);
        assert_eq!(l.lent(), json!({ "c": [3] }));
        let said = l.along("c", Tell::No).unwrap();
        assert!(said.contains("run_logs") && !said.contains("terminal_read"));
        assert_eq!(l.along("c", Tell::No), None);

        l.change("c", &pay, |o| {
            o.errors = 2;
            o.last_error = "it broke".to_owned();
        });
        assert_eq!(l.along("c", Tell::No), None);
        // By itself: once, until the person speaks again.
        assert_eq!(l.to_tell().len(), 1);
        assert!(l.to_tell().is_empty());
        l.spoke("c");
        assert!(l.along("c", Tell::Next).unwrap().contains("it broke"));
        assert_eq!(l.along("c", Tell::Next), None);
        assert!(l.to_tell().is_empty(), "it knows them already");
        l.seen("c", &pay, 40);
        assert_eq!((l.of("c")[0].errors, l.of("c")[0].read), (0, 40));

        assert!(l.to_watch() && !l.to_watch());
        l.drop("c", &pay);
        l.forget("c");
        assert_eq!(l.all(), json!({}));
    }
}
