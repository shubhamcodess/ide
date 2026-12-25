//! Built-in module that reads the Spring side of a repository (northstar §20,
//! Spring batch, ADR-0064). Nothing of it runs on its own: it reads sources and
//! the metadata inside the libraries when it is asked, keeps what it read while
//! files stay the same, and forgets it when nobody asks any more. No server,
//! no build and no program of the person is started.
//!
//! Every command about a file takes `{root, path, text?}`: the workspace folder,
//! the file in it, and its text when it is not saved. Offsets are UTF-16.
//!
//! - `spring.model {root}`: `{projects: [{dir, boot, modules, beans, endpoints,
//!   configs, profiles}]}`.
//! - `spring.values {root}`: what the configuration files say, by line; a
//!   password or a token is never in it: `{files: [{path, module, entries}]}`.
//! - `spring.marks {root, path, text?}`: `{spring, marks, port}` to show beside lines.
//! - `spring.check {root, path, text?}`: `{problems}`.
//! - `spring.problems {root}`: the same for every file of a folder.
//! - `spring.complete {root, path, text, at}`: `{from, to, choices}`.
//! - `spring.about {root, path, text, at}`: `{markdown}` for a key.
//! - `spring.target {root, path, text, at}`: `{places}`.
//! - `spring.across {roots, endpoint}`: the other side of an endpoint, a call or
//!   a topic in other repositories: `{places}`.
//! - `spring.entity {root, path, text?, line}`: `{entity, why}`: the entity a line
//!   is in, with its table, columns and relations.
//! - `spring.entities {root}`: `{entities: [{name, table, path, line}]}`.
//! - `spring.method {root, path, text?, line, engine}`: `{name, query, why}`: what a
//!   method of a repository asks, as the SQL of an engine.
//! - `spring.sql {root, path, text?, jpql, engine, keep}`: `{query, why}`: a query in
//!   the words of the entities as SQL; `keep` keeps rows whose relation is empty.
//! - `spring.start {name, group, artifact, package, java, kotlin, gradle, boot,
//!   starters}`: `{files}` of a new application; nothing is written.

pub mod assist;
pub mod checks;
pub mod config;
pub mod entities;
pub mod facts;
pub mod jpql;
pub mod meta;
pub mod model;
pub mod queries;
pub mod start;
mod writing;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use assist::{Choice, Place};
use checks::Problem;
use meta::Jars;
use model::{Cache, Endpoint, Model};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "spring.model",
    "spring.values",
    "spring.marks",
    "spring.check",
    "spring.problems",
    "spring.complete",
    "spring.about",
    "spring.target",
    "spring.across",
    "spring.start",
    "spring.entity",
    "spring.entities",
    "spring.method",
    "spring.sql",
];

/// How long an answer about which files there are is good for.
const FRESH: Duration = Duration::from_secs(2);
/// Unused for so long, everything read is dropped.
const IDLE: Duration = Duration::from_secs(600);
/// Most repositories kept read at a time.
const MOST_OPEN: usize = 4;

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
}

#[derive(Debug, Deserialize)]
struct RootParam {
    root: PathBuf,
}

#[derive(Debug, Deserialize)]
struct FileParams {
    root: PathBuf,
    path: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    at: usize,
    #[serde(default)]
    line: u32,
    #[serde(default)]
    engine: String,
    #[serde(default)]
    jpql: String,
    #[serde(default)]
    keep: bool,
}

#[derive(Debug, Deserialize)]
struct AcrossParams {
    roots: Vec<PathBuf>,
    endpoint: Wanted,
}

#[derive(Debug, Deserialize)]
struct Wanted {
    method: String,
    path: String,
    kind: String,
}

/// UTF-16 units before a byte.
fn units(text: &str, byte: usize) -> usize {
    text.get(..byte).map_or(0, |t| t.encode_utf16().count())
}

/// The byte at a number of UTF-16 units.
fn byte_at(text: &str, at: usize) -> usize {
    let mut n = 0;
    for (i, c) in text.char_indices() {
        if n >= at {
            return i;
        }
        n += c.len_utf16();
    }
    text.len()
}

struct Held {
    model: Arc<Model>,
    cache: Cache,
    stamp: u64,
    jars: Vec<Vec<PathBuf>>,
    looked: Instant,
    used: Instant,
    /// The model with the text of an editor in it.
    draft: Option<(String, String, Arc<Model>)>,
}

