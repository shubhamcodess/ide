//! A server as it is kept: how it is reached, for whom, and which values it
//! needs. The values themselves lie in the keychain, never beside it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use plugin_sdk::{ModuleContext, Secret, glob_match};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{R, fail};

/// Setting: whether agents get servers of others at all.
pub(crate) const ENABLED: &str = "mcp.enabled";
/// Setting: only these, by address or command line.
pub(crate) const ALLOWED: &str = "mcp.allowed";
/// Setting: never these, by name, address or command line.
pub(crate) const DENIED: &str = "mcp.denied";
/// Setting: servers that come with the settings.
pub(crate) const SERVERS: &str = "mcp.servers";
/// Setting: whether an address without TLS is taken outside this computer.
pub(crate) const PLAIN: &str = "mcp.plain_http";

/// The name of our own server, and one that Claude Code keeps for itself.
const TAKEN: &[&str] = &["workbench", "workspace"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    #[default]
    #[serde(alias = "local")]
    Stdio,
    #[serde(
        alias = "streamable-http",
        alias = "streamable_http",
        alias = "streamableHttp"
    )]
    Http,
    Sse,
}

/// What is kept. No value of a variable or a header is in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Server {
    pub(crate) name: String,
    #[serde(default, rename = "type")]
    pub(crate) kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) args: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) url: String,
    /// Names of variables; their values are secret.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) env: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) headers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cwd: Option<PathBuf>,
    /// Only for these accounts, or kinds as `kind:claude`; all when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) agents: Vec<String>,
    /// Only below these folders; everywhere when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) projects: Vec<PathBuf>,
    /// One process for each session: for a server that remembers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) each: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) off: bool,
    /// Tools of it that no agent gets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) without: Vec<String>,
    /// How long a call may take; that of the settings when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) seconds: Option<u64>,
    /// The name under which we are known where one signs in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) client_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) scopes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) callback_port: Option<u16>,
    /// The plugin of the agents it came with, and goes with.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) plugin: String,
}

/// Secret values: `env:NAME`, `header:Name`, `var:NAME`, `client_secret`.
pub(crate) type Values = BTreeMap<String, String>;

/// A server as a form or a file gives it: with values. None keeps the value
/// that is there.
#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Given {
    #[serde(flatten)]
    pub(crate) rest: serde_json::Map<String, Value>,
    #[serde(default)]
    pub(crate) env: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub(crate) headers: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub(crate) client_secret: Option<String>,
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
}

/// Whether a name says that its value is a secret.
pub(crate) fn sounds_secret(name: &str) -> bool {
    const WORDS: &[&str] = &[
        "token",
        "secret",
        "password",
        "passwd",
        "pass",
        "pat",
        "key",
        "apikey",
        "auth",
        "authorization",
        "credential",
        "credentials",
        "bearer",
        "signature",
        "sig",
    ];
    words(name).any(|w| WORDS.contains(&w.as_str()))
}

