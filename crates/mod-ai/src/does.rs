//! What each tool of the IDE does (ADR-0101): the commands of the modules it
//! asks, and the short answer an agent gets.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use plugin_sdk::{Attribution, ModuleContext};
use serde_json::{Map, Value, json};

use crate::acp::inside;
use crate::logs::{self, Logs, Which, is_error};

/// Most characters of an answer.
const MOST: usize = 40_000;
/// What a language server may take that has to start first.
const SERVER_WAIT_MS: u64 = 60_000;
/// How long an application may take to its port once it runs.
const PORT_WAIT: Duration = Duration::from_secs(90);
/// Last lines that say why an application ended.
const OUTSIDE: &str = "outside the IDE, in a terminal or by another program";
const LAST_LINES: usize = 15;
/// How long a program that was told to go on may take to its next stop.
const STEP_WAIT_MS: u64 = 15_000;
const TESTS_AT_MOST: Duration = Duration::from_secs(60 * 60);

const NONE_LENT: &str = "No terminal is attached to this session. `log_attach` finds one that runs something, `terminal_run` opens one, and the person can attach one from the menu of a terminal.";

pub(crate) type R<T> = Result<T, String>;

/// One call of a tool.
pub(crate) struct Do<'a> {
    pub(crate) ctx: &'a ModuleContext,
    pub(crate) who: Attribution,
    /// The folders of the session.
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) args: Map<String, Value>,
    /// The terminals the person lent to the session.
    pub(crate) terminals: Vec<u64>,
    pub(crate) logs: &'a Logs,
}

/// A log that a tool is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Log {
    pub(crate) which: Which,
    pub(crate) name: String,
    /// An application of the session's projects writes it.
    pub(crate) app: bool,
    pub(crate) attached: bool,
}

/// Something that writes a log, and what it is found by.
#[derive(Debug)]
struct Writes {
    log: Log,
    lives: bool,
    ports: Vec<u64>,
    words: Vec<String>,
}

impl Writes {
    /// How well it is what is looked for: 0 for not at all.
    fn fits(&self, what: &str) -> u8 {
        let what = what.trim().to_lowercase();
        if what.is_empty() {
            return 1;
        }
        if what
            .trim_start_matches(':')
            .parse()
            .is_ok_and(|n| self.ports.contains(&n))
        {
            return 3;
        }
        let of = |w: &String| {
            let w = w.to_lowercase();
            if w == what {
                3
            } else if w.contains(&what) {
                2
            } else {
                0
            }
        };
        self.words.iter().map(of).max().unwrap_or(0)
    }

    fn told(&self) -> String {
        let ports: Vec<String> = self.ports.iter().map(u64::to_string).collect();
        let at = if ports.is_empty() {
            String::new()
        } else {
            format!(", port {}", ports.join(" and "))
        };
        let how = if self.lives { "runs" } else { "does not run" };
        format!("{} ({how}{at})", self.log.name)
    }
}

fn numbers(v: &Value) -> Vec<u64> {
    match v {
        Value::Object(m) => m.values().filter_map(Value::as_u64).collect(),
        Value::Array(a) => a.iter().filter_map(Value::as_u64).collect(),
        _ => Vec::new(),
    }
}

/// Errors with what belongs to them.
fn with_traces(text: &str) -> Vec<&str> {
    let mut on = false;
    text.lines()
        .filter(|l| {
            let head = l.split([':', ' ']).next().unwrap_or_default();
            let more = l.starts_with(char::is_whitespace)
                || l.starts_with("Caused by:")
                || head.contains('.') && (head.ends_with("Exception") || head.ends_with("Error"));
            on = is_error(l) || on && more;
            on
        })
        .collect()
}

/// A connection: how its module names it, its name, and whether it is
/// production.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct At {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) production: bool,
}

pub(crate) fn s<'v>(v: &'v Value, k: &str) -> &'v str {
    v[k].as_str().unwrap_or_default()
}

pub(crate) fn rows<'v>(v: &'v Value, k: &str) -> &'v [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}

fn has(v: &Value, text: &str) -> bool {
    text.is_empty() || v.to_string().to_lowercase().contains(&text.to_lowercase())
}

/// Leaves out what says nothing, and what only a screen needs.
pub(crate) fn tidy(v: Value) -> Value {
    const DULL: &[&str] = &["elapsed_ms", "color", "fingerprint", "rev", "seq"];
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(k, _)| !DULL.contains(&k.as_str()))
                .map(|(k, v)| (k, tidy(v)))
                .filter(|(_, v)| match v {
                    Value::Null => false,
                    Value::String(s) => !s.is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                    _ => true,
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(tidy).collect()),
        v => v,
    }
}

/// Cuts an answer that is too long and says so.
pub(crate) fn short(mut text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let all = text.len();
    let mut end = MOST;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    let _ = write!(
        text,
        "\n[cut here: {} more characters; ask for less, with a name, a text or a limit]",
        all - end
    );
    text
}

/// The first entries of a list, and how many there are besides.
fn few(list: Vec<Value>, most: usize) -> (Vec<Value>, usize) {
    let more = list.len().saturating_sub(most);
    (list.into_iter().take(most).collect(), more)
}

fn and_more(out: &mut String, more: usize) {
    if more > 0 {
        let _ = writeln!(out, "[and {more} more]");
    }
}

/// Changes as the text that everybody knows.
pub(crate) fn patch(files: &[Value]) -> String {
    let mut out = String::new();
    for f in files {
        let path = s(f, "path");
        let old = f["old_path"].as_str().unwrap_or(path);
        let _ = writeln!(out, "--- {old}\n+++ {path}");
        if f["binary"] == true {
            out.push_str("(binary)\n");
        }
        for h in rows(f, "hunks") {
            let _ = writeln!(
                out,
                "@@ -{},{} +{},{} @@ {}",
                h["old_start"],
                h["old_lines"],
                h["new_start"],
                h["new_lines"],
                s(h, "section")
            );
            for l in rows(h, "lines") {
                let _ = writeln!(out, "{}{}", s(l, "kind"), s(l, "text"));
            }
        }
    }
    out
}

fn outline(items: &[Value], depth: usize, out: &mut String) {
    for i in items {
        let line = i["selection"]["start"]["line"].as_u64().unwrap_or(0) + 1;
        let _ = writeln!(
            out,
            "{:indent$}{line}: {} {}{}",
            "",
            s(i, "kind"),
            s(i, "name"),
            s(i, "detail"),
            indent = depth * 2
        );
        outline(rows(i, "children"), depth + 1, out);
    }
}

/// The column of a whole word in a line, in UTF-16 units.
fn column(line: &str, name: &str) -> Option<usize> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    line.match_indices(name)
        .find(|(at, _)| !line[..*at].ends_with(part) && !line[at + name.len()..].starts_with(part))
        .map(|(at, _)| line[..at].encode_utf16().count())
}

fn severity(v: &Value) -> &'static str {
    match v.as_u64() {
        Some(1) => "error",
        Some(2) => "warning",
        _ => "note",
    }
}

/// What a question about a name can be about.
#[derive(Clone, Copy)]
enum Want {
    Any,
    Type,
    /// Something that runs.
    Code,
}

/// What to tell of a file no compiler here looks at; `None` for Java and Kotlin.
fn unchecked(path: &Path) -> Option<String> {
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if matches!(kind, "java" | "kt" | "kts") {
        return None;
    }
    let what = if kind.is_empty() {
        "files of this kind".to_owned()
    } else {
        format!(".{kind} files")
    };
    Some(format!(
        "Not checked: only Java and Kotlin files are checked here, not {what}. \
         Use the project's own check, such as its build or linter."
    ))
}

/// Places by file, each path said once.
#[derive(Default)]
struct Found(Vec<(String, Vec<String>)>);

impl Found {
    fn add(&mut self, path: &str, line: Option<u64>, text: &str) {
        let row = match line {
            Some(n) => format!("{n}: {text}"),
            None => text.to_owned(),
        };
        match self.0.iter_mut().find(|(p, _)| p == path) {
            Some((_, l)) if l.contains(&row) => {}
            Some((_, l)) => l.push(row),
            None => self.0.push((path.to_owned(), vec![row])),
        }
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for (path, rows) in &self.0 {
            if let ([one], true) = (rows.as_slice(), path != "in a library") {
                let _ = writeln!(out, "{path}:{one}");
            } else {
                let _ = writeln!(out, "{path}\n  {}", rows.join("\n  "));
            }
        }
        out
    }
}

