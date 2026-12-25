//! Built-in module for local history (ADR-0037, ADR-0086): a version of a
//! file at every change, whoever made it, independent of Git.
//!
//! Who changes files says so with `localhistory.keep`: the editor before and
//! after it writes, the file watcher for changes from outside. The content is
//! read at once and written by a thread of its own, so nobody waits for it.

mod archive;
mod chunk;
mod store;

use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use store::{Keep, S, Seen, Store};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "localhistory.keep",
    "localhistory.moved",
    "localhistory.timeline",
    "localhistory.deleted",
    "localhistory.at",
    "localhistory.action",
    "localhistory.version",
    "localhistory.label",
    "localhistory.unlabel",
    "localhistory.export",
    "localhistory.import",
    "localhistory.forget",
    "localhistory.stats",
];

/// Larger files are not kept.
pub(crate) const MAX_FILE: u64 = 10 * 1024 * 1024;
/// Of a folder that goes, at most so many files are read first.
const MAX_FILES: usize = 5000;
/// Jobs that wait for the writer; whoever adds more waits.
const WAITING: usize = 256;
/// Thinned when nothing was to do for this long.
const IDLE: Duration = Duration::from_secs(60);
const THIN_EVERY: Duration = Duration::from_secs(6 * 3600);

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

fn to_json<T: serde::Serialize>(v: &T) -> R<Value> {
    serde_json::to_value(v).map_err(|e| fail(e.to_string()))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

type Job = Box<dyn FnOnce(&mut Store) + Send>;

/// The one who reads and writes the store.
#[derive(Debug, Clone)]
struct Writer {
    jobs: SyncSender<Job>,
    keep: Arc<Mutex<Keep>>,
}

fn work(mut store: Store, jobs: &Receiver<Job>, keep: &Mutex<Keep>) {
    let mut thinned: Option<Instant> = None;
    loop {
        let due = thinned.is_none_or(|t| t.elapsed() >= THIN_EVERY);
        let job = if due {
            match jobs.recv_timeout(IDLE) {
                Ok(j) => j,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    let limits = *keep.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Err(e) = store.thin(now(), limits) {
                        tracing::warn!(error = %e, "local history not thinned");
                    }
                    thinned = Some(Instant::now());
                    continue;
                }
            }
        } else {
            match jobs.recv() {
                Ok(j) => j,
                Err(_) => return,
            }
        };
        job(&mut store);
    }
}

impl Writer {
    fn start(file: &Path) -> S<Self> {
        let store = Store::open(file)?;
        let (jobs, rx) = sync_channel(WAITING);
        let keep = Arc::new(Mutex::new(Keep {
            days: 7,
            bytes: 1 << 30,
        }));
        let limits = Arc::clone(&keep);
        std::thread::Builder::new()
            .name("local-history".to_owned())
            .spawn(move || work(store, &rx, &limits))
            .map_err(|e| e.to_string())?;
        Ok(Self { jobs, keep })
    }

    /// Hands a job over without waiting for it to be done.
    async fn send(&self, job: Job) -> R<()> {
        let jobs = self.jobs.clone();
        // Waits only when very much is written at once.
        tokio::task::spawn_blocking(move || jobs.send(job))
            .await
            .map_err(|e| fail(e.to_string()))?
            .map_err(|_| fail("local history has stopped"))
    }

    async fn note(&self, job: impl FnOnce(&mut Store) -> S<()> + Send + 'static) -> R<()> {
        self.send(Box::new(move |s| {
            if let Err(e) = job(s) {
                tracing::warn!(error = %e, "a version was not kept");
            }
        }))
        .await
    }

    async fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Store) -> S<T> + Send + 'static,
    ) -> R<T> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.send(Box::new(move |s| {
            let _ = tx.send(job(s));
        }))
        .await?;
        rx.await
            .map_err(|_| fail("local history has stopped"))?
            .map_err(fail)
    }
}

/// One form for each path: whole, links followed, `/` between.
fn whole(path: &Path) -> R<String> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(fail(format!("`{}` is no whole path", path.display())));
    }
    // What is gone has no true path: that of the folder it was in.
    let mut there = path;
    let mut rest = Vec::new();
    while !there.exists() {
        let (Some(name), Some(up)) = (there.file_name(), there.parent()) else {
            break;
        };
        rest.push(name);
        there = up;
    }
    let mut full = core_index::canonical(there);
    full.extend(rest.iter().rev());
    let text = full.to_string_lossy().replace('\\', "/");
    Ok(text.trim_end_matches('/').to_owned())
}