/// A repository's endpoints alone, for looking across many.
struct Brief {
    stamp: u64,
    endpoints: Arc<Vec<(Endpoint, Place)>>,
}

#[derive(Default)]
struct State {
    held: Mutex<HashMap<PathBuf, Held>>,
    briefs: Mutex<HashMap<PathBuf, Brief>>,
    jars: Jars,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The builds of a folder: itself, or the ones directly in it.
fn builds(root: &Path) -> Vec<PathBuf> {
    if mod_build::detect_tool(root).is_some() {
        return vec![root.to_path_buf()];
    }
    let mut out: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && mod_build::detect_tool(p).is_some())
        .collect();
    out.sort();
    out
}

/// The build a file belongs to: the outermost in its repository.
fn build_of(root: &Path, file: &Path) -> Option<PathBuf> {
    let mut found = None;
    for a in file.ancestors().skip(1) {
        if !a.starts_with(root) {
            break;
        }
        if mod_build::detect_tool(a).is_some() {
            found = Some(a.to_path_buf());
        }
        if a.join(".git").exists() {
            break;
        }
    }
    found
}

impl State {
    /// The model of a build, read again where files changed.
    fn model(&self, root: &Path, cache_dir: Option<&Path>) -> R<Arc<Model>> {
        let mut all = lock(&self.held);
        let now = Instant::now();
        if let Some(h) = all.get_mut(root) {
            h.used = now;
            if h.looked.elapsed() < FRESH {
                return Ok(Arc::clone(&h.model));
            }
        }
        let project = mod_build::read(root)
            .map_err(|e| fail(e.to_string()))?
            .ok_or_else(|| fail("no Maven or Gradle build here"))?;
        let (jars, fresh) = jars_of(root, &project, cache_dir);
        // Without Spring no file is looked at.
        let flat: Vec<PathBuf> = jars.iter().flatten().cloned().collect();
        let scan = if model::uses_spring(&project, &flat) {
            model::scan(&project)
        } else {
            model::Scan::default()
        };
        if let Some(h) = all.get_mut(root)
            && h.stamp == scan.stamp
            && h.jars == jars
        {
            h.looked = now;
            return Ok(Arc::clone(&h.model));
        }
        let mut cache = all.remove(root).map(|h| h.cache).unwrap_or_default();
        let stamp = scan.stamp;
        let names: HashMap<&str, &Vec<PathBuf>> = project
            .modules
            .iter()
            .map(|m| m.name.as_str())
            .zip(&jars)
            .collect();
        let model = Arc::new(model::build(
            &project,
            scan,
            &|m| names.get(m).map(|j| (*j).clone()).unwrap_or_default(),
            fresh,
            &mut cache,
            &self.jars,
        ));
        if all.len() >= MOST_OPEN
            && let Some(old) = all
                .iter()
                .min_by_key(|(_, h)| h.used)
                .map(|(k, _)| k.clone())
        {
            all.remove(&old);
        }
        all.insert(
            root.to_path_buf(),
            Held {
                model: Arc::clone(&model),
                cache,
                stamp,
                jars,
                looked: now,
                used: now,
                draft: None,
            },
        );
        Ok(model)
    }

    /// The model with a file as the editor has it.
    fn drafted(
        &self,
        root: &Path,
        cache_dir: Option<&Path>,
        path: &str,
        text: &str,
    ) -> R<Arc<Model>> {
        let model = self.model(root, cache_dir)?;
        if !model.spring {
            return Ok(model);
        }
        if let Some((p, t, m)) = lock(&self.held).get(root).and_then(|h| h.draft.as_ref())
            && p == path
            && t == text
        {
            return Ok(Arc::clone(m));
        }
        let m = Arc::new(model.with(path, text));
        if let Some(h) = lock(&self.held).get_mut(root)
            && Arc::ptr_eq(&h.model, &model)
        {
            h.draft = Some((path.to_owned(), text.to_owned(), Arc::clone(&m)));
        }
        Ok(m)
    }

