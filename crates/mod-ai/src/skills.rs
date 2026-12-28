//! Skills (ADR-0118): folders with a `SKILL.md` in the open format of Agent
//! Skills, from the projects of a session or the person's own. Every agent
//! can use every skill: it is told their names and what each is for, and reads
//! one with a tool of ours when a task asks for it, or gets it when the person
//! picks it. Nothing is written into the folders of the agents.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use plugin_sdk::{Audience, ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use yaml_rust2::{Yaml, YamlLoader};

use crate::kinds::Vendor;
use crate::peer::fail;
use crate::serve::Place;
use crate::session::{Piece, own_dir, put_own};

/// The tools of this group read skills.
pub(crate) const GROUP: &str = "skills";
/// Names of skills that agents do not get.
const OFF: &str = "ai.skills.off";
/// Names of skills that count for every message (ADR-0123).
const ALWAYS: &str = "ai.skills.always";
/// For whom a skill is, by its name; all others are for every agent (ADR-0129).
const FOR: &str = "ai.skills.for";
/// Whether those of projects are read, and those of other tools shown.
const PROJECTS: &str = "ai.skills.from_projects";
const OTHERS: &str = "ai.skills.from_tools";
/// `ask` once for each skill with programs, or `never` use one.
const PROGRAMS: &str = "ai.skills.programs";
/// How many are told with their purpose at the start.
const AT_START: &str = "ai.skills.at_start";
const CHANGED: &str = "ai.skills.changed";
const FILE: &str = "SKILL.md";
/// What the person agreed to: the sums of contents.
const YES: &str = "skills.json";
/// From a folder, an archive or an address the person named.
const BROUGHT: &str = "brought";
/// Where projects keep them.
const PROJECT: &[&str] = &[".claude/skills", ".agents/skills", ".github/skills"];
/// Where other tools keep the person's.
const TOOLS: &[(&str, &str)] = &[
    ("Claude Code", ".claude/skills"),
    ("Copilot", ".copilot/skills"),
    ("Codex", ".codex/skills"),
    ("Several agents", ".agents/skills"),
    ("Cursor", ".cursor/skills"),
    ("Gemini", ".gemini/skills"),
];
/// Those that come with the IDE, with their files.
const OURS: &[(&str, &[(&str, &str)])] = &[
    (
        "telegraph",
        &[(FILE, include_str!("../skills/telegraph/SKILL.md"))],
    ),
    (
        "panels",
        &[(FILE, include_str!("../skills/panels/SKILL.md"))],
    ),
    (
        "kubernetes",
        &[(FILE, include_str!("../skills/kubernetes/SKILL.md"))],
    ),
    (
        "git",
        &[
            (FILE, include_str!("../skills/git/SKILL.md")),
            (
                "references/commits.md",
                include_str!("../skills/git/references/commits.md"),
            ),
            (
                "references/branches.md",
                include_str!("../skills/git/references/branches.md"),
            ),
            (
                "references/finding.md",
                include_str!("../skills/git/references/finding.md"),
            ),
            (
                "references/recovery.md",
                include_str!("../skills/git/references/recovery.md"),
            ),
            (
                "references/pull-requests.md",
                include_str!("../skills/git/references/pull-requests.md"),
            ),
            (
                "references/repositories.md",
                include_str!("../skills/git/references/repositories.md"),
            ),
        ],
    ),
];
/// What an agent finds by itself in the project it was started in: it is not
/// told of these a second time.
const fn finds(vendor: Vendor) -> &'static [&'static str] {
    match vendor {
        Vendor::Claude => &[".claude/skills"],
        Vendor::Codex => &[".agents/skills"],
        Vendor::Copilot => PROJECT,
        _ => &[],
    }
}
/// Bounds, so that a stray folder does not stop a session.
const MOST_SKILLS: usize = 300;
const MOST_FILES: usize = 500;
const MOST_BYTES: u64 = 20 * 1024 * 1024;
const MOST_TEXT: u64 = 256 * 1024;
/// A reminder goes with every message, so it is short.
const REMINDS: usize = 300;
/// So many are told with their purpose unless the settings say another number; the rest is found with the tool.
const TOLD: usize = 60;
/// How much of what a skill says about itself is told at the start.
const ABOUT: usize = 200;
/// Files that are read, not run.
const PLAIN: &[&str] = &[
    "md",
    "markdown",
    "txt",
    "json",
    "yaml",
    "yml",
    "toml",
    "xml",
    "xsd",
    "xsl",
    "csv",
    "tsv",
    "html",
    "css",
    "svg",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "webp",
    "pdf",
    "properties",
    "tmpl",
    "template",
];

type R<T> = Result<T, PluginError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum From {
    Project,
    Own,
    /// It is a part of a plugin.
    Plugin,
    /// It comes with the IDE.
    Ide,
    Tool,
}

/// How a skill stands for the sessions of these projects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stands {
    On,
    Off,
    /// It has programs the person has not agreed to, in just this form.
    Asks,
    /// It has programs, and the settings use none with programs.
    Barred,
    /// Another one with the same name goes before it.
    Behind,
    /// It is only in another tool.
    Elsewhere,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Skill {
    /// The one word an agent and a person call it by.
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) from: From,
    /// The tool it was found in.
    of: String,
    root: Option<PathBuf>,
    dir: PathBuf,
    /// Its files beside `SKILL.md`, below its folder.
    files: Vec<String>,
    /// Some of them can be run.
    programs: Vec<String>,
    /// What is wrong with its form.
    problem: Option<String>,
    sum: String,
    stands: Stands,
    /// Made to be on for a whole session: it has a line to remind of it.
    lasting: bool,
    /// The settings have it on in every session.
    always: bool,
    /// For which agents, and where.
    #[serde(rename = "for")]
    whom: Audience,
    /// The folder of the plugin it is a part of, and for whom that one is.
    #[serde(skip)]
    plugin: Option<(PathBuf, Audience)>,
}

impl Skill {
    fn reaches(&self, agent: &str, kind: &str, roots: &[PathBuf]) -> bool {
        self.whom.reaches(agent, kind, roots)
            && self
                .plugin
                .as_ref()
                .is_none_or(|(_, w)| w.reaches(agent, kind, roots))
    }
}

/// The head of a `SKILL.md` and the words below it.
pub(crate) fn head(text: &str) -> Result<(Option<String>, Option<String>, &str), String> {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return Err("it does not begin with a head between two lines of `---`".to_owned());
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            let doc = YamlLoader::load_from_str(&rest[..at])
                .map_err(|e| format!("its head cannot be read: {e}"))?;
            let Some(Yaml::Hash(h)) = doc.into_iter().next() else {
                return Err("its head is empty".to_owned());
            };
            let word = |k: &str| {
                h.get(&Yaml::String(k.to_owned()))
                    .and_then(Yaml::as_str)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            };
            let body = &rest[at + line.len()..];
            return Ok((word("name"), word("description"), body));
        }
        at += line.len();
    }
    Err("its head does not end: a line of `---` is missing".to_owned())
}

/// The line that is said again with each message while a skill is always on:
/// `reminder` below `metadata`, where the format leaves room for such things.
fn reminder(text: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let doc = text.strip_prefix("---\n")?.split("\n---").next()?;
    let doc = YamlLoader::load_from_str(doc).ok()?.into_iter().next()?;
    let line = doc["metadata"]["reminder"].as_str()?;
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then(|| line.chars().take(REMINDS).collect())
}

/// Whether a name is one of the format: small letters, digits and hyphens.
pub(crate) fn good_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

