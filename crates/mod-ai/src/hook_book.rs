//! What is kept about hooks (ADR-0131): how the last runs went, which were
//! switched off after failing again and again, and the hooks of projects that
//! the person said yes to; and the page's commands.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use plugin_sdk::{ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hook_bring;
use crate::hooks::{self, Deed, Does, HOOKS, Hook, On, Told};
use crate::peer::fail;
use crate::ready;
use crate::session::{Store, now, own_dir, put_own};

/// Setting: whether the person's own hooks count at all.
const COUNT: &str = "ai.hooking.on";
/// Setting: whether hooks of a project count, once it has a yes.
const PROJECTS: &str = "ai.hooking.projects";
/// Setting: failures in a row after which a hook is switched off; 0 for never.
const OFF_AFTER: &str = "ai.hooking.off_after";
const CHANGED: &str = "ai.hooks.changed";
/// Where a project keeps its own.
const FILE: &str = ".ide/hooks.json";
const LONGEST: u64 = 256 * 1024;
const BOOK: &str = "hooks.json";
const RUNS: &str = "hook-runs.json";
const MOST_RUNS: usize = 100;
/// How much of an output is kept.
const MOST_OUTPUT: usize = 2_000;

type R<T> = Result<T, PluginError>;

/// What stands in the way of a hook.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Mark {
    fails: u32,
    /// Switched off since then.
    off: Option<u64>,
    why: String,
}

/// Hooks of a project as the person saw them. They count as they were then,
/// whatever becomes of the file: no agent can take a rule away by changing it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Agreed {
    sum: String,
    hooks: Vec<Value>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    marks: BTreeMap<String, Mark>,
    projects: BTreeMap<PathBuf, Agreed>,
}

/// One run, or one rule that spoke.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Run {
    pub(crate) at: u64,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) on: String,
    pub(crate) chat: String,
    /// A command, files, or whatever it was about.
    pub(crate) about: String,
    /// `ok`, `found`, `refused`, `asked`, `allowed`, `changed` or `failed`.
    pub(crate) result: String,
    pub(crate) code: Option<i32>,
    pub(crate) ms: u64,
    pub(crate) output: String,
}

/// Files are read and written whole, one at a time.
static KEEP: Mutex<()> = Mutex::new(());

