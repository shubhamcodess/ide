//! What each agent is told of how to work (ADR-0130): the person's own
//! instructions beside the files of the organisation, the workspace and the
//! project, for just the agents and places chosen (ADR-0129), and never twice
//! to one that reads a file by itself.

use std::path::{Path, PathBuf};

use plugin_sdk::{Audience, ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use yaml_rust2::{Yaml, YamlLoader};

use crate::instructions::{self, Layer, Level, Merged};
use crate::kinds::Vendor;
use crate::peer::fail;
use crate::ready::{self, Said};
use crate::serve::Place;
use crate::session::{own_dir, put_own};

/// Whether the person's own count, and the files of projects and workspaces.
const OWN: &str = "ai.instructions.own";
const PROJECTS: &str = "ai.instructions.from_projects";
const CHANGED: &str = "ai.rules.changed";
/// The file of a project that all agents share.
const SHARED: &str = "AGENTS.md";
/// The first of these that a project has is told.
const OF_PROJECT: [&str; 5] = [
    SHARED,
    ".ide/agent.md",
    "CLAUDE.md",
    ".claude/CLAUDE.md",
    ".github/copilot-instructions.md",
];
const LONGEST: usize = 64 * 1024;
const TITLE: usize = 100;

type R<T> = Result<T, PluginError>;

/// One instruction of the person, or of the organisation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Rule {
    /// The name of its file, without the ending; empty for a new one.
    pub(crate) id: String,
    title: String,
    text: String,
    off: bool,
    #[serde(flatten)]
    whom: Audience,
    /// Only for work on files like these, such as `*.java`.
    files: Vec<String>,
    /// Why its head cannot be read. It is for nobody then.
    #[serde(skip_deserializing)]
    problem: Option<String>,
    #[serde(skip_deserializing)]
    path: PathBuf,
}

/// The head between two lines of `---`, and what follows it.
fn head(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches('\u{feff}');
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

fn words(y: &Yaml) -> Result<Vec<String>, String> {
    match y {
        Yaml::BadValue | Yaml::Null => Ok(Vec::new()),
        Yaml::Array(a) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "a list in its head holds something else than words".to_owned())
            })
            .collect(),
        _ => Err("`agents`, `projects` and `files` are lists".to_owned()),
    }
}

impl Rule {
    fn read(path: &Path) -> Option<Self> {
        let id = path.file_stem()?.to_string_lossy().into_owned();
        let whole = instructions::read(path)?;
        let mut r = Self {
            title: id.clone(),
            id,
            path: path.to_owned(),
            ..Self::default()
        };
        let Some((h, body)) = head(&whole) else {
            r.text = whole;
            return Some(r);
        };
        body.trim().clone_into(&mut r.text);
        if let Err(e) = r.take(h) {
            r.problem = Some(e);
        }
        Some(r)
    }

    fn take(&mut self, h: &str) -> Result<(), String> {
        let doc =
            YamlLoader::load_from_str(h).map_err(|e| format!("its head cannot be read: {e}"))?;
        let Some(doc) = doc.first() else {
            return Ok(());
        };
        if let Some(t) = doc["title"].as_str() {
            t.trim().clone_into(&mut self.title);
        }
        self.off = match &doc["on"] {
            Yaml::BadValue => false,
            Yaml::Boolean(b) => !b,
            _ => return Err("`on` is true or false".to_owned()),
        };
        self.whom.agents = words(&doc["agents"])?;
        self.whom.projects = words(&doc["projects"])?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        self.files = words(&doc["files"])?;
        Ok(())
    }

    /// As it is kept: a text in JSON is one in YAML too.
    fn whole(&self) -> String {
        let mut out = format!("---\ntitle: {}\n", json!(self.title));
        if self.off {
            out.push_str("on: false\n");
        }
        for (key, list) in [
            ("agents", json!(self.whom.agents)),
            ("projects", json!(self.whom.projects)),
            ("files", json!(self.files)),
        ] {
            if list.as_array().is_some_and(|l| !l.is_empty()) {
                out.push_str(&format!("{key}: {list}\n"));
            }
        }
        out.push_str(&format!("---\n\n{}\n", self.text.trim()));
        out
    }