/// Whether a value looks like one, whatever it is called.
fn looks_secret(value: &str) -> bool {
    const STARTS: &[&str] = &[
        "ghp_",
        "gho_",
        "ghs_",
        "github_pat_",
        "glpat-",
        "sk-",
        "sk_",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "eyJ",
        "Bearer ",
    ];
    STARTS.iter().any(|s| value.starts_with(s))
        // A password in an address: `scheme://name:password@host`.
        || value.split_once("://").is_some_and(|(_, rest)| {
            rest.split('/').next().and_then(|a| a.rsplit_once('@')).is_some_and(|(who, _)| who.contains(':'))
        })
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(|c: char| c.is_ascii_digit())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Every `${NAME}` and `${NAME:-usual}` of a text, put through `read`.
fn each_var(
    text: &str,
    mut read: impl FnMut(&str, Option<&str>) -> Result<String, String>,
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        let Some(end) = rest[at..].find('}').map(|e| at + e) else {
            break;
        };
        let inner = &rest[at + 2..end];
        let (name, usual) = match inner.split_once(":-") {
            Some((n, u)) => (n, Some(u)),
            None => (inner, None),
        };
        out.push_str(&rest[..at]);
        if is_name(name) {
            out.push_str(&read(name, usual)?);
        } else {
            out.push_str(&rest[at..=end]);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Puts the values in: ours first, then the environment.
pub(crate) fn filled(text: &str, values: &Values) -> Result<String, String> {
    each_var(text, |name, usual| {
        values
            .get(&format!("var:{name}"))
            .cloned()
            .or_else(|| std::env::var(name).ok().filter(|v| !v.is_empty()))
            .or_else(|| usual.map(str::to_owned))
            .ok_or_else(|| format!("the variable `{name}` is not set"))
    })
}

fn vars_of(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let _ = each_var(text, |n, _| {
        out.insert(n.to_owned());
        Ok(String::new())
    });
    out
}

/// Takes secrets out of arguments and an address, and leaves a `${NAME}`.
fn hide(s: &mut Server, values: &mut Values) {
    let mut n = 1;
    let mut put = |values: &mut Values, value: String| {
        while values.contains_key(&format!("var:SECRET_{n}")) {
            n += 1;
        }
        values.insert(format!("var:SECRET_{n}"), value);
        format!("${{SECRET_{n}}}")
    };
    let mut named = false;
    for a in &mut s.args {
        if a.contains("${") {
            named = false;
            continue;
        }
        let flag = a.starts_with('-');
        if let Some((name, value)) = a.split_once('=')
            && (sounds_secret(name) || looks_secret(value))
            && !value.is_empty()
        {
            *a = format!("{name}={}", put(values, value.to_owned()));
        } else if (named && !flag) || looks_secret(a) {
            *a = put(values, a.clone());
        }
        named = flag && !a.contains('=') && sounds_secret(a);
    }
    if let Some((base, query)) = s.url.split_once('?') {
        let query: Vec<String> = query
            .split('&')
            .map(|p| match p.split_once('=') {
                Some((k, v)) if !v.contains("${") && (sounds_secret(k) || looks_secret(v)) => {
                    format!("{k}={}", put(values, v.to_owned()))
                }
                _ => p.to_owned(),
            })
            .collect();
        s.url = format!("{base}?{}", query.join("&"));
    }
}

/// Scheme, host with port, and path of an address.
pub(crate) fn parts(url: &str) -> Option<(&str, &str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    (!host.is_empty()).then_some((scheme, host, path))
}

/// Whether one pattern of an organisation speaks about a server. A `*` in a
/// host stays in the host, one in a word of a command stays in that word.
fn speaks(pattern: &str, s: &Server) -> bool {
    let pattern = pattern.trim();
    if let Some((scheme, host, path)) = parts(pattern) {
        return parts(&s.url).is_some_and(|(at_scheme, at_host, at_path)| {
            let place = at_path.split(['?', '#']).next().unwrap_or_default();
            glob_match(
                &scheme.to_ascii_lowercase(),
                &at_scheme.to_ascii_lowercase(),
            ) && glob_match(&host.to_ascii_lowercase(), &at_host.to_ascii_lowercase())
                && (path.is_empty() || path == "/*" || glob_match(path, place))
        });
    }
    if s.command.is_empty() {
        return false;
    }
    let want: Vec<&str> = pattern.split_whitespace().collect();
    let has: Vec<&str> = std::iter::once(s.command.as_str())
        .chain(s.args.iter().map(String::as_str))
        .collect();
    let (want, open) = match want.split_last() {
        Some((&"*", before)) if !before.is_empty() => (before, true),
        _ => (&want[..], false),
    };
    !want.is_empty()
        && (has.len() == want.len() || (open && has.len() > want.len()))
        && want.iter().zip(&has).all(|(w, h)| glob_match(w, h))
}

fn patterns(ctx: &ModuleContext, key: &str) -> Option<Vec<String>> {
    match ctx.setting(key)? {
        Value::Array(a) => Some(
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
        ),
        Value::String(s) => Some(vec![s]),
        // What cannot be read allows nothing.
        _ => Some(Vec::new()),
    }
}

/// Whether agents get servers of others at all.
pub(crate) fn enabled(ctx: &ModuleContext) -> bool {
    ctx.setting(ENABLED).and_then(|v| v.as_bool()) != Some(false)
}

/// Whether a server may be used, and if not, why.
pub(crate) fn may(ctx: &ModuleContext, s: &Server) -> Result<(), String> {
    let by = |key| {
        if ctx.setting_locked(key) {
            "by your organisation"
        } else {
            "in Settings"
        }
    };
    let denied = patterns(ctx, DENIED).unwrap_or_default();
    if denied
        .iter()
        .any(|p| glob_match(p, &s.name) || speaks(p, s))
    {
        return Err(format!("it is refused {}", by(DENIED)));
    }
    if let Some(list) = patterns(ctx, ALLOWED)
        && !list.iter().any(|p| speaks(p, s))
    {
        return Err(format!("it is not among those allowed {}", by(ALLOWED)));
    }
    Ok(())
}

impl Server {
    /// The host and port it is reached at, and whether that is this computer.
    pub(crate) fn target(&self, plain: bool) -> Result<String, String> {
        target(&self.url, plain)
    }

    pub(crate) fn key(name: &str) -> String {
        format!("mcp/{}", name.to_ascii_lowercase())
    }

    pub(crate) fn token_key(name: &str) -> String {
        format!("mcp-token/{}", name.to_ascii_lowercase())
    }

    /// What of it decides which server that is: when this changes, what was
    /// learnt from it counts no more.
    pub(crate) fn mark(&self) -> String {
        json!([
            self.kind,
            self.command,
            self.args,
            self.url,
            self.env,
            self.headers,
            self.cwd
        ])
        .to_string()
    }

    /// Whether a session gets it.
    pub(crate) fn fits(&self, agent: &str, kind: &str, roots: &[PathBuf]) -> bool {
        !self.off
            && plugin_sdk::reaches_agent(&self.agents, agent, kind)
            && plugin_sdk::reaches_place(&self.projects, roots)
    }

    fn check(&self, plain: bool) -> Result<(), String> {
        let n = &self.name;
        if n.is_empty() || n.len() > 40 {
            return Err("a server needs a name of at most 40 letters".to_owned());
        }
        if !n
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(
                "a name has letters, digits, `-` and `_` only: agents put it before each tool"
                    .to_owned(),
            );
        }
        if TAKEN.iter().any(|t| n.eq_ignore_ascii_case(t)) {
            return Err(format!(
                "`{n}` is the name of a server of the agents or the IDE itself"
            ));
        }
        if self.kind == Kind::Stdio {
            if self.command.trim().is_empty() {
                return Err("say which command starts it".to_owned());
            }
            if let Some(bad) = self
                .env
                .iter()
                .find(|e| e.is_empty() || e.contains(['=', '\0']))
            {
                return Err(format!("`{bad}` is no name of a variable"));
            }
            return Ok(());
        }
        if self.url.contains("${") && parts(&self.url).is_none_or(|(_, h, _)| h.contains("${")) {
            return Err("the host of an address has to be written out".to_owned());
        }
        if let Some(bad) = self.headers.iter().find(|h| {
            h.is_empty()
                || !h
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.!#$%&'*+^`|~".contains(&b))
        }) {
            return Err(format!("`{bad}` is no name of a header"));
        }
        self.target(plain).map(|_| ())
    }
}

/// The host and port of an address we may speak with.
pub(crate) fn target(url: &str, plain: bool) -> Result<String, String> {
    let (scheme, host, _) = parts(url).ok_or("say its address, with https://")?;
    if host.contains('@') {
        return Err("a name and password do not belong in an address; use a header".to_owned());
    }
    match core_fetch::target_of(url) {
        Ok((t, _)) => Ok(t),
        Err(core_fetch::FetchError::Insecure(_)) if plain => Ok(if host.contains(':') {
            host.to_owned()
        } else {
            format!("{host}:80")
        }),
        Err(core_fetch::FetchError::Insecure(_)) => Err(
            "http:// would send your token unprotected over the network: use https://, or allow it in Settings".to_owned(),
        ),
        Err(_) if scheme != "https" && scheme != "http" => {
            Err(format!("`{scheme}` is no way to an MCP server; it is https"))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Makes what is kept of what was given. `before` are the values so far.
pub(crate) fn take(given: Given, before: &Values, plain: bool) -> R<(Server, Values)> {
    let mut rest = given.rest;
    rest.insert("env".to_owned(), json!([]));
    rest.insert("headers".to_owned(), json!([]));
    // Files of agents leave the way out when it is plain.
    if !rest.contains_key("type") {
        let http = rest
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| !u.is_empty());
        rest.insert(
            "type".to_owned(),
            json!(if http { "http" } else { "stdio" }),
        );
    }
    let mut s: Server = serde_json::from_value(Value::Object(rest))
        .map_err(|e| fail(format!("this server cannot be read: {e}")))?;
    s.name = s.name.trim().to_owned();
    s.command = s.command.trim().to_owned();
    s.url = s.url.trim().to_owned();
    let mut values = Values::new();
    let mut put = |kind: &str, all: BTreeMap<String, Option<String>>| -> Vec<String> {
        let mut names = Vec::new();
        for (name, value) in all {
            let name = name.trim().to_owned();
            let key = format!("{kind}:{name}");
            if let Some(v) = value.or_else(|| before.get(&key).cloned()) {
                values.insert(key, v);
            }
            names.push(name);
        }
        names
    };
    if s.kind == Kind::Stdio {
        s.env = put("env", given.env);
        s.url.clear();
        s.client_id.clear();
        s.scopes.clear();
        s.callback_port = None;
    } else {
        s.headers = put("header", given.headers);
        s.command.clear();
        s.args.clear();
        s.cwd = None;
    }
    if let Some(v) = given.client_secret.filter(|v| !v.is_empty()) {
        values.insert("client_secret".to_owned(), v);
    } else if let Some(v) = before
        .get("client_secret")
        .filter(|_| !s.client_id.is_empty())
    {
        values.insert("client_secret".to_owned(), v.clone());
    }
    // Those that its words still name are kept.
    for text in s.args.iter().chain([&s.url]) {
        for name in vars_of(text) {
            let key = format!("var:{name}");
            if let Some(v) = before.get(&key) {
                values.insert(key, v.clone());
            }
        }
    }
    hide(&mut s, &mut values);
    s.check(plain).map_err(fail)?;
    Ok((s, values))
}

pub(crate) fn values(ctx: &ModuleContext, name: &str) -> R<Values> {
    Ok(ctx
        .secret(&Server::key(name))?
        .and_then(|s| serde_json::from_str(s.expose()).ok())
        .unwrap_or_default())
}

pub(crate) fn keep_values(ctx: &ModuleContext, name: &str, values: &Values, had: bool) -> R<()> {
    let key = Server::key(name);
    if values.is_empty() {
        return if had { ctx.delete_secret(&key) } else { Ok(()) };
    }
    let text = serde_json::to_string(values).map_err(|e| fail(e.to_string()))?;
    ctx.set_secret(&key, Secret::new(text))
}

pub(crate) fn plain(ctx: &ModuleContext) -> bool {
    ctx.setting(PLAIN)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// A server that is known, and where it is written.
#[derive(Debug, Clone)]
pub(crate) struct Known {
    pub(crate) server: Server,
    /// Values that stand in the settings; none when they are in the keychain.
    pub(crate) values: Option<Values>,
}

impl Known {
    pub(crate) fn values(&self, ctx: &ModuleContext) -> R<Values> {
        let s = &self.server;
        match &self.values {
            Some(v) => Ok(v.clone()),
            // The keychain is asked only for one that has something there.
            None if s.env.is_empty()
                && s.headers.is_empty()
                && s.client_id.is_empty()
                && s.args.iter().chain([&s.url]).all(|a| !a.contains("${")) =>
            {
                Ok(Values::new())
            }
            None => values(ctx, &s.name),
        }
    }
}

/// All servers. One of the settings goes before one of the person with the
/// same name.
pub(crate) async fn all(ctx: &ModuleContext) -> R<Vec<Known>> {
    let mut out: Vec<Known> = Vec::new();
    if let Some(Value::Object(table)) = ctx.setting(SERVERS) {
        for (name, mut v) in table {
            if let Some(o) = v.as_object_mut() {
                o.insert("name".to_owned(), json!(name));
            }
            let taken = serde_json::from_value::<Given>(v)
                .map_err(|e| fail(e.to_string()))
                .and_then(|g| take(g, &Values::new(), plain(ctx)));
            match taken {
                Ok((server, values)) => out.push(Known {
                    server,
                    values: Some(values),
                }),
                Err(e) => {
                    tracing::warn!(server = %name, error = %e, "ignoring an MCP server of the settings")
                }
            }
        }
    }
    for row in ctx
        .query("SELECT body FROM mcp_servers ORDER BY name", Vec::new())
        .await?
    {
        let text = row["body"].as_str().unwrap_or_default();
        if let Ok(server) = serde_json::from_str::<Server>(text)
            && !out
                .iter()
                .any(|k| k.server.name.eq_ignore_ascii_case(&server.name))
        {
            out.push(Known {
                server,
                values: None,
            });
        }
    }
    Ok(out)
}

pub(crate) async fn find(ctx: &ModuleContext, name: &str) -> R<Known> {
    all(ctx)
        .await?
        .into_iter()
        .find(|k| k.server.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| fail(format!("there is no server `{name}`")))
}

/// Words of a server without the secrets that we gave it.
pub(crate) fn without_secrets(text: &str, values: &Values) -> String {
    let mut all: Vec<&str> = values
        .values()
        .map(String::as_str)
        .filter(|v| v.len() >= 6)
        .collect();
    all.sort_by_key(|v| std::cmp::Reverse(v.len()));
    all.iter().fold(text.to_owned(), |t, v| t.replace(v, "•••"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn given(v: Value) -> Given {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn secrets_leave_the_words() {
        let (s, v) = take(
            given(json!({"name": "db", "command": "npx", "args": ["-y", "pg", "postgres://me:made-up@db/x", "--token", "abc", "--api-key=def", "--port", "5432"],
                "env": {"LEVEL": "info"}})),
            &Values::new(),
            false,
        )
        .unwrap();
        assert_eq!(
            s.args,
            [
                "-y",
                "pg",
                "${SECRET_1}",
                "--token",
                "${SECRET_2}",
                "--api-key=${SECRET_3}",
                "--port",
                "5432"
            ]
        );
        assert_eq!(
            filled(&s.args[2], &v).unwrap(),
            "postgres://me:made-up@db/x"
        );
        let text = serde_json::to_string(&s).unwrap();
        assert!(
            !text.contains("made-up") && !text.contains("info"),
            "{text}"
        );
        // Saved again as the form shows it: all values stay.
        let mut again = serde_json::to_value(&s).unwrap();
        again["env"] = json!({"LEVEL": null});
        let (s2, v2) = take(given(again), &v, false).unwrap();
        assert_eq!((s2, v2), (s, v));
    }

    #[test]
    fn an_address_says_where_and_nothing_else() {
        let ask = |url: &str, plain| {
            take(
                given(json!({"name": "a", "url": url})),
                &Values::new(),
                plain,
            )
        };
        let (s, v) = ask("https://a.example.com/mcp?api_key=xyz&v=1", false).unwrap();
        assert_eq!(
            (s.kind, s.url.as_str()),
            (
                Kind::Http,
                "https://a.example.com/mcp?api_key=${SECRET_1}&v=1"
            )
        );
        assert_eq!(v["var:SECRET_1"], "xyz");
        assert!(ask("http://127.0.0.1:9/mcp", false).is_ok());
        assert!(ask("http://a.example.com/mcp", false).is_err());
        assert!(ask("http://a.example.com/mcp", true).is_ok());
        assert!(ask("https://me:pw@a.example.com/mcp", false).is_err());
        assert!(ask("https://${HOST}/mcp", false).is_err());
        assert!(ask("ftp://a.example.com", true).is_err());
    }

    #[test]
    fn a_pattern_stays_in_its_part() {
        let http = |url: &str| Server {
            url: url.to_owned(),
            kind: Kind::Http,
            ..Server::default()
        };
        let p = "https://*.corp.example/*";
        assert!(speaks(p, &http("https://mcp.corp.example/x/y")));
        assert!(!speaks(p, &http("https://evil.example/a.corp.example/")));
        assert!(!speaks(p, &http("http://mcp.corp.example/x")));
        let run = |line: &str| {
            let mut w = line.split(' ').map(str::to_owned);
            Server {
                command: w.next().unwrap(),
                args: w.collect(),
                ..Server::default()
            }
        };
        assert!(speaks("npx -y @corp/*", &run("npx -y @corp/a")));
        assert!(!speaks("npx -y @corp/*", &run("npx -y @corp/a @evil/b")));
        assert!(speaks(
            "npx -y @corp/a *",
            &run("npx -y @corp/a --any thing")
        ));
        assert!(!speaks("npx", &run("npx x")));
        assert!(!speaks("*", &http("https://a.example/")));
    }

    #[test]
    fn variables_have_a_usual_value() {
        let v = Values::from([("var:A".to_owned(), "1".to_owned())]);
        assert_eq!(
            filled("${A}-${NO_SUCH_VAR_HERE:-2}-$B-${ x }", &v).unwrap(),
            "1-2-$B-${ x }"
        );
        assert!(filled("${NO_SUCH_VAR_HERE}", &v).is_err());
    }

    #[test]
    fn it_goes_to_those_it_is_for() {
        let s = Server {
            agents: vec!["claude".into()],
            projects: vec!["/w/a".into()],
            ..Server::default()
        };
        assert!(s.fits("claude", "claude", &["/w/a/b".into()]));
        assert!(!s.fits("claude", "claude", &["/w/ab".into()]));
        assert!(!s.fits("copilot", "copilot", &["/w/a".into()]));
    }
}