    /// The endpoints of a build; what was read for them is not kept.
    fn brief(&self, root: &Path) -> Arc<Vec<(Endpoint, Place)>> {
        let none = || Arc::new(Vec::new());
        let Ok(Some(project)) = mod_build::read(root) else {
            return none();
        };
        if !model::uses_spring(&project, &[]) {
            return none();
        }
        let scan = model::scan(&project);
        if let Some(b) = lock(&self.briefs).get(root)
            && b.stamp == scan.stamp
        {
            return Arc::clone(&b.endpoints);
        }
        let stamp = scan.stamp;
        let m = model::build(
            &project,
            scan,
            &|_| Vec::new(),
            false,
            &mut Cache::default(),
            &self.jars,
        );
        let endpoints = Arc::new(
            m.endpoints
                .iter()
                .map(|e| {
                    let mut e = e.clone();
                    let place = m.endpoint_place(&e);
                    if e.kind == "server" && e.path.starts_with('/') {
                        let part = m.sources.get(e.source).map_or(0, |s| s.part);
                        e.path = model::join(&m.base_path(part), &e.path);
                    }
                    (e, place)
                })
                .collect(),
        );
        lock(&self.briefs).insert(
            root.to_path_buf(),
            Brief {
                stamp,
                endpoints: Arc::clone(&endpoints),
            },
        );
        endpoints
    }

    /// Drops what was not asked for in a while; whether something is left.
    fn tidy(&self) -> bool {
        let mut held = lock(&self.held);
        held.retain(|_, h| h.used.elapsed() < IDLE);
        if held.is_empty() {
            lock(&self.briefs).clear();
            self.jars.clear();
            return false;
        }
        true
    }
}

/// The libraries of each module, as the build resolved them last, and whether
/// the build files are still the same.
fn jars_of(
    root: &Path,
    project: &mod_build::Project,
    cache_dir: Option<&Path>,
) -> (Vec<Vec<PathBuf>>, bool) {
    let cp = cache_dir
        .map(|c| mod_build::classpath_file(c, root))
        .and_then(|f| mod_build::classpath::load(&f));
    let fresh = cp
        .as_ref()
        .is_some_and(|c| c.fingerprint == project.fingerprint);
    let jars = project
        .modules
        .iter()
        .map(|m| {
            let mut out: Vec<PathBuf> = cp
                .iter()
                .filter_map(|c| c.modules.get(&m.name))
                .flat_map(|sets| sets.values())
                .flat_map(|s| s.runtime.iter().chain(&s.compile))
                .filter(|j| j.extension().is_some_and(|e| e == "jar"))
                .cloned()
                .collect();
            out.sort();
            out.dedup();
            out
        })
        .collect();
    (jars, fresh)
}

/// Everything a command about one file needs.
struct Asked {
    root: PathBuf,
    /// The build below the workspace folder, with `/` at the end, or nothing.
    lead: String,
    /// The file below the build.
    path: String,
    text: String,
    at: usize,
    line: u32,
    engine: String,
    jpql: String,
    keep: bool,
    model: Arc<Model>,
}

impl Asked {
    fn yaml(&self) -> bool {
        !self.path.ends_with(".properties")
    }

    fn is_config(&self) -> bool {
        config::is_config(self.path.rsplit('/').next().unwrap_or_default()).is_some()
    }

    fn places(&self, list: &[Place]) -> Vec<Value> {
        list.iter()
            .map(|p| put(&self.root, &self.lead, p))
            .collect()
    }
}

/// A place as the editor opens it: the folder and the path in it.
fn put(root: &Path, lead: &str, p: &Place) -> Value {
    json!({ "root": root, "path": format!("{lead}{}", p.path), "line": p.line, "col": p.col,
        "label": p.label, "detail": p.detail })
}

fn lead_of(root: &Path, build: &Path) -> String {
    let rel = build.strip_prefix(root).unwrap_or(Path::new(""));
    let rel = rel.to_string_lossy().replace('\\', "/");
    if rel.is_empty() {
        rel
    } else {
        format!("{rel}/")
    }
}

/// A text without the line that is being written: half a declaration makes the
/// rest of the file unreadable. Every offset stays.
fn without_line(text: &str, at: usize) -> String {
    let start = text
        .get(..at)
        .and_then(|t| t.rfind('\n'))
        .map_or(0, |i| i + 1);
    let end = text
        .get(at..)
        .and_then(|t| t.find('\n'))
        .map_or(text.len(), |i| at + i);
    match text.get(start..end) {
        Some(line) if !line.contains(['{', '}']) => {
            let mut out = text.to_owned();
            out.replace_range(start..end, &" ".repeat(line.len()));
            out
        }
        _ => text.to_owned(),
    }
}