    fn reaches(&self, who: &Who<'_>) -> bool {
        self.problem.is_none() && !self.off && self.whom.reaches(who.agent, who.kind, who.roots)
    }

    /// One section by its title, whatever headings are in it.
    fn section(&self) -> String {
        let when = if self.files.is_empty() {
            String::new()
        } else {
            format!(
                "(For work on files like {}.)\n\n",
                self.files
                    .iter()
                    .map(|f| format!("`{f}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        format!("## {}\n{when}{}", self.title, lower(&self.text))
    }
}

/// Second headings one step lower, so that a text stays one section.
fn lower(text: &str) -> String {
    let mut fence = false;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
        }
        if !fence && (line.starts_with("## ") || line.starts_with("# ")) {
            out.push_str(if line.starts_with("# ") { "##" } else { "#" });
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The files of a folder, by name.
fn all_in(dir: &Path) -> Vec<Rule> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    files.sort();
    files.iter().filter_map(|p| Rule::read(p)).collect()
}

/// Those in these files of a plugin.
pub(crate) fn of_plugin(dir: &Path, at: &[String]) -> Vec<Rule> {
    at.iter().filter_map(|a| Rule::read(&dir.join(a))).collect()
}

pub(crate) fn changed(ctx: &ModuleContext) {
    let _ = ctx.tell(CHANGED, json!({}));
}

fn place(ctx: &ModuleContext, of: &str) -> R<PathBuf> {
    ctx.data_dir("settings")
        .map(|d| d.join("instructions").join(of))
        .ok_or_else(|| fail("there is no folder for instructions"))
}

fn own(ctx: &ModuleContext) -> Vec<Rule> {
    place(ctx, "own").map(|d| all_in(&d)).unwrap_or_default()
}

/// Those of the person with these ids as files for others: for everyone, and on.
pub(crate) fn to_give(ctx: &ModuleContext, ids: &[String]) -> Vec<(String, String)> {
    own(ctx)
        .into_iter()
        .filter(|r| ids.contains(&r.id) && r.problem.is_none())
        .map(|r| {
            let r = Rule {
                off: false,
                whom: plugin_sdk::Audience::default(),
                ..r
            };
            (r.id.clone(), r.whole())
        })
        .collect()
}

/// Who is told, and where they work.
pub(crate) struct Who<'a> {
    agent: &'a str,
    kind: &'a str,
    roots: &'a [PathBuf],
}

/// Whether an agent of this kind reads this file of the folder it works in by
/// itself, as its maker says (read 2026-12-28). Where that depends on its
/// version or on other files, it is told: twice is better than never.
fn reads(kind: &str, root: &Path, file: &str) -> bool {
    match Vendor::named(kind) {
        Some(Vendor::Codex | Vendor::Bob) => file == SHARED,
        Some(Vendor::Copilot) => file != ".ide/agent.md",
        Some(Vendor::Claude) => {
            let its = ["CLAUDE.md", ".claude/CLAUDE.md"];
            its.contains(&file)
                || (file == SHARED
                    && its.iter().any(|f| {
                        instructions::read(&root.join(f)).is_some_and(|t| {
                            t.split_whitespace().any(|w| {
                                matches!(w, "@AGENTS.md" | "@./AGENTS.md" | "@../AGENTS.md")
                            })
                        })
                    }))
        }
        _ => false,
    }
}

fn of_project(root: &Path) -> Option<(&'static str, PathBuf, String)> {
    OF_PROJECT.iter().find_map(|f| {
        let path = root.join(f);
        instructions::read(&path).map(|t| (*f, path, t))
    })
}

fn said(ctx: &ModuleContext, key: &str) -> bool {
    ctx.setting(key).and_then(|v| v.as_bool()).unwrap_or(true)
}

/// All that this agent is told in these folders.
pub(crate) fn merged(
    ctx: &ModuleContext,
    agent: &str,
    roots: &[PathBuf],
    workspace: Option<&Path>,
    session: Option<&str>,
    ready: &Said,
) -> Merged {
    let who = Who {
        agent,
        kind: crate::providers::kind_of(ctx, agent),
        roots,
    };
    let layer = |level, path: PathBuf, text| Layer {
        level,
        path: Some(path),
        text,
        itself: false,
    };
    // Without an agent all of them are shown.
    let its = |r: &Rule| {
        if agent.is_empty() {
            r.problem.is_none() && !r.off && plugin_sdk::reaches_place(&r.whom.projects, roots)
        } else {
            r.reaches(&who)
        }
    };
    let mut layers = Vec::new();
    for r in place(ctx, "org").map(|d| all_in(&d)).unwrap_or_default() {
        if let Some(p) = &r.problem {
            // A mistake there must not take a rule away.
            tracing::warn!(path = %r.path.display(), problem = %p, "told to every agent");
        }
        if r.problem.is_some() || its(&r) {
            layers.push(layer(Level::Org, r.path, r.text));
        }
    }
    if said(ctx, OWN) || ctx.setting_locked(ready::RULES) {
        layers.extend(ready.layers(agent, who.kind, roots));
    }
    if said(ctx, OWN) {
        for r in own(ctx).into_iter().filter(its) {
            layers.push(layer(Level::Own, r.path.clone(), r.section()));
        }
    }
    if said(ctx, OWN) {
        for p in crate::plugins::live(ctx) {
            let here = if agent.is_empty() {
                plugin_sdk::reaches_place(&p.whom.projects, roots)
            } else {
                p.whom.reaches(agent, who.kind, roots)
            };
            let on = |r: &Rule| here && p.has(&format!("text:{}", r.id)) && its(r);
            for r in of_plugin(&p.dir, &p.seen.texts_at).into_iter().filter(on) {
                let text = crate::plugins::placed_in(&r.section(), &p.dir);
                layers.push(layer(Level::Own, r.path.clone(), text));
            }
        }
    }
    let first = roots.first();
    let projects = said(ctx, PROJECTS);
    if projects {
        if let Some((path, text)) =
            instructions::of_workspace(workspace, first.map(PathBuf::as_path))
        {
            layers.push(layer(Level::Workspace, path, text));
        }
        if let Some((root, (file, path, text))) = first.and_then(|r| Some((r, of_project(r)?))) {
            layers.push(Layer {
                itself: reads(who.kind, root, file),
                ..layer(Level::Repo, path, text)
            });
        }
    }
    if let Some(text) = session.filter(|t| !t.trim().is_empty()) {
        layers.push(Layer {
            level: Level::Session,
            path: None,
            text: text.to_owned(),
            itself: false,
        });
    }
    let mut all = instructions::merge(&layers);
    // An agent looks in the folder it works in only: what the other projects of
    // a session say is told, each for its own files.
    if projects {
        for root in roots.iter().skip(1) {
            if let Some((_, path, text)) = of_project(root) {
                all.beside(root, &path, &text, lower);
            }
        }
    }
    all
}

/// What stands around it.
pub(crate) fn around(text: &str, again: bool) -> String {
    let rules = crate::session::RULES;
    if text.is_empty() {
        return format!(
            "{rules} (from the IDE):\n\nThe instructions from before do not count any more."
        );
    }
    let more = if again {
        "; they changed, and take the place of the earlier ones"
    } else {
        ""
    };
    format!(
        "{rules} (from the user, their organisation, workspace and repository; follow them{more}):\n\n{text}"
    )
}

// ---- what an agent brings --------------------------------------------------

/// An instruction an agent wrote; without a title it is a whole `AGENTS.md`.
pub(crate) struct New {
    title: String,
    text: String,
}

impl New {
    pub(crate) fn of(title: &str, text: &str) -> Result<Self, String> {
        let title = title.trim_start_matches('#').trim();
        if text.trim().is_empty() || text.len() > LONGEST {
            return Err("it has no text, or one of more than 64 KB".to_owned());
        }
        if title.contains('\n') || title.chars().count() > TITLE {
            return Err("its title is one short line".to_owned());
        }
        Ok(Self {
            title: title.to_owned(),
            text: text.trim().to_owned(),
        })
    }

    pub(crate) fn whole_file(&self) -> bool {
        self.title.is_empty()
    }
}

fn named(ctx: &ModuleContext, title: &str) -> Option<Rule> {
    own(ctx)
        .into_iter()
        .find(|r| instructions::same(&r.title, title))
}

pub(crate) fn has(ctx: &ModuleContext, n: &New) -> bool {
    !n.whole_file() && named(ctx, &n.title).is_some()
}

/// How the answer for the project reads, and what is to know before it.
pub(crate) fn in_file(root: Option<&Path>, n: &New) -> (String, String) {
    let there = root.and_then(|r| instructions::read(&r.join(SHARED)));
    let into = format!("Into {SHARED}, shared");
    match there {
        None => (into, String::new()),
        Some(t) if n.whole_file() => (
            format!("Replace {SHARED}"),
            format!(
                "\nIt takes the place of all of {SHARED}, which has {} lines now.",
                t.lines().count()
            ),
        ),
        Some(t) if part_of(&t, &n.title).is_some() => (
            into,
            format!("\n{SHARED} has this heading: there, its text would be replaced."),
        ),
        Some(_) => (into, String::new()),
    }
}

/// Where the section of this heading is, from its line to the next one.
fn part_of(text: &str, title: &str) -> Option<std::ops::Range<usize>> {
    let (mut at, mut from, mut fence) = (0, None, false);
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
        }
        let ends = line.starts_with("# ") || line.starts_with("## ");
        if !fence && ends {
            if let Some(f) = from {
                return Some(f..at);
            }
            if line
                .strip_prefix("## ")
                .is_some_and(|h| instructions::same(h, title))
            {
                from = Some(at);
            }
        }
        at += line.len();
    }
    from.map(|f| f..at)
}

/// The file with this section in it: in place of the one there, or at the end.
fn with_part(text: &str, title: &str, body: &str) -> String {
    let part = format!("## {title}\n\n{}\n", lower(body).trim_end());
    let (before, after) = match part_of(text, title) {
        Some(r) => (&text[..r.start], &text[r.end..]),
        None => (text, ""),
    };
    let mut out = before.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&part);
    if !after.trim().is_empty() {
        out.push('\n');
        out.push_str(after);
    }
    if text.contains("\r\n") {
        out = out.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    out
}

/// A file of the project that agents are told; empty where there is none.
fn old_text(at: &Path, name: &str) -> Result<String, String> {
    match std::fs::read_to_string(at) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{name}: {e}")),
    }
}
/// Writes it; says where.
fn write_shared(
    ctx: &ModuleContext,
    root: &Path,
    name: &str,
    new: &str,
) -> Result<PathBuf, String> {
    let at = root.join(name);
    // A link of the project stays one: what it leads to is written.
    let real = at.canonicalize().unwrap_or_else(|_| at.clone());
    let inside = root.canonicalize().map_err(|e| e.to_string())?;
    if !real.starts_with(&inside) && real != at {
        return Err(format!("{name} leads out of the project"));
    }
    let part = real.with_extension("md.new");
    std::fs::write(&part, new)
        .and_then(|()| std::fs::rename(&part, &real))
        .map_err(|e| format!("{name}: {e}"))?;
    let _ = ctx.tell(CHANGED, json!({}));
    Ok(real)
}