impl Do<'_> {
    pub(crate) fn text(&self, k: &str) -> &str {
        self.args.get(k).and_then(Value::as_str).unwrap_or_default()
    }

    pub(crate) fn given(&self, k: &str) -> Option<&Value> {
        self.args.get(k)
    }

    pub(crate) fn yes(&self, k: &str) -> bool {
        self.args.get(k) == Some(&Value::Bool(true))
    }

    pub(crate) fn number(&self, k: &str) -> Option<u64> {
        self.args.get(k).and_then(Value::as_u64)
    }

    pub(crate) fn limit(&self, usual: usize) -> usize {
        self.number("limit")
            .and_then(|n| usize::try_from(n).ok())
            .map_or(usual, |n| n.clamp(1, 1_000))
    }

    pub(crate) async fn ask(&self, command: &str, params: Value) -> R<Value> {
        self.ctx
            .invoke_as(&self.who, command, params)
            .await
            .map_err(|e| match e {
                plugin_sdk::PluginError::Failed(m) => m,
                e => e.to_string(),
            })
    }

    /// The project that is meant.
    pub(crate) fn root(&self) -> R<PathBuf> {
        let first = self.roots.first().ok_or("this session has no folder")?;
        let want = self.text("project");
        if want.is_empty() {
            return Ok(first.clone());
        }
        let is = |r: &&PathBuf| r.as_path() == Path::new(want) || name_of(r) == want;
        if let Some(r) = self.roots.iter().find(is) {
            return Ok(r.clone());
        }
        // A folder below one of them counts too, such as a service of many.
        for r in &self.roots {
            if let Ok(p) = inside(r, &r.join(want), true)
                && p.is_dir()
            {
                return Ok(p);
            }
        }
        let names: Vec<String> = self.roots.iter().map(|r| name_of(r)).collect();
        Err(format!(
            "this session has no project `{want}`; there is: {}",
            names.join(", ")
        ))
    }

    /// A file inside the folders of the session: its project, its path there
    /// and the whole path.
    fn file(&self) -> R<(PathBuf, String, PathBuf)> {
        let given = Path::new(self.text("file"));
        let mut tries = vec![self.root()?];
        if self.text("project").is_empty() {
            tries.clone_from(&self.roots);
        }
        let mut why = String::new();
        for root in tries {
            let whole = if given.is_absolute() {
                given.to_path_buf()
            } else {
                root.join(given)
            };
            match inside(&root, &whole, true) {
                Ok(p) => {
                    let rel = p.strip_prefix(&root).unwrap_or(&p);
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    return Ok((root, rel, p));
                }
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// A path as it is told: below its project, with the project's name when
    /// there are several.
    pub(crate) fn shown(&self, path: &str) -> String {
        for r in &self.roots {
            if let Ok(p) = Path::new(path).strip_prefix(r) {
                let p = p.to_string_lossy();
                return if self.roots.len() > 1 {
                    format!("{}/{p}", name_of(r))
                } else {
                    p.into_owned()
                };
            }
        }
        path.to_owned()
    }

    fn joined(&self, v: &Value) -> String {
        self.shown(&Path::new(s(v, "root")).join(s(v, "path")).to_string_lossy())
    }

    pub(crate) fn told(v: Value) -> String {
        short(tidy(v).to_string())
    }

    /// Places of a language server with the text of their lines.
    fn places(&self, list: &[Value]) -> String {
        let mut read: std::collections::HashMap<&str, Vec<String>> =
            std::collections::HashMap::new();
        let mut found = Found::default();
        let (list, more) = few(list.to_vec(), self.limit(100));
        for l in &list {
            let line = l["range"]["start"]["line"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0);
            let Some(path) = l["path"].as_str() else {
                let uri = s(l, "uri");
                let uri = uri.split(['?', '=']).next().unwrap_or(uri);
                found.add("in a library", None, uri);
                continue;
            };
            let lines = read.entry(path).or_insert_with(|| {
                std::fs::read_to_string(path)
                    .map(|t| t.lines().map(str::to_owned).collect())
                    .unwrap_or_default()
            });
            let text = lines.get(line).map_or("", |t| t.trim());
            found.add(&self.shown(path), Some(line as u64 + 1), text);
        }
        let mut out = found.text();
        and_more(&mut out, more);
        if out.is_empty() {
            "Nothing found.".clone_into(&mut out);
        }
        out
    }

    /// The connection that a tool is told to use, if it names one.
    pub(crate) async fn at(&self, group: &str) -> R<Option<At>> {
        let (list, key, id) = match group {
            "kubernetes" => (self.clusters().await?, "cluster", "name"),
            "kafka" => (
                rows(
                    &self.ask("kafka.cluster.list", json!({})).await?,
                    "clusters",
                )
                .to_vec(),
                "cluster",
                "name",
            ),
            "database" => (self.databases().await?, "database", "id"),
            _ => return Ok(None),
        };
        let want = self.text(key);
        if want.is_empty() {
            return Ok(None);
        }
        let same = |v: &&Value| s(v, "name").eq_ignore_ascii_case(want) || s(v, id) == want;
        let Some(c) = list.iter().find(same) else {
            let names: Vec<&str> = list.iter().map(|c| s(c, "name")).collect();
            return Err(format!(
                "there is no connection `{want}`; there is: {}",
                if names.is_empty() {
                    if group == "kubernetes" {
                        "none yet; `kube_connect` adds one".to_owned()
                    } else {
                        "none yet, the person has to add one".to_owned()
                    }
                } else {
                    names.join(", ")
                }
            ));
        };
        Ok(Some(At {
            id: s(c, id).to_owned(),
            name: s(c, "name").to_owned(),
            production: c["production"] == true,
        }))
    }

    async fn clusters(&self) -> R<Vec<Value>> {
        Ok(rows(&self.ask("kube.list", json!({})).await?, "connections").to_vec())
    }

    async fn databases(&self) -> R<Vec<Value>> {
        let v = self.ask("db.list", json!({ "roots": self.roots })).await?;
        Ok(rows(&v, "connections").to_vec())
    }

    // --- code ----------------------------------------------------------------

    async fn projects(&self) -> R<String> {
        let mut out = Vec::new();
        for r in &self.roots {
            let (git, build) = tokio::join!(
                self.ask("git.status", json!({ "root": r })),
                self.ask("build.model", json!({ "path": r }))
            );
            let build = build.unwrap_or_default();
            let modules: Vec<&Value> = rows(&build, "modules").iter().map(|m| &m["name"]).collect();
            out.push(json!({
                "project": name_of(r),
                "folder": r,
                "branch": git.ok().map(|g| g["branch"].clone()),
                "build": build["tool"],
                "build_files": build["build_files"],
                "modules": modules,
            }));
        }
        Ok(Self::told(json!(out)))
    }

    async fn search_text(&self) -> R<String> {
        let v = self
            .ask(
                "search.text",
                json!({
                    "pattern": self.text("text"),
                    "literal": !self.yes("regex"),
                    "case_sensitive": self.yes("case"),
                    "whole_word": self.yes("word"),
                    "include": self.given("files").cloned().unwrap_or(json!([])),
                    "max_results": self.limit(200),
                    "max_per_file": 40,
                    "roots": if self.text("project").is_empty() { self.roots.clone() } else { vec![self.root()?] },
                }),
            )
            .await?;
        let mut out = String::new();
        for f in rows(&v, "files") {
            let path = self.joined(f);
            let mut last = None;
            for m in rows(f, "matches") {
                let line = m["line"].as_u64().unwrap_or(0) + 1;
                if last.replace(line) == Some(line) {
                    continue;
                }
                let text: String = s(m, "text").trim().chars().take(300).collect();
                let _ = writeln!(out, "{path}:{line}: {text}");
            }
        }
        if out.is_empty() {
            return Ok("Nothing found.".to_owned());
        }
        if v["truncated"] == true {
            out.push_str("[there is more; narrow it with `files` or a longer text]\n");
        }
        Ok(short(out))
    }

    async fn named(&self, command: &str) -> R<Value> {
        self.ask(
            command,
            json!({ "query": self.text("name"), "limit": self.limit(50), "roots": self.roots }),
        )
        .await
    }

    async fn outline(&self) -> R<String> {
        let (root, path, _) = self.file()?;
        let v = self
            .ask("doc.open", json!({ "root": root, "path": path }))
            .await?;
        let _ = self.ask("doc.close", json!({ "id": v["id"] })).await;
        let mut out = String::new();
        outline(rows(&v, "outline"), 0, &mut out);
        if out.is_empty() {
            "No outline for this kind of file.".clone_into(&mut out);
        }
        Ok(short(out))
    }

    /// The projects a search is for.
    fn search_in(&self) -> R<Vec<PathBuf>> {
        Ok(if self.text("project").is_empty() {
            self.roots.clone()
        } else {
            vec![self.root()?]
        })
    }

    /// Where a name is declared, by the index: `Order` or `Order.save`.
    /// A class and its constructor, or a field and a method, may share it: then
    /// what the question can be about is meant.
    async fn declared(&self, name: &str, in_file: Option<&Path>, want: Want) -> R<(PathBuf, u64)> {
        let parts: Vec<&str> = name
            .split(['.', '#', ':', '$'])
            .map(|p| p.split('(').next().unwrap_or_default().trim())
            .filter(|p| !p.is_empty())
            .collect();
        let Some((last, around)) = parts.split_last() else {
            return Err("say which name".to_owned());
        };
        let roots = self.search_in()?;
        let v = self
            .ask(
                "search.symbols",
                json!({ "query": last, "limit": 200, "roots": roots }),
            )
            .await?;
        let mut found = Vec::new();
        for x in rows(&v, "symbols").iter().filter(|x| s(x, "name") == *last) {
            let fqn: Vec<&str> = s(x, "fqn").split(['.', '#', '$', '(']).collect();
            if !around.iter().all(|a| fqn.contains(a)) {
                continue;
            }
            for l in rows(x, "locations") {
                let path = Path::new(s(l, "root")).join(s(l, "path"));
                if in_file.is_some_and(|f| f != path) {
                    continue;
                }
                found.push((path, l["line"].as_u64().unwrap_or(0), x));
            }
        }
        let runs = |x: &Value| matches!(s(x, "kind"), "method" | "function" | "constructor");
        let holds =
            |x: &Value| matches!(s(x, "kind"), "field" | "property" | "constant" | "variable");
        let is_type = |x: &Value| !runs(x) && !holds(x);
        let keep: &dyn Fn(&Value) -> bool = match want {
            Want::Code if found.iter().any(|f| runs(f.2)) => &runs,
            Want::Type | Want::Any if found.iter().any(|f| is_type(f.2)) => &is_type,
            _ => &|_| true,
        };
        found.retain(|f| keep(f.2));
        match found.as_slice() {
            [] => Err(format!(
                "no class, method or field `{name}` is declared here; `search_text` finds other words"
            )),
            [(path, line, _)] => Ok((path.clone(), *line)),
            many => {
                let mut out = format!(
                    "There are {} of `{name}`; say which with `file` and `line`:\n",
                    many.len()
                );
                for (path, line, x) in many.iter().take(20) {
                    let _ = writeln!(
                        out,
                        "{}:{}: {} {}{}",
                        self.shown(&path.to_string_lossy()),
                        line + 1,
                        s(x, "kind"),
                        s(x, "fqn"),
                        s(x, "detail")
                    );
                }
                and_more(&mut out, many.len().saturating_sub(20));
                Err(out)
            }
        }
    }

    /// The place of a name one asks about: file, line and column, from 0.
    async fn named_at(&self) -> R<(PathBuf, u64, usize)> {
        let name = self.text("name");
        let want = match self.text("what") {
            "callers" | "calls" => Want::Code,
            _ => Want::Any,
        };
        let file = if self.text("file").is_empty() {
            None
        } else {
            Some(self.file()?.2)
        };
        let (path, line) = match (file, self.number("line")) {
            (Some(f), Some(n)) => (f, n.max(1) - 1),
            (f, _) => match self.declared(name, f.as_deref(), want).await {
                Ok(at) => at,
                // Not declared there, but it may stand there.
                Err(e) => (f.ok_or(e)?, 0),
            },
        };
        // `Order.save` stands there as `save`.
        let name = name
            .split('(')
            .next()
            .and_then(|n| n.rsplit(['.', '#', ':', '$']).next())
            .unwrap_or(name);
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let at = usize::try_from(line)
            .ok()
            .and_then(|n| text.lines().nth(n))
            .and_then(|l| column(l, name));
        if let Some(col) = at {
            return Ok((path, line, col));
        }
        let near = text
            .lines()
            .enumerate()
            .filter_map(|(n, l)| Some((n as u64, column(l, name)?)))
            .min_by_key(|(n, _)| n.abs_diff(line));
        match (near, self.number("line")) {
            (Some((n, col)), None) => Ok((path, n, col)),
            (Some((n, _)), Some(_)) => Err(format!(
                "`{name}` is not in line {}; it is in line {}",
                line + 1,
                n + 1
            )),
            (None, _) => Err(format!("`{name}` is not in this file")),
        }
    }

    async fn symbol(&self) -> R<String> {
        let (path, line, col) = match self.named_at().await {
            Ok(at) => at,
            // A type of a library: who names it as the one above can be read.
            Err(e) if self.text("what") == "implementations" && self.text("file").is_empty() => {
                return self.said_below().await?.ok_or(e);
            }
            Err(e) => return Err(e),
        };
        let mut ask = json!({ "path": path, "line": line, "character": col });
        match self.text("what") {
            "about" => {
                let v = self.ask("lsp.hover", ask).await?;
                Ok(match s(&v, "text") {
                    "" => "Nothing is known about it.".to_owned(),
                    t => short(t.to_owned()),
                })
            }
            what @ ("callers" | "calls") => {
                let callers = what == "callers";
                ask["direction"] = json!(if callers { "incoming" } else { "outgoing" });
                let v = self.ask("lsp.call_hierarchy", ask).await?;
                let (list, more) = few(rows(&v, "results").to_vec(), self.limit(100));
                let (mut found, mut outside) = (Found::default(), Vec::new());
                for c in &list {
                    let i = &c["item"];
                    // The package stands in the path.
                    let class = s(i, "detail").rsplit('.').next().unwrap_or_default();
                    let what = if class.is_empty() {
                        s(i, "name").to_owned()
                    } else {
                        format!("{class}.{}", s(i, "name"))
                    };
                    let at = Path::new(s(i, "path"));
                    // What it calls in the libraries is said by name only.
                    if !callers && !self.roots.iter().any(|r| at.starts_with(r)) {
                        outside.push(s(i, "name").to_owned());
                        continue;
                    }
                    // Of a caller the call itself, of what is called its declaration.
                    let line = if callers {
                        &c["ranges"][0]
                    } else {
                        &i["selection"]
                    };
                    let line = line["start"]["line"]
                        .as_u64()
                        .or_else(|| i["selection"]["start"]["line"].as_u64())
                        .unwrap_or(0)
                        + 1;
                    found.add(&self.shown(s(i, "path")), Some(line), &what);
                }
                let mut out = found.text();
                and_more(&mut out, more);
                if !outside.is_empty() {
                    let _ = writeln!(out, "in libraries: {}", outside.join(", "));
                }
                if out.is_empty() {
                    if callers {
                        "Nobody calls it in the code that is known. A framework may: `spring_links` tells endpoints and listeners."
                            .clone_into(&mut out);
                    } else {
                        "It calls nothing.".clone_into(&mut out);
                    }
                }
                Ok(short(out))
            }
            "parents" => {
                ask["direction"] = json!("up");
                let v = self.ask("lsp.relatives", ask).await?;
                let mut out = String::new();
                for i in rows(&v, "items") {
                    let name = [s(i, "package"), s(i, "name")]
                        .into_iter()
                        .filter(|n| !n.is_empty())
                        .collect::<Vec<_>>()
                        .join(".");
                    let line = i["range"]["start"]["line"].as_u64().unwrap_or(0) + 1;
                    let _ = match i["path"].as_str() {
                        Some(p) => writeln!(out, "{}:{line}: {name}", self.shown(p)),
                        None => writeln!(out, "in a library: {name}"),
                    };
                }
                if out.is_empty() {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    let at = usize::try_from(line).ok();
                    let said = at.and_then(|n| text.lines().nth(n)).unwrap_or_default();
                    out = format!(
                        "Nothing above it is known. It is declared as: {}",
                        said.trim()
                    );
                }
                Ok(short(out))
            }
            "uses" => {
                let v = self.ask("lsp.references", ask).await?;
                Ok(short(
                    self.places(&self.without_imports(rows(&v, "locations"))),
                ))
            }
            what => {
                let command = match what {
                    "implementations" => "lsp.implementation",
                    _ => "lsp.definition",
                };
                let v = self.ask(command, ask).await?;
                let found = rows(&v, "locations");
                if found.is_empty() && what == "implementations" {
                    let said = self.said_below().await?;
                    return Ok(said.unwrap_or_else(|| "Nothing found.".to_owned()));
                }
                Ok(short(self.places(found)))
            }
        }
    }

    /// Types that name a type as the one above them, by their text: a server
    /// knows none below a Kotlin class that only a compiler plugin opens.
    async fn said_below(&self) -> R<Option<String>> {
        let name = self.text("name");
        let name = name.rsplit(['.', '#', '$']).next().unwrap_or(name);
        let word = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !word || !name.starts_with(char::is_uppercase) {
            return Ok(None);
        }
        // Others may stand before it, with their own types and arguments.
        let others = r"(?:[\w.]+(?:<[^>]*>)?(?:\([^)]*\))?\s*,\s*)*(?:[\w]+\.)*";
        let head = r"\b(?:class|interface|object|record|enum)\s+\w+(?:<[^>]*>)?\s*(?:\(.*\))?\s*";
        let v = self
            .ask(
                "search.text",
                json!({
                    "pattern": format!(r"{head}(?::|[^:{{]*\b(?:extends|implements))\s*{others}{name}\b"),
                    "case_sensitive": true, "include": ["**/*.java", "**/*.kt"],
                    "max_results": self.limit(100), "roots": self.search_in()?,
                }),
            )
            .await?;
        let mut found = Found::default();
        for f in rows(&v, "files") {
            for m in rows(f, "matches") {
                let line = m["line"].as_u64().unwrap_or(0) + 1;
                found.add(&self.joined(f), Some(line), s(m, "text").trim());
            }
        }
        let out = found.text();
        Ok((!out.is_empty())
            .then(|| short(format!("By their text, not by the language server:\n{out}"))))
    }

    /// Uses without the lines that only import the name: the file with one has
    /// a real use as well. All of them when there is nothing else.
    fn without_imports(&self, list: &[Value]) -> Vec<Value> {
        let mut read: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let real: Vec<Value> = list
            .iter()
            .filter(|l| {
                let Some(path) = l["path"].as_str() else {
                    return true;
                };
                let text = read
                    .entry(path.to_owned())
                    .or_insert_with(|| std::fs::read_to_string(path).unwrap_or_default());
                let line = l["range"]["start"]["line"]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(0);
                !text
                    .lines()
                    .nth(line)
                    .is_some_and(|t| t.trim_start().starts_with("import "))
            })
            .cloned()
            .collect();
        if real.is_empty() { list.to_vec() } else { real }
    }

    async fn spring_links(&self) -> R<String> {
        let (root, rel) = if self.text("file").is_empty() {
            let (path, _) = self.declared(self.text("name"), None, Want::Type).await?;
            let root = self.roots.iter().find(|r| path.starts_with(r));
            let root = root.ok_or("it is not in a project of this session")?;
            let rel = path.strip_prefix(root).unwrap_or(&path);
            (root.clone(), rel.to_string_lossy().replace('\\', "/"))
        } else {
            let (root, rel, _) = self.file()?;
            (root, rel)
        };
        let v = self
            .ask("spring.marks", json!({ "root": root, "path": rel }))
            .await?;
        if v["spring"] != true {
            return Err("this is no Spring application".to_owned());
        }
        let mut out = String::new();
        for m in rows(&v, "marks") {
            let line = m["line"].as_u64().unwrap_or(0) + 1;
            let _ = writeln!(out, "{line}: {}: {}", s(m, "kind"), s(m, "title"));
            let (list, more) = few(rows(m, "places").to_vec(), self.limit(50));
            for p in &list {
                let _ = writeln!(
                    out,
                    "  {}:{}: {} {}",
                    self.joined(p),
                    p["line"].as_u64().unwrap_or(0) + 1,
                    s(p, "label"),
                    s(p, "detail")
                );
            }
            and_more(&mut out, more);
        }
        if out.is_empty() {
            return Ok(format!("Spring has nothing to do with {rel}."));
        }
        Ok(short(format!("{rel}\n{out}")))
    }

    async fn problems(&self) -> R<String> {
        let (_, _, path) = self.file()?;
        // Not a failure: there is just nobody here who could say.
        if let Some(why) = unchecked(&path) {
            return Ok(why);
        }
        let v = self
            .ask(
                "lsp.diagnostics",
                json!({ "path": path, "wait_ms": SERVER_WAIT_MS }),
            )
            .await?;
        let mut out = String::new();
        for d in rows(&v, "diagnostics") {
            let line = d["range"]["start"]["line"].as_u64().unwrap_or(0) + 1;
            let _ = writeln!(
                out,
                "{line}: {}: {}",
                severity(&d["severity"]),
                s(d, "message")
            );
        }
        if v["current"] == false {
            out.push_str("[the language server is not done with the newest text]\n");
        }
        if out.is_empty() {
            "No problems.".clone_into(&mut out);
        }
        Ok(short(out))
    }

    // --- git -----------------------------------------------------------------

    async fn git_diff(&self) -> R<String> {
        let (from, to) = (self.given("from"), self.given("to"));
        let path = if self.text("file").is_empty() {
            None
        } else {
            // One that was deleted is no longer there.
            Some(match self.file() {
                Ok((_, rel, _)) => rel,
                Err(_) => self.text("file").to_owned(),
            })
        };
        let v = self
            .ask(
                "git.diff",
                json!({ "root": self.root()?, "path": path, "staged": self.yes("staged"), "from": from, "to": to }),
            )
            .await?;
        let text = patch(rows(&v, "files"));
        Ok(if text.is_empty() {
            "No changes.".to_owned()
        } else {
            short(text)
        })
    }

    async fn git_log(&self) -> R<String> {
        let path = if self.text("file").is_empty() {
            None
        } else {
            Some(self.file()?.1)
        };
        let v = self
            .ask(
                "git.log",
                json!({
                    "root": self.root()?, "path": path, "limit": self.limit(30),
                    "grep": self.given("text"), "changed": self.given("changed"),
                    "author": self.given("author"), "since": self.given("since"),
                    "rev": self.given("rev"),
                }),
            )
            .await?;
        let mut out = String::new();
        for c in rows(&v, "commits") {
            let sha: String = s(c, "sha").chars().take(10).collect();
            let refs: Vec<&str> = rows(c, "refs").iter().filter_map(Value::as_str).collect();
            let _ = write!(
                out,
                "{sha} {} {}: {}",
                s(c, "date"),
                s(c, "author"),
                s(c, "subject")
            );
            if !refs.is_empty() {
                let _ = write!(out, " ({})", refs.join(", "));
            }
            out.push('\n');
        }
        if out.is_empty() {
            "No commits.".clone_into(&mut out);
        }
        Ok(short(out))
    }

    async fn git_show(&self) -> R<String> {
        let v = self
            .ask(
                "git.show",
                json!({ "root": self.root()?, "rev": self.text("commit") }),
            )
            .await?;
        let c = &v["commit"];
        Ok(short(format!(
            "{} {} {}\n{}\n\n{}",
            s(c, "sha"),
            s(c, "date"),
            s(c, "author"),
            s(&v, "message"),
            patch(rows(&v, "files"))
        )))
    }

    async fn git_blame(&self) -> R<String> {
        let (root, rel, path) = self.file()?;
        let v = self
            .ask("git.blame", json!({ "root": root, "path": rel }))
            .await?;
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let (from, to) = (
            self.number("from").unwrap_or(1),
            self.number("to").unwrap_or(u64::MAX),
        );
        let mut out = String::new();
        let mut last = "";
        for l in rows(&v, "lines") {
            let n = l["line"].as_u64().unwrap_or(0);
            if n < from || n > to {
                continue;
            }
            let sha = s(l, "sha");
            let c = &v["commits"][sha];
            if sha != last {
                last = sha;
                let day = c["time"].as_i64().unwrap_or(0) / 86_400;
                let head: String = sha.chars().take(10).collect();
                let _ = writeln!(
                    out,
                    "# {head} {} {}: {}",
                    date(day),
                    s(c, "author"),
                    s(c, "summary")
                );
            }
            let at = usize::try_from(n.saturating_sub(1)).unwrap_or(usize::MAX);
            let _ = writeln!(out, "{n}: {}", lines.get(at).unwrap_or(&""));
        }
        Ok(short(out))
    }

    /// What a command answers that wants the person themself.
    fn refused(v: &Value) -> R<()> {
        if let Some(b) = v["protected"].as_str() {
            return Err(format!(
                "the branch `{b}` is protected: make another branch, or the person does it"
            ));
        }
        if v["confirm_required"] == true || v["blocked"].is_string() {
            return Err(format!("not done: {}", tidy(v.clone())));
        }
        Ok(())
    }

    async fn git_commit(&self) -> R<String> {
        let root = self.root()?;
        if let Some(files) = self.given("files") {
            let v = self
                .ask("git.stage", json!({ "root": root, "paths": files }))
                .await?;
            Self::refused(&v)?;
        }
        let v = self
            .ask(
                "git.commit",
                json!({ "root": root, "message": self.text("message") }),
            )
            .await?;
        Self::refused(&v)?;
        Ok(Self::told(v))
    }

    async fn pulls(&self) -> R<String> {
        let root = self.root()?;
        let Some(number) = self.number("number") else {
            let v = self.ask("pulls.list", json!({ "roots": [root] })).await?;
            return Ok(Self::told(v["repos"].clone()));
        };
        if self.yes("changes") {
            return self.pull_changes(number).await;
        }
        let one = json!({ "root": root, "number": number });
        let (page, threads) = tokio::join!(
            self.ask("pulls.get", one.clone()),
            self.ask("pulls.threads", one)
        );
        let page = page?;
        if page["pull"].is_null() {
            return Err(s(&page["problem"], "message").to_owned());
        }
        Ok(Self::told(json!({
            "pull": page["pull"],
            "problem": page["problem"],
            "threads": threads.as_ref().ok().map(|t| t["threads"].clone()),
            "waiting_to_be_sent": threads.ok().map(|t| t["drafts"].clone()),
        })))
    }

    // --- run and debug -------------------------------------------------------

    /// Run settings of the projects of this session.
    async fn profiles(&self) -> R<Vec<Value>> {
        let v = self.ask("run.profile.list", json!({})).await?;
        let mine = |p: &&Value| {
            let root = Path::new(s(p, "root"));
            self.roots
                .iter()
                .any(|r| root.starts_with(r) || r.starts_with(root) && root.is_absolute())
        };
        Ok(rows(&v, "profiles").iter().filter(mine).cloned().collect())
    }

    async fn running(&self) -> R<Vec<Value>> {
        let (mine, all) = tokio::join!(self.profiles(), self.ask("run.list", json!({})));
        let mine = mine?;
        let all = all?;
        Ok(rows(&all, "runs")
            .iter()
            .filter(|r| mine.iter().any(|p| p["run"] == r["run"]))
            .cloned()
            .collect())
    }

    pub(crate) async fn profile(&self, name: &str) -> R<Value> {
        let all = self.profiles().await?;
        if let Some(p) = all.iter().find(|p| p["run"] == name || p["name"] == name) {
            return Ok(p.clone());
        }
        let names: Vec<&str> = all.iter().map(|p| s(p, "name")).collect();
        if names.is_empty() {
            return Err("the projects of this session have no run settings yet; the person adds one in the IDE".to_owned());
        }
        Err(format!(
            "there is no run setting `{name}` in the projects of this session; there is: {}",
            names.join(", ")
        ))
    }

    async fn runs(&self) -> R<String> {
        let (profiles, live, outside) =
            tokio::join!(self.profiles(), self.running(), self.outside());
        let live = live?;
        let mut list: Vec<Value> = profiles?
            .iter()
            .map(|p| {
                let run = live.iter().find(|r| r["run"] == p["run"]);
                let run = run.cloned().unwrap_or_default();
                if let Some(o) = outside.iter().find(|o| o["run"] == p["run"]) {
                    return json!({
                        "name": p["name"], "project": self.shown(s(p, "root")), "main": p["main"],
                        "status": "running", "started": OUTSIDE, "open_ports": o["ports"],
                    });
                }
                json!({
                    "name": p["name"], "project": self.shown(s(p, "root")), "kind": p["kind"],
                    "main": p["main"], "module": p["module"], "status": p["status"],
                    "ports": run["ports"], "debug_port": run["debug_port"],
                    "uptime_ms": run["uptime_ms"], "ready_ms": run["ready_ms"],
                    "exit": run["exit"], "memory_mb": run["rss_mb"],
                })
            })
            .collect();
        list.extend(outside.iter().filter(|o| o["run"].is_null()).map(|o| {
            json!({
                "main": o["name"], "project": self.shown(s(o, "root")), "module": o["module"],
                "status": "running", "started": OUTSIDE, "open_ports": o["ports"],
            })
        }));
        Ok(if list.is_empty() {
            "No run settings in these projects yet.".to_owned()
        } else {
            Self::told(json!(list))
        })
    }

    async fn run_start(&self) -> R<String> {
        let p = self.profile(self.text("name")).await?;
        if let Some(o) = self.outside().await.iter().find(|o| o["run"] == p["run"]) {
            return Err(format!(
                "it runs already, {OUTSIDE}, on ports {}. Stop it with run_stop first if it is to run from the IDE.",
                o["ports"]
            ));
        }
        let v = self
            .ask(
                "run.start",
                json!({ "name": p["name"], "ws": p["ws"], "debug": self.yes("debug"), "wait": true }),
            )
            .await?;
        let (live, came) = (self.lives(&p).await?, v["already_running"] == true);
        let mut out = json!({
            "name": p["name"], "status": live["status"], "ports": live["ports"],
            "ready_ms": live["ready_ms"], "already_running": came, "exit": live["exit"],
        });
        if !matches!(s(&live, "status"), "running" | "starting") {
            let logs = self.last_lines(&p).await?;
            return Err(short(format!("it ended: {}\n{logs}", tidy(out))));
        }
        if self.yes("debug") {
            out["debugger"] = match self.attach(&p, &live).await {
                Ok(session) => json!(session),
                Err(e) => json!(format!("not attached: {e}")),
            };
        }
        Ok(Self::told(out))
    }

    /// A run once it has its port, or has ended; some never have one.
    async fn lives(&self, p: &Value) -> R<Value> {
        let began = Instant::now();
        loop {
            let v = self.ask("run.list", json!({})).await?;
            let run = rows(&v, "runs").iter().find(|r| r["run"] == p["run"]);
            let run = run.cloned().unwrap_or_default();
            let open = run["ports"].as_object().is_some_and(|m| !m.is_empty());
            let alive = matches!(s(&run, "status"), "running" | "starting");
            // Whether it is to have one, only frameworks of the web tell.
            let web = s(p, "kind") == "spring_boot";
            let most = if web {
                PORT_WAIT
            } else {
                Duration::from_secs(3)
            };
            if open || !alive || began.elapsed() > most {
                return Ok(run);
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }

    async fn last_lines(&self, p: &Value) -> R<String> {
        let v = self
            .ask(
                "run.logs",
                json!({ "run": p["run"], "name": p["name"], "ws": p["ws"], "limit": LAST_LINES * 10 }),
            )
            .await?;
        // A long trace says why at its causes, not at its end.
        let lines: Vec<&str> = rows(&v, "lines").iter().map(|l| s(l, "text")).collect();
        let tail = lines.len().saturating_sub(LAST_LINES);
        let telling = |l: &str| {
            ["Caused by", "ERROR", "Exception", "Description:", "Action:"]
                .iter()
                .any(|w| l.contains(w))
                && !l.trim_start().starts_with("at ")
        };
        let kept: Vec<&str> = lines
            .iter()
            .enumerate()
            .filter(|(i, l)| *i >= tail || telling(l))
            .map(|(_, l)| *l)
            .collect();
        Ok(self.clean(kept.join("\n")))
    }

    /// Attaches the debugger to a run, unless one is attached.
    async fn attach(&self, p: &Value, live: &Value) -> R<String> {
        let port = &live["debug_port"];
        if !port.is_number() {
            return Err("it runs without the debugger; stop it first".to_owned());
        }
        let all = self.sessions().await?;
        let there = all
            .iter()
            .find(|d| &d["port"] == port && d["state"] == "attached");
        if let Some(d) = there {
            return Ok(s(d, "session").to_owned());
        }
        let v = self
            .ask("debug.attach", json!({ "root": p["root"], "port": port }))
            .await?;
        Ok(s(&v, "session").to_owned())
    }

    /// The lent terminals that are still there.
    pub(crate) async fn lent(&self) -> R<Vec<Value>> {
        let v = self.ask("terminal.list", json!({})).await?;
        let lent = |t: &&Value| {
            t["id"]
                .as_u64()
                .is_some_and(|n| self.terminals.contains(&n))
        };
        Ok(rows(&v, "terminals").iter().filter(lent).cloned().collect())
    }

    fn chat(&self) -> &str {
        self.who.corr.as_deref().unwrap_or_default()
    }

    /// What an agent may read of a log.
    pub(crate) fn clean(&self, text: String) -> String {
        logs::clean(self.ctx, text)
    }

    fn attached(&self, which: &Which) -> bool {
        self.logs.of(self.chat()).iter().any(|o| o.which == *which)
    }

    fn run_of(&self, p: &Value) -> Log {
        let which = Which::Run(s(p, "run").to_owned());
        Log {
            attached: self.attached(&which),
            which,
            name: s(p, "name").to_owned(),
            app: true,
        }
    }

    /// The run whose log is wanted: by name, or the one that is attached.
    pub(crate) async fn run_meant(&self) -> R<Log> {
        let name = self.text("name");
        let there = self.logs.of(self.chat());
        let runs: Vec<_> = there
            .iter()
            .filter(|o| matches!(o.which, Which::Run(_)))
            .filter(|o| name.is_empty() || o.name == name)
            .collect();
        match runs.as_slice() {
            [one] => Ok(Log {
                which: one.which.clone(),
                name: one.name.clone(),
                app: true,
                attached: true,
            }),
            [] if name.is_empty() => Err(
                "no run is attached to this session: say its name from `runs`, or find it with `log_attach`"
                    .to_owned(),
            ),
            [] => Ok(self.run_of(&self.profile(name).await?)),
            _ => Err(format!(
                "several are attached, say which: {}",
                runs.iter()
                    .map(|o| o.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// All that writes a log here: runs of these projects, and terminals.
    async fn writers(&self) -> R<Vec<Writes>> {
        let (profiles, live, outside, terms) = tokio::join!(
            self.profiles(),
            self.running(),
            self.outside(),
            self.ask("terminal.list", json!({}))
        );
        let live = live.unwrap_or_default();
        let mut out: Vec<Writes> = profiles
            .unwrap_or_default()
            .iter()
            .map(|p| {
                let run = live.iter().find(|r| r["run"] == p["run"]);
                let run = run.cloned().unwrap_or_default();
                let words = ["name", "main", "module"].map(|k| s(p, k).to_owned());
                let mut words: Vec<String> = words.into_iter().filter(|w| !w.is_empty()).collect();
                words.push(run["command"].as_str().unwrap_or_default().to_owned());
                Writes {
                    log: self.run_of(p),
                    lives: matches!(s(&run, "status"), "running" | "starting"),
                    ports: numbers(&run["ports"]),
                    words,
                }
            })
            .collect();
        for t in rows(&terms.unwrap_or_default(), "terminals") {
            let Some(id) = t["id"].as_u64().filter(|_| t["running"] == true) else {
                continue;
            };
            let of = |o: &&Value| {
                let above = o["above"].as_array();
                above.is_some_and(|a| a.contains(&t["pid"]))
            };
            let app = outside.iter().find(of);
            let mut words = vec![s(t, "title").to_owned(), format!("terminal {id}")];
            for k in ["name", "module"] {
                words.extend(app.and_then(|a| a[k].as_str()).map(str::to_owned));
            }
            let end = t["end"].as_u64().unwrap_or(0);
            if t["busy"] == true {
                // The command it was started with stands above its output.
                let p = json!({ "id": id, "from": end.saturating_sub(64 * 1024) });
                let said = self.ask("terminal.said", p).await.unwrap_or_default();
                words.push(s(&said, "text").to_owned());
            }
            let which = Which::Terminal(id);
            let name = app.map_or_else(
                || format!("the terminal \"{}\"", s(t, "title")),
                |a| {
                    let name = s(a, "name");
                    let jar = Path::new(name).extension().is_some_and(|e| e == "jar");
                    let short = if jar {
                        name
                    } else {
                        name.rsplit('.').next().unwrap_or(name)
                    };
                    format!("{short}, {}", s(t, "title"))
                },
            );
            out.push(Writes {
                log: Log {
                    attached: self.attached(&which),
                    which,
                    name,
                    app: app.is_some(),
                },
                lives: t["busy"] == true || app.is_some(),
                ports: app.map(|a| numbers(&a["ports"])).unwrap_or_default(),
                words,
            });
        }
        Ok(out)
    }

    /// The log that an agent looks for.
    pub(crate) async fn log_meant(&self) -> R<Log> {
        let what = self.text("what");
        let all = self.writers().await?;
        // One that runs comes before one that does not, an application before
        // a terminal, a name before a part of it.
        let rank = |w: &Writes| (w.lives, w.log.app, w.fits(what));
        let fits = all
            .iter()
            .filter(|w| w.fits(what) > 0 && (w.lives || !what.is_empty()));
        let best = fits.clone().map(rank).max();
        let best: Vec<&Writes> = fits.filter(|w| Some(rank(w)) == best).collect();
        let names = |l: &[&Writes]| l.iter().map(|w| w.told()).collect::<Vec<_>>().join("; ");
        match best.as_slice() {
            [one] => Ok(one.log.clone()),
            [] => {
                // A port that only the application itself tells of.
                if what.len() > 1 && what.parse::<u16>().is_ok() {
                    let mut tells = Vec::new();
                    for w in all.iter().filter(|w| w.lives) {
                        if self.says_port(&w.log.which, what).await {
                            tells.push(w);
                        }
                    }
                    if let [one] = tells.as_slice() {
                        return Ok(one.log.clone());
                    }
                }
                let far = self.outside().await;
                let far = far.iter().find(|o| {
                    let words = ["name", "module"].map(|k| s(o, k).to_lowercase());
                    let port = what
                        .parse()
                        .is_ok_and(|n| numbers(&o["ports"]).contains(&n));
                    port || words.iter().any(|w| w.contains(&what.to_lowercase()))
                });
                if let Some(o) = far {
                    return Err(format!(
                        "{} runs outside of the IDE, so its output cannot be read here. Started in a terminal of the IDE or with `run_start`, it can.",
                        s(o, "name")
                    ));
                }
                let there: Vec<&Writes> = all.iter().filter(|w| w.lives || w.log.app).collect();
                Err(if there.is_empty() {
                    "nothing runs from the IDE in these projects".to_owned()
                } else {
                    format!(
                        "nothing like that runs from the IDE. There is: {}",
                        names(&there)
                    )
                })
            }
            more => Err(format!("several fit, say which: {}", names(more))),
        }
    }

    /// Whether the newest start of an application named this port in its output.
    async fn says_port(&self, which: &Which, port: &str) -> bool {
        let Which::Run(run) = which else { return false };
        let q = json!({ "run": run, "query": port });
        let Ok(v) = self.ask("run.logs", q).await else {
            return false;
        };
        let began = v["began"].as_u64().unwrap_or(0);
        v["lines"].as_array().is_some_and(|l| {
            l.iter().any(|l| {
                l["n"].as_u64() > Some(began)
                    && s(l, "text")
                        .split(|c: char| !c.is_ascii_digit())
                        .any(|w| w == port)
            })
        })
    }

    async fn log_attach(&self) -> R<String> {
        // It was found and attached before this; which one is the newest.
        let of = self.logs.of(self.chat());
        let meant = self.log_meant().await?;
        let one = of.iter().find(|o| o.which == meant.which);
        let one = one.ok_or("it is gone meanwhile")?;
        let how = match one.which {
            Which::Run(_) => json!({ "tool": "run_logs", "name": one.name }),
            Which::Terminal(n) => json!({ "tool": "terminal_read", "terminal": n }),
        };
        Ok(Self::told(
            json!({ "attached": one.name, "read_it_with": how }),
        ))
    }

    async fn terminals(&self) -> R<String> {
        let list: Vec<Value> = self
            .lent()
            .await?
            .iter()
            .map(|t| {
                json!({
                    "terminal": t["id"], "title": t["title"], "folder": self.shown(s(t, "cwd")),
                    "runs_something": t["busy"], "ended": !t["running"].as_bool().unwrap_or(true),
                })
            })
            .collect();
        Ok(if list.is_empty() {
            NONE_LENT.to_owned()
        } else {
            Self::told(json!(list))
        })
    }

    /// The terminal that is meant: only ever a lent one.
    pub(crate) async fn terminal(&self) -> R<u64> {
        let ids: Vec<u64> = self
            .lent()
            .await?
            .iter()
            .filter_map(|t| t["id"].as_u64())
            .collect();
        match (
            self.args.get("terminal").and_then(Value::as_u64),
            ids.as_slice(),
        ) {
            (_, []) => Err(NONE_LENT.to_owned()),
            (Some(n), _) if ids.contains(&n) => Ok(n),
            (Some(n), _) => Err(format!("terminal {n} is not attached to this session")),
            (None, [one]) => Ok(*one),
            (None, _) => {
                Err("several terminals are attached: say which, see `terminals`".to_owned())
            }
        }
    }

    async fn terminal_said(&self, id: u64, from: u64, usual: u64) -> R<(String, bool)> {
        let wait = self.args.get("wait_seconds").and_then(Value::as_u64);
        let wait = wait.unwrap_or(usual).min(120) * 1000;
        let v = self
            .ask(
                "terminal.said",
                json!({ "id": id, "from": from, "wait_ms": wait }),
            )
            .await?;
        let mut out = self.picked(s(&v, "text").trim_end());
        if v["ended"] == true {
            out.push_str("\n[the terminal has ended]");
        } else if v["busy"] == true {
            out.push_str("\n[still running]");
        }
        let to = v["next"].as_u64().unwrap_or(from);
        self.logs.seen(self.chat(), &Which::Terminal(id), to);
        Ok((tail(self.clean(out)), v["dropped"] == true))
    }

    /// The part of an output that is asked for.
    fn picked(&self, text: &str) -> String {
        let word = self.text("text").to_lowercase();
        let mut lines: Vec<&str> = if self.yes("errors") {
            with_traces(text)
        } else {
            text.lines().collect()
        };
        lines.retain(|l| word.is_empty() || l.to_lowercase().contains(&word));
        if lines.is_empty() && !text.is_empty() {
            return "No such lines.".to_owned();
        }
        let from = lines.len().saturating_sub(self.limit(300));
        lines.get(from..).unwrap_or_default().join("\n")
    }

    async fn terminal_read(&self) -> R<String> {
        let id = self.terminal().await?;
        let read = self.read_to(&Which::Terminal(id));
        let (out, dropped) = self.terminal_said(id, read, 0).await?;
        Ok(match (read, out.trim_start()) {
            (0, _) => out,
            (_, "" | "[still running]" | "[the terminal has ended]") => {
                format!("Nothing new.{}", if out.is_empty() { "" } else { &out })
            }
            _ if dropped => format!("[so much came that its beginning is gone]\n{out}"),
            _ => out,
        })
    }

    /// Where the agent stopped reading, when only what is new is wanted.
    fn read_to(&self, which: &Which) -> u64 {
        if !self.yes("new") {
            return 0;
        }
        let of = self.logs.of(self.chat());
        of.iter().find(|o| o.which == *which).map_or(0, |o| o.read)
    }

    async fn terminal_run(&self) -> R<String> {
        let id = self.terminal().await?;
        let v = json!({ "id": id, "text": self.text("command") });
        let v = self.ask("terminal.run", v).await?;
        let (said, _) = self
            .terminal_said(id, v["from"].as_u64().unwrap_or(0), 30)
            .await?;
        // The window finds the terminal by this line.
        Ok(format!("[terminal {id}]\n{said}"))
    }

    pub(crate) fn first_root(&self) -> Option<&PathBuf> {
        self.roots.first()
    }

    /// Applications of these projects that were started in a terminal or by another program.
    async fn outside(&self) -> Vec<Value> {
        let v = self
            .ask("run.outside", json!({ "roots": self.roots }))
            .await;
        let mine = |o: &&Value| {
            let root = Path::new(s(o, "root"));
            self.roots.iter().any(|r| root.starts_with(r))
        };
        let v = v.unwrap_or_default();
        rows(&v, "outside").iter().filter(mine).cloned().collect()
    }

    /// A terminal of the session's own, in its folder.
    pub(crate) async fn terminal_open(&self) -> R<u64> {
        let root = self.roots.first().ok_or("there is no folder to work in")?;
        let name = root.file_name().map(|n| n.to_string_lossy().into_owned());
        let title = format!("{} (agent)", name.unwrap_or_else(|| "Terminal".to_owned()));
        let v = self
            .ask("terminal.open", json!({ "cwd": root, "title": title }))
            .await?;
        let id = v["id"].as_u64().ok_or("no terminal was opened")?;
        // Its own start is over before anything is typed.
        self.ask("terminal.said", json!({ "id": id, "wait_ms": 8000 }))
            .await?;
        Ok(id)
    }

    async fn run_logs(&self) -> R<String> {
        let log = self.run_meant().await?;
        let Which::Run(key) = &log.which else {
            return Err("this is a terminal: `terminal_read` reads it".to_owned());
        };
        let read = self.read_to(&log.which);
        let v = self
            .ask(
                "run.logs",
                json!({
                    "run": key, "after": read, "level": self.given("level"),
                    "query": self.given("text"), "limit": self.limit(200),
                }),
            )
            .await?;
        let lines = rows(&v, "lines");
        let mut out = String::new();
        let all = self.given("level").is_none() && self.text("text").is_empty();
        let first = lines.first().and_then(|l| l["n"].as_u64()).unwrap_or(0);
        if read > 0 && all && first > read + 1 {
            let _ = writeln!(
                out,
                "[{} lines before these are not shown]",
                first - read - 1
            );
        }
        let began = v["began"].as_u64().unwrap_or(0);
        let mut again = self.yes("new") && began > 0;
        for l in lines {
            let now = l["n"].as_u64().is_none_or(|n| n > began);
            if again && read == 0 && !now {
                // Of a start before this one, which nobody asked for.
                continue;
            }
            if again && now {
                again = false;
                if read > 0 && read <= began {
                    let _ = writeln!(out, "[it was started again]");
                }
            }
            let _ = writeln!(out, "{}", s(l, "text"));
        }
        if out.is_empty() {
            let new = if read > 0 { "Nothing new" } else { "No lines" };
            out = format!("{new}. It is {}.", s(&v, "status"));
        }
        self.logs
            .seen(self.chat(), &log.which, v["last"].as_u64().unwrap_or(read));
        Ok(tail(self.clean(out)))
    }

    async fn actuator(&self) -> R<String> {
        let p = self.profile(self.text("name")).await?;
        let v = self
            .ask(
                "run.actuator",
                json!({ "run": p["run"], "part": self.text("part") }),
            )
            .await?;
        if v["has"] == false {
            return Err("it has no actuator (spring-boot-starter-actuator)".to_owned());
        }
        if v["status"] == 404 {
            return Err("its actuator does not show this part; management.endpoints.web.exposure.include names those shown".to_owned());
        }
        let text = self.text("text");
        if text.is_empty() {
            return Ok(Self::told(v));
        }
        let mut out = Vec::new();
        sift(&v, text, &mut out);
        Ok(Self::told(json!(out)))
    }

    async fn sessions(&self) -> R<Vec<Value>> {
        let v = self.ask("debug.sessions", json!({})).await?;
        let mine = |d: &&Value| {
            let root = Path::new(s(d, "root"));
            self.roots
                .iter()
                .any(|r| root.starts_with(r) || r.starts_with(root))
        };
        Ok(rows(&v, "sessions").iter().filter(mine).cloned().collect())
    }

    async fn session(&self) -> R<Value> {
        let all = self.sessions().await?;
        let want = self.text("session");
        let fits: Vec<&Value> = all
            .iter()
            .filter(|d| {
                if want.is_empty() {
                    d["state"] == "attached"
                } else {
                    d["session"] == want
                }
            })
            .collect();
        match fits.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err("nothing is debugged; start an application with run_start and `debug`, or let the person do it".to_owned()),
            many => {
                let ids: Vec<&str> = many.iter().map(|d| s(d, "session")).collect();
                Err(format!("which session? There is: {}", ids.join(", ")))
            }
        }
    }

    async fn stopped(&self, d: &Value) -> R<String> {
        let id = &d["session"];
        let Ok(stack) = self
            .ask("debug.stack", json!({ "session": id, "levels": 40 }))
            .await
        else {
            return Ok(format!("{}: runs, no thread is stopped.", s(d, "session")));
        };
        let mut out = format!(
            "{}: thread {} is stopped.\n",
            s(d, "session"),
            stack["thread"]
        );
        let frames = rows(&stack, "frames");
        // Libraries between the lines of the project say little: their number does.
        let mut skipped = 0_usize;
        for (n, f) in frames.iter().enumerate() {
            let path = f["path"].as_str().or_else(|| f["source"].as_str());
            let path = path.unwrap_or_default();
            let ours = self.roots.iter().any(|r| Path::new(path).starts_with(r));
            if n > 0 && !ours {
                skipped += 1;
                continue;
            }
            if skipped > 0 {
                let _ = writeln!(out, "   ({skipped} of libraries)");
                skipped = 0;
            }
            let at = if ours {
                format!("{}:{}", self.shown(path), f["line"])
            } else {
                "in a library".to_owned()
            };
            let _ = writeln!(out, "#{n} {} {at}", s(f, "name"));
        }
        if skipped > 0 {
            let _ = writeln!(out, "   ({skipped} of libraries)");
        }
        let want = usize::try_from(self.number("frame").unwrap_or(0)).unwrap_or(0);
        let Some(frame) = frames.get(want) else {
            return Ok(out);
        };
        let scopes = self
            .ask(
                "debug.scopes",
                json!({ "session": id, "frame": frame["id"] }),
            )
            .await?;
        for sc in rows(&scopes, "scopes") {
            if sc["expensive"] == true {
                continue;
            }
            let v = self
                .ask(
                    "debug.variables",
                    json!({ "session": id, "reference": sc["reference"], "count": 100 }),
                )
                .await?;
            let _ = writeln!(out, "{} of #{want}:", s(sc, "name"));
            for x in rows(&v, "variables") {
                let value: String = s(x, "value").chars().take(500).collect();
                let _ = writeln!(out, "  {}: {} = {value}", s(x, "name"), s(x, "type"));
            }
        }
        Ok(short(out))
    }

    async fn debug_state(&self) -> R<String> {
        let all = self.sessions().await?;
        if all.len() > 1 && self.text("session").is_empty() {
            return Ok(Self::told(json!(all)));
        }
        let d = self.session().await?;
        self.stopped(&d).await
    }

    async fn debug_break(&self) -> R<String> {
        let d = self.session().await?;
        let (_, _, path) = self.file()?;
        let gone = self.yes("remove");
        let v = self
            .ask(
                "debug.breakpoints",
                json!({
                    "session": d["session"], "path": path,
                    "beside": if gone { "removed" } else { "added" },
                    "breakpoints": [{
                        "line": self.number("line"), "condition": self.given("condition"),
                        "log_message": self.given("log"),
                    }],
                }),
            )
            .await?;
        if gone {
            return Ok("The breakpoint is gone.".to_owned());
        }
        Ok(Self::told(
            rows(&v, "breakpoints").first().cloned().unwrap_or_default(),
        ))
    }

    async fn debug_step(&self) -> R<String> {
        let d = self.session().await?;
        let how = self.text("how");
        let command = match how {
            "over" => "debug.next",
            "into" => "debug.step_in",
            "out" => "debug.step_out",
            "pause" => "debug.pause",
            _ => "debug.continue",
        };
        let v = self
            .ask(command, json!({ "session": d["session"] }))
            .await?;
        let e = self
            .ask(
                "debug.events",
                json!({
                    "session": d["session"], "after": v["after"], "wait_ms": STEP_WAIT_MS,
                    "types": ["stopped", "terminated", "exited"],
                }),
            )
            .await?;
        if e["ended"] == true
            || rows(&e, "events")
                .iter()
                .any(|x| x["event"] == "terminated")
        {
            return Ok("The program has ended.".to_owned());
        }
        if rows(&e, "events").is_empty() {
            return Ok("It runs and has not stopped again yet; ask debug_state later.".to_owned());
        }
        self.stopped(&d).await
    }

    async fn debug_evaluate(&self) -> R<String> {
        let d = self.session().await?;
        let v = self
            .ask(
                "debug.evaluate",
                json!({ "session": d["session"], "expression": self.text("expression") }),
            )
            .await?;
        let what = match s(&v, "type") {
            "" => String::new(),
            t => format!("{t} = "),
        };
        let mut out = format!("{what}{}\n", s(&v, "result"));
        if v["reference"].as_i64().unwrap_or(0) > 0 {
            let inner = self
                .ask(
                    "debug.variables",
                    json!({ "session": d["session"], "reference": v["reference"], "count": 100 }),
                )
                .await
                .unwrap_or_default();
            for x in rows(&inner, "variables") {
                let _ = writeln!(out, "  {}: {}", s(x, "name"), s(x, "value"));
            }
        }
        Ok(short(out))
    }

    // --- tests and build -----------------------------------------------------

    async fn tests(&self) -> R<String> {
        let (root, file) = if self.text("file").is_empty() {
            (self.root()?, None)
        } else {
            let (root, _, path) = self.file()?;
            (root, Some(path))
        };
        let v = self
            .ask("test.discover", json!({ "path": root, "file": file }))
            .await?;
        let text = self.text("text");
        let mut out = String::new();
        for m in rows(&v, "modules") {
            for c in rows(m, "classes").iter().filter(|c| has(c, text)) {
                let names: Vec<&str> = rows(c, "methods").iter().map(|t| s(t, "name")).collect();
                let _ = writeln!(
                    out,
                    "{} ({}, {}): {}",
                    s(c, "id"),
                    s(m, "module"),
                    s(c, "file"),
                    names.join(", ")
                );
            }
        }
        if out.is_empty() {
            "No tests found.".clone_into(&mut out);
        }
        Ok(short(out))
    }

    async fn test_run(&self) -> R<String> {
        let module = self.given("module");
        let tests: Vec<Value> = self
            .given("tests")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|t| {
                let (class, method) = t.split_once('#').map_or((t, None), |(c, m)| (c, Some(m)));
                json!({ "module": module, "class": class, "method": method })
            })
            .collect();
        let tests = if tests.is_empty() && module.is_some() {
            vec![json!({ "module": module })]
        } else {
            tests
        };
        let started = self
            .ask("test.run", json!({ "path": self.root()?, "tests": tests }))
            .await?;
        let id = &started["id"];
        let began = Instant::now();
        let v = loop {
            let v = self
                .ask("test.status", json!({ "id": id, "wait_ms": 20_000 }))
                .await?;
            if v["state"] != "running" {
                break v;
            }
            if began.elapsed() > TESTS_AT_MOST {
                let _ = self.ask("test.stop", json!({ "id": id })).await;
                return Err("the tests took longer than an hour and were stopped".to_owned());
            }
        };
        let bad: Vec<Value> = rows(&v, "results")
            .iter()
            .filter(|r| matches!(s(r, "outcome"), "failed" | "error" | "errored"))
            .map(|r| {
                json!({
                    "test": format!("{}#{}", s(r, "class"), s(r, "name")),
                    "message": r["message"], "exception": r["exception"], "trace": r["trace"],
                })
            })
            .collect();
        let total = v["counts"]["total"].as_u64().unwrap_or(0);
        let mut out = tidy(json!({
            "state": v["state"], "counts": v["counts"], "exit_code": v["exit_code"], "failed": bad,
        }));
        // No test and no success: the build itself said why.
        if total == 0 || (bad.is_empty() && v["exit_code"].as_i64().unwrap_or(0) != 0) {
            let lines = rows(&v, "output");
            let from = lines.len().saturating_sub(60);
            let text: Vec<&str> = lines[from..].iter().filter_map(Value::as_str).collect();
            out["output"] = json!(text.join("\n"));
        }
        Ok(short(out.to_string()))
    }

    async fn build(&self) -> R<String> {
        let v = self
            .ask("build.model", json!({ "path": self.root()? }))
            .await?;
        let (module, text) = (self.text("module"), self.text("text"));
        let modules: Vec<Value> = rows(&v, "modules")
            .iter()
            .filter(|m| module.is_empty() || s(m, "name") == module)
            .map(|m| {
                let deps: Vec<String> = rows(m, "dependencies")
                    .iter()
                    .filter(|d| has(d, text))
                    .map(|d| {
                        let mut t = format!("{}:{}", s(d, "group"), s(d, "artifact"));
                        for k in ["version", "scope"] {
                            if !s(d, k).is_empty() {
                                let _ = write!(t, ":{}", s(d, k));
                            }
                        }
                        t
                    })
                    .collect();
                let sources: Vec<&str> = rows(m, "sources").iter().map(|x| s(x, "path")).collect();
                json!({
                    "name": m["name"], "dir": m["dir"], "coords": m["coords"], "depends_on": m["depends_on"],
                    "dependencies": deps, "sources": sources,
                })
            })
            .collect();
        Ok(Self::told(
            json!({ "tool": v["tool"], "build_files": v["build_files"], "modules": modules }),
        ))
    }

    // --- spring --------------------------------------------------------------

    async fn spring(&self) -> R<String> {
        let v = self
            .ask("spring.model", json!({ "root": self.root()? }))
            .await?;
        let (part, text) = (self.text("part"), self.text("text"));
        let mut out = String::new();
        for p in rows(&v, "projects") {
            if part.is_empty() || part == "summary" {
                let mut kinds: std::collections::BTreeMap<&str, usize> =
                    std::collections::BTreeMap::new();
                for b in rows(p, "beans") {
                    *kinds.entry(s(b, "kind")).or_default() += 1;
                }
                let _ = writeln!(
                    out,
                    "{}",
                    tidy(json!({
                        "boot": p["boot"], "dir": p["dir"], "modules": p["modules"],
                        "profiles": p["profiles"], "beans": kinds,
                        "endpoints": rows(p, "endpoints").len(), "configs": p["configs"],
                    }))
                );
                continue;
            }
            let all = rows(p, part).iter().filter(|x| has(x, text)).cloned();
            let (list, more) = few(all.collect(), self.limit(200));
            for x in &list {
                let at = &x["place"];
                let at = if at.is_object() {
                    format!(
                        "{}:{}",
                        self.joined(at),
                        at["line"].as_u64().unwrap_or(0) + 1
                    )
                } else {
                    String::new()
                };
                let line = match part {
                    "beans" => format!("{} {} {} {at}", s(x, "kind"), s(x, "name"), s(x, "type")),
                    "endpoints" => format!(
                        "{} {} {} {} {at}",
                        s(x, "kind"),
                        s(x, "method"),
                        s(x, "path"),
                        s(x, "handler")
                    ),
                    _ => tidy(x.clone()).to_string(),
                };
                let profiles: Vec<&str> = rows(x, "profiles")
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                out.push_str(&line);
                if part == "beans" && !profiles.is_empty() {
                    let _ = write!(out, " only in: {}", profiles.join(", "));
                }
                out.push('\n');
            }
            and_more(&mut out, more);
        }
        if out.is_empty() {
            "Nothing of Spring found.".clone_into(&mut out);
        }
        Ok(short(out))
    }

    async fn spring_values(&self) -> R<String> {
        let v = self
            .ask("spring.values", json!({ "root": self.root()? }))
            .await?;
        let key = self.text("key").to_lowercase();
        let mut out = String::new();
        for f in rows(&v, "files") {
            let mut head = false;
            for e in rows(f, "entries") {
                if !s(e, "key").to_lowercase().contains(&key) {
                    continue;
                }
                if !head {
                    head = true;
                    let _ = writeln!(out, "# {}", s(f, "path"));
                }
                let value = if e["hidden"] == true {
                    "(hidden)"
                } else {
                    s(e, "value")
                };
                let line = e["line"].as_u64().unwrap_or(0) + 1;
                let _ = writeln!(out, "{line}: {} = {value}", s(e, "key"));
            }
        }
        if out.is_empty() {
            "No such properties.".clone_into(&mut out);
        }
        Ok(short(out))
    }

    // --- requests ------------------------------------------------------------

    async fn requests(&self) -> R<String> {
        let mut out = Vec::new();
        // They are kept with the project or with a folder over it.
        let root = self.root()?;
        for place in root.ancestors() {
            let v = self.ask("requests.list", json!({ "place": place })).await?;
            for r in rows(&v, "kept") {
                out.push(json!({
                    "name": r["name"], "group": r["group"], "method": r["method"], "url": r["url"],
                    "run": r["run"], "headers": rows(r, "headers").iter().map(|h| &h["name"]).collect::<Vec<_>>(),
                    "body": r["body"]["text"],
                }));
            }
            for e in rows(&v, "envs") {
                let vars: Vec<&Value> = rows(e, "vars").iter().map(|x| &x["name"]).collect();
                out.push(json!({ "environment": e["name"], "names": vars }));
            }
        }
        Ok(if out.is_empty() {
            "No requests are kept here.".to_owned()
        } else {
            Self::told(json!(out))
        })
    }

    /// The address a request goes to first, for the question.
    pub(crate) async fn base(&self) -> R<String> {
        let run = self.text("run");
        if run.is_empty() {
            return Ok(String::new());
        }
        if self.text("url").contains("://") || self.text("url").starts_with("{{") {
            return Err("with `run` the url is only a path".to_owned());
        }
        let p = self.profile(run).await?;
        let live = self.running().await?;
        let port = live
            .iter()
            .find(|r| r["run"] == p["run"])
            .and_then(|r| r["ports"].as_object())
            .and_then(|m| m.get("http").or_else(|| m.values().next()))
            .and_then(Value::as_u64)
            .filter(|p| *p > 0);
        port.map(|n| format!("http://127.0.0.1:{n}"))
            .ok_or_else(|| format!("`{run}` does not run, or has no port; start it with run_start"))
    }

    async fn request_send(&self) -> R<String> {
        let base = self.base().await?;
        let mut environment = String::new();
        if !self.text("environment").is_empty() {
            let root = self.root()?;
            for place in root.ancestors() {
                let v = self.ask("requests.list", json!({ "place": place })).await?;
                let same = |e: &&Value| s(e, "name") == self.text("environment");
                if let Some(e) = rows(&v, "envs").iter().find(same) {
                    s(e, "id").clone_into(&mut environment);
                    break;
                }
            }
            if environment.is_empty() {
                return Err("there is no environment of this name".to_owned());
            }
        }
        let body = self.text("body");
        let kind = match serde_json::from_str::<Value>(body) {
            Ok(Value::Object(_) | Value::Array(_)) => "json",
            _ if body.is_empty() => "none",
            _ => "text",
        };
        let headers: Vec<Value> = self
            .given("headers")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(k, v)| json!({ "name": k, "value": v }))
            .collect();
        let method = match self.text("method") {
            "" => "GET",
            m => m,
        };
        let v = self
            .ask(
                "requests.send",
                json!({
                    "request": {
                        "method": method, "url": self.text("url"), "run": self.text("run"),
                        "headers": headers, "body": { "kind": kind, "text": body },
                        "place": self.root()?,
                        // A read that was allowed for one host does not go on to another.
                        "follow": false,
                    },
                    "base": base,
                    "env": environment,
                }),
            )
            .await?;
        let mut out = format!("{} {} in {} ms\n", v["status"], s(&v, "reason"), v["ms"]);
        for h in rows(&v, "headers") {
            let name = h[0].as_str().unwrap_or_default();
            let value = if name.eq_ignore_ascii_case("set-cookie") {
                "(hidden)"
            } else {
                h[1].as_str().unwrap_or_default()
            };
            let _ = writeln!(out, "{name}: {value}");
        }
        out.push('\n');
        if v["binary"] == true {
            let _ = write!(out, "({} bytes that are no text)", v["bytes"]);
        } else {
            out.push_str(s(&v, "body"));
        }
        Ok(short(out))
    }

    // --- connected systems ---------------------------------------------------

    async fn kafka(&self, name: &str, at: Option<&At>, yes: bool) -> R<String> {
        let cluster = at.map(|a| a.name.as_str()).unwrap_or_default();
        let with = |mut v: Value| {
            v["cluster"] = json!(cluster);
            v
        };
        match name {
            "kafka_topics" => {
                let topic = self.text("topic");
                if !topic.is_empty() {
                    let v = with(json!({ "topic": topic }));
                    return Ok(Self::told(self.ask("kafka.topic.describe", v).await?));
                }
                let v = with(json!({ "query": self.given("text"), "counts": true }));
                Ok(Self::told(self.ask("kafka.topics", v).await?))
            }
            "kafka_groups" => {
                let group = self.text("group");
                let v = if group.is_empty() {
                    self.ask("kafka.groups", with(json!({}))).await?
                } else {
                    self.ask("kafka.group.lag", with(json!({ "group": group })))
                        .await?
                };
                Ok(Self::told(v))
            }
            "kafka_messages" => {
                let from = match self.text("from") {
                    "" => "latest",
                    f => f,
                };
                let v = with(json!({
                    "topic": self.text("topic"), "from": from,
                    "limit": self.limit(10).min(200), "wait_ms": 8_000,
                    "filter": { "text": self.given("text"), "key": self.given("key") },
                }));
                Ok(Self::told(self.ask("kafka.consume", v).await?))
            }
            _ => {
                let headers = self.given("headers").cloned().unwrap_or(json!({}));
                let v = with(json!({
                    "topic": self.text("topic"), "key": self.given("key"), "value": self.text("value"),
                    "headers": headers,
                    // The person said yes to this message on this cluster.
                    "confirm": yes.then_some(cluster),
                }));
                Ok(Self::told(self.ask("kafka.produce", v).await?))
            }
        }
    }

    async fn container_logs(&self) -> R<String> {
        let v = self
            .ask(
                "containers.logs",
                json!({
                    "container": self.text("name"), "tail": self.limit(200), "grep": self.given("text"),
                }),
            )
            .await?;
        let lines: Vec<String> = rows(&v, "lines")
            .iter()
            .map(|l| {
                l.as_str()
                    .or_else(|| l["text"].as_str())
                    .or_else(|| l["line"].as_str())
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        Ok(if lines.is_empty() {
            "No lines.".to_owned()
        } else {
            tail(lines.join("\n"))
        })
    }

    async fn database(&self, name: &str, at: Option<&At>, yes: bool) -> R<String> {
        let id = at.map(|a| a.id.as_str()).unwrap_or_default();
        let query = format!("agent-{}", self.who.corr.as_deref().unwrap_or("tool"));
        match name {
            "database_tables" => {
                let table = self.text("table");
                let v = self.ask("db.tables", json!({ "id": id })).await?;
                let text = if table.is_empty() {
                    self.text("text")
                } else {
                    table.rsplit('.').next().unwrap_or(table)
                };
                let fits: Vec<Value> = rows(&v, "tables")
                    .iter()
                    .filter(|t| s(t, "name").to_lowercase().contains(&text.to_lowercase()))
                    .cloned()
                    .collect();
                if table.is_empty() {
                    let (list, more) = few(fits, 300);
                    return Ok(Self::told(json!({ "tables": list, "more": more })));
                }
                let schema = table.rsplit_once('.').map(|(x, _)| x);
                let one = fits.iter().find(|t| {
                    s(t, "name").eq_ignore_ascii_case(text)
                        && schema.is_none_or(|x| s(t, "schema").eq_ignore_ascii_case(x))
                });
                let Some(t) = one else {
                    return Err(format!("there is no table `{table}`"));
                };
                let v = self
                    .ask(
                        "db.table",
                        json!({ "id": id, "schema": t["schema"], "table": t["name"] }),
                    )
                    .await?;
                Ok(match s(&v, "create") {
                    "" => Self::told(v),
                    sql => short(sql.to_owned()),
                })
            }
            "database_query" => {
                let v = self
                    .ask(
                        "db.query",
                        json!({
                            "id": id, "query": query, "sql": self.text("sql"),
                            "limit": self.limit(50),
                        }),
                    )
                    .await?;
                Ok(table(&v))
            }
            _ => {
                let v = self
                    .ask(
                        "db.write",
                        json!({
                            "id": id, "query": query, "statements": self.given("sql"),
                            "confirm": yes.then(|| at.map(|a| a.name.clone())),
                        }),
                    )
                    .await?;
                Ok(Self::told(v))
            }
        }
    }

    async fn kube(&self, name: &str, at: Option<&At>) -> R<String> {
        let with = |mut v: Value| {
            v["connection"] = json!(at.map(|a| a.name.as_str()));
            if let Some(n) = self.given("namespace") {
                v["namespace"] = n.clone();
            }
            v
        };
        let text = self.text("text");
        match name {
            "kube_overview" if self.yes("namespaces") => {
                let v = self.ask("kube.namespaces", with(json!({}))).await?;
                Ok(Self::told(v))
            }
            "kube_overview" => {
                let mut v = self.ask("kube.overview", with(json!({}))).await?;
                if let Some(e) = v["error"].as_str().filter(|e| !e.is_empty()) {
                    return Err(e.to_owned());
                }
                let uses = v["uses"].take();
                for k in ["work", "pods"] {
                    let mut list = rows(&v, k).to_vec();
                    list.retain(|x| text.is_empty() || s(x, "name").contains(text));
                    for x in &mut list {
                        if let Some(o) = x.as_object_mut() {
                            for dull in ["id", "uid", "ip", "created"] {
                                o.remove(dull);
                            }
                            let name = o.get("name").and_then(Value::as_str).unwrap_or("");
                            let ns = o.get("namespace").and_then(Value::as_str).unwrap_or("");
                            let use_now = [name.to_owned(), format!("{ns}/{name}")]
                                .iter()
                                .find_map(|n| uses.get(n).cloned());
                            if let (Some(u), "pods") = (use_now, k) {
                                let (cpu, memory) = (u[0].as_u64(), u[1].as_u64());
                                o.insert("cpu".into(), json!(cpu.map(crate::kube_tools::cpu)));
                                o.insert(
                                    "memory".into(),
                                    json!(memory.map(crate::kube_tools::mib)),
                                );
                            }
                        }
                    }
                    v[k] = json!(list);
                }
                Ok(Self::told(v))
            }
            "kube_things" => {
                let part = self.text("part");
                let v = self
                    .ask("kube.things", with(json!({ "part": part })))
                    .await?;
                let all = rows(&v, "things").iter().filter(|x| has(x, text)).cloned();
                let (mut list, more) = few(all.collect(), self.limit(100));
                for x in &mut list {
                    if let Some(o) = x.as_object_mut() {
                        o.remove("id");
                        if part == "events" {
                            for dull in ["created", "name", "kind"] {
                                o.remove(dull);
                            }
                        }
                    }
                }
                Ok(Self::told(
                    json!({ "notes": v["notes"], part: list, "more": (more > 0).then_some(more) }),
                ))
            }
            "kube_describe" => {
                let (kind, thing) = (self.text("kind"), self.text("name"));
                let of = json!({ "kind": kind, "name": thing });
                // Not in any spelling: the value of a secret stays with the person.
                let secret = kind.to_lowercase().contains("secret");
                match self.text("what") {
                    what @ ("network" | "limits") => {
                        let mut v = with(of);
                        v["what"] = json!(what);
                        Ok(Self::told(self.ask("kube.around", v).await?))
                    }
                    "data" | "yaml" if secret => {
                        Err("the values of a secret are not shown to agents".to_owned())
                    }
                    "data" => Ok(Self::told(self.ask("kube.data", with(of)).await?)),
                    what => {
                        let mut v = with(of);
                        v["what"] = json!(if what == "yaml" { "yaml" } else { "describe" });
                        let v = self.ask("kube.text", v).await?;
                        Ok(short(s(&v, "text").to_owned()))
                    }
                }
            }
            "kube_usage" => self.kube_usage(with).await,
            _ => self.kube_logs(with).await,
        }
    }

    async fn kube_logs(&self, with: impl Fn(Value) -> Value) -> R<String> {
        if self.text("pod").is_empty() == self.text("selector").is_empty() {
            return Err("give either `pod` or `selector`".to_owned());
        }
        let v = self
            .ask(
                "kube.log.open",
                with(json!({
                    "pod": self.given("pod"), "selector": self.given("selector"),
                    "container": self.given("container"), "previous": self.yes("previous"),
                    "tail": self.limit(200),
                })),
            )
            .await?;
        let (id, began) = (v["id"].clone(), Instant::now());
        let (mut after, mut quiet, mut lines) = (json!(0), 0, Vec::new());
        // It goes on for ever: what is there already comes at once.
        let why = loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let r = match self
                .ask("kube.log.read", json!({ "id": id, "after": after }))
                .await
            {
                Ok(r) => r,
                Err(e) => break e,
            };
            let new = rows(&r, "lines");
            quiet = if new.is_empty() { quiet + 1 } else { 0 };
            lines.extend(new.iter().cloned());
            after = r["at"].clone();
            if r["ended"] == true || r["gone"] == true {
                break s(&r, "why").to_owned();
            }
            let waited = began.elapsed();
            if !lines.is_empty() && quiet >= 2
                || lines.len() >= self.limit(200)
                || waited > Duration::from_secs(8)
            {
                break String::new();
            }
        };
        let _ = self.ask("kube.log.close", json!({ "id": id })).await;
        let text = self.text("text").to_lowercase();
        let several = !self.text("selector").is_empty();
        let mut out = String::new();
        for l in &lines {
            if !s(l, "line").to_lowercase().contains(&text) {
                continue;
            }
            if several {
                let _ = write!(out, "[{}] ", s(l, "pod"));
            }
            let _ = writeln!(out, "{} {}", s(l, "stamp"), s(l, "line"));
        }
        if out.is_empty() {
            return if why.is_empty() {
                Ok("No lines.".to_owned())
            } else {
                Err(why)
            };
        }
        Ok(tail(out))
    }

    /// Does what a tool is for. `yes`: the person allowed exactly this.
    pub(crate) async fn run(&self, name: &str, at: Option<&At>, yes: bool) -> R<String> {
        match name {
            "projects" => self.projects().await,
            "search_text" => self.search_text().await,
            "find_files" => {
                let v = self.named("search.files").await?;
                let l: Vec<String> = rows(&v, "files").iter().map(|f| self.joined(f)).collect();
                Ok(lines_or(&l, "No such file."))
            }
            "find_symbol" => {
                let v = self.named("search.symbols").await?;
                let mut l = Vec::new();
                for x in rows(&v, "symbols") {
                    for p in rows(x, "locations") {
                        l.push(format!(
                            "{} {}{} {}:{}",
                            s(x, "kind"),
                            s(x, "fqn"),
                            s(x, "detail"),
                            self.joined(p),
                            p["line"].as_u64().unwrap_or(0) + 1
                        ));
                    }
                }
                Ok(lines_or(&l, "No such symbol."))
            }
            "outline" => self.outline().await,
            "symbol" => self.symbol().await,
            "problems" => self.problems().await,
            "git_status" => {
                let v = self
                    .ask("git.status", json!({ "root": self.root()? }))
                    .await?;
                Ok(Self::told(v))
            }
            "git_diff" => self.git_diff().await,
            "git_log" => self.git_log().await,
            "git_show" => self.git_show().await,
            "git_blame" => self.git_blame().await,
            "git_look" => self.git_look().await,
            "git_solve" => self.git_solve().await,
            "git_bisect" => self.git_bisect().await,
            "local_history" => self.local_history().await,
            "local_history_restore" => self.local_history_restore().await,
            "pull_request_note" => self.pull_note().await,
            "git_commit" => self.git_commit().await,
            "git_push" => {
                let v = self
                    .ask("git.push", json!({ "root": self.root()? }))
                    .await?;
                Self::refused(&v)?;
                Ok(Self::told(v))
            }
            "pull_requests" => self.pulls().await,
            "runs" => self.runs().await,
            "run_start" => self.run_start().await,
            "build_run" => self.build_run().await,
            "project_setup" => self.project_setup().await,
            "project_change" => self.project_change().await,
            "jdk_install" => {
                let v = json!({ "feature": self.number("version") });
                Ok(Self::told(self.ask("jdk.install", v).await?))
            }
            "run_setting" => self.run_setting().await,
            "run_setting_write" => self.run_setting_write().await,
            "run_stop" => {
                let p = self.profile(self.text("name")).await?;
                if let Some(o) = self.outside().await.iter().find(|o| o["run"] == p["run"]) {
                    let v = json!({ "pid": o["pid"], "roots": self.roots });
                    return Ok(Self::told(self.ask("run.outside.stop", v).await?));
                }
                let v = json!({ "run": p["run"], "name": p["name"], "ws": p["ws"] });
                Ok(Self::told(self.ask("run.stop", v).await?))
            }
            "terminals" => self.terminals().await,
            "terminal_read" => self.terminal_read().await,
            "terminal_run" => self.terminal_run().await,
            "log_attach" => self.log_attach().await,
            "run_logs" => self.run_logs().await,
            "run_actuator" => self.actuator().await,
            "debug_state" => self.debug_state().await,
            "debug_break" => self.debug_break().await,
            "debug_step" => self.debug_step().await,
            "debug_evaluate" => self.debug_evaluate().await,
            "tests" => self.tests().await,
            "test_run" => self.test_run().await,
            "build" => self.build().await,
            "spring" => self.spring().await,
            "spring_links" => self.spring_links().await,
            "spring_values" => self.spring_values().await,
            "spring_problems" => {
                let v = self
                    .ask("spring.problems", json!({ "root": self.root()? }))
                    .await?;
                let l = rows(&v, "files").to_vec();
                Ok(if l.is_empty() {
                    "No problems.".to_owned()
                } else {
                    Self::told(json!(l))
                })
            }
            "spring_callers" => {
                let mut places = Vec::new();
                for kind in ["server", "client"] {
                    let v = self
                        .ask(
                            "spring.across",
                            json!({ "roots": self.roots, "endpoint": {
                                "method": self.text("method").to_uppercase(),
                                "path": self.text("path"), "kind": kind,
                            }}),
                        )
                        .await?;
                    // It answers with the other side of the one that was asked for.
                    let side = if kind == "server" { "called" } else { "served" };
                    for p in rows(&v, "places") {
                        let line = p["line"].as_u64().unwrap_or(0) + 1;
                        places.push(format!(
                            "{side}: {}:{line} {} {}",
                            self.joined(p),
                            s(p, "label"),
                            s(p, "detail")
                        ));
                    }
                }
                Ok(lines_or(
                    &places,
                    "Nobody serves or calls it in these projects.",
                ))
            }
            "spring_entities" => {
                let v = self
                    .ask("spring.entities", json!({ "root": self.root()? }))
                    .await?;
                let l: Vec<String> = rows(&v, "entities")
                    .iter()
                    .map(|e| {
                        let line = e["line"].as_u64().unwrap_or(0) + 1;
                        format!(
                            "{} = table {} {}:{line}",
                            s(e, "name"),
                            s(e, "table"),
                            self.joined(e)
                        )
                    })
                    .collect();
                Ok(lines_or(&l, "No entities."))
            }
            "requests" => self.requests().await,
            "request_send" => self.request_send().await,
            "kafka_clusters" => {
                let v = self.ask("kafka.cluster.list", json!({})).await?;
                Ok(connections(rows(&v, "clusters"), &["bootstrap", "writes"]))
            }
            "kafka_links" => {
                let v = self
                    .ask(
                        "kafka.links",
                        json!({ "roots": self.roots, "topic": self.given("topic") }),
                    )
                    .await?;
                Ok(Self::told(v))
            }
            "kafka_topics" | "kafka_groups" | "kafka_messages" | "kafka_send" => {
                self.kafka(name, at, yes).await
            }
            "containers" => {
                let one = self.text("name");
                let v = if one.is_empty() {
                    let v = json!({ "everything": true, "all": self.yes("all") });
                    self.ask("containers.list", v).await?
                } else {
                    self.ask("containers.inspect", json!({ "container": one }))
                        .await?
                };
                Ok(Self::told(v))
            }
            "container_logs" => self.container_logs().await,
            "container_do" => {
                let command = format!("containers.{}", self.text("do"));
                let v = json!({ "container": self.text("name") });
                Ok(Self::told(self.ask(&command, v).await?))
            }
            "databases" => Ok(connections(
                &self.databases().await?,
                &["engine_name", "writes", "running"],
            )),
            "database_tables" | "database_query" | "database_change" => {
                self.database(name, at, yes).await
            }
            "kube_clusters" => Ok(connections(
                &self.clusters().await?,
                &["namespace", "usual_namespace", "missing"],
            )),
            "kube_overview" | "kube_things" | "kube_describe" | "kube_usage" | "kube_logs" => {
                self.kube(name, at).await.map_err(Self::sign_in_hint)
            }
            "kube_test" => self.kube_test(at).await.map_err(Self::sign_in_hint),
            "kube_forward" => self.kube_forward(at).await.map_err(Self::sign_in_hint),
            "kube_sign_in" => self.kube_sign_in(at).await,
            "kube_connect" => self.kube_connect().await.map_err(Self::sign_in_hint),
            "history" => {
                let v = self
                    .ask(
                        "history.timeline",
                        json!({
                            "ticket": self.given("ticket"), "since": self.given("since"),
                            "limit": self.limit(50),
                        }),
                    )
                    .await?;
                Ok(Self::told(v))
            }
            other => Err(format!("there is no tool `{other}`")),
        }
    }
}

pub(crate) fn name_of(p: &Path) -> String {
    p.file_name()
        .map_or_else(|| p.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

fn lines_or(l: &[String], none: &str) -> String {
    if l.is_empty() {
        none.to_owned()
    } else {
        short(l.join("\n"))
    }
}

/// The end of a log: what came last says most.
fn tail(text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let mut from = text.len() - MOST;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    format!("[older lines are left out]\n{}", &text[from..])
}

/// Connections by name, without addresses and names of users.
fn connections(list: &[Value], also: &[&str]) -> String {
    if list.is_empty() {
        return "None yet; the person adds one in the IDE.".to_owned();
    }
    let list: Vec<Value> = list
        .iter()
        .map(|c| {
            let mut v = json!({ "name": c["name"], "production": c["production"] });
            for k in also {
                v[*k] = c[*k].clone();
            }
            v
        })
        .collect();
    Do::told(json!(list))
}

/// The parts of an answer that hold a text, the smallest that are whole.
fn sift(v: &Value, text: &str, out: &mut Vec<Value>) {
    if out.len() >= 100 || !has(v, text) {
        return;
    }
    let small = v.to_string().len() < 1_500;
    match v {
        Value::Object(m) if !small => {
            for (k, x) in m {
                if k.to_lowercase().contains(&text.to_lowercase()) {
                    out.push(json!({ k: x }));
                } else {
                    sift(x, text, out);
                }
            }
        }
        Value::Array(a) if !small => a.iter().for_each(|x| sift(x, text, out)),
        v => out.push(v.clone()),
    }
}

/// Rows of a query as a table with tabs.
fn table(v: &Value) -> String {
    let names: Vec<&str> = rows(v, "columns")
        .iter()
        .map(|c| c.as_str().unwrap_or_else(|| s(c, "name")))
        .collect();
    let cell = |c: &Value| match c {
        Value::Null => "null".to_owned(),
        Value::String(t) => t.replace(['\n', '\t'], " "),
        v => v.to_string(),
    };
    let mut out = format!("{}\n", names.join("\t"));
    let list = rows(v, "rows");
    for r in list {
        let cells: Vec<String> = r.as_array().into_iter().flatten().map(cell).collect();
        let _ = writeln!(out, "{}", cells.join("\t"));
    }
    let _ = write!(
        out,
        "[{} rows{}]",
        list.len(),
        if v["more"] == true {
            ", there are more"
        } else {
            ""
        }
    );
    short(out)
}

/// `2026-12-26` of a number of days since 1970.
fn date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_without_a_compiler_here_are_told_of_not_failed() {
        for known in ["a/Order.java", "Order.kt", "build.gradle.kts"] {
            assert_eq!(unchecked(Path::new(known)), None, "{known}");
        }
        let ts = unchecked(Path::new("web/main.ts")).unwrap();
        assert!(
            ts.starts_with("Not checked") && ts.contains(".ts files"),
            "{ts}"
        );
        assert!(
            unchecked(Path::new("Makefile"))
                .unwrap()
                .contains("of this kind")
        );
    }

    #[test]
    fn answers_are_short() {
        let v = tidy(
            json!({ "a": null, "b": "", "c": [], "d": { "e": {} }, "f": false, "g": 0, "elapsed_ms": 4 }),
        );
        assert_eq!(v, json!({ "f": false, "g": 0 }));
        let long = short("ä".repeat(MOST));
        assert!(long.len() < MOST + 200 && long.contains("[cut here"));
        assert!(tail("x\n".repeat(MOST)).starts_with("[older"));
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(20_813), "2026-12-26");
    }

    #[test]
    fn a_name_is_found_as_a_whole() {
        assert_eq!(column("val order = orders.find(order)", "orders"), Some(12));
        assert_eq!(column("reorder(order)", "order"), Some(8));
        assert_eq!(column("\"ä𝒳\" + total", "total"), Some(8));
        assert_eq!(column("totals", "total"), None);
    }

    #[test]
    fn changes_are_a_patch() {
        let f = json!([{ "path": "a.txt", "hunks": [{ "old_start": 1, "old_lines": 1, "new_start": 1, "new_lines": 1,
            "section": "", "lines": [{ "kind": "-", "text": "x" }, { "kind": "+", "text": "y" }] }] }]);
        assert_eq!(
            patch(f.as_array().unwrap()),
            "--- a.txt\n+++ a.txt\n@@ -1,1 +1,1 @@ \n-x\n+y\n"
        );
    }

    #[test]
    fn a_big_answer_is_sifted() {
        let filler = "x".repeat(2_000);
        let v = json!({ "contexts": { "app": { "beans": { "orderStore": { "type": "S" }, "other": { "type": filler } } } } });
        let mut out = Vec::new();
        sift(&v, "orderstore", &mut out);
        assert_eq!(out, [json!({ "orderStore": { "type": "S" } })]);
    }

    #[test]
    fn rows_are_a_table() {
        let v = json!({ "columns": [{ "name": "id" }, { "name": "n" }], "rows": [[1, null], [2, "a\nb"]], "more": true });
        assert_eq!(
            table(&v),
            "id\tn\n1\tnull\n2\ta b\n[2 rows, there are more]"
        );
    }
}
