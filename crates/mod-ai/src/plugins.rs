//! Plugins of the agents (ADR-0135): a folder with skills, hooks,
//! instructions and MCP servers, as Claude Code, Copilot and others know them.
//! The person sees all that is in one before anything of it counts, and the
//! yes is for exactly that. It is taken apart then: what can be shared goes to
//! every agent through us, what only Claude Code knows goes to it for a
//! session. Nothing is written into the folders of an agent.

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use plugin_sdk::{Audience, ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hook_book;
use crate::hook_bring::{self, Maker};
use crate::hooks::Hook;
use crate::peer::fail;
use crate::plugin_found::{self, Has};
use crate::rules;
use crate::session::{now, own_dir, put_own};
use crate::skills;
use crate::{plugin_lists, plugin_make};

pub(crate) type R<T> = Result<T, PluginError>;

/// Setting: whether plugins count at all.
const ON: &str = "ai.plugins.on";
const CHANGED: &str = "ai.plugins.changed";
const BOOK: &str = "plugins.json";
/// Below the folder of the agents: the plugins, what they keep, and what is
/// lent to Claude Code of them.
const PLACE: &str = "plugins";
const KEEPS: &str = "plugins-data";
const LENT: &str = "plugins-claude";
const MOST_FILES: usize = 5_000;
const MOST_BYTES: u64 = 60 * 1024 * 1024;
const MOST_PLUGINS: usize = 300;
/// Where one says what it is, and in whose words it is written.
const MANIFESTS: [&str; 5] = [
    ".claude-plugin/plugin.json",
    ".github/plugin/plugin.json",
    ".plugin/plugin.json",
    ".codex-plugin/plugin.json",
    "plugin.json",
];
const ROOTS: [&str; 3] = [
    "${CLAUDE_PLUGIN_ROOT}",
    "${COPILOT_PLUGIN_ROOT}",
    "${PLUGIN_ROOT}",
];
const DATA: &str = "${CLAUDE_PLUGIN_DATA}";
/// A value that it asked the person for.
const ASKED: &str = "${user_config.";

/// One thing it asks the person for.
#[derive(Debug, Clone, Serialize)]
struct Asked {
    key: String,
    title: String,
    about: String,
    /// `string`, `number`, `boolean`, `directory` or `file`.
    kind: String,
    required: bool,
    /// It lies in the keychain and is not shown again.
    secret: bool,
    #[serde(skip_serializing_if = "Value::is_null")]
    usual: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    options: Vec<String>,
}

/// A command or a helper: a file with a name and what it is for.
#[derive(Debug, Clone, Serialize)]
struct Named {
    name: String,
    about: String,
    file: String,
}

/// All that is in one.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Seen {
    name: String,
    pub(crate) title: String,
    about: String,
    version: String,
    author: String,
    homepage: String,
    dir: PathBuf,
    sum: String,
    files: Vec<String>,
    /// Those that can be run.
    programs: Vec<String>,
    /// Folders of its skills, and files of its instructions.
    #[serde(skip)]
    pub(crate) skills_at: Vec<String>,
    #[serde(skip)]
    pub(crate) texts_at: Vec<String>,
    skills: Vec<skills::Skill>,
    texts: Vec<rules::Rule>,
    hooks: Vec<Value>,
    /// The file of its servers, as it stands there.
    #[serde(skip)]
    servers_text: String,
    servers: Vec<Value>,
    commands: Vec<Named>,
    helpers: Vec<Named>,
    asks: Vec<Asked>,
    /// What of it does not count here, and why.
    left: Vec<Value>,
}

/// What is kept of one that the person took.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    sum: String,
    /// The files it had then: what its programs write there later is not of it.
    files: Vec<String>,
    source: String,
    /// The list it came from, and its name there.
    #[serde(skip_serializing_if = "String::is_empty")]
    list: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    entry: String,
    added: u64,
    off: bool,
    /// What the person answered, and which secrets they gave.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    values: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    secrets: Vec<String>,
    /// Parts that are switched off, as `hook:…` or `text:…`.
    without: Vec<String>,
    #[serde(flatten)]
    whom: Audience,
}

type Book = BTreeMap<String, Kept>;

/// One that counts now.
pub(crate) struct Live {
    pub(crate) name: String,
    pub(crate) dir: PathBuf,
    pub(crate) whom: Audience,
    without: Vec<String>,
    pub(crate) seen: Arc<Seen>,
}

impl Live {
    /// Whether this part of it is on.
    pub(crate) fn has(&self, part: &str) -> bool {
        !self.without.iter().any(|w| w == part)
    }
}

/// The book is read and written whole, one at a time.
static KEEP: Mutex<()> = Mutex::new(());
/// What was read of a plugin whose files were as agreed, by its folder.
static READ: LazyLock<Mutex<HashMap<PathBuf, Arc<Seen>>>> = LazyLock::new(Mutex::default);

fn known() -> MutexGuard<'static, HashMap<PathBuf, Arc<Seen>>> {
    READ.lock().unwrap_or_else(PoisonError::into_inner)
}

fn below_agents(ctx: &ModuleContext, what: &str) -> Option<PathBuf> {
    ctx.data_dir("agents").map(|d| d.join(what))
}

fn place(ctx: &ModuleContext, what: &str, name: &str) -> R<PathBuf> {
    if !skills::good_name(name) {
        return Err(fail(format!("`{name}` is no name of a plugin")));
    }
    below_agents(ctx, what)
        .map(|d| d.join(name))
        .ok_or_else(|| fail("there is no folder for plugins"))
}

fn book(ctx: &ModuleContext) -> Book {
    below_agents(ctx, BOOK)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn change<A>(ctx: &ModuleContext, f: impl FnOnce(&mut Book) -> A) -> R<A> {
    let _one = KEEP.lock().unwrap_or_else(PoisonError::into_inner);
    let at = below_agents(ctx, BOOK).ok_or_else(|| fail("there is no folder for plugins"))?;
    let mut now = book(ctx);
    let out = f(&mut now);
    let kept = |e: std::io::Error| fail(format!("it could not be kept: {e}"));
    if let Some(dir) = at.parent() {
        own_dir(dir).map_err(kept)?;
    }
    let bytes = serde_json::to_vec(&now).map_err(|e| fail(e.to_string()))?;
    put_own(&at, &bytes).map_err(kept)?;
    Ok(out)
}

fn count(ctx: &ModuleContext) -> bool {
    ctx.setting(ON).and_then(|v| v.as_bool()).unwrap_or(true)
}

/// What it holds, when it is still as the person agreed to.
fn as_agreed(dir: &Path, k: &Kept, anew: bool) -> Result<Arc<Seen>, String> {
    if !anew && let Some(s) = known().get(dir).filter(|s| s.sum == k.sum) {
        return Ok(s.clone());
    }
    known().remove(dir);
    let sum = skills::sum_of(dir, &k.files).map_err(|_| "files of it are missing".to_owned())?;
    if sum != k.sum {
        return Err("its files are not those you agreed to".to_owned());
    }
    let seen = Arc::new(see(dir, k.files.clone(), sum)?);
    known().insert(dir.to_owned(), seen.clone());
    Ok(seen)
}

/// A value in words, as programs get it.
fn in_words(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(l) => l.iter().map(in_words).collect::<Vec<_>>().join(","),
        v => v.to_string(),
    }
}

