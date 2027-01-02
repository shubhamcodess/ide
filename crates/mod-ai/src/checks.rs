//! What the hooks that the IDE brings do (ADR-0133). They ask the modules of
//! the IDE in place of a script, so they work the same on every system.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use plugin_sdk::ModuleContext;
use regex::Regex;
use serde_json::{Value, json};

use core_secrets::looks::Found as Secret;

use crate::guards::{self, Reach};
use crate::hooks::{Deed, On, Ran};
use crate::shell_words::{Git, Line, git};

/// Told to the window: an agent was at work for long and is done.
pub(crate) const LONG_DONE: &str = "ai.hooks.long_done";
/// A turn that takes this long is one nobody watches.
const LONG_SECONDS: u64 = 120;
/// Files that are looked at in one go.
const MOST_FILES: usize = 30;
const MOST_TESTS: usize = 25;
const MOST_BYTES: u64 = 1024 * 1024;
const SERVER_WAIT_MS: u64 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Check {
    Branches,
    Production,
    Secrets,
    Message,
    Format,
    Problems,
    Tests,
    Long,
    Search,
}

fn ok(output: impl Into<String>) -> Ran {
    Ran {
        code: Some(0),
        output: output.into(),
        ms: 0,
    }
}
/// Refused before a step; something to mend after a change.
fn no(output: impl Into<String>) -> Ran {
    Ran {
        code: Some(2),
        ..ok(output)
    }
}
/// The person decides.
fn ask(output: impl Into<String>) -> Ran {
    Ran {
        code: Some(3),
        ..ok(output)
    }
}

fn is_code(file: &str) -> bool {
    [".java", ".kt", ".kts"].iter().any(|e| file.ends_with(e))
}

fn commits<'a>(l: &'a Line) -> impl Iterator<Item = Git<'a>> {
    l.parts
        .iter()
        .filter_map(git)
        .filter(|g| g.sub == "commit" && !g.args.iter().any(|a| a == "--dry-run"))
}

impl Check {
    /// Whether it has something to say to a step at all.
    pub(crate) fn about(self, d: &Deed) -> bool {
        if let (Self::Search, Some(p)) = (self, &d.pattern) {
            return !guards::names_in(p).is_empty()
                && !d.files.iter().any(|f| Path::new(f).extension().is_some());
        }
        let Some(command) = &d.command else {
            return self == Self::Secrets && d.tool == "git_commit";
        };
        let l = Line::of(command);
        match self {
            Self::Branches => l
                .parts
                .iter()
                .filter_map(git)
                .any(|g| guards::push(&g).is_some()),
            Self::Production => l.parts.iter().any(|p| guards::reach(p).is_some()),
            Self::Search => l
                .parts
                .iter()
                .enumerate()
                .any(|(i, p)| !guards::searched(i, p).is_empty()),
            Self::Secrets | Self::Message => commits(&l).next().is_some(),
            _ => false,
        }
    }

    /// Whether it looks at a changed file.
    pub(crate) fn looks_at(self, file: &str) -> bool {
        match self {
            Self::Format | Self::Problems | Self::Tests => is_code(file),
            _ => true,
        }
    }