pub(crate) fn write(ctx: &ModuleContext, n: &New, place: &Place) -> Result<String, String> {
    if let Place::Project(root) = place {
        let old = old_text(&root.join(SHARED), SHARED)?;
        let new = if n.whole_file() {
            format!("{}\n", n.text)
        } else {
            with_part(&old, &n.title, &n.text)
        };
        let real = write_shared(ctx, root, SHARED, &new)?;
        return Ok(format!(
            "Written to {}; it counts from the next message on.",
            real.display()
        ));
    }
    let mut r = named(ctx, &n.title).unwrap_or_else(|| Rule {
        title: n.title.clone(),
        whom: Audience {
            projects: match place {
                Place::Here(root) => vec![root.clone()],
                _ => Vec::new(),
            },
            ..Audience::default()
        },
        ..Rule::default()
    });
    r.text.clone_from(&n.text);
    save(ctx, r).map_err(|e| e.to_string())?;
    Ok("Kept; it counts from the next message on.".to_owned())
}

// ---- a line for the team ----------------------------------------------------

/// The headings that a line can go below.
fn headings(text: &str) -> Vec<String> {
    let mut fence = false;
    text.lines()
        .filter_map(|l| {
            let t = l.trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                fence = !fence;
            }
            let h = l.strip_prefix("## ").filter(|_| !fence)?;
            let h = h.trim().trim_end_matches('#').trim();
            (!h.is_empty()).then(|| h.to_owned())
        })
        .collect()
}