impl Kept {
    /// The answer to this question; the usual one when there is none.
    fn answer(&self, a: &Asked) -> String {
        in_words(self.values.get(&a.key).unwrap_or(&a.usual))
    }

    /// What it must know and was not told.
    fn needs(&self, s: &Seen) -> Vec<String> {
        s.asks
            .iter()
            .filter(|a| a.required)
            .filter(|a| {
                if a.secret {
                    !self.secrets.contains(&a.key)
                } else {
                    self.answer(a).is_empty()
                }
            })
            .map(|a| a.title.clone())
            .collect()
    }
}

/// What was answered, by the folder of the plugin, for its texts. Secrets are
/// not among them.
static SAID: LazyLock<Mutex<HashMap<PathBuf, Answers>>> = LazyLock::new(Mutex::default);
/// Names, and what stands for them.
type Answers = Vec<(String, String)>;

fn note_answers(dir: &Path, k: &Kept, s: &Seen) {
    let said = s
        .asks
        .iter()
        .map(|a| {
            let v = if a.secret {
                "[a secret that is not told]".to_owned()
            } else {
                k.answer(a)
            };
            (format!("{ASKED}{}}}", a.key), v)
        })
        .collect();
    SAID.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(dir.to_owned(), said);
}

fn secret_key(plugin: &str, key: &str) -> String {
    format!("ai-plugin/{plugin}/{key}")
}

/// What its hooks find in their environment of what the person answered.
pub(crate) fn answers(ctx: &ModuleContext, dir: &Path) -> Vec<(String, String)> {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    let (Some(k), Some(s)) = (book(ctx).remove(name.as_ref()), known().get(dir).cloned()) else {
        return Vec::new();
    };
    s.asks
        .iter()
        .map(|a| {
            let v = if a.secret {
                secret(ctx, &name, &a.key)
            } else {
                k.answer(a)
            };
            (format!("CLAUDE_PLUGIN_OPTION_{}", a.key.to_uppercase()), v)
        })
        .collect()
}

fn secret(ctx: &ModuleContext, plugin: &str, key: &str) -> String {
    match ctx.secret(&secret_key(plugin, key)) {
        Ok(s) => s.map(|s| s.expose().to_owned()).unwrap_or_default(),
        Err(e) => {
            tracing::warn!(%plugin, %key, error = %e, "a value of a plugin cannot be read");
            String::new()
        }
    }
}

/// Narrows for whom one is to those that have not got it by themselves: what
/// an agent has of its own would count twice. None when nobody is left.
fn without_owners(who: &Audience, name: &str, has: &[Has]) -> Option<Audience> {
    let itself = |h: &Has| h.plugins.iter().any(|p| p.counts && p.name == name);
    if !has.iter().any(itself) {
        return Some(who.clone());
    }
    let agents: Vec<String> = has
        .iter()
        .filter(|h| !itself(h) && plugin_sdk::reaches_agent(&who.agents, &h.agent, h.kind))
        .map(|h| h.agent.clone())
        .collect();
    (!agents.is_empty()).then(|| Audience {
        agents,
        projects: who.projects.clone(),
    })
}

/// All that count, by name.
pub(crate) fn live(ctx: &ModuleContext) -> Vec<Live> {
    if !count(ctx) {
        return Vec::new();
    }
    let on: Vec<(String, Kept)> = book(ctx).into_iter().filter(|(_, k)| !k.off).collect();
    if on.is_empty() {
        return Vec::new();
    }
    let has = plugin_found::by_agent(ctx);
    let on = on
        .into_iter()
        .filter(|(_, k)| plugin_lists::may(ctx, &k.list).is_ok());
    on.filter_map(|(name, k)| {
        let dir = place(ctx, PLACE, &name).ok()?;
        match as_agreed(&dir, &k, false) {
            Ok(seen) => {
                if !k.needs(&seen).is_empty() {
                    return None;
                }
                note_answers(&dir, &k, &seen);
                Some(Live {
                    whom: without_owners(&k.whom, &name, &has)?,
                    name,
                    dir,
                    without: k.without,
                    seen,
                })
            }
            Err(e) => {
                tracing::warn!(plugin = %name, error = %e, "a plugin does not count");
                None
            }
        }
    })
    .collect()
}

/// Words with the folder of the plugin put in where they ask for it.
pub(crate) fn placed_in(text: &str, dir: &Path) -> String {
    let at = dir.to_string_lossy();
    let text = ROOTS
        .iter()
        .fold(text.to_owned(), |t, r| t.replace(r, at.as_ref()));
    if !text.contains(ASKED) {
        return text;
    }
    let said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    let said = said.get(dir).into_iter().flatten();
    said.fold(text, |t, (k, v)| t.replace(k, v))
}