    pub(crate) async fn run(self, ctx: &ModuleContext, on: On, root: &Path, data: &Value) -> Ran {
        let command = data["command"].as_str().unwrap_or_default();
        let files: Vec<PathBuf> = data["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(MOST_FILES)
            .map(|f| root.join(f))
            .collect();
        match self {
            Self::Branches => branches(ctx, root, command).await,
            Self::Production => production(ctx, command).await,
            Self::Secrets if on == On::Before => secrets_in_commit(ctx, root, command).await,
            Self::Secrets => secrets_in_files(root, &files, &data["was"]),
            Self::Message => message(ctx, root, command).await,
            Self::Format => format(ctx, root, &files, &data["was"]).await,
            Self::Problems => problems(ctx, root, &files).await,
            Self::Tests => tests(ctx, &files).await,
            Self::Long => long(ctx, data),
            Self::Search => search(ctx, root, data).await,
        }
    }
}

fn at(root: &Path, g: &Git<'_>) -> PathBuf {
    g.dir
        .as_ref()
        .map_or_else(|| root.to_path_buf(), |d| root.join(d))
}

fn told(root: &Path, file: &Path) -> String {
    crate::session::below(root, file)
}

// ---- before a step ---------------------------------------------------------

/// The searches that were held, by folder, session and name: the second goes
/// through.
static HELD: std::sync::Mutex<Vec<(PathBuf, String, String)>> = std::sync::Mutex::new(Vec::new());
const MOST_HELD: usize = 500;
const MOST_NAMES: usize = 5;

async fn search(ctx: &ModuleContext, root: &Path, data: &Value) -> Ran {
    let line = Line::of(data["command"].as_str().unwrap_or_default());
    let mut names = data["pattern"]
        .as_str()
        .map(guards::names_in)
        .unwrap_or_default();
    for (i, p) in line.parts.iter().enumerate() {
        names.extend(guards::searched(i, p));
    }
    if ctx.setting(crate::serve::ENABLED) == Some(Value::Bool(false)) {
        return ok("");
    }
    // The first that is known speaks for all of them.
    let (mut name, mut at) = (String::new(), Vec::new());
    for n in names.into_iter().take(MOST_NAMES) {
        let q = json!({ "query": n, "limit": 50, "roots": [root] });
        // Without an index there is nothing better than its own search.
        let Ok(v) = ctx.invoke("search.symbols", q).await else {
            return ok("");
        };
        for x in v["symbols"].as_array().into_iter().flatten() {
            if x["name"] != n.as_str() || !matches!(x["lang"].as_str(), Some("java" | "kotlin")) {
                continue;
            }
            for l in x["locations"].as_array().into_iter().flatten() {
                let line = l["line"].as_u64().unwrap_or(0) + 1;
                let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
                at.push(format!("{} {}:{line}", text(&x["kind"]), text(&l["path"])));
            }
        }
        if !at.is_empty() {
            name = n;
            break;
        }
    }
    if at.is_empty() {
        return ok("");
    }
    {
        let key = (
            root.to_path_buf(),
            data["session"].as_str().unwrap_or_default().to_owned(),
            name.clone(),
        );
        let mut held = HELD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.contains(&key) {
            return ok("");
        }
        if held.len() >= MOST_HELD {
            held.remove(0);
        }
        held.push(key);
    }
    at.truncate(5);
    no(format!(
        "The IDE knows `{name}`: {}. Ask its tool `symbol` with this name for `callers`, `uses`, `implementations` or `parents`: exact, and less to read. `search_text` finds plain text. If you do need this search, run it again.",
        at.join(", ")
    ))
}

async fn branches(ctx: &ModuleContext, root: &Path, command: &str) -> Ran {
    let protected: Vec<String> = ctx
        .setting("git.branch_rules")
        .and_then(|r| r.get("protected")?.as_array().cloned())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let line = Line::of(command);
    let mut asks = None;
    for g in line.parts.iter().filter_map(git) {
        let Some(p) = guards::push(&g) else { continue };
        let mut to = p.to.clone();
        if to.is_empty() {
            let here = ctx
                .invoke("git.status", json!({ "root": at(root, &g) }))
                .await;
            match here
                .ok()
                .and_then(|v| v["branch"].as_str().map(str::to_owned))
            {
                Some(b) => to.push(b),
                None => asks = Some("It is not known which branch this would replace.".to_owned()),
            }
        }
        if let Some(b) = to.iter().find(|b| guards::shared(b, &protected)) {
            return no(format!(
                "`{b}` is shared, others build on it. Leave its history as it is: mend it with a new commit or a revert, or work on a branch of its own."
            ));
        }
        if p.forced {
            return no(
                "A forced push can wipe out commits of others. On a branch of its own use `git push --force-with-lease`; the person is asked then.",
            );
        }
        let to = to.join("`, `");
        asks = asks.or_else(|| {
            Some(if p.delete {
                format!("It deletes `{to}` on the server.")
            } else {
                format!("It replaces the commits of `{to}` on the server.")
            })
        });
    }
    asks.map_or_else(|| ok(""), ask)
}

/// The cluster that `kubectl` means by itself: only its file is read.
fn context_of(config: Option<&str>) -> Option<String> {
    let files: Vec<PathBuf> = match config {
        Some(c) => std::env::split_paths(c).collect(),
        None => match std::env::var_os("KUBECONFIG").filter(|v| !v.is_empty()) {
            Some(v) => std::env::split_paths(&v).collect(),
            None => std::env::home_dir()
                .map(|h| h.join(".kube").join("config"))
                .into_iter()
                .collect(),
        },
    };
    files
        .iter()
        .find_map(|f| guards::chosen_context(&std::fs::read_to_string(f).ok()?))
}

async fn production(ctx: &ModuleContext, command: &str) -> Ran {
    let line = Line::of(command);
    for p in &line.parts {
        let Some(reach) = guards::reach(p) else {
            continue;
        };
        let env = p.env.iter().map(|(_, v)| v.as_str());
        // A name of its own tells most; so do addresses and namespaces.
        let mut names: Vec<String> = env
            .chain(p.args().iter().map(String::as_str))
            // The words of a query speak of anything.
            .filter(|w| !w.contains(char::is_whitespace))
            .map(str::to_owned)
            .collect();
        let mut marked = None;
        if let Reach::Cluster { context, config } = &reach {
            let context = context.clone().or_else(|| context_of(config.as_deref()));
            if let Some(c) = context {
                // One that the person marked, whatever its name.
                let known = ctx.invoke("kube.list", json!({})).await.unwrap_or_default();
                let list = known["connections"].as_array().or_else(|| known.as_array());
                marked = list
                    .into_iter()
                    .flatten()
                    .any(|k| k["context"] == json!(c) && k["production"] == true)
                    .then(|| c.clone());
                names.push(c);
            }
        }
        let name = marked
            .or_else(|| guards::production(names.iter().map(String::as_str)).map(str::to_owned));
        if let Some(name) = name {
            return ask(format!(
                "It can change production ({}, {}).",
                reach.word(),
                crate::logs::hide(&name)
            ));
        }
    }
    ok("")
}

/// The words of a commit, as far as the line has them.
fn words_of(root: &Path, l: &Line, g: &Git<'_>) -> Option<String> {
    let mut out = Vec::new();
    let mut args = g.args.iter();
    let whole = |w: &str| l.block(w).unwrap_or(w).to_owned();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-F" | "--file" => {
                let f = args.next()?;
                if f == "-" {
                    return g.args.iter().find_map(|w| l.block(w)).map(str::to_owned);
                }
                return std::fs::read_to_string(at(root, g).join(f)).ok();
            }
            "--message" => out.push(whole(args.next()?)),
            a if a.starts_with("--message=") => out.push(whole(&a["--message=".len()..])),
            a if a.starts_with('-') && !a.starts_with("--") => {
                // `-m words`, `-am words`, `-mwords`.
                if let Some((_, rest)) = a.split_once('m') {
                    out.push(if rest.is_empty() {
                        whole(args.next()?)
                    } else {
                        whole(rest)
                    });
                }
            }
            _ => {}
        }
    }
    // What another command makes is not known before it ran.
    let text = out.join("\n\n");
    (!text.trim().is_empty() && !text.contains("$(")).then_some(text)
}