/// The file with one more point in this section: at the end of the section's
/// own points, before headings below it. All else stays letter by letter.
fn with_line(text: &str, title: &str, line: &str) -> String {
    let Some(at) = part_of(text, title) else {
        return with_part(text, title, &format!("- {line}"));
    };
    let mut fence = false;
    let (mut end, mut from) = (at.end, at.start);
    for l in text[at.clone()].split_inclusive('\n') {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
        }
        if !fence && l.starts_with("###") {
            end = from;
            break;
        }
        from += l.len();
    }
    let (head, rest) = text.split_at(at.start + text[at.start..end].trim_end().len());
    let own = &head[at.start..];
    let last = own
        .lines()
        .rev()
        .find(|l| !l.starts_with(char::is_whitespace));
    let sign = last.and_then(|l| ["- ", "* ", "+ "].into_iter().find(|s| l.starts_with(s)));
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // A point after others, or the first one after a paragraph or the heading.
    let gap = if sign.is_some() { "" } else { nl };
    let rest = if rest.is_empty() { nl } else { rest };
    format!("{head}{nl}{gap}{}{line}{rest}", sign.unwrap_or("- "))
}

#[derive(Deserialize)]
struct Line {
    root: PathBuf,
    /// The heading; a new one comes at the end.
    title: String,
    line: String,
    /// The file as the person saw it: then it is written.
    #[serde(default)]
    was: Option<String>,
}
/// Puts one line into the file that all agents of a project are told, or only
/// shows how it would be. The change is left in the working copy.
fn line(ctx: &ModuleContext, p: Value) -> R<Value> {
    let q: Line = serde_json::from_value(p).map_err(|e| fail(e.to_string()))?;
    let line = q.line.split_whitespace().collect::<Vec<_>>().join(" ");
    let New { title, .. } = New::of(&q.title, &line).map_err(fail)?;
    if title.is_empty() {
        return Err(fail("it needs a heading"));
    }
    // The one that counts here; a new one beside it would take its place.
    let name = of_project(&q.root).map_or(SHARED, |(name, _, _)| name);
    let at = q.root.join(name);
    let before = old_text(&at, name).map_err(fail)?;
    if before.len() as u64 >= instructions::MAX_FILE_BYTES {
        return Err(fail(format!("{name} is too long")));
    }
    let is = |l: &str| l.trim_start_matches(['-', '*', '+', ' ']).trim() == line;
    if before.lines().any(is) {
        return Err(fail(format!("{name} has this line already")));
    }
    let after = with_line(&before, &title, &line);
    if let Some(was) = &q.was {
        if *was != before {
            return Err(fail(format!("{name} has changed meanwhile; look again")));
        }
        write_shared(ctx, &q.root, name, &after).map_err(fail)?;
    }
    Ok(json!({
        "name": name, "path": at, "headings": headings(&before), "before": before, "after": after,
        "line": line,
    }))
}