fn ask(state: &State, cache_dir: Option<&Path>, q: FileParams, writing: bool) -> R<Option<Asked>> {
    if q.path.split('/').any(|s| s == "..") {
        return Err(fail("the path leaves the folder"));
    }
    let file = q.root.join(&q.path);
    let Some(build) = build_of(&q.root, &file) else {
        return Ok(None);
    };
    let lead = lead_of(&q.root, &build);
    let path = q.path.strip_prefix(&lead).unwrap_or(&q.path).to_owned();
    let text = match q.text {
        Some(t) => t,
        None => std::fs::read_to_string(&file).map_err(|e| fail(format!("{}: {e}", q.path)))?,
    };
    let at = byte_at(&text, q.at);
    let (line, engine, jpql, keep) = (q.line, q.engine, q.jpql, q.keep);
    let code = path.ends_with(".java") || path.ends_with(".kt");
    let model = if writing && code {
        state.drafted(&build, cache_dir, &path, &without_line(&text, at))?
    } else {
        state.drafted(&build, cache_dir, &path, &text)?
    };
    if !model.spring {
        return Ok(None);
    }
    Ok(Some(Asked {
        root: q.root,
        lead,
        path,
        text,
        at,
        line,
        engine,
        jpql,
        keep,
        model,
    }))
}

fn problems(list: &[Problem], text: &str) -> Vec<Value> {
    list.iter()
        .map(|p| {
            json!({ "from": units(text, p.at.from), "to": units(text, p.at.to), "line": p.at.line,
                "col": p.at.col, "message": p.message,
                "severity": if p.error { "error" } else { "warning" }, "fix": p.fix })
        })
        .collect()
}

fn choices(list: Vec<Choice>, text: &str) -> Vec<Value> {
    list.into_iter()
        .map(|c| {
            let edits: Vec<Value> = c
                .edits
                .iter()
                .map(|e| json!({ "from": units(text, e.from), "to": units(text, e.to), "insert": e.insert }))
                .collect();
            json!({ "label": c.label, "insert": c.insert, "detail": c.detail, "kind": c.kind,
                "doc": c.doc, "edits": edits })
        })
        .collect()
}

fn overview(m: &Model, root: &Path, build: &Path) -> Value {
    let lead = lead_of(root, build);
    let part = |source: usize| {
        m.sources
            .get(source)
            .and_then(|s| m.parts.get(s.part))
            .map_or("", |p| p.name.as_str())
    };
    let beans: Vec<Value> = m
        .beans
        .iter()
        .filter(|b| m.sources.get(b.source).is_some_and(|s| !s.test))
        .map(|b| {
            let p = m.place(b.source, b.at, &b.name, &b.ty);
            json!({ "name": b.name, "type": b.ty, "kind": b.kind, "module": part(b.source),
                "profiles": b.profiles, "conditional": b.conditional, "uses": m.goes_to(b).len(),
                "place": put(root, &lead, &p) })
        })
        .collect();
    let endpoints: Vec<Value> = m
        .endpoints
        .iter()
        .map(|e| {
            let of = m.sources.get(e.source).map_or(0, |s| s.part);
            let path = if e.kind == "server" && e.path.starts_with('/') {
                model::join(&m.base_path(of), &e.path)
            } else {
                e.path.clone()
            };
            json!({ "method": e.method, "path": path, "kind": e.kind, "handler": e.handler,
                "service": e.service, "module": part(e.source),
                "port": m.sources.get(e.source).map_or(8080, |s| m.port(&s.path)),
                "place": put(root, &lead, &m.endpoint_place(e)) })
        })
        .collect();
    let configs: Vec<Value> = m
        .configs
        .iter()
        .filter(|c| !c.test)
        .map(|c| {
            let profiles: std::collections::BTreeSet<&String> =
                c.config.docs.iter().flatten().collect();
            json!({ "path": format!("{lead}{}", c.path), "profiles": profiles,
                "module": m.parts.get(c.part).map(|p| &p.name),
                "keys": c.config.entries.iter().filter(|e| !e.holds).count() })
        })
        .collect();
    json!({
        "dir": lead.trim_end_matches('/'),
        "boot": m.boot,
        "modules": m.parts.iter().map(|p| &p.name).collect::<Vec<_>>(),
        "libraries": m.parts.iter().any(|p| !p.jars.is_empty()),
        "beans": beans,
        "endpoints": endpoints,
        "configs": configs,
        "profiles": m.profiles().into_keys().collect::<Vec<_>>(),
    })
}