async fn message(ctx: &ModuleContext, root: &Path, command: &str) -> Ran {
    let l = Line::of(command);
    for g in commits(&l) {
        let Some(text) = words_of(root, &l, &g) else {
            continue;
        };
        let q = json!({ "root": at(root, &g), "message": text });
        let v = match ctx.invoke("git.commit_validate", q).await {
            Ok(v) => v,
            Err(e) => return Ran::failed(e.to_string()),
        };
        if v["active"] != false && v["ok"] == false {
            let bad: Vec<&str> = v["problems"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["level"] == "error")
                .filter_map(|p| p["message"].as_str())
                .collect();
            return no(format!(
                "The message does not keep to the rules of this repository: {}",
                bad.join("; ")
            ));
        }
    }
    ok("")
}

// ---- secrets ---------------------------------------------------------------

fn list(found: &[(String, Secret)]) -> String {
    let mut out = String::new();
    for (file, s) in found.iter().take(12) {
        let _ = writeln!(out, "{file}:{}: {}", s.line, s.what);
    }
    if found.len() > 12 {
        let _ = writeln!(out, "and {} more", found.len() - 12);
    }
    out
}

fn text_of(f: &Path) -> Option<String> {
    let small = std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES);
    small.then(|| std::fs::read_to_string(f).ok()).flatten()
}