fn read<T: Default + serde::de::DeserializeOwned>(ctx: &ModuleContext, file: &str) -> T {
    ctx.data_dir("agents")
        .and_then(|d| std::fs::read(d.join(file)).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn change<T, A>(ctx: &ModuleContext, file: &str, f: impl FnOnce(&mut T) -> A) -> R<A>
where
    T: Default + Serialize + serde::de::DeserializeOwned,
{
    let _one = KEEP.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = ctx
        .data_dir("agents")
        .ok_or_else(|| fail("there is no folder for agents"))?;
    let mut now: T = read(ctx, file);
    let out = f(&mut now);
    let kept = |e: std::io::Error| fail(format!("it could not be kept: {e}"));
    own_dir(&dir).map_err(kept)?;
    let bytes = serde_json::to_vec(&now).map_err(|e| fail(e.to_string()))?;
    put_own(&dir.join(file), &bytes).map_err(kept)?;
    Ok(out)
}

pub(crate) fn flag(ctx: &ModuleContext, key: &str) -> bool {
    ctx.setting(key).and_then(|v| v.as_bool()).unwrap_or(true)
}

/// Its name in the book: another program or another rule is another hook.
pub(crate) fn id_of(v: &Value) -> String {
    let mut v = v.clone();
    if let Some(m) = v.as_object_mut() {
        for k in ["name", "off", "agents", "projects"] {
            m.remove(k);
        }
    }
    let mut sum = core_fetch::sha256_bytes(v.to_string().as_bytes());
    sum.truncate(16);
    sum
}

pub(crate) fn hook(v: &Value) -> Result<Hook, String> {
    let mut h: Hook = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    h.id = id_of(v);
    Ok(h)
}

fn listed(ctx: &ModuleContext) -> Vec<Value> {
    match ctx.setting(HOOKS) {
        Some(Value::Array(l)) => l,
        _ => Vec::new(),
    }
}

/// Those of the person, each with how the book knows it.
pub(crate) fn own(ctx: &ModuleContext) -> Vec<(String, Value)> {
    let all = listed(ctx).into_iter();
    all.map(|v| (id_of(&v), v)).collect()
}

/// Those of the person do not count when they switched them off; those that an
/// organisation locked always do.
fn count(ctx: &ModuleContext) -> bool {
    flag(ctx, COUNT) || ctx.setting_locked(HOOKS)
}

/// All that count in these folders, in their order; everywhere without folders.
pub(crate) fn all(ctx: &ModuleContext, roots: Option<&[PathBuf]>) -> Vec<Hook> {
    let own = if count(ctx) { listed(ctx) } else { Vec::new() };
    let ready = if flag(ctx, COUNT) || ctx.setting_locked(ready::HOOKS) {
        ready::hooks(ctx)
    } else {
        Vec::new()
    };
    let plugins = if flag(ctx, COUNT) {
        crate::plugins::hooks(ctx)
    } else {
        Vec::new()
    };
    let projects = flag(ctx, PROJECTS);
    if own.is_empty() && ready.is_empty() && plugins.is_empty() && !projects {
        return Vec::new();
    }
    let book: Book = read(ctx, BOOK);
    let of_projects = book
        .projects
        .iter()
        .filter(|(at, _)| projects && roots.is_none_or(|l| l.iter().any(|r| r.starts_with(at))))
        .flat_map(|(_, a)| a.hooks.iter());
    let listed = own.iter().chain(of_projects).filter_map(|v| match hook(v) {
        Ok(h) => Some(h),
        Err(e) => {
            tracing::warn!(error = %e, "ignoring a hook that cannot be read");
            None
        }
    });
    ready
        .into_iter()
        .chain(listed)
        .chain(plugins)
        .filter(|h| !h.off)
        .filter(|h| h.on == On::Before || book.marks.get(&h.id).is_none_or(|m| m.off.is_none()))
        .collect()
}

pub(crate) fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut from = text.len() - most;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    format!("…{}", &text[from..])
}

/// Forgets how the hooks of a plugin did.
pub(crate) fn forget(ctx: &ModuleContext, begins: &str) -> R<()> {
    change(ctx, BOOK, |b: &mut Book| {
        b.marks.retain(|id, _| !id.starts_with(begins));
    })
}

/// It did its work and has nothing to tell.
pub(crate) fn well(ctx: &ModuleContext, h: &Hook) {
    if read::<Book>(ctx, BOOK).marks.contains_key(&h.id) {
        let _ = change(ctx, BOOK, |b: &mut Book| b.marks.remove(&h.id));
    }
}

/// Writes down a run. A hook that fails again and again is switched off, but
/// for one that guards a step: without it the step would go unasked.
pub(crate) async fn ran(ctx: &ModuleContext, h: &Hook, mut run: Run, broken: bool) {
    run.at = now();
    run.id.clone_from(&h.id);
    run.name = h.title();
    run.on = h.on.word().to_owned();
    run.output = cut(&run.output, MOST_OUTPUT);
    run.about = cut(&run.about, 300);
    let event = json!({
        "chat": run.chat, "hook": run.name, "on": run.on, "exit_code": run.code,
        "result": run.result, "ms": run.ms,
    });
    if let Err(e) = ctx.record("ai.hook.ran", None, event).await {
        tracing::warn!(error = %e, "could not record a hook");
    }
    let why = run.output.clone();
    let kept = change(ctx, RUNS, |l: &mut VecDeque<Run>| {
        l.push_front(run);
        l.truncate(MOST_RUNS);
    });
    if let Err(e) = kept {
        tracing::warn!(error = %e, "could not keep the run of a hook");
    }
    let known = read::<Book>(ctx, BOOK).marks.contains_key(&h.id);
    if !broken && !known {
        return;
    }
    let after = ctx.setting(OFF_AFTER).and_then(|v| v.as_u64()).unwrap_or(3);
    let stays = h.on == On::Before || after == 0 || ctx.setting_locked(HOOKS);
    let off = change(ctx, BOOK, |b: &mut Book| {
        if !broken {
            b.marks.remove(&h.id);
            return false;
        }
        let m = b.marks.entry(h.id.clone()).or_default();
        m.fails = m.fails.saturating_add(1);
        m.why = why;
        let off = !stays && m.off.is_none() && u64::from(m.fails) >= after;
        if off {
            m.off = Some(now());
        }
        off
    });
    if off.is_ok_and(|off| off) {
        changed(ctx, json!({ "off": h.title() })).await;
    }
}

pub(crate) async fn changed(ctx: &ModuleContext, what: Value) {
    if let Err(e) = ctx.record(CHANGED, None, what).await {
        tracing::warn!(error = %e, "could not tell of a change of hooks");
    }
}

/// A sum over the bytes of a file, its text and its hooks.
type Seen = (String, String, Vec<Value>);

/// The hooks in the file of a project; none without one.
fn in_project(root: &Path) -> Option<Result<Seen, String>> {
    let at = root.join(FILE);
    let meta = std::fs::metadata(&at).ok().filter(|m| m.is_file())?;
    if meta.len() > LONGEST {
        return Some(Err("the file is too long".to_owned()));
    }
    let text = match std::fs::read_to_string(&at) {
        Ok(t) => t,
        Err(e) => return Some(Err(e.to_string())),
    };
    let read = || {
        let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let list = v["hooks"].as_array().or_else(|| v.as_array());
        let list = list.cloned().ok_or("it has no list of hooks")?;
        for (n, v) in list.iter().enumerate() {
            hook(v).map_err(|e| format!("hook {}: {e}", n + 1))?;
        }
        let sum = core_fetch::sha256_bytes(text.as_bytes());
        Ok((sum, text.clone(), list))
    };
    Some(read())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct At {
    roots: Vec<PathBuf>,
}

fn list(ctx: &ModuleContext, at: &At) -> Value {
    let book: Book = read(ctx, BOOK);
    let one = |v: &Value| {
        let mut out = json!({ "id": id_of(v), "hook": v });
        if let Err(e) = hook(v) {
            out["problem"] = json!(e);
        }
        if let Some(m) = book.marks.get(&id_of(v)) {
            out["fails"] = json!(m.fails);
            out["off_since"] = json!(m.off);
            out["why"] = json!(m.why);
        }
        out
    };
    let own: Vec<Value> = listed(ctx).iter().map(one).collect();
    let projects: Vec<Value> = at
        .roots
        .iter()
        .filter_map(|root| {
            let yes = book.projects.get(root);
            let file = in_project(root);
            if file.is_none() && yes.is_none() {
                return None;
            }
            let counts = yes.map(|a| a.hooks.iter().map(one).collect::<Vec<_>>());
            let mut out = json!({ "root": root, "path": root.join(FILE), "counts": counts });
            out["stands"] = json!(match (&file, yes) {
                (None, _) => "gone",
                (Some(Err(e)), _) => {
                    out["problem"] = json!(e);
                    "bad"
                }
                (Some(Ok((sum, text, list))), yes) => {
                    if yes.is_some_and(|a| a.sum == *sum) {
                        "on"
                    } else {
                        out["sum"] = json!(sum);
                        out["text"] = json!(text);
                        out["hooks"] = json!(list.iter().map(one).collect::<Vec<_>>());
                        if yes.is_some() { "changed" } else { "waits" }
                    }
                }
            });
            Some(out)
        })
        .collect();
    let ready: Vec<Value> = ready::hooks_listed(ctx)
        .into_iter()
        .map(|mut r| {
            let id = format!("ide:{}", r["id"].as_str().unwrap_or_default());
            if let Some(m) = book.marks.get(&id) {
                r["fails"] = json!(m.fails);
                r["off_since"] = json!(m.off);
                r["why"] = json!(m.why);
            }
            r
        })
        .collect();
    let mark = |id: &str| match book.marks.get(id) {
        Some(m) => json!({ "fails": m.fails, "off_since": m.off, "why": m.why }),
        None => json!({}),
    };
    let runs: Vec<Run> = read(ctx, RUNS);
    json!({
        "plugins": crate::plugins::hooks_listed(ctx, mark),
        "ready": ready,
        "own": own, "counts": count(ctx), "projects": projects, "runs": runs,
        "projects_count": flag(ctx, PROJECTS),
    })
}

/// A yes for exactly what was seen, or taking it back.
#[derive(Debug, Deserialize)]
struct Yes {
    root: PathBuf,
    /// Of what the person saw; none takes the yes back.
    #[serde(default)]
    sum: Option<String>,
}

fn project(ctx: &ModuleContext, q: Yes) -> R<Value> {
    let agreed = match &q.sum {
        None => None,
        Some(seen) => {
            let (sum, _, hooks) = in_project(&q.root)
                .ok_or_else(|| fail("this project has no hooks any more"))?
                .map_err(fail)?;
            if sum != *seen {
                return Err(fail(
                    "the hooks of this project changed since you looked; look again",
                ));
            }
            Some(Agreed { sum, hooks })
        }
    };
    change(ctx, BOOK, |b: &mut Book| match agreed {
        Some(a) => {
            b.projects.insert(q.root, a);
        }
        None => {
            b.projects.remove(&q.root);
        }
    })?;
    Ok(json!({}))
}

/// A made-up step.
#[derive(Debug, Deserialize)]
struct Trial {
    hook: Value,
    root: PathBuf,
    #[serde(default)]
    chat: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    tool: String,
    #[serde(default)]
    text: String,
}

/// Tries a hook as it is written now. What it runs, it runs.
async fn trial(ctx: &ModuleContext, q: Trial) -> R<Value> {
    let h = hook(&q.hook).map_err(fail)?;
    let command = q.command.filter(|c| !c.trim().is_empty());
    let deed = Deed {
        tool: if command.is_some() && q.tool.is_empty() {
            "execute".to_owned()
        } else {
            q.tool
        },
        command,
        files: q.files,
        pattern: None,
    };
    let mut data = json!({ "agent": "trial" });
    match h.on {
        On::Before | On::After => {
            data["command"] = json!(deed.command);
            data["files"] = json!(deed.files);
            data["tool"] = json!(deed.tool);
        }
        On::Edit => data["files"] = json!(deed.files),
        On::Sent => data["text"] = json!(q.text),
        On::Helper | On::Helped => data["helper"] = json!(deed.tool),
        _ => {}
    }
    let fits = match h.on {
        On::Before | On::After | On::Edit | On::Helper | On::Helped => h.about(&deed),
        _ => true,
    };
    let mut out = json!({ "fits": fits });
    if !fits {
        return Ok(out);
    }
    if h.does.acts() {
        let told = Told {
            chat: &q.chat,
            on: h.on,
            root: &q.root,
            data,
        };
        let (gets, r) = hooks::act(ctx, &h, &told).await;
        out["gets"] = gets;
        out["result"] = json!(r.result(&h));
        out["code"] = json!(r.code);
        out["ms"] = json!(r.ms);
        out["output"] = json!(r.output);
        return Ok(out);
    }
    let v = hooks::rule(std::slice::from_ref(&h), &deed);
    out["result"] = json!(match h.does {
        Does::Refuse => "refused",
        Does::Ask => "asked",
        Does::Allow => "allowed",
        Does::Change if v.changed.is_none() => "ok",
        Does::Change => "changed",
        _ => "told",
    });
    out["output"] = json!(match h.does {
        Does::Refuse => v.refusal(),
        Does::Change => v.changed.unwrap_or_default(),
        _ => hooks::filled(
            &h.text,
            &json!({
                "folder": q.root, "branch": "feature/SHOP-12-fix", "ticket": "SHOP-12",
                "text": q.text,
            })
        ),
    });
    Ok(out)
}

pub(crate) async fn command(
    ctx: &ModuleContext,
    store: &Arc<Store>,
    name: &str,
    p: Value,
) -> R<Value> {
    fn as_is<T: serde::de::DeserializeOwned>(p: Value) -> R<T> {
        serde_json::from_value(p).map_err(|e| fail(e.to_string()))
    }
    match name {
        "ai.hooks.list" => Ok(list(ctx, &as_is(p)?)),
        "ai.hooks.found" => {
            let at: At = as_is(p)?;
            Ok(json!({ "files": hook_bring::found(&at.roots) }))
        }
        "ai.hooks.try" => {
            let q: Trial = as_is(p)?;
            if !q.chat.is_empty() && store.see(&q.chat, |_| ()).is_none() {
                return Err(fail("this session is not there any more"));
            }
            trial(ctx, q).await
        }
        "ai.hooks.again" => {
            let id = p["id"].as_str().unwrap_or_default().to_owned();
            change(ctx, BOOK, |b: &mut Book| b.marks.remove(&id))?;
            changed(ctx, json!({})).await;
            Ok(json!({}))
        }
        "ai.hooks.project" => {
            let v = project(ctx, as_is(p)?)?;
            changed(ctx, json!({})).await;
            Ok(v)
        }
        other => Err(fail(format!("unknown command `{other}`"))),
    }
}