fn problem(folder: &str, name: Option<&str>, about: Option<&str>) -> Option<String> {
    let Some(name) = name else {
        return Some("it has no `name`; its folder is taken for it".to_owned());
    };
    if !good_name(name) {
        return Some(
            "its name may have small letters, digits and single hyphens only, at most 64"
                .to_owned(),
        );
    }
    if name != folder {
        return Some(format!("its folder is named `{folder}`, not `{name}`"));
    }
    match about {
        None => Some("it has no `description`: an agent cannot know when it is of use".to_owned()),
        Some(a) if a.chars().count() > 1024 => {
            Some("its `description` is longer than 1024 letters".to_owned())
        }
        Some(_) => None,
    }
}

/// Everything in a folder, below it. Links are not followed.
fn files_in(dir: &Path) -> Result<Vec<String>, String> {
    files_of(dir, MOST_FILES, MOST_BYTES)
}

pub(crate) fn files_of(
    dir: &Path,
    most_files: usize,
    most_bytes: u64,
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    let mut bytes = 0;
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let path = e.path();
            let Ok(kind) = e.file_type() else { continue };
            if e.file_name() == ".git" || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                todo.push(path);
                continue;
            }
            bytes += e.metadata().map_or(0, |m| m.len());
            if out.len() >= most_files || bytes > most_bytes {
                return Err(format!(
                    "it is too large: at most {most_files} files and {} MB",
                    most_bytes / 1024 / 1024
                ));
            }
            if let Ok(p) = path.strip_prefix(dir) {
                out.push(p.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    Ok(out)
}

pub(crate) fn runs(dir: &Path, file: &str) -> bool {
    let at = dir.join(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(&at).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    match at.extension().and_then(|e| e.to_str()) {
        Some(e) => !PLAIN.contains(&e.to_ascii_lowercase().as_str()),
        // `LICENSE` and the like.
        None => std::fs::read(&at).is_ok_and(|b| b.starts_with(b"#!") || b.contains(&0)),
    }
}

/// One sum over names and contents: another byte is another skill.
pub(crate) fn sum_of(dir: &Path, files: &[String]) -> std::io::Result<String> {
    let mut all = String::new();
    for f in files {
        let sum = core_fetch::sha256_file(&dir.join(f))?;
        all.push_str(&format!("{sum} {f}\n"));
    }
    Ok(core_fetch::sha256_bytes(all.as_bytes()))
}

/// Reads a skill; `None` when the folder is none.
fn read(dir: &Path, from: From, of: &str, root: Option<&Path>) -> Option<Skill> {
    let at = dir.join(FILE);
    let size = std::fs::metadata(&at).ok().filter(|m| m.is_file())?.len();
    let folder = dir.file_name()?.to_str()?.to_owned();
    let mut s = Skill {
        name: folder.clone(),
        about: String::new(),
        from,
        of: of.to_owned(),
        root: root.map(Path::to_path_buf),
        dir: dir.to_path_buf(),
        files: Vec::new(),
        programs: Vec::new(),
        problem: None,
        sum: String::new(),
        stands: Stands::On,
        lasting: false,
        always: false,
        whom: Audience::default(),
        plugin: None,
    };
    let done = (|| {
        if size > MOST_TEXT {
            return Err(format!("its {FILE} is larger than {} KB", MOST_TEXT / 1024));
        }
        let files = files_in(dir)?;
        s.sum = sum_of(dir, &files).map_err(|e| e.to_string())?;
        s.programs = files.iter().filter(|f| runs(dir, f)).cloned().collect();
        s.files = files.into_iter().filter(|f| f != FILE).collect();
        let text = std::fs::read_to_string(&at).map_err(|e| e.to_string())?;
        let (name, about, _) = head(&text)?;
        s.lasting = reminder(&text).is_some();
        // One that is brought in gets a folder of its name.
        let folder = name
            .as_deref()
            .filter(|_| of == BROUGHT || from == From::Plugin)
            .unwrap_or(&folder);
        s.problem = problem(folder, name.as_deref(), about.as_deref());
        if let Some(n) = name.filter(|n| good_name(n)) {
            s.name = n;
        }
        s.about = about.unwrap_or_default();
        Ok(())
    })();
    if let Err(e) = done {
        s.problem = Some(e);
    }
    Some(s)
}

fn all_in(at: &Path, from: From, of: &str, root: Option<&Path>, out: &mut Vec<Skill>) {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(at)
        .into_iter()
        .flatten()
        .flatten()
        // A link to a folder of skills is usual: `.claude/skills/x` to `.agents/skills/x`.
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for d in dirs {
        if out.len() >= MOST_SKILLS {
            return;
        }
        // The same folder by a second way is one skill.
        let real = d.canonicalize().unwrap_or(d.clone());
        // A link of a project that leads out of it is not the project's.
        let inside = root
            .is_none_or(|r| real.starts_with(r.canonicalize().unwrap_or_else(|_| r.to_path_buf())));
        if !inside || out.iter().any(|s| s.dir == real && s.from == from) {
            continue;
        }
        out.extend(read(&real, from, of, root));
    }
}

/// Those in these folders of a plugin.
pub(crate) fn of_plugin(dir: &Path, at: &[String], name: &str) -> Vec<Skill> {
    at.iter()
        .filter_map(|a| read(&dir.join(a), From::Plugin, name, None))
        .collect()
}

fn own_place(ctx: &ModuleContext) -> R<PathBuf> {
    ctx.data_dir("settings")
        .map(|d| d.join("skills"))
        .ok_or_else(|| fail("there is no folder for skills"))
}

/// Puts those that come with the IDE where they can be read like others. One
/// that was changed there is put right: a person's own version goes among
/// theirs, and before this one.
fn put_ours(ctx: &ModuleContext) -> Option<PathBuf> {
    let at = ctx.data_dir("agents")?.join("skills");
    for (name, files) in OURS {
        for (file, text) in *files {
            let to = at.join(name).join(file);
            if std::fs::read(&to).is_ok_and(|b| b == text.as_bytes()) {
                continue;
            }
            let done = to
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&to, text));
            if let Err(e) = done {
                tracing::warn!(error = %e, "a skill of ours could not be written");
                return None;
            }
        }
    }
    Some(at)
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Agreed {
    #[serde(default)]
    sums: BTreeSet<String>,
    /// For whom one is, as the person said when an agent brought it; the
    /// settings go before it.
    #[serde(default)]
    whom: BTreeMap<String, Audience>,
}

fn agreed(ctx: &ModuleContext) -> Agreed {
    ctx.data_dir("agents")
        .and_then(|d| std::fs::read(d.join(YES)).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn agree(ctx: &ModuleContext, sum: &str) -> R<()> {
    keep(ctx, |now| {
        now.sums.insert(sum.to_owned());
    })
}

fn keep(ctx: &ModuleContext, change: impl FnOnce(&mut Agreed)) -> R<()> {
    let dir = ctx
        .data_dir("agents")
        .ok_or_else(|| fail("there is no folder for agents"))?;
    let mut now = agreed(ctx);
    change(&mut now);
    let kept = |e: std::io::Error| fail(format!("it could not be kept: {e}"));
    own_dir(&dir).map_err(kept)?;
    let bytes = serde_json::to_vec(&now).unwrap_or_default();
    put_own(&dir.join(YES), &bytes).map_err(kept)
}

/// Gives each its standing: projects before one's own, in the order given.
fn settle(all: &mut [Skill], off: &[String], agreed: &Agreed, never: bool) {
    let mut taken: Vec<String> = Vec::new();
    for s in all {
        s.stands = if s.from == From::Tool {
            Stands::Elsewhere
        } else if taken.contains(&s.name) {
            Stands::Behind
        } else {
            taken.push(s.name.clone());
            if off.contains(&s.name) {
                Stands::Off
            } else if never && !s.programs.is_empty() && s.from != From::Ide {
                Stands::Barred
            } else if !s.programs.is_empty()
                // All of a plugin was agreed to at once.
                && s.from != From::Plugin
                && !agreed.sums.contains(&s.sum)
            {
                Stands::Asks
            } else {
                Stands::On
            }
        };
    }
}

/// These folders, and the repositories inside one that only holds them.
fn with_inner(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for root in roots {
        let mut add = vec![root.clone()];
        if !root.ancestors().any(|a| a.join(".git").exists()) {
            let mut inner = crate::files::repos(root);
            inner.sort();
            add.append(&mut inner);
        }
        for a in add {
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

/// The skills for sessions in these folders; with `others` those of other tools too.
fn find(ctx: &ModuleContext, roots: &[PathBuf], others: bool) -> Vec<Skill> {
    let mut all = Vec::new();
    let said = |key: &str| ctx.setting(key).and_then(|v| v.as_bool()).unwrap_or(true);
    let places = if said(PROJECTS) {
        with_inner(roots)
    } else {
        Vec::new()
    };
    for root in places {
        for at in PROJECT {
            all_in(&root.join(at), From::Project, "", Some(&root), &mut all);
        }
    }
    if let Ok(own) = own_place(ctx) {
        all_in(&own, From::Own, "", None, &mut all);
    }
    for p in crate::plugins::live(ctx) {
        all.extend(
            of_plugin(&p.dir, &p.seen.skills_at, &p.name)
                .into_iter()
                .map(|s| Skill {
                    plugin: Some((p.dir.clone(), p.whom.clone())),
                    ..s
                }),
        );
    }
    if let Some(at) = put_ours(ctx) {
        all_in(&at, From::Ide, "", None, &mut all);
        // A stray folder there is none of ours.
        all.retain(|s| s.from != From::Ide || OURS.iter().any(|(n, _)| *n == s.name));
    }
    if let Some(home) = crate::reach::user_home().filter(|_| others && said(OTHERS)) {
        for (of, at) in TOOLS {
            all_in(&home.join(at), From::Tool, of, None, &mut all);
        }
    }
    let off: Vec<String> = ctx
        .setting(OFF)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let never = ctx.setting(PROGRAMS).is_some_and(|v| v == "never");
    settle(&mut all, &off, &agreed(ctx), never);
    let whom = audiences(ctx);
    let always: Vec<String> = ctx
        .setting(ALWAYS)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    for s in &mut all {
        s.always = always.contains(&s.name);
        if s.from != From::Tool
            && let Some(to) = whom.get(&s.name)
        {
            s.whom = to.clone();
        }
    }
    all
}

/// One entry that cannot be read is for nobody rather than for everyone.
fn audiences(ctx: &ModuleContext) -> BTreeMap<String, Audience> {
    let said = match ctx.setting(FOR) {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let mut all = agreed(ctx).whom;
    all.extend(said.into_iter().map(|(name, v)| {
        let to = serde_json::from_value(v).unwrap_or_else(|e| {
            tracing::warn!(skill = %name, error = %e, "for whom a skill is cannot be read");
            Audience {
                agents: vec!["kind:".to_owned()],
                ..Audience::default()
            }
        });
        (name, to)
    }));
    all
}

/// Those that this agent may have in these folders.
async fn found_for(ctx: &ModuleContext, agent: &str, roots: Vec<PathBuf>) -> Vec<Skill> {
    let kind = crate::providers::kind_of(ctx, agent);
    let mut all = found(ctx, roots.clone(), false).await;
    all.retain(|s| s.reaches(agent, kind, &roots));
    all
}

fn at_start(ctx: &ModuleContext) -> usize {
    ctx.setting(AT_START)
        .and_then(|v| v.as_u64())
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(TOLD)
}

/// Finds them off the threads that answer: it reads many small files.
async fn found(ctx: &ModuleContext, roots: Vec<PathBuf>, others: bool) -> Vec<Skill> {
    let ctx = ctx.clone();
    tokio::task::spawn_blocking(move || find(&ctx, &roots, others))
        .await
        .unwrap_or_default()
}

/// A skill that is on for every message of a session.
#[derive(Debug, Clone)]
pub(crate) struct Lasting {
    name: String,
    sum: String,
    text: String,
    remind: String,
}

/// Those that are on for a session: what it chose itself goes before the
/// settings, unless an organisation locked them.
fn lasting(all: &[Skill], here: &BTreeMap<String, bool>, locked: bool) -> Vec<Lasting> {
    all.iter()
        .filter(|s| s.stands == Stands::On)
        .filter(|s| match here.get(&s.name) {
            Some(on) if !locked || !s.always => *on,
            _ => s.always,
        })
        .filter_map(|s| {
            Some(Lasting {
                name: s.name.clone(),
                sum: s.sum.clone(),
                text: whole(s).ok()?,
                remind: text_of(&s.dir, FILE)
                    .ok()
                    .and_then(|t| reminder(&t))
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// What to say of them with the next message: one that is new or changed in
/// whole, one that went, and one line for those that the agent has already.
pub(crate) fn lasting_words(told: &mut BTreeMap<String, String>, now: &[Lasting]) -> Vec<String> {
    let mut out = Vec::new();
    told.retain(|name, _| {
        let stays = now.iter().any(|l| l.name == *name);
        if !stays {
            out.push(format!(
                "The skill `{name}` is off again from this message on: no longer work by it."
            ));
        }
        stays
    });
    let mut still = Vec::new();
    for l in now {
        if told.get(&l.name) == Some(&l.sum) {
            still.push(if l.remind.is_empty() {
                format!("The skill `{}` is still on.", l.name)
            } else {
                l.remind.clone()
            });
        } else {
            out.push(format!(
                "The person switched on the skill `{}`. Work by it from this message on, until you \
                 are told that it is off:\n\n{}",
                l.name, l.text
            ));
            told.insert(l.name.clone(), l.sum.clone());
        }
    }
    if !still.is_empty() {
        out.push(still.join("\n"));
    }
    out
}

/// Whether an agent lists this skill among its own commands: the same name and
/// the same first words, as another command may have the name by chance.
fn has_itself(s: &Skill, commands: &[Value]) -> bool {
    let start = |t: &str| -> String {
        let all = t.split_whitespace().collect::<Vec<_>>().join(" ");
        all.chars().take(60).collect()
    };
    let text = |c: &Value, k: &str| c[k].as_str().unwrap_or_default().to_owned();
    s.from != From::Ide
        && commands.iter().any(|c| {
            let name = text(c, "name");
            name.rsplit(':').next() == Some(s.name.as_str())
                && start(&text(c, "description")) == start(&s.about)
        })
}

/// What an agent is told of the skills it may use: all of them, to see whether
/// that changed, and those that it does not have itself. Empty for none, and those
/// that are on for every message.
pub(crate) async fn told(
    ctx: &ModuleContext,
    agent: &str,
    vendor: Vendor,
    roots: Vec<PathBuf>,
    here: &BTreeMap<String, bool>,
    commands: &[Value],
) -> (String, String, Vec<Lasting>) {
    if !crate::serve::group_on(ctx, GROUP) {
        return (String::new(), String::new(), Vec::new());
    }
    let first = roots.first().cloned().unwrap_or_default();
    let kind = crate::providers::kind_of(ctx, agent);
    let mut all = found(ctx, roots.clone(), false).await;
    // What the person switched on in this session they gave to this agent.
    all.retain(|s| here.get(&s.name) == Some(&true) || s.reaches(agent, kind, &roots));
    let on = lasting(&all, here, ctx.setting_locked(ALWAYS));
    all.retain(|s| s.reaches(agent, kind, &roots));
    all.retain(|s| !finds_itself(s, vendor, &first));
    let most = at_start(ctx);
    let whole = lines(&all, most);
    all.retain(|s| !has_itself(s, commands));
    (whole, lines(&all, most), on)
}

fn finds_itself(s: &Skill, vendor: Vendor, first: &Path) -> bool {
    finds(vendor)
        .iter()
        .any(|p| s.dir.starts_with(first.join(p)))
}

/// What each account is told at the start of a session in these folders: how
/// many skills, and how many letters that takes.
fn room(ctx: &ModuleContext, all: &[Skill], roots: &[PathBuf]) -> Vec<Value> {
    let first = roots.first().cloned().unwrap_or_default();
    let locked = ctx.setting_locked(ALWAYS);
    crate::providers::agents(|k| ctx.setting(k))
        .iter()
        .map(|p| {
            let its: Vec<Skill> = all
                .iter()
                .filter(|s| s.reaches(&p.id, p.vendor.id(), roots))
                .cloned()
                .collect();
            let whole: usize = lasting(&its, &BTreeMap::new(), locked)
                .iter()
                .map(|l| l.text.chars().count())
                .sum();
            let its: Vec<Skill> = its
                .into_iter()
                .filter(|s| s.stands == Stands::On && !finds_itself(s, p.vendor, &first))
                .collect();
            let list = lines(&its, at_start(ctx));
            let told = if list.is_empty() {
                0
            } else {
                words(&list).chars().count()
            };
            json!({ "agent": p.id, "skills": its.len(), "letters": told + whole })
        })
        .collect()
}

fn lines(all: &[Skill], most: usize) -> String {
    let on: Vec<&Skill> = all.iter().filter(|s| s.stands == Stands::On).collect();
    let mut out: Vec<String> = on
        .iter()
        .take(most)
        .map(|s| {
            // Only what says when to read it; the whole is a call away.
            let mut about = s.about.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some((end, _)) = about.char_indices().nth(ABOUT) {
                about.truncate(end);
                about.push('…');
            }
            format!("- {}: {about}", s.name)
        })
        .collect();
    if on.len() > most {
        out.push(format!("and {} more: `skills` lists all", on.len() - most));
    }
    out.join("\n")
}

/// The words around the list.
pub(crate) fn words(list: &str) -> String {
    if list.is_empty() {
        return "There are no skills any more.".to_owned();
    }
    format!(
        "Skills you can use: tested ways to do a kind of work. When a task fits one, read it first \
         with the IDE's tool `skill_read` and follow it; one that you know already from your own \
         list of skills you need not read again. This list takes the place of an earlier one.\n\n{list}"
    )
}

fn below(dir: &Path, file: &str) -> Result<PathBuf, String> {
    let p = Path::new(file);
    if !p.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(format!("`{file}` is not a file of the skill"));
    }
    let at = dir
        .join(p)
        .canonicalize()
        .map_err(|_| format!("the skill has no file `{file}`"))?;
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    if !at.starts_with(dir) || !at.is_file() {
        return Err(format!("the skill has no file `{file}`"));
    }
    Ok(at)
}

pub(crate) fn text_of(dir: &Path, file: &str) -> Result<String, String> {
    let at = below(dir, file)?;
    let size = std::fs::metadata(&at).map_or(0, |m| m.len());
    if size > MOST_TEXT {
        return Err(format!(
            "{} is larger than {} KB; read a part of it",
            at.display(),
            MOST_TEXT / 1024
        ));
    }
    std::fs::read_to_string(&at).map_err(|_| format!("{} is no text", at.display()))
}

/// A skill in words, with where its other files are.
fn whole(s: &Skill) -> Result<String, String> {
    let text = text_of(&s.dir, FILE)?;
    let body = head(&text).map_or(text.as_str(), |(_, _, b)| b).trim();
    let body = match &s.plugin {
        Some((at, _)) => crate::plugins::placed_in(body, at),
        None => body.to_owned(),
    };
    let mut out = format!("Its folder: {}\n", s.dir.display());
    if !s.files.is_empty() {
        out.push_str(&format!(
            "Its other files, read with `file` when the text names them: {}\n",
            s.files.join(", ")
        ));
    }
    Ok(format!("{out}\n{body}"))
}

/// The tools `skills` and `skill_read`.
pub(crate) async fn tool(
    ctx: &ModuleContext,
    agent: &str,
    roots: &[PathBuf],
    name: &str,
    args: &serde_json::Map<String, Value>,
) -> Result<String, String> {
    let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
    let all = found_for(ctx, agent, roots.to_vec()).await;
    if name == "skills" {
        let list = lines(&all, usize::MAX);
        return Ok(if list.is_empty() {
            "There are no skills.".to_owned()
        } else {
            list
        });
    }
    let s = all
        .iter()
        .filter(|s| s.stands != Stands::Behind)
        .find(|s| s.name == text("name"))
        .ok_or_else(|| format!("there is no skill `{}`; `skills` lists them", text("name")))?;
    match s.stands {
        Stands::On => {}
        Stands::Asks => {
            return Err(format!(
                "`{}` has programs the person has not agreed to yet; they can do so on the page Skills",
                s.name
            ));
        }
        Stands::Barred => {
            return Err(format!(
                "`{}` has programs, and the settings let no skill with programs be used",
                s.name
            ));
        }
        _ => return Err(format!("the person has switched off `{}`", s.name)),
    }
    match text("file") {
        "" => whole(s),
        file => text_of(&s.dir, file),
    }
}

/// Puts the words of each skill the person picked into the message.
pub(crate) async fn fill(ctx: &ModuleContext, roots: Vec<PathBuf>, pieces: &mut [Piece]) -> R<()> {
    let is = |p: &Piece| p.at.as_ref().is_some_and(|a| a.kind == "skill");
    if !pieces.iter().any(is) {
        return Ok(());
    }
    let all = found(ctx, roots, false).await;
    for p in pieces.iter_mut().filter(|p| is(p)) {
        let s = all
            .iter()
            .find(|s| s.name == p.title && s.stands != Stands::Behind)
            .ok_or_else(|| fail(format!("there is no skill `{}` here any more", p.title)))?;
        // One that is switched off can still be picked: that is a word of the person.
        if s.stands == Stands::Asks {
            return Err(fail(format!(
                "`{}` has programs you have not agreed to yet: look at it on the page Skills",
                s.name
            )));
        }
        if s.stands == Stands::Barred {
            return Err(fail(format!(
                "`{}` has programs, and the settings let no skill with programs be used",
                s.name
            )));
        }
        p.text = whole(s).map_err(fail)?;
        if let Some(at) = &mut p.at {
            at.path = s.dir.join(FILE).to_string_lossy().into_owned();
        }
    }
    Ok(())
}

/// Which of these this agent does not have, for one who names them.
pub(crate) async fn unknown(
    ctx: &ModuleContext,
    agent: &str,
    roots: Vec<PathBuf>,
    names: &[String],
) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    let all = found_for(ctx, agent, roots).await;
    let on = |n: &String| all.iter().any(|s| s.name == *n && s.stands == Stands::On);
    names.iter().find(|n| !on(n)).cloned()
}

pub(crate) fn picked(name: &str) -> Piece {
    Piece {
        title: name.to_owned(),
        text: String::new(),
        at: Some(crate::session::Spot {
            kind: "skill".to_owned(),
            path: String::new(),
            from: None,
            to: None,
        }),
    }
}

// ---- what the page does ----------------------------------------------------

/// A file beside `SKILL.md` that is new or changed.
#[derive(Debug, Deserialize)]
struct Given {
    path: String,
    #[serde(default)]
    text: Option<String>,
    /// A file of this computer to copy, in place of a text. Only the window
    /// says so, never an agent.
    #[serde(default)]
    from: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
struct Ask {
    #[serde(default)]
    roots: Vec<PathBuf>,
    #[serde(default)]
    dir: Option<PathBuf>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    text: Option<String>,
    /// The name it had.
    #[serde(default)]
    was: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    sum: Option<String>,
    #[serde(default)]
    root: Option<PathBuf>,
    #[serde(default)]
    replace: bool,
    /// A folder, an archive or the address of a repository.
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    files: Vec<Given>,
    /// Files that go.
    #[serde(default)]
    gone: Vec<String>,
}

/// Builds a folder beside the place and puts it there: whole or not at all.
pub(crate) fn placed(
    to: &Path,
    name: &str,
    fill: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let e = |e: std::io::Error| format!("{}: {e}", to.display());
    let parent = to.parent().ok_or("no folder to put it in")?;
    std::fs::create_dir_all(parent).map_err(e)?;
    let part = parent.join(format!(".{name}.new"));
    if part.exists() {
        std::fs::remove_dir_all(&part).map_err(e)?;
    }
    let done = std::fs::create_dir_all(&part)
        .map_err(e)
        .and_then(|()| fill(&part))
        .and_then(|()| {
            if to.exists() {
                std::fs::remove_dir_all(to).map_err(e)?;
            }
            std::fs::rename(&part, to).map_err(e)
        });
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    done
}

/// Copies some of its files; links are none of them.
pub(crate) fn copy_files<'a>(
    from: &Path,
    files: impl Iterator<Item = &'a str>,
    to: &Path,
) -> Result<(), String> {
    for f in files {
        let at = to.join(f);
        at.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::copy(from.join(f), &at))
            .map_err(|e| format!("{f}: {e}"))?;
    }
    Ok(())
}

fn copy(from: &Skill, to: &Path) -> R<()> {
    let files = from.files.iter().map(String::as_str).chain([FILE]);
    placed(to, &from.name, |part| copy_files(&from.dir, files, part)).map_err(fail)
}

/// Whether a file may stand beside `SKILL.md` under this name.
fn good_path(path: &str) -> bool {
    path != FILE
        && (1..=200).contains(&path.len())
        && path.split('/').all(|p| {
            !p.is_empty()
                && !p.starts_with('.')
                && !p.ends_with(['.', ' '])
                && !p.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && !p.chars().any(char::is_control)
        })
}

/// Puts a new or changed file into the folder of a skill.
fn put_file(dir: &Path, f: &Given) -> Result<(), String> {
    if !good_path(&f.path) {
        return Err(format!("`{}` is no name for a file of a skill", f.path));
    }
    let at = dir.join(&f.path);
    let e = |e: std::io::Error| format!("{}: {e}", f.path);
    at.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .map_err(e)?;
    if let Some(from) = &f.from {
        std::fs::copy(from, &at).map_err(e)?;
        return Ok(());
    }
    let text = f.text.as_deref().unwrap_or_default();
    std::fs::write(&at, text).map_err(e)?;
    // A script says by its first line that it is run.
    #[cfg(unix)]
    if text.starts_with("#!") {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).map_err(e)?;
    }
    Ok(())
}

/// Keeps one of one's own: its words, and what changed of its other files.
fn save(ctx: &ModuleContext, q: &Ask) -> R<Value> {
    let text = must(q.text.as_ref(), "text")?;
    let (name, about, _) = head(text).map_err(fail)?;
    let name = must(name, "name")?;
    if let Some(p) = problem(&name, Some(&name), about.as_deref()) {
        return Err(fail(p));
    }
    let to = own_place(ctx)?.join(&name);
    if to.exists() && q.was.as_deref() != Some(name.as_str()) {
        return Err(fail(format!("you have a skill `{name}` already")));
    }
    let old = q.was.as_ref().map(|w| own_one(ctx, w)).transpose()?;
    placed(&to, &name, |part| {
        if let Some(o) = &old {
            let stay = o.files.iter().filter(|f| !q.gone.contains(f));
            copy_files(&o.dir, stay.map(String::as_str), part)?;
        }
        for f in &q.files {
            put_file(part, f)?;
        }
        std::fs::write(part.join(FILE), text).map_err(|e| e.to_string())?;
        // Too many or too large: said now, not when an agent wants it.
        files_in(part).map(|_| ())
    })
    .map_err(fail)?;
    if let Some(o) = old.as_ref().filter(|o| o.dir != to) {
        if let Some(w) = agreed(ctx).whom.remove(&o.name) {
            keep(ctx, |now| {
                now.whom.remove(&o.name);
                now.whom.insert(name.clone(), w);
            })?;
        }
        std::fs::remove_dir_all(&o.dir).map_err(|e| fail(format!("the old folder stays: {e}")))?;
    }
    // What the person wrote or was shown needs no second yes; programs that
    // came into the folder in another way still do.
    let known = old
        .as_ref()
        .is_none_or(|o| o.programs.is_empty() || agreed(ctx).sums.contains(&o.sum));
    if known {
        agree(ctx, &own_one(ctx, &name)?.sum)?;
    }
    changed(ctx);
    Ok(json!({ "name": name }))
}

/// A new one for a project, from what the person was shown.
fn save_in(ctx: &ModuleContext, root: &Path, q: &Ask) -> R<PathBuf> {
    let text = must(q.text.as_ref(), "text")?;
    let (name, about, _) = head(text).map_err(fail)?;
    let name = must(name, "name")?;
    if let Some(p) = problem(&name, Some(&name), about.as_deref()) {
        return Err(fail(p));
    }
    let to = in_project(root, &name)?;
    placed(&to, &name, |part| {
        for f in &q.files {
            put_file(part, f)?;
        }
        std::fs::write(part.join(FILE), text).map_err(|e| e.to_string())?;
        files_in(part).map(|_| ())
    })
    .map_err(fail)?;
    if let Some(s) = read(&to, From::Project, "", Some(root)) {
        agree(ctx, &s.sum)?;
    }
    changed(ctx);
    Ok(to)
}

/// Whether the project can take one of this name.
pub(crate) fn free_in(root: &Path, name: &str) -> bool {
    in_project(root, name).is_ok()
}

/// Keeps for whom a new one of the person is.
fn meant(ctx: &ModuleContext, name: &str, place: &Place) -> R<()> {
    let whom = match place {
        Place::Here(root) => Some(Audience {
            projects: vec![root.clone()],
            ..Audience::default()
        }),
        _ => None,
    };
    if whom.is_none() && !agreed(ctx).whom.contains_key(name) {
        return Ok(());
    }
    keep(ctx, |now| {
        now.whom.remove(name);
        if let Some(w) = whom {
            now.whom.insert(name.to_owned(), w);
        }
    })?;
    changed(ctx);
    Ok(())
}

/// Whether the person has a skill of this name.
pub(crate) fn has(ctx: &ModuleContext, name: &str) -> bool {
    own_one(ctx, name).is_ok()
}

fn must<T>(v: Option<T>, what: &str) -> R<T> {
    v.ok_or_else(|| fail(format!("`{what}` is missing")))
}

pub(crate) fn changed(ctx: &ModuleContext) {
    let _ = ctx.tell(CHANGED, json!({}));
}

/// The commands `ai.skills.*` of the window.
pub(crate) async fn command(ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
    let q: Ask = serde_json::from_value(p).map_err(|e| fail(e.to_string()))?;
    if command == "ai.skills.fetch" {
        let found = fetch(ctx, must(q.source.as_deref(), "source")?.trim()).await?;
        return Ok(json!({ "skills": found }));
    }
    let (ctx, command) = (ctx.clone(), command.to_owned());
    tokio::task::spawn_blocking(move || run(&ctx, &command, q))
        .await
        .map_err(|e| fail(e.to_string()))?
}

/// Repository, branch and folder of an address as one copies it from a page
/// of the server: `https://host/team/repo/tree/main/skills/x`.
fn parts_of(url: &str) -> (String, Option<String>, String) {
    if let Some(rest) = url.strip_prefix("https://raw.githubusercontent.com/") {
        let rest = rest.replacen("/refs/heads/", "/", 1);
        let l: Vec<&str> = rest.splitn(4, '/').collect();
        if let [team, repo, branch, file] = l[..] {
            return parts_of(&format!(
                "https://github.com/{team}/{repo}/blob/{branch}/{file}"
            ));
        }
    }
    let cut = ["/-/tree/", "/tree/", "/-/blob/", "/blob/"]
        .iter()
        .find_map(|c| url.split_once(c))
        .filter(|_| url.starts_with("http"));
    let Some((repo, rest)) = cut else {
        return (url.to_owned(), None, String::new());
    };
    let (branch, below) = rest.split_once('/').unwrap_or((rest, ""));
    let below = below.trim_end_matches(FILE).trim_matches('/').to_owned();
    (repo.to_owned(), Some(branch.to_owned()), below)
}

/// The folders with a `SKILL.md` in and below this one.
fn within(dir: &Path) -> Vec<Skill> {
    let mut out = Vec::new();
    let mut todo = vec![(dir.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((d, deep)) = todo.pop() {
        seen += 1;
        if out.len() >= MOST_SKILLS || seen > 5000 {
            break;
        }
        let real = d.canonicalize().unwrap_or_else(|_| d.clone());
        if let Some(s) = read(&real, From::Tool, BROUGHT, None) {
            out.push(Skill {
                stands: Stands::Elsewhere,
                ..s
            });
            continue;
        }
        if deep >= 6 {
            continue;
        }
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let name = e.file_name();
            let skip = [".git", "node_modules", "target", "build"];
            if e.file_type().is_ok_and(|t| t.is_dir()) && !skip.iter().any(|s| name == *s) {
                todo.push((e.path(), deep + 1));
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Looks at what is in a folder, an archive or a repository. Nothing of it is
/// used before the person takes it.
async fn fetch(ctx: &ModuleContext, source: &str) -> R<Vec<Skill>> {
    let dir = bring(ctx, source, "skills-in").await?;
    let found = tokio::task::spawn_blocking(move || within(&dir))
        .await
        .map_err(|e| fail(e.to_string()))?;
    if found.is_empty() {
        return Err(fail(format!("there is no {FILE} in it")));
    }
    Ok(found)
}

/// A folder of its own in the cache, not there yet.
pub(crate) fn new_place(ctx: &ModuleContext, into: &str) -> R<PathBuf> {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let place = ctx
        .data_dir("cache")
        .map(|d| d.join(into))
        .ok_or_else(|| fail("there is no folder to look at it in"))?;
    let e = |e: std::io::Error| fail(e.to_string());
    own_dir(&place).map_err(e)?;
    let now = crate::session::now();
    // What was looked at before goes; what is being looked at stays.
    for old in std::fs::read_dir(&place).map_err(e)?.flatten() {
        let at = old.file_name().to_string_lossy().parse::<u64>();
        if at.is_ok_and(|t| t + 60 * 60 * 1000 < now) {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    // Two in one moment get two folders.
    let order = std::sync::atomic::Ordering::Relaxed;
    let before = LAST.fetch_max(now, order);
    let n = if before < now {
        now
    } else {
        LAST.fetch_add(1, order) + 1
    };
    Ok(place.join(n.to_string()))
}

/// An address in full: `team/repo` is one of GitHub.
pub(crate) fn address(text: &str) -> String {
    let good = |p: &str| {
        !p.is_empty()
            && !p.starts_with(['.', '-'])
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    match text.split_once('/') {
        Some((team, repo)) if good(team) && good(repo) => format!("https://github.com/{text}"),
        _ => text.to_owned(),
    }
}

/// The folder where a source can be looked at: itself, or what an archive or a
/// repository holds, below `into` in the cache.
pub(crate) async fn bring(ctx: &ModuleContext, source: &str, into: &str) -> R<PathBuf> {
    let here = PathBuf::from(source);
    let archive = here.is_file();
    if here.is_dir() && here.is_absolute() {
        Ok(here)
    } else {
        let dest = new_place(ctx, into)?;
        if archive {
            let format = core_fetch::Format::of(source)
                .ok_or_else(|| fail("only zip and tar.gz archives can be read"))?;
            let to = dest.clone();
            tokio::task::spawn_blocking(move || {
                let limits = core_fetch::Limits {
                    max_bytes: 10 * MOST_BYTES,
                    max_entries: 20_000,
                };
                core_fetch::install(&here, format, &to, limits)
            })
            .await
            .map_err(|e| fail(e.to_string()))?
            .map_err(|e| fail(e.to_string()))?;
            Ok(dest)
        } else {
            let (url, branch, below) = parts_of(&address(source));
            let q = json!({ "url": url, "dest": dest, "branch": branch, "shallow": true });
            ctx.invoke("git.clone", q).await?;
            let at = dest.join(&below);
            // A folder that is no more, or an address that leads out.
            let inside = at
                .canonicalize()
                .is_ok_and(|a| dest.canonicalize().is_ok_and(|d| a.starts_with(d)));
            if !inside {
                return Err(fail(format!("there is no folder `{below}` in it")));
            }
            Ok(at)
        }
    }
}

/// What an agent wants to add, and all the person has to see of it.
pub(crate) struct Offered {
    skill: Skill,
    pub(crate) shown: String,
}

impl Offered {
    pub(crate) fn name(&self) -> &str {
        &self.skill.name
    }

    /// For the question: all its files, to be read there.
    pub(crate) fn look(&self) -> Value {
        json!({
            "dir": self.skill.dir,
            "files": self.skill.files,
            "programs": self.skill.programs,
        })
    }
}

/// Said with a message that has an address and is about skills: most agents
/// would else copy it into a folder that only they look in.
pub(crate) fn hint(ctx: &ModuleContext, text: &str) -> Option<&'static str> {
    let about = text.to_lowercase().contains("skill")
        && text
            .split_whitespace()
            .any(|w| w.contains("://") || w.contains("git@"));
    (about && crate::serve::group_on(ctx, GROUP)).then_some(
        "If the person wants a skill added or installed from this address, use the IDE's tool \
         `skill_add` with it, not a terminal and not your own way: it shows them the skill and \
         they pick where it goes. Set `project` when they said it is for the project.",
    )
}

/// Where a skill goes in a project: where it has some already, else where
/// most agents look.
fn in_project(root: &Path, name: &str) -> R<PathBuf> {
    let place = PROJECT
        .iter()
        .find(|p| root.join(p).is_dir())
        .unwrap_or(&".agents/skills");
    let to = root.join(place).join(name);
    if to.exists() {
        return Err(fail(format!("the project has a skill `{name}` already")));
    }
    Ok(to)
}

/// Whether this is an address, not a folder of this computer.
pub(crate) fn is_address(url: &str) -> bool {
    url.contains("://") || (url.contains('@') && url.contains(':'))
}

/// Fetches the skill an agent names. Nothing of it is used yet.
pub(crate) async fn offered(ctx: &ModuleContext, url: &str, name: &str) -> Result<Offered, String> {
    let mut all = fetch(ctx, url).await.map_err(|e| e.to_string())?;
    let names: Vec<String> = all.iter().map(|s| s.name.clone()).collect();
    if !name.is_empty() {
        all.retain(|s| s.name == name);
    }
    let skill = match (all.pop(), all.is_empty()) {
        (Some(s), true) => s,
        (None, _) => {
            return Err(format!(
                "there is no skill `{name}` in it, only: {}",
                names.join(", ")
            ));
        }
        _ => {
            return Err(format!(
                "there are several in it: {}. Ask the person which, then name one",
                names.join(", ")
            ));
        }
    };
    if !good_name(&skill.name) || skill.sum.is_empty() {
        let why = skill.problem.unwrap_or_default();
        return Err(format!("`{}` cannot be added: {why}", skill.name));
    }
    let mut shown = format!("Add the skill {} from {url}", skill.name);
    if own_one(ctx, &skill.name).is_ok() {
        shown.push_str("\nYou have a skill of this name: for you, it takes the place of that one.");
    }
    shown.push_str(&format!("\n\n{}", skill.about.trim()));
    Ok(Offered { skill, shown })
}

/// Adds just what was shown, after the yes.
pub(crate) async fn add(ctx: &ModuleContext, o: Offered, place: &Place) -> Result<String, String> {
    let e = |e: PluginError| e.to_string();
    if let Place::Project(root) = place {
        let to = in_project(root, &o.skill.name).map_err(e)?;
        // Exactly what was shown, and nothing that came meanwhile.
        let files = files_in(&o.skill.dir)?;
        if sum_of(&o.skill.dir, &files).ok().as_ref() != Some(&o.skill.sum) || to.exists() {
            return Err("it changed meanwhile".to_owned());
        }
        copy(&o.skill, &to).map_err(e)?;
        agree(ctx, &o.skill.sum).map_err(e)?;
        changed(ctx);
        return Ok(format!(
            "Added to the project as {}; every agent can use it there from the next message on.",
            to.display()
        ));
    }
    let q = json!({ "dir": o.skill.dir, "sum": o.skill.sum, "replace": true });
    command(ctx, "ai.skills.take", q).await.map_err(e)?;
    meant(ctx, &o.skill.name, place).map_err(e)?;
    Ok(format!(
        "Added as `{}`, {}; it can be used from the next message on.",
        o.skill.name,
        said(place)
    ))
}

pub(crate) fn said(place: &Place) -> String {
    match place {
        Place::Everywhere => "for every project".to_owned(),
        Place::Here(r) => format!("only for {}", r.display()),
        Place::Project(r) => format!("in the project {}", r.display()),
    }
}

/// Keeps what an agent wrote and the person agreed to.
pub(crate) fn write(
    ctx: &ModuleContext,
    args: &serde_json::Map<String, Value>,
    place: &Place,
) -> Result<String, String> {
    let word = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
    let (name, about, body) = (word("name"), word("about"), word("text"));
    let mut files: Vec<Given> = args
        .get("files")
        .map(|f| serde_json::from_value(f.clone()))
        .transpose()
        .map_err(|e| format!("`files` has the wrong form: {e}"))?
        .unwrap_or_default();
    for f in &mut files {
        f.from = None;
        if f.text.is_none() {
            return Err(format!("`{}` has no text", f.path));
        }
    }
    let about = about.split_whitespace().collect::<Vec<_>>().join(" ");
    let q = Ask {
        // A text in JSON is one in YAML too.
        text: Some(format!(
            "---\nname: {name}\ndescription: {}\n---\n\n{}\n",
            json!(about),
            body.trim()
        )),
        was: own_one(ctx, name).ok().map(|s| s.name),
        files,
        ..Ask::default()
    };
    let e = |e: PluginError| e.to_string();
    let known = q.was.is_some();
    if let Place::Project(root) = place {
        save_in(ctx, root, &q).map_err(e)?;
    } else {
        run(ctx, "ai.skills.save", q).map_err(e)?;
        // One that is changed stays for whom it was.
        if !known {
            meant(ctx, name, place).map_err(e)?;
        }
    }
    Ok(format!(
        "Kept as `{name}`{}; it can be used from the next message on.",
        if known {
            String::new()
        } else {
            format!(", {}", said(place))
        }
    ))
}

/// A skill of the list, or a folder the person chose.
fn at(ctx: &ModuleContext, q: &Ask) -> R<Skill> {
    let dir = must(q.dir.as_ref(), "dir")?;
    find(ctx, &q.roots, true)
        .into_iter()
        .find(|s| s.dir == *dir)
        .or_else(|| {
            let dir = dir.canonicalize().ok()?;
            read(&dir, From::Tool, BROUGHT, None).map(|s| Skill {
                stands: Stands::Elsewhere,
                ..s
            })
        })
        .ok_or_else(|| fail(format!("there is no {FILE} in {}", dir.display())))
}

fn run(ctx: &ModuleContext, command: &str, q: Ask) -> R<Value> {
    match command {
        "ai.skills.list" => {
            let all = find(ctx, &q.roots, true);
            Ok(json!({
                "lent": crate::serve::group_on(ctx, GROUP),
                "room": room(ctx, &all, &q.roots),
                "skills": all,
            }))
        }
        "ai.skills.look" => Ok(json!({ "skill": at(ctx, &q)? })),
        "ai.skills.read" => {
            let s = at(ctx, &q)?;
            let file = q.file.as_deref().unwrap_or(FILE);
            Ok(json!({ "text": text_of(&s.dir, file).map_err(fail)? }))
        }
        "ai.skills.save" => save(ctx, &q),
        "ai.skills.take" => {
            let s = at(ctx, &q)?;
            // Exactly what the person was shown.
            if q.sum.as_deref() != Some(s.sum.as_str()) || s.sum.is_empty() {
                return Err(fail("it changed meanwhile: look at it again"));
            }
            if !good_name(&s.name) {
                return Err(fail(s.problem.unwrap_or_default()));
            }
            let to = own_place(ctx)?.join(&s.name);
            if to.exists() && !q.replace {
                return Err(fail(format!("you have a skill `{}` already", s.name)));
            }
            copy(&s, &to)?;
            agree(ctx, &own_one(ctx, &s.name)?.sum)?;
            changed(ctx);
            Ok(json!({ "name": s.name }))
        }
        "ai.skills.give" => {
            let s = own_one(ctx, &must(q.name, "name")?)?;
            let root = must(q.root, "root")?;
            let to = in_project(&root, &s.name)?;
            copy(&s, &to)?;
            changed(ctx);
            Ok(json!({ "path": to }))
        }
        "ai.skills.remove" => {
            let s = own_one(ctx, &must(q.name, "name")?)?;
            std::fs::remove_dir_all(&s.dir)
                .map_err(|e| fail(format!("it could not be removed: {e}")))?;
            meant(ctx, &s.name, &Place::Everywhere)?;
            changed(ctx);
            Ok(json!({}))
        }
        "ai.skills.allow" => {
            let s = at(ctx, &q)?;
            if q.sum.as_deref() != Some(s.sum.as_str()) || s.sum.is_empty() {
                return Err(fail("it changed meanwhile: look at it again"));
            }
            agree(ctx, &s.sum)?;
            changed(ctx);
            Ok(json!({}))
        }
        other => Err(fail(format!("unknown command `{other}`"))),
    }
}

fn own_one(ctx: &ModuleContext, name: &str) -> R<Skill> {
    let own = own_place(ctx)?;
    let mut all = Vec::new();
    all_in(&own, From::Own, "", None, &mut all);
    all.into_iter()
        .find(|s| s.name == name)
        .ok_or_else(|| fail(format!("you have no skill `{name}`")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_lasting_skill_is_told_once_reminded_of_and_taken_back() {
        let one = |sum: &str| Lasting {
            name: "short".to_owned(),
            sum: sum.to_owned(),
            text: "Be brief.".to_owned(),
            remind: "Brief!".to_owned(),
        };
        let mut told = BTreeMap::new();
        let mut say = |now: &[Lasting]| lasting_words(&mut told, now).join("|");
        assert!(say(&[one("1")]).contains("Be brief."));
        assert_eq!(say(&[one("1")]), "Brief!");
        assert!(say(&[one("2")]).contains("Be brief."), "it changed");
        assert!(say(&[]).contains("off again"));
        assert_eq!(say(&[]), "");
    }

    #[test]
    fn a_reminder_stands_below_metadata() {
        let t = "---\nname: a\nmetadata:\n  reminder: |\n    Be\n    brief\n---\n\nx";
        assert_eq!(reminder(t).as_deref(), Some("Be brief"));
        assert_eq!(reminder("---\nname: a\n---\nreminder: x"), None);
        for (name, files) in OURS {
            assert_eq!(
                reminder(files[0].1).is_some(),
                !matches!(*name, "git" | "kubernetes")
            );
        }
    }

    #[test]
    fn a_skill_the_agent_has_itself_is_known_by_name_and_words() {
        let dir = tempfile::tempdir().unwrap();
        put(
            dir.path(),
            "pdf",
            "Anything with PDF files, to read, join, split or make them in all ways",
        );
        let mut all = Vec::new();
        all_in(dir.path(), From::Own, "", None, &mut all);
        let c = |name: &str, about: &str| vec![json!({ "name": name, "description": about })];
        let same = "Anything with PDF files, to read, join, split or make them in all ways, longer";
        assert!(has_itself(&all[0], &c("tools:pdf", same)));
        assert!(!has_itself(&all[0], &c("pdf", "Prints the page")));
        assert!(!has_itself(&all[0], &c("docx", same)));
        all[0].from = From::Ide;
        assert!(!has_itself(&all[0], &c("pdf", same)), "ours is always told");
    }

    fn put(dir: &Path, name: &str, about: &str) -> PathBuf {
        let at = dir.join(name);
        std::fs::create_dir_all(&at).unwrap();
        let text =
            format!("---\nname: {name}\ndescription: >\n  {about}\n  and more\n---\n\n# Do it\n");
        std::fs::write(at.join(FILE), text).unwrap();
        at
    }

    #[test]
    fn a_head_is_read_and_checked() {
        let (n, d, b) = head("---\nname: a\ndescription: \"x: y\"\n---\nwords\n").unwrap();
        assert_eq!(
            (n.unwrap(), d.unwrap(), b),
            ("a".into(), "x: y".into(), "words\n")
        );
        assert!(head("# no head").is_err());
        assert!(head("---\nname: a\n").unwrap_err().contains("does not end"));
        for bad in ["", "Big", "a--b", "-a", "a_b"] {
            assert!(!good_name(bad), "{bad}");
        }
        assert!(
            problem("b", Some("a"), Some("x"))
                .unwrap()
                .contains("folder")
        );
        assert!(
            problem("a", Some("a"), None)
                .unwrap()
                .contains("description")
        );
    }

    #[test]
    fn an_address_of_a_page_is_taken_apart() {
        let (u, b, d) = parts_of("https://git.example/a/b/tree/main/skills/x/SKILL.md");
        assert_eq!(
            (u.as_str(), d.as_str()),
            ("https://git.example/a/b", "skills/x")
        );
        assert_eq!(b.as_deref(), Some("main"));
        let raw = "https://raw.githubusercontent.com/a/b/refs/heads/main/x/SKILL.md";
        let page = "https://github.com/a/b/blob/main/x/SKILL.md";
        assert_eq!(parts_of(raw), parts_of(page));
        let plain = "git@git.example:a/tree/b.git";
        assert_eq!(parts_of(plain), (plain.to_owned(), None, String::new()));
    }

    #[test]
    fn files_stay_in_the_folder() {
        for good in ["run.sh", "scripts/check.kts", "references/names.md"] {
            assert!(good_path(good), "{good}");
        }
        for bad in [
            "",
            FILE,
            "../a",
            "/a",
            "a//b",
            ".git/config",
            "a\\b",
            "c:x",
            "a/",
        ] {
            assert!(!good_path(bad), "{bad}");
        }
    }

    #[test]
    fn a_projects_goes_first_and_programs_ask() {
        let tmp = tempfile::tempdir().unwrap();
        let (root, own) = (tmp.path().join("shop"), tmp.path().join("own"));
        put(&own, "release", "mine");
        let theirs = root.join(".claude/skills");
        put(&theirs, "release", "theirs");
        let kt = put(&theirs, "kotlin-tests", "tests");
        std::fs::write(kt.join("run.kts"), "println(1)").unwrap();
        std::fs::write(kt.join("NOTES"), "words").unwrap();
        let mut all = Vec::new();
        all_in(&theirs, From::Project, "", Some(&root), &mut all);
        all_in(&own, From::Own, "", None, &mut all);
        settle(&mut all, &[], &Agreed::default(), false);
        let how: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.stands)).collect();
        assert_eq!(
            how,
            [
                ("kotlin-tests", Stands::Asks),
                ("release", Stands::On),
                ("release", Stands::Behind)
            ]
        );
        assert_eq!(all[0].programs, ["run.kts"]);
        assert_eq!(all[0].files, ["NOTES", "run.kts"]);
        assert_eq!(lines(&all, 9), "- release: theirs and more");
        // A yes is for just this content.
        let yes = Agreed {
            sums: [all[0].sum.clone()].into(),
            ..Agreed::default()
        };
        settle(&mut all, &["release".into()], &yes, false);
        assert_eq!((all[0].stands, all[1].stands), (Stands::On, Stands::Off));
        std::fs::write(kt.join("run.kts"), "println(2)").unwrap();
        let mut again = vec![read(&kt, From::Project, "", Some(&root)).unwrap()];
        settle(&mut again, &[], &yes, false);
        assert_eq!(again[0].stands, Stands::Asks);
        settle(&mut again, &[], &yes, true);
        assert_eq!(again[0].stands, Stands::Barred);
        // No way out of its folder.
        assert!(text_of(&kt, "../release/SKILL.md").is_err());
        assert_eq!(text_of(&kt, "NOTES").unwrap(), "words");
    }
}