/// The lines that the agent wrote, with their numbers.
fn new_lines<'a>(now: &'a str, was: Option<&'a str>) -> Vec<(usize, &'a str)> {
    let old: BTreeSet<&str> = was.unwrap_or_default().lines().collect();
    now.lines()
        .enumerate()
        .filter(|(_, l)| !old.contains(l))
        .map(|(i, l)| (i + 1, l))
        .collect()
}

fn secrets_in_files(root: &Path, files: &[PathBuf], was: &Value) -> Ran {
    let mut found = Vec::new();
    for f in files {
        // Files that hold them by their nature are looked at when they are committed.
        if crate::suggest::secret(&f.to_string_lossy()) {
            continue;
        }
        let name = told(root, f);
        let Some(now) = text_of(f) else { continue };
        let lines = new_lines(&now, was[&name].as_str());
        found.extend(
            core_secrets::looks::secrets(&name, lines)
                .into_iter()
                .map(|s| (name.clone(), s)),
        );
    }
    if found.is_empty() {
        return ok("");
    }
    no(format!(
        "{}\nTake them out: read them from the environment or a vault, and name them with a placeholder. What is only made up for a test belongs below a test folder.",
        list(&found)
    ))
}

/// What a commit would take: the staged lines, and what the line itself adds.
async fn secrets_in_commit(ctx: &ModuleContext, root: &Path, command: &str) -> Ran {
    let l = Line::of(command);
    let adds = l
        .parts
        .iter()
        .filter_map(git)
        .any(|g| matches!(g.sub, "add" | "stage"));
    let mut roots: Vec<(PathBuf, bool)> = commits(&l)
        .map(|g| {
            let all = g.args.iter().any(|a| {
                a == "--all" || (a.starts_with('-') && !a.starts_with("--") && a.contains('a'))
            });
            let named = g
                .args
                .iter()
                .any(|a| a == "--" || a == "--only" || a == "-o");
            (at(root, &g), adds || all || named)
        })
        .collect();
    // The tool of the IDE stages what it is told by itself.
    if command.is_empty() {
        roots.push((root.to_path_buf(), true));
    }
    let mut found = Vec::new();
    for (root, more) in roots {
        let mut diffs = vec![json!({ "root": root, "staged": true, "context": 0 })];
        if more {
            diffs.push(json!({ "root": root, "context": 0 }));
        }
        let mut files = Vec::new();
        for q in diffs {
            match ctx.invoke("git.diff", q).await {
                Ok(v) => files.extend(v["files"].as_array().cloned().unwrap_or_default()),
                Err(e) => return Ran::failed(e.to_string()),
            }
        }
        for f in &files {
            let name = f["path"].as_str().unwrap_or_default();
            if f["status"] == "added" && crate::suggest::secret(name) {
                found.push((name.to_owned(), by_nature()));
                continue;
            }
            let lines = f["hunks"].as_array().into_iter().flatten().flat_map(|h| {
                h["lines"].as_array().into_iter().flatten().filter_map(|l| {
                    let n = usize::try_from(l["new"].as_u64()?).ok()?;
                    (l["kind"] == "+").then(|| Some((n, l["text"].as_str()?)))?
                })
            });
            let here = core_secrets::looks::secrets(name, lines);
            found.extend(here.into_iter().map(|s| (name.to_owned(), s)));
        }
        if adds || command.is_empty() {
            let v = ctx
                .invoke("git.status", json!({ "root": root }))
                .await
                .unwrap_or_default();
            let fresh = v["files"].as_array().into_iter().flatten();
            for f in fresh.filter(|f| f["untracked"] == true).take(500) {
                let name = f["path"].as_str().unwrap_or_default();
                if crate::suggest::secret(name) {
                    found.push((name.to_owned(), by_nature()));
                } else if let Some(text) = text_of(&root.join(name)) {
                    let here = core_secrets::looks::secrets(name, new_lines(&text, None));
                    found.extend(here.into_iter().map(|s| (name.to_owned(), s)));
                }
            }
        }
    }
    if found.is_empty() {
        return ok("");
    }
    let text = format!("The commit would hold secrets:\n{}", list(&found));
    if found.iter().any(|(_, s)| s.sure) {
        no(format!(
            "{text}\nTake them out first; one that was in a commit counts as known."
        ))
    } else {
        ask(text)
    }
}