/// Places whose files are made by tools and can be made again.
fn made(path: &str) -> bool {
    let mut in_source = false;
    path.split('/').any(|s| {
        in_source |= s == "src";
        matches!(
            s,
            ".git" | "node_modules" | ".gradle" | ".idea" | "__pycache__" | ".venv"
        ) || (!in_source && matches!(s, "target" | "build" | "out" | "dist"))
    })
}

/// The part of a path that decides: not where the project itself lies.
fn left_out(root: Option<&str>, path: &str) -> bool {
    made(root.and_then(|r| path.strip_prefix(r)).unwrap_or(path))
}

/// A file as it is on disk, or what stands in the way of keeping it.
enum Read {
    Text(Vec<u8>),
    /// Text in another encoding than UTF-8.
    Other,
    No,
}

fn read(path: &Path) -> Read {
    let small = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
    match std::fs::read(path) {
        Ok(b) if small => {
            let zero = b.iter().take(8000).any(|c| *c == 0);
            // UTF-16 has zeros and a mark at its start.
            if b.starts_with(&[0xff, 0xfe]) || b.starts_with(&[0xfe, 0xff]) {
                Read::Other
            } else if zero {
                Read::No
            } else if std::str::from_utf8(&b).is_ok() {
                Read::Text(b)
            } else {
                Read::Other
            }
        }
        _ => Read::No,
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in list.flatten() {
        if out.len() >= MAX_FILES {
            return;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if !made(&entry.file_name().to_string_lossy()) {
                walk(&entry.path(), out);
            }
        } else if kind.is_file() {
            out.push(entry.path());
        }
    }
}

#[derive(Debug, Deserialize)]
struct Given {
    path: String,
    text: String,
}

#[derive(Debug, Deserialize)]
struct KeepParams {
    /// Paths are from here; without it they are whole.
    #[serde(default)]
    root: Option<PathBuf>,
    /// Read from disk; a folder with all in it; one that is not there is gone.
    #[serde(default)]
    paths: Vec<String>,
    /// Text that is not on disk (yet).
    #[serde(default)]
    files: Vec<Given>,
    cause: String,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    what: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MovedParams {
    root: PathBuf,
    from: String,
    to: String,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    what: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PathParams {
    path: PathBuf,
    /// Only what is older than this.
    #[serde(default)]
    before: Option<i64>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    at: Option<i64>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: i64,
    /// With the text it had before.
    #[serde(default)]
    previous: bool,
}

#[derive(Debug, Deserialize)]
struct ActionParams {
    action: String,
}

#[derive(Debug, Deserialize)]
struct ArchiveParams {
    path: PathBuf,
    file: PathBuf,
    #[serde(default)]
    since: Option<i64>,
    /// Also files that look like secrets.
    #[serde(default)]
    secrets: bool,
}

/// The local history module.
#[derive(Debug, Default)]
pub struct LocalHistoryModule {
    writer: Mutex<Option<Writer>>,
}

impl LocalHistoryModule {
    /// The module, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::default())
    }

    fn writer(&self, ctx: &ModuleContext) -> R<Writer> {
        let mut at = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let writer = match &*at {
            Some(w) => w.clone(),
            None => {
                let dir = ctx
                    .data_dir("history")
                    .ok_or_else(|| fail("host provides no history directory"))?;
                let w = Writer::start(&dir.join("index.db")).map_err(fail)?;
                at.insert(w).clone()
            }
        };
        let number = |key: &str, or: i64| ctx.setting(key).and_then(|v| v.as_i64()).unwrap_or(or);
        *writer.keep.lock().unwrap_or_else(PoisonError::into_inner) = Keep {
            days: number("localhistory.days", 7).clamp(1, 180),
            bytes: number("localhistory.max_mib", 1024).clamp(16, 1 << 20) << 20,
        };
        Ok(writer)
    }

    async fn keep(&self, ctx: &ModuleContext, p: KeepParams) -> R<Value> {
        if ctx.setting("localhistory.enabled") == Some(json!(false)) {
            return Ok(json!({ "kept": false }));
        }
        let at = now();
        let about = Seen {
            cause: p.cause,
            action: p.action,
            what: p.what,
            ..Seen::default()
        };
        let model = about.clone();
        let (seen, gone, other) = tokio::task::spawn_blocking(move || {
            let base = p.root.as_deref().map(whole).transpose()?;
            let full = |path: &str| match &p.root {
                Some(r) => whole(&path.split(['/', '\\']).fold(r.clone(), |a, s| a.join(s))),
                None => whole(Path::new(path)),
            };
            let (mut seen, mut gone, mut other) = (Vec::new(), Vec::new(), Vec::new());
            for f in p.files {
                let path = full(&f.path)?;
                if f.text.len() as u64 <= MAX_FILE && !left_out(base.as_deref(), &path) {
                    seen.push(Seen {
                        path,
                        text: Some(f.text.into_bytes()),
                        ..model.clone()
                    });
                }
            }
            for path in &p.paths {
                let path = full(path)?;
                let there = Path::new(&path);
                if left_out(base.as_deref(), &path) {
                    continue;
                }
                if !there.exists() {
                    gone.push(path);
                    continue;
                }
                let mut files = Vec::new();
                if there.is_dir() {
                    walk(there, &mut files);
                } else {
                    files.push(there.to_path_buf());
                }
                for file in files {
                    let path = file.to_string_lossy().replace('\\', "/");
                    match read(&file) {
                        Read::Text(text) => seen.push(Seen {
                            path,
                            text: Some(text),
                            ..model.clone()
                        }),
                        Read::Other => other.push(path),
                        Read::No => {}
                    }
                }
            }
            Ok::<_, PluginError>((seen, gone, other))
        })
        .await
        .map_err(|e| fail(e.to_string()))??;
        let mut seen = seen;
        for path in other {
            // The editor knows how this file keeps its characters.
            let Some((root, name)) = path.rsplit_once('/') else {
                continue;
            };
            let read = ctx
                .invoke("file.read", json!({ "root": root, "path": name }))
                .await;
            if let Some(text) = read.ok().as_ref().and_then(|v| v["text"].as_str()) {
                seen.push(Seen {
                    path: path.clone(),
                    text: Some(text.as_bytes().to_vec()),
                    ..about.clone()
                });
            }
        }
        if seen.is_empty() && gone.is_empty() {
            return Ok(json!({ "kept": false }));
        }
        self.writer(ctx)?
            .note(move |s| {
                s.keep(&seen, at)?;
                for path in gone {
                    s.gone_under(&path, &about, at)?;
                }
                Ok(())
            })
            .await?;
        Ok(json!({ "kept": true }))
    }

    async fn moved(&self, ctx: &ModuleContext, p: MovedParams) -> R<Value> {
        let join = |rel: &str| {
            whole(
                &rel.split(['/', '\\'])
                    .fold(p.root.clone(), |a, s| a.join(s)),
            )
        };
        let (from, to, at) = (join(&p.from)?, join(&p.to)?, now());
        let about = Seen {
            action: p.action,
            what: p.what,
            ..Seen::default()
        };
        self.writer(ctx)?
            .note(move |s| s.moved(&from, &to, &about, at))
            .await?;
        Ok(json!({}))
    }

    async fn on_path(&self, ctx: &ModuleContext, command: &str, p: PathParams) -> R<Value> {
        let path = whole(&p.path)?;
        let folder = p.path.is_dir();
        let before = p.before.unwrap_or(i64::MAX);
        let limit = p.limit.unwrap_or(300).clamp(1, 5000);
        let writer = self.writer(ctx)?;
        match command {
            "localhistory.timeline" => {
                let (versions, labels) = writer
                    .ask(move |s| {
                        let versions = if folder {
                            s.of_folder(&path, before, limit)?
                        } else {
                            s.of_file(&path, before, limit)?
                        };
                        Ok((versions, s.labels(&path)?))
                    })
                    .await?;
                let more = versions.len() == limit;
                Ok(json!({ "versions": versions, "labels": labels, "more": more }))
            }
            "localhistory.deleted" => {
                let mut list = writer.ask(move |s| s.deleted(&path)).await?;
                // Made again by a hand that was not seen.
                list.retain(|v| !Path::new(&v.path).exists());
                Ok(json!({ "versions": list }))
            }
            "localhistory.at" => {
                let at = p.at.ok_or_else(|| fail("`at` is missing"))?;
                let list = writer.ask(move |s| s.at(&path, at)).await?;
                Ok(json!({ "files": list }))
            }
            "localhistory.label" => {
                let name = p.name.unwrap_or_default().trim().to_owned();
                if name.is_empty() || name.chars().count() > 200 {
                    return Err(fail("a label needs a name of at most 200 characters"));
                }
                let at = now();
                let id = writer.ask(move |s| s.label(&path, &name, at)).await?;
                Ok(json!({ "id": id, "at": at }))
            }
            _ => {
                let n = writer.ask(move |s| s.forget(&path)).await?;
                Ok(json!({ "versions": n }))
            }
        }
    }
}

#[async_trait]
impl Module for LocalHistoryModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.localhistory".to_owned(),
            version: semver::Version::new(0, 1, 0),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: plugin_sdk::API_VERSION.major,
                    minor: Some(plugin_sdk::API_VERSION.minor),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:localhistory.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read", "history:write"]),
                process: false,
                commands: strings(&["file.read"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "localhistory.keep" => self.keep(ctx, params(p)?).await,
            "localhistory.moved" => self.moved(ctx, params(p)?).await,
            "localhistory.timeline"
            | "localhistory.deleted"
            | "localhistory.at"
            | "localhistory.label"
            | "localhistory.forget" => self.on_path(ctx, command, params(p)?).await,
            "localhistory.action" => {
                let ActionParams { action } = params(p)?;
                let list = self
                    .writer(ctx)?
                    .ask(move |s| s.before_action(&action))
                    .await?;
                Ok(json!({ "files": list }))
            }
            "localhistory.version" => {
                let IdParams { id, previous } = params(p)?;
                let (bytes, before) = self
                    .writer(ctx)?
                    .ask(move |s| {
                        let before = if previous { s.previous(id)? } else { None };
                        let old = before.as_ref().map(|v| s.bytes(v.id)).transpose()?;
                        Ok((s.bytes(id)?, before.zip(old)))
                    })
                    .await?;
                let text = |b: Option<Vec<u8>>| b.map(|b| String::from_utf8_lossy(&b).into_owned());
                let before =
                    before.map(|(v, b)| json!({ "id": v.id, "path": v.path, "text": text(b) }));
                Ok(json!({ "text": text(bytes), "previous": before }))
            }
            "localhistory.unlabel" => {
                let IdParams { id, .. } = params(p)?;
                let done = self.writer(ctx)?.ask(move |s| s.unlabel(id)).await?;
                Ok(json!({ "removed": done }))
            }
            "localhistory.export" => {
                let a: ArchiveParams = params(p)?;
                let path = whole(&a.path)?;
                let done = self
                    .writer(ctx)?
                    .ask(move |s| {
                        archive::export(s, &path, &a.file, a.since.unwrap_or(i64::MIN), a.secrets)
                    })
                    .await?;
                to_json(&done)
            }
            "localhistory.import" => {
                let a: ArchiveParams = params(p)?;
                let path = whole(&a.path)?;
                let n = self
                    .writer(ctx)?
                    .ask(move |s| archive::import(s, &path, &a.file))
                    .await?;
                Ok(json!({ "versions": n }))
            }
            "localhistory.stats" => to_json(&self.writer(ctx)?.ask(|s| s.stats()).await?),
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn deactivate(&self) {
        let writer = self
            .writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        // What waits is written before the program ends.
        if let Some(w) = writer {
            let _ = w.ask(|_| Ok(())).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = LocalHistoryModule::default().manifest();
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
    }

    #[test]
    fn what_tools_make_is_left_out() {
        for p in ["/w/target/a", "/w/.git/x", "/w/a/node_modules/b"] {
            assert!(left_out(Some("/w"), p), "{p}");
        }
        assert!(!left_out(Some("/w"), "/w/src/main/java/shop/build/A.java"));
        // Where the project lies says nothing of its files.
        assert!(!left_out(Some("/home/build/w"), "/home/build/w/A.java"));
    }
}