// ---- what the page does ----------------------------------------------------

fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "instruction".to_owned()
    } else {
        out.to_owned()
    }
}

/// Keeps one: a new one gets a file of its own, a known one keeps its file.
fn save(ctx: &ModuleContext, mut r: Rule) -> R<String> {
    let New { title, text } = New::of(&r.title, &r.text).map_err(fail)?;
    if title.is_empty() {
        return Err(fail("it needs a title"));
    }
    (r.title, r.text) = (title, text);
    r.files.retain(|f| !f.trim().is_empty());
    let dir = place(ctx, "own")?;
    let known = own(ctx);
    if r.id.is_empty() {
        let first = slug(&r.title);
        r.id = (1..)
            .map(|n| {
                if n == 1 {
                    first.clone()
                } else {
                    format!("{first}-{n}")
                }
            })
            .find(|id| !dir.join(format!("{id}.md")).exists())
            .unwrap_or_default();
    } else if !known.iter().any(|k| k.id == r.id) {
        return Err(fail("this instruction is gone"));
    }
    own_dir(&dir)
        .and_then(|()| put_own(&dir.join(format!("{}.md", r.id)), r.whole().as_bytes()))
        .map_err(|e| fail(format!("it could not be kept: {e}")))?;
    let _ = ctx.tell(CHANGED, json!({}));
    Ok(r.id)
}