/// What its programs find in their environment.
pub(crate) fn variables(dir: &Path, keeps: &Path) -> [(&'static str, String); 4] {
    let dir = dir.to_string_lossy().into_owned();
    [
        ("CLAUDE_PLUGIN_ROOT", dir.clone()),
        ("COPILOT_PLUGIN_ROOT", dir.clone()),
        ("PLUGIN_ROOT", dir),
        ("CLAUDE_PLUGIN_DATA", keeps.to_string_lossy().into_owned()),
    ]
}

fn hook_id(plugin: &str, v: &Value) -> String {
    format!("plugin:{plugin}:{}", hook_book::id_of(v))
}

/// The hooks of all that count.
pub(crate) fn hooks(ctx: &ModuleContext) -> Vec<Hook> {
    let mut out = Vec::new();
    for p in live(ctx) {
        let Ok(keeps) = place(ctx, KEEPS, &p.name) else {
            continue;
        };
        for v in &p.seen.hooks {
            let id = hook_id(&p.name, v);
            if let Some(h) = hook_book::hook(v).ok().filter(|_| p.has(&id)) {
                out.push(h.of_plugin(id, &p.whom, (p.dir.clone(), keeps.clone())));
            }
        }
    }
    out
}

/// The same for the page of the hooks, with how they did.
pub(crate) fn hooks_listed(ctx: &ModuleContext, mark: impl Fn(&str) -> Value) -> Vec<Value> {
    live(ctx)
        .iter()
        .filter(|p| !p.seen.hooks.is_empty())
        .map(|p| {
            let all: Vec<Value> = p
                .seen
                .hooks
                .iter()
                .map(|v| hook_shown(p, v, &mark))
                .collect();
            json!({ "name": p.name, "title": p.seen.title, "hooks": all })
        })
        .collect()
}

fn hook_shown(p: &Live, v: &Value, mark: &impl Fn(&str) -> Value) -> Value {
    let id = hook_id(&p.name, v);
    let mut out = mark(&id);
    out["on"] = json!(p.has(&id));
    out["id"] = json!(id);
    out["hook"] = v.clone();
    out
}

/// What Claude Code is lent of them for a session of this account: folders
/// with their commands and helpers, and nothing else.
pub(crate) fn for_claude(ctx: &ModuleContext, agent: &str, roots: &[PathBuf]) -> Vec<Value> {
    let kind = crate::providers::kind_of(ctx, agent);
    live(ctx)
        .iter()
        .filter(|p| p.whom.reaches(agent, kind, roots))
        .filter_map(|p| match lend(ctx, p) {
            Ok(at) => at,
            Err(e) => {
                tracing::warn!(plugin = %p.name, error = %e, "its commands are not lent");
                None
            }
        })
        .map(|at| json!({ "type": "local", "path": at }))
        .collect()
}

/// Puts its commands and helpers where Claude Code can read them. Its skills,
/// hooks and servers are not there: they come from us.
fn lend(ctx: &ModuleContext, p: &Live) -> R<Option<PathBuf>> {
    let to = place(ctx, LENT, &p.name)?;
    let has = |of: &str, n: &&Named| p.has(&format!("{of}:{}", n.name));
    let commands = p.seen.commands.iter().filter(|n| has("command", n));
    let helpers = p.seen.helpers.iter().filter(|n| has("helper", n));
    let all: Vec<(&str, &Named)> = commands
        .map(|n| ("commands", n))
        .chain(helpers.map(|n| ("agents", n)))
        .collect();
    if all.is_empty() {
        return Ok(None);
    }
    let about = json!({
        "name": p.name, "description": p.seen.about, "version": p.seen.version,
    });
    let mut files = vec![(".claude-plugin/plugin.json".to_owned(), about.to_string())];
    for (of, n) in all {
        let text = skills::text_of(&p.dir, &n.file).map_err(fail)?;
        let name = n.name.replace(':', "/");
        files.push((format!("{of}/{name}.md"), placed_in(&text, &p.dir)));
    }
    // Written only when it is another: another session may be reading it.
    let is = |(f, t): &(String, String)| std::fs::read_to_string(to.join(f)).is_ok_and(|h| h == *t);
    let there = skills::files_of(&to, MOST_FILES, MOST_BYTES).map_or(0, |l| l.len());
    if there == files.len() && files.iter().all(is) {
        return Ok(Some(to));
    }
    skills::placed(&to, &p.name, |part| {
        for (f, text) in &files {
            let at = part.join(f);
            at.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&at, text))
                .map_err(|e| format!("{f}: {e}"))?;
        }
        Ok(())
    })
    .map_err(fail)?;
    Ok(Some(to))
}

// ---- what is in one --------------------------------------------------------