/// Whether a setting is not to be shown: by its name, or an address with a password.
fn is_secret(key: &str, value: &str) -> bool {
    let k: String = key
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let named = [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "credential",
        "apikey",
        "accesskey",
        "privatekey",
        "jaasconfig",
        "authorization",
    ]
    .iter()
    .any(|w| k.contains(w));
    let inside = value.split_once("://").is_some_and(|(_, rest)| {
        rest.split(['/', '?'])
            .next()
            .is_some_and(|host| host.contains('@'))
    });
    // `${DB_PASSWORD}` only names where it is.
    let refers = value.starts_with("${") && value.ends_with('}') && !value.contains(':');
    (named || inside) && !refers && !value.is_empty()
}

fn values(m: &Model, root: &Path, build: &Path) -> Vec<Value> {
    let lead = lead_of(root, build);
    m.configs
        .iter()
        .filter(|c| !c.test)
        .map(|c| {
            let entries: Vec<Value> = c
                .config
                .entries
                .iter()
                .filter(|e| !e.holds)
                .map(|e| {
                    let hidden = is_secret(&e.key, &e.value);
                    json!({ "key": e.key, "line": e.value_at.line, "hidden": hidden,
                        "value": if hidden { "" } else { e.value.as_str() } })
                })
                .collect();
            json!({ "path": format!("{lead}{}", c.path), "entries": entries,
                "module": m.parts.get(c.part).map(|p| &p.name) })
        })
        .collect()
}

/// The Spring module.
#[derive(Default)]
pub struct SpringModule {
    state: Arc<State>,
    watching: Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for SpringModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpringModule").finish_non_exhaustive()
    }
}

impl SpringModule {
    /// The module as a kernel plugin.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::default())
    }

    /// Forgets everything once nobody asked for a while.
    fn forget_later(&self) {
        use std::sync::atomic::Ordering;
        if self.watching.swap(true, Ordering::AcqRel) {
            return;
        }
        let state: Weak<State> = Arc::downgrade(&self.state);
        let watching = Arc::clone(&self.watching);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(IDLE / 4).await;
                if !state.upgrade().is_some_and(|s| s.tidy()) {
                    watching.store(false, Ordering::Release);
                    return;
                }
            }
        });
    }
}