#[derive(Debug, Default, Deserialize)]
struct Ask {
    #[serde(default)]
    roots: Vec<PathBuf>,
    #[serde(default)]
    workspace: Option<PathBuf>,
    #[serde(default)]
    id: String,
    #[serde(default)]
    rule: Option<Rule>,
    /// Read what those of the IDE say here that are off, too.
    #[serde(default)]
    texts: bool,
}

/// The commands `ai.rules.*` of the window.
pub(crate) async fn command(ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
    if command == "ai.rules.line" {
        return line(ctx, p);
    }
    let q: Ask = serde_json::from_value(p).map_err(|e| fail(e.to_string()))?;
    match command {
        "ai.rules.list" => {
            let ready = ready::said(ctx, &q.roots).await;
            let listed = ready::rules_listed(ctx, &q.roots, q.texts).await;
            let told: Vec<Value> = crate::providers::agents(|k| ctx.setting(k))
                .iter()
                .map(|p| {
                    let m = merged(ctx, &p.id, &q.roots, q.workspace.as_deref(), None, &ready);
                    json!({
                        "agent": p.id,
                        "letters": m.text().chars().count(),
                        "itself": m.itself(),
                    })
                })
                .collect();
            let plugins: Vec<Value> = crate::plugins::live(ctx)
                .iter()
                .filter(|p| !p.seen.texts_at.is_empty())
                .map(|p| {
                    let all = of_plugin(&p.dir, &p.seen.texts_at);
                    let on: Vec<bool> = all
                        .iter()
                        .map(|r| p.has(&format!("text:{}", r.id)))
                        .collect();
                    json!({ "name": p.name, "title": p.seen.title, "rules": all, "on": on })
                })
                .collect();
            Ok(
                json!({ "own": own(ctx), "plugins": plugins, "told": told, "ready": listed, "counts": said(ctx, OWN) }),
            )
        }
        "ai.rules.save" => {
            let r = q.rule.ok_or_else(|| fail("`rule` is missing"))?;
            Ok(json!({ "id": save(ctx, r)? }))
        }
        "ai.rules.remove" => {
            let r = own(ctx)
                .into_iter()
                .find(|r| r.id == q.id)
                .ok_or_else(|| fail("this instruction is gone"))?;
            std::fs::remove_file(&r.path)
                .map_err(|e| fail(format!("it could not be removed: {e}")))?;
            let _ = ctx.tell(CHANGED, json!({}));
            Ok(json!({}))
        }
        other => Err(fail(format!("unknown command `{other}`"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_is_kept_as_a_file_one_can_write_by_hand() {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().join("java-style.md");
        let r = Rule {
            id: "java-style".into(),
            title: "Java: \"style\"".into(),
            text: "Use records.\n\n## Names\nShort.".into(),
            off: true,
            whom: Audience {
                agents: vec!["kind:claude".into()],
                projects: vec!["/w/shop".into()],
            },
            files: vec!["*.java".into(), "*.kt".into()],
            problem: None,
            path: at.clone(),
        };
        std::fs::write(&at, r.whole()).unwrap();
        assert_eq!(Rule::read(&at).unwrap(), r);
        assert_eq!(
            r.section(),
            "## Java: \"style\"\n(For work on files like `*.java`, `*.kt`.)\n\nUse records.\n\n### Names\nShort.\n"
        );
        // By hand, without a head; and with one that is wrong.
        std::fs::write(&at, "Just words.\n").unwrap();
        let r = Rule::read(&at).unwrap();
        assert_eq!((r.title.as_str(), r.problem), ("java-style", None));
        std::fs::write(&at, "---\nagents: claude\n---\nx").unwrap();
        assert!(Rule::read(&at).unwrap().problem.is_some());
        assert_eq!(slug("  Größe & Style! "), "gr-e-style");
        assert_eq!(slug("日本"), "instruction");
    }

    #[test]
    fn a_section_of_a_file_is_put_in_its_place() {
        let t = "# Shop\n\n## Tests\nold\n```\n## no heading\n```\n\n## Style\nTabs.\n";
        assert_eq!(
            with_part(t, "tests", "JUnit.\n## Kotlin\nKotest."),
            "# Shop\n\n## tests\n\nJUnit.\n### Kotlin\nKotest.\n\n## Style\nTabs.\n"
        );
        assert_eq!(
            with_part("# Shop\r\n", "New", "a"),
            "# Shop\r\n\r\n## New\r\n\r\na\r\n"
        );
        assert_eq!(with_part("", "New", "a"), "## New\n\na\n");
    }

    #[test]
    fn a_line_comes_to_the_others_of_its_section() {
        let t = "# Shop\n\n## Tests\n\nHow we test.\n\n* JUnit 5\n  and no other.\n\n### Slow ones\n- tagged\n\n## Style\nTabs.\n";
        assert_eq!(headings(t), ["Tests", "Style"]);
        assert_eq!(
            with_line(t, "tests", "AssertJ"),
            t.replace("no other.\n", "no other.\n* AssertJ\n")
        );
        assert_eq!(
            with_line(t, "Style", "Records"),
            t.replace("Tabs.\n", "Tabs.\n\n- Records\n")
        );
        // A new heading at the end; an empty file; no line end; of Windows.
        assert_eq!(
            with_line(t, "Decisions", "Cents"),
            format!("{t}\n## Decisions\n\n- Cents\n")
        );
        assert_eq!(with_line("", "Code", "a"), "## Code\n\n- a\n");
        assert_eq!(
            with_line("## Code\n- a", "Code", "b"),
            "## Code\n- a\n- b\n"
        );
        assert_eq!(
            with_line("## Code\r\n- a\r\n\r\n## B\r\n", "Code", "b"),
            "## Code\r\n- a\r\n- b\r\n\r\n## B\r\n"
        );
        assert_eq!(with_line("## Code\n", "Code", "b"), "## Code\n\n- b\n");
    }

    #[test]
    fn what_an_agent_reads_itself_is_known() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert!(reads("codex", root, "AGENTS.md") && !reads("codex", root, "CLAUDE.md"));
        assert!(reads("copilot", root, "CLAUDE.md") && !reads("other", root, "AGENTS.md"));
        assert!(!reads("claude", root, "AGENTS.md"));
        std::fs::write(root.join("CLAUDE.md"), "Notes\n\n@AGENTS.md\n").unwrap();
        assert!(reads("claude", root, "AGENTS.md"));
    }
}