/// A file such as `.env` or a key.
fn by_nature() -> Secret {
    Secret {
        line: 1,
        what: "a file that holds secrets by its nature",
        sure: false,
    }
}

// ---- after a change --------------------------------------------------------

/// The lines from the first to the last that changed, from nought.
fn changed(was: &str, now: &str) -> Option<(usize, usize)> {
    let (old, new): (Vec<&str>, Vec<&str>) = (was.lines().collect(), now.lines().collect());
    let first = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    if first == new.len() {
        return None;
    }
    let same = old[first..]
        .iter()
        .rev()
        .zip(new[first..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let last = new.len() - same;
    (last > first).then(|| (first, last - 1))
}

/// Only the lines that the agent changed: the rest would drown them in a review.
async fn format(ctx: &ModuleContext, root: &Path, files: &[PathBuf], was: &Value) -> Ran {
    let (mut done, mut trouble) = (Vec::new(), Vec::new());
    for f in files {
        let name = told(root, f);
        let Some(now) = text_of(f) else { continue };
        let mut q = json!({ "path": f });
        if let Some(old) = was[&name].as_str() {
            let Some((from, to)) = changed(old, &now) else {
                continue;
            };
            q["line"] = json!(from);
            q["end_line"] = json!(to);
        }
        let tidy = async {
            let v = ctx.invoke("lsp.format", q).await?;
            ctx.invoke("lsp.apply_edit", json!({ "edit": v["edit"] }))
                .await
        };
        match tidy.await {
            Ok(v) => {
                let new = v["files"]
                    .as_array()
                    .and_then(|l| l.first()?["text"].as_str());
                // Whatever was written meanwhile stays.
                if let Some(new) = new
                    && new != now
                    && text_of(f).as_deref() == Some(&now)
                {
                    match crate::acp::write_atomic(f, new) {
                        Ok(()) => done.push(name),
                        Err(e) => trouble.push(format!("{name}: {e}")),
                    }
                }
            }
            Err(e) => trouble.push(format!("{name}: {e}")),
        }
    }
    if done.is_empty() && !trouble.is_empty() {
        return Ran::failed(trouble.join("\n"));
    }
    if done.is_empty() {
        return ok("");
    }
    ok(format!("Formatted {}", done.join(", ")))
}

async fn problems(ctx: &ModuleContext, root: &Path, files: &[PathBuf]) -> Ran {
    let (mut found, mut trouble, mut looked) = (String::new(), Vec::new(), 0);
    for f in files.iter().filter(|f| f.is_file()) {
        let q = json!({ "path": f, "wait_ms": SERVER_WAIT_MS });
        let v = match ctx.invoke("lsp.diagnostics", q).await {
            Ok(v) => v,
            Err(e) => {
                trouble.push(format!("{}: {e}", told(root, f)));
                continue;
            }
        };
        if v["current"] == false {
            trouble.push(format!(
                "{}: the language server is not done with it",
                told(root, f)
            ));
            continue;
        }
        looked += 1;
        for d in v["diagnostics"].as_array().into_iter().flatten() {
            if d["severity"] == 1 {
                let line = d["range"]["start"]["line"].as_u64().unwrap_or(0) + 1;
                let text = d["message"].as_str().unwrap_or_default();
                let _ = writeln!(found, "{}:{line}: {text}", told(root, f));
            }
        }
    }
    if !found.is_empty() {
        return Ran {
            code: Some(1),
            ..ok(found)
        };
    }
    if looked == 0 && !trouble.is_empty() {
        return Ran::failed(trouble.join("\n"));
    }
    if looked == 0 {
        return ok("");
    }
    ok(format!(
        "No errors in {looked} changed {}",
        if looked == 1 { "file" } else { "files" }
    ))
}

/// The folder of the project a file is in.
fn project_of(f: &Path) -> Option<&Path> {
    f.ancestors().skip(1).find(|d| d.join(".git").exists())
}

/// Whether a test class is about a type, by its name.
fn named_for(test: &str, stem: &str) -> bool {
    test == format!("Test{stem}")
        || test.strip_prefix(stem).is_some_and(|rest| {
            ["Test", "Tests", "IT", "Spec", "TestCase", "ITCase"]
                .iter()
                .any(|e| rest.ends_with(e))
        })
}

/// Tests that changed, that are named after a changed type or that speak of one.
async fn tests(ctx: &ModuleContext, files: &[PathBuf]) -> Ran {
    let mut by_project: std::collections::BTreeMap<&Path, Vec<&PathBuf>> =
        std::collections::BTreeMap::new();
    for f in files {
        if let Some(p) = project_of(f) {
            by_project.entry(p).or_default().push(f);
        }
    }
    let (mut said, mut bad) = (Vec::new(), String::new());
    for (project, files) in by_project {
        let all = match ctx
            .invoke("test.discover", json!({ "path": project }))
            .await
        {
            Ok(v) => v,
            Err(e) => return Ran::failed(e.to_string()),
        };
        let stems: Vec<&str> = files
            .iter()
            .filter_map(|f| f.file_stem()?.to_str())
            .collect();
        let word = Regex::new(&format!(
            r"\b(?:{})\b",
            stems
                .iter()
                .map(|s| regex::escape(s))
                .collect::<Vec<_>>()
                .join("|")
        ));
        let Ok(word) = word else { continue };
        let mut near = Vec::new();
        let mut far = Vec::new();
        for m in all["modules"].as_array().into_iter().flatten() {
            for c in m["classes"].as_array().into_iter().flatten() {
                let (Some(id), Some(name)) = (c["id"].as_str(), c["name"].as_str()) else {
                    continue;
                };
                // Those within another run with it.
                if id.contains('$') {
                    continue;
                }
                let file = project.join(c["file"].as_str().unwrap_or_default());
                let one = json!({ "module": m["module"], "class": id });
                if files.iter().any(|f| **f == file) || stems.iter().any(|s| named_for(name, s)) {
                    near.push(one);
                } else if text_of(&file).is_some_and(|t| word.is_match(&t)) {
                    far.push(one);
                }
            }
        }
        near.extend(far);
        near.truncate(MOST_TESTS);
        if near.is_empty() {
            continue;
        }
        let classes = near.len();
        let v = match finished(ctx, project, near).await {
            Ok(v) => v,
            Err(e) => return Ran::failed(e.to_string()),
        };
        let results = v["results"].as_array().cloned().unwrap_or_default();
        let failed: Vec<&Value> = results
            .iter()
            .filter(|r| matches!(r["outcome"].as_str(), Some("failed" | "error" | "errored")))
            .collect();
        for r in failed.iter().take(10) {
            let _ = writeln!(
                bad,
                "{}#{}: {}",
                r["class"].as_str().unwrap_or_default(),
                r["name"].as_str().unwrap_or_default(),
                r["message"]
                    .as_str()
                    .or_else(|| r["exception"].as_str())
                    .unwrap_or("it failed"),
            );
        }
        if v["state"] == "stopped" {
            said.push("The tests were stopped".to_owned());
            continue;
        }
        if results.is_empty() {
            // It did not compile, or the build has a problem of its own.
            let last = |k: &str| {
                let l: Vec<&str> = v[k].as_array()?.iter().filter_map(Value::as_str).collect();
                (!l.is_empty()).then(|| l[l.len().saturating_sub(40)..].join("\n"))
            };
            let why = last("problems")
                .or_else(|| last("output"))
                .unwrap_or_default();
            if v["state"] != "build_failed" {
                return Ran::failed(format!("no test ran. {why}"));
            }
            let _ = writeln!(bad, "The build failed, no test ran:\n{why}");
        }
        said.push(format!(
            "{} of {} tests passed in {classes} {}",
            results.len() - failed.len(),
            results.len(),
            if classes == 1 { "class" } else { "classes" }
        ));
    }
    if !bad.is_empty() {
        return Ran {
            code: Some(1),
            ..ok(format!("{}\n{bad}", said.join("\n")))
        };
    }
    ok(said.join("\n"))
}

async fn finished(
    ctx: &ModuleContext,
    project: &Path,
    tests: Vec<Value>,
) -> Result<Value, plugin_sdk::PluginError> {
    let run = ctx
        .invoke("test.run", json!({ "path": project, "tests": tests }))
        .await?;
    // Whoever stops waiting stops them, too.
    struct Stop(ModuleContext, Value, bool);
    impl Drop for Stop {
        fn drop(&mut self) {
            if self.2 {
                let (ctx, id) = (self.0.clone(), self.1.clone());
                tokio::spawn(async move { ctx.invoke("test.stop", json!({ "id": id })).await });
            }
        }
    }
    let mut stop = Stop(ctx.clone(), run["id"].clone(), true);
    loop {
        let q = json!({ "id": run["id"], "wait_ms": 20_000 });
        let v = ctx.invoke("test.status", q).await?;
        if v["state"] != "running" {
            stop.2 = false;
            return Ok(v);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn long(ctx: &ModuleContext, data: &Value) -> Ran {
    let seconds = data["seconds"].as_u64().unwrap_or(0);
    if seconds < LONG_SECONDS {
        return ok("");
    }
    let minutes = seconds / 60;
    let what = json!({
        "chat": data["session"], "title": data["title"], "minutes": minutes,
        "ended": data["ended"],
    });
    match ctx.tell(LONG_DONE, what) {
        Ok(()) => ok(format!("Told you after {minutes} minutes")),
        Err(e) => Ran::failed(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_the_lines_that_changed_are_meant() {
        assert_eq!(changed("a\nb\nc\nd", "a\nx\ny\nd"), Some((1, 2)));
        assert_eq!(changed("a\nb", "a\nb"), None);
        assert_eq!(changed("a\nb\nc", "a\nc"), None);
        assert_eq!(changed("a", "a\nb"), Some((1, 1)));
        assert_eq!(new_lines("a\nb\na", Some("a")), [(2, "b")]);
    }

    #[test]
    fn a_test_is_known_by_the_name_of_what_it_tests() {
        assert!(named_for("PriceTest", "Price") && named_for("PriceRoundingIT", "Price"));
        assert!(named_for("TestPrice", "Price") && !named_for("PriceList", "Price"));
    }

    #[test]
    fn the_words_of_a_commit_are_found() {
        let of = |line: &str| {
            let l = Line::of(line);
            let g = commits(&l).next().unwrap();
            words_of(Path::new("/"), &l, &g)
        };
        assert_eq!(
            of("git commit -am 'x: y' -m more").as_deref(),
            Some("x: y\n\nmore")
        );
        assert_eq!(of("git commit --message=a").as_deref(), Some("a"));
        assert_eq!(
            of("git commit -F - <<EOF\nhey\nEOF").as_deref(),
            Some("hey")
        );
        assert_eq!(of("git commit --amend --no-edit"), None);
        assert_eq!(of("git commit -m \"$(date)\""), None);
    }
}