/// A path of the manifest, below the folder; none when it leads out.
pub(crate) fn inside(path: &str) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    for c in Path::new(path).components() {
        match c {
            Component::CurDir => {}
            Component::Normal(p) => out.push(p.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    Some(out.join("/"))
}

/// Where it keeps something: where the manifest says, or the usual place.
fn places(v: &Value, key: &str, usual: &str) -> Vec<String> {
    let mut out: Vec<String> = match &v[key] {
        Value::String(s) => vec![s.clone()],
        Value::Array(l) => l
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    out.retain_mut(|p| {
        inside(p).is_some_and(|i| {
            *p = i;
            true
        })
    });
    if !out.iter().any(|p| p == usual) {
        out.push(usual.to_owned());
    }
    out
}

fn is_below(file: &str, at: &str) -> bool {
    at.is_empty()
        || file
            .strip_prefix(at)
            .is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// Its text files below these places, with their names.
fn named(dir: &Path, files: &[String], at: &[String]) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    for f in files.iter().filter(|f| f.ends_with(".md")) {
        let Some(a) = at.iter().find(|a| is_below(f, a)) else {
            continue;
        };
        let name = f
            .strip_prefix(a.as_str())
            .map(|n| n.trim_start_matches('/'))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| f.rsplit('/').next().unwrap_or(f))
            .trim_end_matches(".md")
            .trim_end_matches(".agent")
            .replace('/', ":");
        if name.eq_ignore_ascii_case("readme") || out.iter().any(|n| n.name == name) {
            continue;
        }
        let text = skills::text_of(dir, f).unwrap_or_default();
        let (about, body) = match skills::head(&text) {
            Ok((_, about, body)) => (about, body),
            Err(_) => (None, text.as_str()),
        };
        let first = || {
            let line = body.lines().map(str::trim).find(|l| !l.is_empty());
            line.unwrap_or_default()
                .trim_start_matches('#')
                .trim()
                .to_owned()
        };
        out.push(Named {
            name,
            about: about.unwrap_or_else(first),
            file: f.clone(),
        });
    }
    out
}

fn json_of(dir: &Path, file: &str) -> Result<Value, String> {
    let text = skills::text_of(dir, file)?;
    serde_json::from_str(&text).map_err(|e| format!("{file} cannot be read: {e}"))
}

/// A name of the format, made of whatever it calls itself.
pub(crate) fn name_of(text: &str) -> String {
    let plain: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let words: Vec<&str> = plain.split('-').filter(|w| !w.is_empty()).collect();
    let mut out = words.join("-");
    out.truncate(64);
    out.trim_end_matches('-').to_owned()
}

pub(crate) fn manifest_in(dir: &Path) -> Option<&'static str> {
    MANIFESTS.into_iter().find(|m| dir.join(m).is_file())
}

/// Whether a folder without a manifest is a plugin all the same.
fn has_parts(dir: &Path) -> bool {
    dir.join("hooks/hooks.json").is_file()
        || (dir.join("skills").is_dir()
            && [".mcp.json", "commands", "agents"]
                .iter()
                .any(|p| dir.join(p).exists()))
}

/// The hooks of a plugin, in our words. Every agent gets them.
fn hooks_in(dir: &Path, v: &Value, files: &[String], left: &mut Vec<Value>) -> Vec<Value> {
    let mut told: Vec<Value> = Vec::new();
    if v["hooks"].is_object() {
        let whole = &v["hooks"];
        told.push(if whole["hooks"].is_object() {
            whole.clone()
        } else {
            json!({ "hooks": whole })
        });
    }
    let mut at = places(v, "hooks", "hooks/hooks.json");
    at.push("hooks.json".to_owned());
    for f in at.iter().filter(|f| files.contains(f)) {
        match json_of(dir, f) {
            Ok(h) => told.push(h),
            Err(why) => left.push(json!({ "what": f, "why": why })),
        }
    }
    let mut out: Vec<Value> = Vec::new();
    for h in &told {
        // Copilot writes the moments with a small letter.
        let small = h["hooks"]
            .as_object()
            .is_some_and(|m| m.keys().any(|k| k.starts_with(|c: char| c.is_lowercase())));
        let maker = if small { Maker::Copilot } else { Maker::Claude };
        let (hooks, not) = hook_bring::in_file(maker, "", h);
        for mut h in hooks {
            if let Some(m) = h.as_object_mut() {
                m.remove("agents");
            }
            // A shell would read it as its own.
            if h["run"].as_str().is_some_and(|r| r.contains(ASKED)) {
                left.push(json!({ "what": h["run"], "why": "this hook is left out: a value you give cannot stand in its command" }));
                continue;
            }
            if !out.contains(&h) {
                out.push(h);
            }
        }
        left.extend(not.into_iter().map(|l| {
            let what = l["what"].as_str().or_else(|| l["event"].as_str());
            json!({ "what": what, "why": format!("this hook is left out: {}", l["why"].as_str().unwrap_or_default()) })
        }));
    }
    out
}

/// What it asks the person for.
fn asks(v: &Value) -> Vec<Asked> {
    let good = |k: &str| {
        !k.starts_with(|c: char| c.is_ascii_digit())
            && !k.is_empty()
            && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let all = v.as_object().into_iter().flatten();
    all.filter(|(k, _)| good(k))
        .map(|(key, a)| {
            let text = |k: &str| a[k].as_str().unwrap_or_default().trim().to_owned();
            let title = text("title");
            let kind = text("type");
            Asked {
                key: key.clone(),
                title: if title.is_empty() { key.clone() } else { title },
                about: text("description"),
                kind: if kind.is_empty() {
                    "string".to_owned()
                } else {
                    kind
                },
                required: a["required"] == true,
                secret: a["sensitive"] == true,
                usual: a["default"].clone(),
                options: serde_json::from_value(a["options"].clone()).unwrap_or_default(),
            }
        })
        .collect()
}

/// Reads all that these files say. Nothing runs.
fn see(dir: &Path, files: Vec<String>, sum: String) -> Result<Seen, String> {
    let v = match manifest_in(dir) {
        Some(m) => json_of(dir, m)?,
        None if has_parts(dir) => json!({}),
        None => return Err("there is no plugin in it".to_owned()),
    };
    let text = |k: &str| v[k].as_str().unwrap_or_default().trim().to_owned();
    let folder = dir.file_name().unwrap_or_default().to_string_lossy();
    let title = [text("displayName"), text("name"), folder.into_owned()]
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or_default();
    let name = name_of(v["name"].as_str().unwrap_or(&title));
    if name.is_empty() {
        return Err("it has no name".to_owned());
    }
    let mut left = Vec::new();
    let at = places(&v, "skills", "skills");
    let mut skills_at: Vec<String> = files
        .iter()
        .filter_map(|f| f.strip_suffix("/SKILL.md"))
        .filter(|d| {
            at.iter().any(|a| {
                *d == a
                    || d.strip_prefix(a.as_str())
                        .is_some_and(|r| r.matches('/').count() == 1)
            })
        })
        .map(str::to_owned)
        .collect();
    skills_at.sort();
    let texts_at: Vec<String> = files
        .iter()
        .filter(|f| f.ends_with(".md") && is_below(f, "instructions"))
        .cloned()
        .collect();
    let hooks = hooks_in(dir, &v, &files, &mut left);
    let servers_text = if v["mcpServers"].is_object() {
        json!({ "mcpServers": v["mcpServers"] }).to_string()
    } else {
        places(&v, "mcpServers", ".mcp.json")
            .iter()
            .find(|f| files.contains(f))
            .map_or_else(String::new, |f| {
                skills::text_of(dir, f).unwrap_or_else(|why| {
                    left.push(json!({ "what": f, "why": why }));
                    String::new()
                })
            })
    };
    for (key, usual, what) in [
        (
            "lspServers",
            ".lsp.json",
            "language servers: this app has its own",
        ),
        (
            "outputStyles",
            "output-styles",
            "styles of answers, which only Claude Code knows",
        ),
    ] {
        let has = |f: &String| !usual.is_empty() && is_below(f, usual);
        if !v[key].is_null() || files.iter().any(has) {
            left.push(json!({ "what": key, "why": what }));
        }
    }
    let author = v["author"]["name"]
        .as_str()
        .or_else(|| v["author"].as_str());
    let asks = asks(&v["userConfig"]);
    Ok(Seen {
        asks,
        title,
        about: text("description"),
        version: text("version"),
        author: author.unwrap_or_default().to_owned(),
        homepage: [text("homepage"), text("repository")]
            .into_iter()
            .find(|h| h.starts_with("https://"))
            .unwrap_or_default(),
        dir: dir.to_owned(),
        sum,
        programs: files
            .iter()
            .filter(|f| skills::runs(dir, f))
            .cloned()
            .collect(),
        skills: skills::of_plugin(dir, &skills_at, &name),
        texts: rules::of_plugin(dir, &texts_at),
        skills_at,
        texts_at,
        hooks,
        servers_text,
        servers: Vec::new(),
        commands: named(dir, &files, &places(&v, "commands", "commands")),
        helpers: named(dir, &files, &places(&v, "agents", "agents")),
        left,
        name,
        files,
    })
}

/// All its files; an error when they are too many.
pub(crate) fn files_in(dir: &Path) -> Result<Vec<String>, String> {
    skills::files_of(dir, MOST_FILES, MOST_BYTES)
}

pub(crate) fn look(dir: &Path) -> Result<Seen, String> {
    let files = files_in(dir)?;
    let sum = skills::sum_of(dir, &files).map_err(|e| e.to_string())?;
    see(dir, files, sum)
}

/// The folders below this one that a list of plugins in it names.
fn on_a_list(dir: &Path) -> Vec<PathBuf> {
    let Ok(v) = plugin_lists::in_folder(dir) else {
        return Vec::new();
    };
    let Ok(top) = dir.canonicalize() else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = Vec::new();
    for p in v["plugins"].as_array().into_iter().flatten() {
        let at = p["source"].as_str().and_then(inside);
        if let Some(at) = at.and_then(|a| top.join(a).canonicalize().ok())
            && at.starts_with(&top)
            && !out.contains(&at)
        {
            out.push(at);
        }
    }
    out.truncate(MOST_PLUGINS);
    out
}

/// The plugins in and below this folder.
fn within(dir: &Path) -> Result<Vec<Seen>, String> {
    let is = |d: &Path| manifest_in(d).is_some() || has_parts(d);
    let real = |d: &Path| d.canonicalize().unwrap_or_else(|_| d.to_path_buf());
    let mut named: Vec<Seen> = on_a_list(dir).iter().filter_map(|d| look(d).ok()).collect();
    if !named.is_empty() {
        named.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(named);
    }
    if is(dir) {
        return look(&real(dir)).map(|s| vec![s]);
    }
    let mut out = Vec::new();
    let mut todo = vec![(dir.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((d, deep)) = todo.pop() {
        seen += 1;
        if out.len() >= MOST_PLUGINS || seen > 5_000 {
            break;
        }
        if deep > 0 && is(&d) {
            match look(&real(&d)) {
                Ok(s) => out.push(s),
                Err(e) => tracing::warn!(path = %d.display(), error = %e, "no plugin"),
            }
            continue;
        }
        if deep >= 4 {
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
    if out.is_empty() {
        return Err(
            "there is no plugin in it: one has a file .claude-plugin/plugin.json, or \
                    folders such as skills and hooks"
                .to_owned(),
        );
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

// ---- its MCP servers -------------------------------------------------------

/// Text of its file of servers with its folders put in.
fn with_places(text: &str, dir: &Path, keeps: &Path) -> String {
    fn walk(v: &mut Value, dir: &Path, keeps: &str) {
        match v {
            Value::String(s) => *s = placed_in(s, dir).replace(DATA, keeps),
            Value::Array(l) => l.iter_mut().for_each(|v| walk(v, dir, keeps)),
            Value::Object(m) => m.values_mut().for_each(|v| walk(v, dir, keeps)),
            _ => {}
        }
    }
    let Ok(mut v) = serde_json::from_str::<Value>(text) else {
        return text.to_owned();
    };
    walk(&mut v, dir, &keeps.to_string_lossy());
    v.to_string()
}

/// Puts what the person answered into a server. Whether a secret stands where
/// it would lie open: only values and headers are kept in the keychain.
fn with_answers(ctx: &ModuleContext, s: &Seen, k: &Kept, v: &mut Value) -> bool {
    fn walk(v: &mut Value, from: &str, to: &str) -> bool {
        match v {
            Value::String(s) if s.contains(from) => {
                *s = s.replace(from, to);
                true
            }
            Value::Array(l) => {
                l.iter_mut()
                    .filter_map(|v| walk(v, from, to).then_some(()))
                    .count()
                    > 0
            }
            Value::Object(m) => {
                m.values_mut()
                    .filter_map(|v| walk(v, from, to).then_some(()))
                    .count()
                    > 0
            }
            _ => false,
        }
    }
    if !v.to_string().contains(ASKED) {
        return false;
    }
    let mut bare = false;
    for a in &s.asks {
        let from = format!("{ASKED}{}}}", a.key);
        if a.secret {
            let value = secret(ctx, &s.name, &a.key);
            for k in ["env", "headers"] {
                walk(&mut v[k], &from, &value);
            }
            bare |= walk(v, &from, "");
        } else {
            walk(v, &from, &k.answer(a));
        }
    }
    bare
}

async fn read_servers(ctx: &ModuleContext, text: &str) -> Result<Vec<Value>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let v = ctx
        .invoke("mcp.read", json!({ "text": text }))
        .await
        .map_err(|e| e.to_string())?;
    Ok(v["servers"].as_array().cloned().unwrap_or_default())
}

/// Puts the servers it brings among what is seen, without the values they get.
async fn with_servers(ctx: &ModuleContext, s: &mut Seen) {
    match read_servers(ctx, &s.servers_text).await {
        Ok(mut l) => {
            for v in &mut l {
                for k in ["env", "headers"] {
                    let names: Vec<String> = v[k]
                        .as_object()
                        .map(|m| m.keys().cloned().collect())
                        .unwrap_or_default();
                    v[k] = json!(names);
                }
            }
            s.servers = l;
        }
        Err(why) => s.left.push(json!({ "what": "MCP servers", "why": why })),
    }
}

/// The servers that came with a plugin, as they are kept now.
async fn servers_of(ctx: &ModuleContext, name: &str) -> (Vec<Value>, Vec<String>) {
    let v = ctx.invoke("mcp.list", json!({})).await.unwrap_or_default();
    let all = v["servers"].as_array().cloned().unwrap_or_default();
    let names = all
        .iter()
        .filter_map(|k| k["server"]["name"].as_str())
        .map(str::to_ascii_lowercase)
        .collect();
    let its = all
        .into_iter()
        .map(|mut k| k["server"].take())
        .filter(|s| s["plugin"] == name)
        .collect();
    (its, names)
}

/// Adds its servers, or brings those of before to what they are now. What the
/// person chose at one stays. Gives those that cannot be had, with why.
async fn put_servers(ctx: &ModuleContext, s: &Seen, dir: &Path, k: &Kept) -> R<Vec<Value>> {
    let keeps = place(ctx, KEEPS, &s.name)?;
    let text = with_places(&s.servers_text, dir, &keeps);
    let mut missed = Vec::new();
    let mut new = read_servers(ctx, &text).await.unwrap_or_default();
    new.retain_mut(|v| {
        let bare = with_answers(ctx, s, k, v);
        if bare {
            missed.push(
                json!({ "what": v["name"], "why": "it wants a secret where others could read it" }),
            );
        }
        !bare
    });
    let (had, mut taken) = servers_of(ctx, &s.name).await;
    let mut stay: Vec<String> = Vec::new();
    for mut v in new {
        let plain: String = v["name"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .take(40)
            .collect();
        let longer: String = format!("{}-{plain}", s.name).chars().take(40).collect();
        let named = |h: &&Value| h["name"] == plain.as_str() || h["name"] == longer.as_str();
        let before = had.iter().find(named);
        let name = match before.and_then(|b| b["name"].as_str()) {
            Some(n) => n.to_owned(),
            None if taken.contains(&plain.to_ascii_lowercase()) => longer.clone(),
            None => plain.clone(),
        };
        if let Some(b) = before {
            for k in ["agents", "projects", "off", "without", "each", "seconds"] {
                if !b[k].is_null() {
                    v[k] = b[k].clone();
                }
            }
        }
        v["name"] = json!(name);
        v["plugin"] = json!(s.name);
        stay.push(name.clone());
        taken.push(name.to_ascii_lowercase());
        let q = json!({ "server": v, "was": before.map(|b| &b["name"]) });
        if let Err(e) = ctx.invoke("mcp.save", q).await {
            missed.push(json!({ "what": name, "why": e.to_string() }));
        }
    }
    for h in had.iter().filter_map(|h| h["name"].as_str()) {
        if !stay.iter().any(|s| s == h) {
            ctx.invoke("mcp.remove", json!({ "name": h })).await?;
        }
    }
    Ok(missed)
}

// ---- the commands of the window --------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Ask {
    source: String,
    dir: PathBuf,
    sum: String,
    file: String,
    name: String,
    on: Option<bool>,
    /// A part of it to switch in place of all of it.
    part: String,
    agents: Option<Vec<String>>,
    projects: Option<Vec<PathBuf>>,
    /// One of a list: the list, and its name there.
    list: String,
    entry: String,
    /// A list to read now.
    again: String,
    /// Answers to what it asks; null takes one back.
    values: Option<BTreeMap<String, Value>>,
}

/// Which list a folder that was looked at came from, as we brought it.
static CAME: LazyLock<Mutex<HashMap<PathBuf, (String, String)>>> = LazyLock::new(Mutex::default);

fn came() -> MutexGuard<'static, HashMap<PathBuf, (String, String)>> {
    CAME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells everything that shows a part of a plugin.
async fn changed(ctx: &ModuleContext) {
    let _ = ctx.tell(CHANGED, json!({}));
    skills::changed(ctx);
    rules::changed(ctx);
    hook_book::changed(ctx, json!({})).await;
}

pub(crate) async fn off_thread<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> R<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(fail)
}

/// Letters an agent is told of it as a session starts.
fn letters(s: &Seen) -> usize {
    let skills = serde_json::to_value(&s.skills).unwrap_or_default();
    let texts = serde_json::to_value(&s.texts).unwrap_or_default();
    let of = |l: &Value, keys: [&str; 2]| -> usize {
        l.as_array()
            .into_iter()
            .flatten()
            .flat_map(|v| keys.map(|k| v[k].as_str().map_or(0, |t| t.chars().count() + 3)))
            .sum()
    };
    of(&skills, ["name", "about"]) + of(&texts, ["title", "text"])
}

fn shown(s: &Seen) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or_default();
    v["letters"] = json!(letters(s));
    v["hooks"] = s
        .hooks
        .iter()
        .map(|h| json!({ "id": hook_id(&s.name, h), "hook": h }))
        .collect();
    v
}

async fn list(ctx: &ModuleContext) -> R<Value> {
    let mut out = Vec::new();
    let has = plugin_found::by_agent(ctx);
    for (name, k) in book(ctx) {
        let dir = place(ctx, PLACE, &name)?;
        let of = k.clone();
        let read = off_thread(move || Ok(as_agreed(&dir, &of, true))).await?;
        let mut v = match read {
            Ok(s) => {
                let mut s = (*s).clone();
                with_servers(ctx, &mut s).await;
                let mut v = shown(&s);
                v["needs"] = json!(k.needs(&s));
                v
            }
            Err(e) => json!({ "name": name, "title": name, "problem": e }),
        };
        if v["problem"].is_null()
            && let Err(e) = plugin_lists::may(ctx, &k.list)
        {
            v["problem"] = json!(e);
        }
        v["values"] = json!(k.values);
        v["secrets"] = json!(k.secrets);
        v["list"] = json!(k.list);
        let itself = has
            .iter()
            .filter(|h| h.plugins.iter().any(|p| p.counts && p.name == name));
        v["itself"] = itself.map(|h| h.agent.clone()).collect();
        v["on"] = json!(!k.off);
        v["source"] = json!(k.source);
        v["added"] = json!(k.added);
        v["without"] = json!(k.without);
        v["for"] = json!(k.whom);
        // As they are kept now: one may have another name here.
        v["servers_now"] = json!(servers_of(ctx, &name).await.0);
        out.push(v);
    }
    Ok(json!({ "on": count(ctx), "plugins": out }))
}

async fn take(ctx: &ModuleContext, q: Ask) -> R<Value> {
    let from = q.dir.clone();
    let s = off_thread(move || look(&from)).await?;
    // Exactly what the person was shown.
    if s.sum != q.sum {
        return Err(fail("it changed meanwhile: look at it again"));
    }
    let (list, entry) = came().get(&s.dir).cloned().unwrap_or_default();
    plugin_lists::may(ctx, &list).map_err(fail)?;
    let to = place(ctx, PLACE, &s.name)?;
    let (from, name, at, sum) = (s.dir.clone(), s.name.clone(), to.clone(), s.sum.clone());
    let files = s.files.clone();
    off_thread(move || {
        skills::placed(&at, &name, |part| {
            skills::copy_files(&from, files.iter().map(String::as_str), part)?;
            let now = skills::sum_of(part, &files).map_err(|e| e.to_string())?;
            if now == sum {
                Ok(())
            } else {
                Err("it changed meanwhile: look at it again".to_owned())
            }
        })
    })
    .await?;
    let before = book(ctx).remove(&s.name).unwrap_or_default();
    let missed = put_servers(ctx, &s, &to, &before).await?;
    change(ctx, |b| {
        let k = b.entry(s.name.clone()).or_default();
        (k.list, k.entry) = (list, entry);
        k.sum.clone_from(&s.sum);
        k.files.clone_from(&s.files);
        k.source = if q.source.is_empty() {
            q.dir.to_string_lossy().into_owned()
        } else {
            q.source
        };
        k.added = now();
    })?;
    changed(ctx).await;
    Ok(json!({ "name": s.name, "missed": missed }))
}

/// Keeps what the person answered, and gives its servers the new values.
async fn answer(ctx: &ModuleContext, name: &str, values: BTreeMap<String, Value>) -> R<Value> {
    let gone = || fail(format!("there is no plugin `{name}`"));
    let k = book(ctx).remove(name).ok_or_else(gone)?;
    let dir = place(ctx, PLACE, name)?;
    let (at, of) = (dir.clone(), k.clone());
    let s = off_thread(move || as_agreed(&at, &of, true)).await?;
    let mut plain = k.values;
    let mut secrets = k.secrets;
    for (key, v) in values {
        let a = s.asks.iter().find(|a| a.key == key);
        let a = a.ok_or_else(|| fail(format!("it does not ask for `{key}`")))?;
        let none = v.is_null() || v == "";
        if a.secret {
            secrets.retain(|s| *s != key);
            if none {
                ctx.delete_secret(&secret_key(name, &key))?;
            } else {
                ctx.set_secret(
                    &secret_key(name, &key),
                    plugin_sdk::Secret::new(in_words(&v)),
                )?;
                secrets.push(key);
            }
        } else if none {
            plain.remove(&key);
        } else {
            let fits = match a.kind.as_str() {
                "number" => v.is_number(),
                "boolean" => v.is_boolean(),
                _ => v.is_string() || v.is_array(),
            };
            let one_of = a.options.is_empty() || a.options.contains(&in_words(&v));
            if !fits || !one_of {
                return Err(fail(format!("this is no answer to `{}`", a.title)));
            }
            plain.insert(key, v);
        }
    }
    let k = change(ctx, |b| {
        let k = b.get_mut(name).ok_or_else(gone)?;
        (k.values, k.secrets) = (plain, secrets);
        Ok::<_, PluginError>(k.clone())
    })??;
    let missed = put_servers(ctx, &s, &dir, &k).await?;
    changed(ctx).await;
    Ok(json!({ "missed": missed }))
}

async fn set(ctx: &ModuleContext, q: Ask) -> R<Value> {
    if let Some(values) = q.values {
        return answer(ctx, &q.name, values).await;
    }
    let gone = || fail(format!("there is no plugin `{}`", q.name));
    change(ctx, |b| {
        let k = b.get_mut(&q.name).ok_or_else(gone)?;
        match q.on {
            Some(on) if q.part.is_empty() => k.off = !on,
            Some(on) => {
                k.without.retain(|p| *p != q.part);
                if !on {
                    k.without.push(q.part.clone());
                }
            }
            None => {}
        }
        if let Some(a) = &q.agents {
            k.whom.agents.clone_from(a);
        }
        if let Some(p) = &q.projects {
            k.whom.projects.clone_from(p);
        }
        Ok::<_, PluginError>(())
    })??;
    changed(ctx).await;
    Ok(json!({}))
}

/// Takes one away with all that came with it.
async fn remove(ctx: &ModuleContext, name: &str) -> R<Value> {
    let Some(k) = book(ctx).remove(name) else {
        return Err(fail(format!("there is no plugin `{name}`")));
    };
    for s in servers_of(ctx, name).await.0 {
        ctx.invoke("mcp.remove", json!({ "name": s["name"] }))
            .await?;
    }
    for key in &k.secrets {
        ctx.delete_secret(&secret_key(name, key))?;
    }
    // From here on nothing of it counts, even if a file cannot be deleted.
    change(ctx, |b| b.remove(name))?;
    hook_book::forget(ctx, &format!("plugin:{name}:"))?;
    let mut done = Ok(());
    for what in [PLACE, KEEPS, LENT] {
        let at = place(ctx, what, name)?;
        if at.exists()
            && let Err(e) = std::fs::remove_dir_all(&at)
        {
            done = Err(fail(format!(
                "it counts no more, but {} could not be deleted: {e}",
                at.display()
            )));
        }
    }
    changed(ctx).await;
    done.map(|()| json!({}))
}

async fn from_list(ctx: &ModuleContext, list: &str, entry: &str, again: bool) -> R<Vec<Seen>> {
    let dir = plugin_lists::bring(ctx, list, entry, again).await?;
    let s = off_thread(move || look(&dir)).await?;
    came().insert(s.dir.clone(), (list.to_owned(), entry.to_owned()));
    Ok(vec![s])
}

/// One that is not there yet, for the page; with what is another in it when
/// another state of it is there.
async fn looked_at(ctx: &ModuleContext, mut s: Seen) -> Value {
    with_servers(ctx, &mut s).await;
    let mut v = shown(&s);
    let Some(k) = book(ctx).remove(&s.name) else {
        v["had"] = Value::Null;
        return v;
    };
    v["had"] = json!(k.sum == s.sum);
    if k.sum == s.sum {
        return v;
    }
    let Ok(dir) = place(ctx, PLACE, &s.name) else {
        return v;
    };
    let at = dir.clone();
    let old = off_thread(move || {
        let s = see(&at, k.files.clone(), k.sum.clone());
        Ok(s.ok())
    });
    if let Ok(Some(mut old)) = old.await {
        with_servers(ctx, &mut old).await;
        let files = off_thread({
            let (old, s) = (old.clone(), s.clone());
            move || Ok(files_changed(&old, &s))
        });
        let files = files.await.unwrap_or_default();
        v["changes"] = json!({
            "version": old.version, "dir": dir, "parts": parts_changed(&old, &s, &files),
            "files": files.iter().map(|(f, how)| json!({ "file": f, "how": how })).collect::<Vec<_>>(),
        });
    }
    v
}

type Changes = BTreeMap<String, &'static str>;

fn files_changed(old: &Seen, new: &Seen) -> Changes {
    let mut out = Changes::new();
    for f in &new.files {
        let same = || std::fs::read(old.dir.join(f)).ok() == std::fs::read(new.dir.join(f)).ok();
        if !old.files.contains(f) {
            out.insert(f.clone(), "new");
        } else if !same() {
            out.insert(f.clone(), "changed");
        }
    }
    for f in old.files.iter().filter(|f| !new.files.contains(f)) {
        out.insert(f.clone(), "gone");
    }
    out
}

/// Which of its parts are new, changed or gone.
fn parts_changed(old: &Seen, new: &Seen, files: &Changes) -> Vec<Value> {
    // Each part by its kind and name, with all that makes it what it is.
    let parts = |s: &Seen| -> BTreeMap<(&'static str, String), String> {
        let mut out = BTreeMap::new();
        for (d, k) in s.skills_at.iter().zip(&s.skills) {
            let touched = files.keys().any(|f| is_below(f, d) && f != d);
            let mark = if touched {
                s.sum.clone()
            } else {
                String::new()
            };
            out.insert(("skill", k.name.clone()), mark);
        }
        for h in &s.hooks {
            out.insert(("hook", hook_id(&s.name, h)), h.to_string());
        }
        for v in &s.servers {
            let name = v["name"].as_str().unwrap_or_default().to_owned();
            out.insert(("server", name), v.to_string());
        }
        for (f, t) in s.texts_at.iter().zip(&s.texts) {
            let mark = files.get(f).map(|_| s.sum.clone()).unwrap_or_default();
            out.insert(("text", t.id.clone()), mark);
        }
        for (kind, l) in [("command", &s.commands), ("helper", &s.helpers)] {
            for n in l {
                let mark = files
                    .get(&n.file)
                    .map(|_| s.sum.clone())
                    .unwrap_or_default();
                out.insert((kind, n.name.clone()), mark);
            }
        }
        for a in &s.asks {
            out.insert(("asks", a.key.clone()), json!(a).to_string());
        }
        out
    };
    let (was, now) = (parts(old), parts(new));
    let line = |k: &(&str, String), how: &str| json!({ "kind": k.0, "name": k.1, "how": how });
    let mut out: Vec<Value> = now
        .iter()
        .filter_map(|(k, v)| match was.get(k) {
            None => Some(line(k, "new")),
            Some(o) if o != v => Some(line(k, "changed")),
            _ => None,
        })
        .collect();
    for k in was.keys().filter(|k| !now.contains_key(*k)) {
        let mut l = line(k, "gone");
        if let Some(h) = old.hooks.iter().find(|h| hook_id(&old.name, h) == k.1) {
            l["name"] = [&h["run"], &h["url"]]
                .into_iter()
                .find(|v| v.is_string())
                .cloned()
                .unwrap_or_default();
        }
        out.push(l);
    }
    out
}

/// The commands `ai.plugins.*` of the window.
pub(crate) async fn command(ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
    let p = if p.is_null() { json!({}) } else { p };
    if command == "ai.plugins.make" {
        let q = serde_json::from_value(p).map_err(|e| fail(e.to_string()))?;
        return plugin_make::make(ctx, q).await;
    }
    let q: Ask = serde_json::from_value(p).map_err(|e| fail(e.to_string()))?;
    match command {
        "ai.plugins.fetch" => {
            let source = q.source.trim();
            let found = if !q.list.is_empty() {
                from_list(ctx, &q.list, &q.entry, false).await?
            } else if source.is_empty() {
                return Err(fail("`source` is missing"));
            } else {
                plugin_lists::may(ctx, "").map_err(fail)?;
                let dir = skills::bring(ctx, source, "plugins-in").await?;
                off_thread(move || within(&dir)).await?
            };
            let mut out = Vec::new();
            for s in found {
                out.push(looked_at(ctx, s).await);
            }
            Ok(json!({ "plugins": out }))
        }
        // What stands where it came from now.
        "ai.plugins.check" => {
            let gone = || fail(format!("there is no plugin `{}`", q.name));
            let k = book(ctx).remove(&q.name).ok_or_else(gone)?;
            let found = if k.list.is_empty() {
                plugin_lists::may(ctx, "").map_err(fail)?;
                let dir = skills::bring(ctx, &k.source, "plugins-in").await?;
                off_thread(move || within(&dir)).await?
            } else {
                from_list(ctx, &k.list, &k.entry, true).await?
            };
            let s = found.into_iter().find(|s| s.name == q.name);
            let s = s.ok_or_else(|| fail("it is no longer where it came from"))?;
            Ok(json!({ "plugin": looked_at(ctx, s).await, "source": k.source }))
        }
        "ai.plugins.lists" => {
            let had = book(ctx);
            plugin_lists::tidy(ctx);
            let had = |name: &str, list: &str| had.get(name).map(|k| k.list == list);
            plugin_lists::listed(ctx, q.again.trim(), had).await
        }
        "ai.plugins.found" => {
            let mut out = Vec::new();
            for g in plugin_found::places(ctx) {
                let mut all = Vec::new();
                for f in g.plugins {
                    let dir = f.dir.clone();
                    let real = move || look(&dir.canonicalize().map_err(|e| e.to_string())?);
                    let mut v = match off_thread(real).await {
                        Ok(s) => looked_at(ctx, s).await,
                        Err(e) => {
                            json!({ "name": f.name, "title": f.name, "problem": e.to_string() })
                        }
                    };
                    v["on"] = json!(f.counts);
                    all.push(v);
                }
                if !all.is_empty() {
                    out.push(json!({ "kind": g.kind, "agents": g.agents, "plugins": all }));
                }
            }
            Ok(json!({ "found": out }))
        }
        "ai.plugins.list" => list(ctx).await,
        "ai.plugins.read" => {
            let text = off_thread(move || {
                if !q.dir.is_absolute() || !(manifest_in(&q.dir).is_some() || has_parts(&q.dir)) {
                    return Err("there is no plugin in this folder".to_owned());
                }
                skills::text_of(&q.dir, &q.file)
            })
            .await?;
            Ok(json!({ "text": text }))
        }
        "ai.plugins.take" => take(ctx, q).await,
        "ai.plugins.set" => set(ctx, q).await,
        "ai.plugins.remove" => remove(ctx, &q.name).await,
        other => Err(fail(format!("unknown command `{other}`"))),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn put(dir: &Path, file: &str, text: &str) {
        let at = dir.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    #[test]
    fn all_in_a_plugin_is_seen_and_what_cannot_be_had_is_said() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("p");
        let about = json!({
            "name": "Order Kit", "version": "1.2.0", "author": { "name": "Team" },
            "skills": ["./more/audit", "../../outside"], "userConfig": { "token": { "sensitive": true }, "1x": {} },
        });
        put(&d, ".claude-plugin/plugin.json", &about.to_string());
        let skill = |n: &str| format!("---\nname: {n}\ndescription: About {n}\n---\nDo it.\n");
        put(&d, "skills/orders/SKILL.md", &skill("orders"));
        put(&d, "skills/orders/run.sh", "echo 1");
        put(&d, "skills/orders/inner/SKILL.md", &skill("inner"));
        put(&d, "more/audit/SKILL.md", &skill("audit"));
        put(
            &d,
            "commands/db/reset.md",
            "---\ndescription: Reset it\n---\nGo.",
        );
        put(&d, "agents/reviewer.md", "# Looks at changes\n");
        put(
            &d,
            "instructions/java.md",
            "---\ntitle: Java\n---\nUse records.\n",
        );
        let hooks = json!({ "hooks": {
            "PreToolUse": [{ "matcher": "Bash", "hooks": [
                { "type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/check.sh" }] }],
            "TeammateIdle": [{ "hooks": [{ "type": "command", "command": "x" }] }],
        } });
        put(&d, "hooks/hooks.json", &hooks.to_string());
        // A list goes before what a search would find.
        let list = json!({ "plugins": [{ "name": "a", "source": "./p" }, { "source": "../x" }] });
        put(
            tmp.path(),
            ".claude-plugin/marketplace.json",
            &list.to_string(),
        );
        let s = within(tmp.path()).unwrap().remove(0);
        assert_eq!(
            (s.name.as_str(), s.title.as_str()),
            ("order-kit", "Order Kit")
        );
        assert_eq!(s.skills_at, ["more/audit", "skills/orders"]);
        assert_eq!(s.commands[0].name, "db:reset");
        assert_eq!(s.helpers[0].about, "Looks at changes");
        assert_eq!((s.hooks.len(), s.texts_at.len()), (1, 1));
        assert!(s.hooks[0]["agents"].is_null(), "for every agent");
        assert_eq!(s.programs, ["skills/orders/run.sh"]);
        let left: Vec<&str> = s.left.iter().filter_map(|l| l["what"].as_str()).collect();
        assert_eq!(left, ["x"]);
        assert_eq!((s.asks[0].key.as_str(), s.asks[0].secret), ("token", true));
        // One more byte is another plugin.
        put(&d, "skills/orders/run.sh", "echo 2");
        assert_ne!(look(&d).unwrap().sum, s.sum);
        assert!(within(&d.join("instructions")).is_err());
    }

    #[test]
    fn places_are_put_in_without_breaking_the_file() {
        let text = r#"{"a":{"command":"${CLAUDE_PLUGIN_ROOT}/x","env":{"K":"${TOKEN}"}}}"#;
        let out = with_places(text, Path::new(r"C:\a b"), Path::new("/keeps"));
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["a"]["command"], r"C:\a b/x");
        assert_eq!(v["a"]["env"]["K"], "${TOKEN}");
    }
}