#[async_trait]
impl Module for SpringModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.spring".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(5),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:spring.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read"]),
                process: false,
                commands: Vec::new(),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        self.forget_later();
        let state = Arc::clone(&self.state);
        let dir = ctx.data_dir("cache");
        match command {
            "spring.start" => {
                let n: start::New = params(p)?;
                let files = start::files(&n).map_err(fail)?;
                Ok(json!({ "files": files }))
            }
            "spring.model" => {
                let q: RootParam = params(p)?;
                blocking(move || {
                    let mut projects = Vec::new();
                    for b in builds(&q.root) {
                        let m = state.model(&b, dir.as_deref())?;
                        if m.spring {
                            projects.push(overview(&m, &q.root, &b));
                        }
                    }
                    Ok(json!({ "projects": projects }))
                })
                .await
            }
            "spring.values" => {
                let q: RootParam = params(p)?;
                blocking(move || {
                    let mut files = Vec::new();
                    for b in builds(&q.root) {
                        let m = state.model(&b, dir.as_deref())?;
                        files.extend(values(&m, &q.root, &b));
                    }
                    Ok(json!({ "files": files }))
                })
                .await
            }
            "spring.entities" => {
                let q: RootParam = params(p)?;
                blocking(move || {
                    let mut out = Vec::new();
                    for b in builds(&q.root) {
                        let m = state.model(&b, dir.as_deref())?;
                        out.extend(entities_of(&m, &q.root, &lead_of(&q.root, &b)));
                    }
                    Ok(json!({ "entities": out }))
                })
                .await
            }
            "spring.problems" => {
                let q: RootParam = params(p)?;
                blocking(move || {
                    Ok(json!({ "files": all_problems(&state, dir.as_deref(), &q.root)? }))
                })
                .await
            }
            "spring.across" => {
                let q: AcrossParams = params(p)?;
                blocking(move || Ok(across(&state, &q))).await
            }
            "spring.marks" | "spring.check" | "spring.complete" | "spring.about"
            | "spring.target" | "spring.entity" | "spring.method" | "spring.sql" => {
                let q: FileParams = params(p)?;
                let command = command.to_owned();
                blocking(move || {
                    let a = ask(&state, dir.as_deref(), q, command == "spring.complete")?;
                    Ok(answer(&state, &command, a.as_ref()))
                })
                .await
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

fn answer(state: &State, command: &str, a: Option<&Asked>) -> Value {
    let Some(a) = a else {
        return json!({ "spring": false, "marks": [], "problems": [], "from": 0, "to": 0,
            "choices": [], "places": [], "markdown": null, "entity": null, "query": null,
            "why": "This file is in no Spring application" });
    };
    let m = &a.model;
    match command {
        "spring.marks" => {
            let marks: Vec<Value> = m
                .marks(&a.path)
                .into_iter()
                .map(|k| {
                    json!({ "line": k.line, "kind": k.kind, "title": k.title,
                        "places": a.places(&k.places), "endpoint": k.endpoint })
                })
                .collect();
            json!({ "spring": true, "marks": marks, "port": m.port(&a.path) })
        }
        "spring.check" => {
            let found = if a.is_config() {
                let name = a.path.rsplit('/').next().unwrap_or_default();
                let c = config::read(&a.text, a.yaml(), config::is_config(name).flatten());
                m.check_config(&a.path, &c, a.yaml(), &state.jars)
            } else {
                let mut found = m.check_source(&a.path);
                m.check_queries_written(&a.path, &a.text, &mut found);
                found
            };
            json!({ "spring": true, "problems": problems(&found, &a.text) })
        }
        "spring.complete" => {
            let (from, list) = if a.is_config() {
                m.complete_config(&a.text, a.at, a.yaml(), &state.jars)
            } else {
                m.sources
                    .iter()
                    .position(|s| s.path == a.path)
                    .and_then(|i| m.complete_query(i, &a.text, a.at))
                    .unwrap_or_else(|| m.complete_code(&a.path, &a.text, a.at))
            };
            json!({ "from": units(&a.text, from), "to": units(&a.text, a.at),
                "choices": choices(list, &a.text) })
        }
        "spring.about" => {
            let key = Model::key_at(&a.text, a.at).map(|(k, _)| k).or_else(|| {
                m.configs
                    .iter()
                    .find(|c| c.path == a.path)?
                    .config
                    .entries
                    .iter()
                    .find(|e| e.key_at.holds(a.at))
                    .map(|e| e.key.clone())
            });
            json!({ "markdown": key.and_then(|k| m.about(&k)) })
        }
        "spring.entity" => match m.entity_at(&a.path, a.line).and_then(|id| m.entity(id)) {
            Some(e) => json!({ "entity": entity(m, &e, &a.root, &a.lead), "why": null }),
            None => json!({ "entity": null, "why": "There is no entity here" }),
        },
        "spring.method" => match m.repository_method(&a.path, a.line) {
            Some((id, x)) => {
                let mut v = said(&x.name, m.method_query(id, x, &a.engine));
                v["module"] = json!(module_of(m, id.0));
                v
            }
            None => said(
                "",
                Err("There is no method of a repository here".to_owned()),
            ),
        },
        "spring.sql" => {
            let source = m.sources.iter().position(|s| s.path == a.path);
            said(
                "",
                m.free_query(source.unwrap_or(0), &a.jpql, &a.engine, a.keep),
            )
        }
        _ => json!({ "places": a.places(&m.targets(&a.path, &a.text, a.at)) }),
    }
}

/// The name of the module a source belongs to.
fn module_of(m: &Model, source: usize) -> Option<&str> {
    let s = m.sources.get(source)?;
    m.parts.get(s.part).map(|p| p.name.as_str())
}

fn said(name: &str, q: Result<queries::Query, String>) -> Value {
    match q {
        Ok(q) => json!({ "name": name, "query": q, "why": null }),
        Err(why) => json!({ "name": name, "query": null, "why": why }),
    }
}

/// An entity as the window needs it.
fn entity(m: &Model, e: &entities::Entity, root: &Path, lead: &str) -> Value {
    let place = |id: model::ClassId| {
        let c = m.class(id)?;
        Some(put(root, lead, &m.place(id.0, c.at, c.simple(), "")))
    };
    let own = |n: &entities::Name| json!({ "name": n.text, "exact": n.exact });
    let fields: Vec<Value> = e
        .fields
        .iter()
        .map(|f| {
            // What a relation to one leads by: `customer.id`.
            let key = f
                .to
                .filter(|_| f.kind == "one")
                .and_then(|t| m.entity(t))
                .and_then(|o| o.key().next().map(|k| k.name.clone()));
            let back = match &f.join {
                entities::Join::Mapped(b) => Some(b),
                _ => None,
            };
            json!({ "name": f.name, "column": f.column.as_ref().map(&own),
                "type": m.say_type(f), "kind": f.kind, "id": f.id, "table": f.table,
                "to": f.to.filter(|_| matches!(f.kind, "one" | "many")).and_then(&place),
                "key": key, "mapped": back,
                "stored": f.stored, "constants": f.constants, "length": f.length,
                "precision": f.precision, "scale": f.scale, "required": f.required,
                "unique": f.unique, "definition": f.definition, "large": f.large,
                "converted": f.converted, "generated": f.generated,
                "line": f.at.line, "source": m.sources.get(f.source).map(|s| format!("{lead}{}", s.path)) })
        })
        .collect();
    json!({ "name": e.name, "schema": e.schema.as_ref().map(&own),
        "tables": e.tables.iter().map(&own).collect::<Vec<_>>(),
        "several": e.only.as_ref().map(|(c, _)| &c.text),
        "place": place(e.class), "fields": fields, "notes": e.notes,
        "indexes": e.indexes.iter().map(|i| json!({ "columns": i.columns, "unique": i.unique })).collect::<Vec<_>>(),
        "module": module_of(m, e.class.0) })
}

fn entities_of(m: &Model, root: &Path, lead: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, s) in m.sources.iter().enumerate().filter(|(_, s)| !s.test) {
        for j in 0..s.facts.classes.len() {
            if let Some(e) = m.entity((i, j))
                && let Some(c) = m.class((i, j)).filter(|c| !c.mods.is_abstract)
            {
                out.push(json!({ "name": e.name,
                    "table": e.tables.first().map(|t| t.text.clone()),
                    "schema": e.schema.map(|s| s.text), "root": root,
                    "path": format!("{lead}{}", s.path), "line": c.at.line }));
            }
        }
    }
    out
}

fn all_problems(state: &State, dir: Option<&Path>, root: &Path) -> R<Vec<Value>> {
    let mut out = Vec::new();
    for b in builds(root) {
        let m = state.model(&b, dir)?;
        if !m.spring {
            continue;
        }
        let lead = lead_of(root, &b);
        let mut add = |path: &str, found: &[Problem]| {
            if !found.is_empty() {
                let text = std::fs::read_to_string(b.join(path)).unwrap_or_default();
                out.push(
                    json!({ "path": format!("{lead}{path}"), "problems": problems(found, &text) }),
                );
            }
        };
        for s in &m.sources {
            add(&s.path, &m.check_source(&s.path));
        }
        for c in &m.configs {
            let yaml = !c.path.ends_with(".properties");
            add(
                &c.path,
                &m.check_config(&c.path, &c.config, yaml, &state.jars),
            );
        }
    }
    Ok(out)
}

fn across(state: &State, q: &AcrossParams) -> Value {
    let kind = ["server", "client", "call", "listener", "event", "producer"]
        .into_iter()
        .find(|k| *k == q.endpoint.kind)
        .unwrap_or("call");
    let me = Endpoint {
        method: q.endpoint.method.clone(),
        path: q.endpoint.path.clone(),
        kind,
        handler: String::new(),
        service: None,
        narrow: false,
        source: 0,
        at: facts::Span::default(),
    };
    let mut out = Vec::new();
    for root in &q.roots {
        for b in builds(root) {
            let lead = lead_of(root, &b);
            for (e, p) in state.brief(&b).iter() {
                if assist::meet(&me, e) {
                    out.push(put(root, &lead, p));
                }
            }
        }
    }
    json!({ "places": out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_known_by_name_and_address() {
        for (key, value, hidden) in [
            ("spring.datasource.password", "x", true),
            ("shop.api-key", "x", true),
            ("shop.apiToken", "x", true),
            ("spring.datasource.url", "jdbc:pg://u:p@db/shop", true),
            ("spring.datasource.url", "jdbc:pg://db/shop?mail=a@b", false),
            ("spring.datasource.password", "${DB_PASSWORD}", false),
            ("spring.datasource.password", "${DB_PASSWORD:x}", true),
            ("server.port", "8080", false),
        ] {
            assert_eq!(is_secret(key, value), hidden, "{key}={value}");
        }
    }

    #[test]
    fn manifest_is_valid() {
        let m = SpringModule::default().manifest();
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
    }
}
