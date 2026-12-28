//! Built-in module for the voice (ADR-0128): one talks instead of typing,
//! and has an answer read aloud. Both happen on this computer; no sound and
//! no word of it goes anywhere.
//!
//! - `voice.state`: what is there, what is chosen, what is being fetched
//! - `voice.get {id}`, `voice.halt`, `voice.remove {id}`: models
//! - `voice.open {roots, expects?}`, `voice.hear {id, pcm?, end?, fresh?}`, `voice.shut {id}`
//! - `voice.pieces {text}`, `voice.say {text}`: reading aloud
//!
//! Nothing runs until one talks. The model is held by a process of its own
//! ([`helper`]), which goes a while after the last word.

pub mod aloud;
mod engine;
pub mod helper;
pub mod kit;
pub mod names;
mod sound;
pub mod tidy;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as Lock, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use plugin_sdk::{
    JobSpec, Manifest, Module, ModuleContext, PluginError, ServiceReader, ServiceSpec,
    ServiceWriter, async_trait,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

use helper::{Begin, Heard, packed};
use kit::{Place, Use};
use names::Names;
use tidy::{Ways, meant};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "voice.state",
    "voice.get",
    "voice.halt",
    "voice.remove",
    "voice.open",
    "voice.hear",
    "voice.shut",
    "voice.pieces",
    "voice.say",
];

/// The model is let go when nobody talks for this long.
const REST: Duration = Duration::from_secs(120);
/// A model of 0.6 billion numbers takes 0.4 GB; one's own may be larger.
const LISTEN_MEMORY: u64 = 4 << 30;
const READ_MEMORY: u64 = 2 << 30;
/// The helper answers in well under a second; a cold disk takes longer.
const PATIENCE: Duration = Duration::from_secs(30);
const HELPER: &str = "listen";
/// So many words of its orders a window may tell the recogniser.
const EXPECTS: usize = 40;
/// The longest piece that is read at once.
const MOST_LETTERS: usize = 1200;

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}
fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

#[derive(Debug, Deserialize)]
struct Id {
    id: String,
}
#[derive(Debug, Deserialize)]
struct Open {
    #[serde(default)]
    roots: Vec<String>,
    /// One steers the window: words of its orders. Folders are told as well then.
    #[serde(default)]
    expects: Option<Vec<String>>,
}
#[derive(Debug, Deserialize)]
struct HearParams {
    id: u64,
    /// 16 bit, 16 kHz, one channel, as base64.
    #[serde(default)]
    pcm: String,
    /// Nothing follows.
    #[serde(default)]
    end: bool,
    /// The person changed the text: what was said so far is theirs now.
    #[serde(default)]
    fresh: bool,
}
#[derive(Debug, Deserialize)]
struct Text {
    text: String,
}

/// The helper with its pipes.
struct Held {
    /// The engine and model it was started with.
    with: (PathBuf, PathBuf),
    stdin: ServiceWriter,
    stdout: BufReader<ServiceReader>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("with", &self.with)
            .finish_non_exhaustive()
    }
}

impl Held {
    async fn ask(&mut self, kind: u8, body: &[u8]) -> R<Heard> {
        let work = async {
            self.stdin.write_all(&packed(kind, body)).await?;
            self.stdin.flush().await?;
            let mut line = String::new();
            self.stdout.read_line(&mut line).await?;
            Ok::<_, std::io::Error>(line)
        };
        let line = tokio::time::timeout(PATIENCE, work)
            .await
            .map_err(|_| fail("the speech engine does not answer"))?
            .map_err(|e| fail(format!("the speech engine ended: {e}")))?;
        let h: Heard = serde_json::from_str(&line).map_err(|_| fail("the speech engine ended"))?;
        match h.error {
            Some(e) => Err(fail(e)),
            None => Ok(h),
        }
    }
}

/// What is said now, from the first word to the last.
#[derive(Debug, Default)]
struct Talk {
    id: u64,
    roots: Vec<String>,
    names: Names,
    begin: Begin,
    held: Option<Held>,
}

/// A download on its way.
#[derive(Debug, Clone, Default)]
struct Getting {
    id: String,
    done: Arc<AtomicU64>,
    total: u64,
    stop: Arc<AtomicBool>,
    error: Option<String>,
    over: bool,
}

#[derive(Debug, Default)]
struct Inner {
    talk: Mutex<Talk>,
    /// Counts what is done, so that the rest is not cut off by an old timer.
    used: AtomicU64,
    getting: Lock<Option<Getting>>,
    /// Waits to let the helper go.
    timer: Lock<Option<tokio::task::JoinHandle<()>>>,
}

/// The module.
#[derive(Debug, Default)]
pub struct VoiceModule {
    inner: Arc<Inner>,
}

impl VoiceModule {
    /// The module, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::default())
    }
}

fn text_of(ctx: &ModuleContext, key: &str, or: &str) -> String {
    ctx.setting(key)
        .and_then(|v| v.as_str().map(|s| s.trim().to_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| or.to_owned())
}
fn flag(ctx: &ModuleContext, key: &str) -> bool {
    ctx.setting(key).and_then(|v| v.as_bool()).unwrap_or(true)
}
fn place(ctx: &ModuleContext) -> R<Place> {
    ctx.data_dir("toolchains")
        .map(|d| Place::new(&d))
        .ok_or_else(|| fail("there is no folder for models"))
}
fn home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => std::env::home_dir().map_or_else(|| path.into(), |h| h.join(rest)),
        None => path.into(),
    }
}

/// What is chosen for one use, and where it is.
#[derive(Debug)]
struct Chosen {
    id: String,
    /// The model's file or folder.
    path: PathBuf,
    own: bool,
    english: bool,
    /// Why it cannot be used yet.
    trouble: Option<String>,
}

fn chosen(ctx: &ModuleContext, place: &Place, what: Use) -> Chosen {
    let (key, usual) = match what {
        Use::Listen => ("voice.listen.model", kit::LISTEN),
        Use::Read => ("voice.read.model", kit::READ),
    };
    let id = text_of(ctx, key, usual);
    let none = kit::engine_here(what)
        .is_none()
        .then(|| "There is no engine for this computer.".to_owned());
    if let Some(p) = kit::pack(&id).filter(|p| p.what == what) {
        let dir = place.model(p.id);
        let trouble = none.or_else(|| {
            (place.missing(p) > 0).then(|| "Its model is not on this computer yet.".to_owned())
        });
        return Chosen {
            path: match what {
                Use::Listen => dir.join("model.gguf"),
                Use::Read => dir,
            },
            id,
            own: false,
            english: p.english,
            trouble,
        };
    }
    let path = home(&id);
    let there = match what {
        Use::Listen => path.is_file(),
        Use::Read => path.join("config.json").is_file(),
    };
    let trouble = none.or_else(|| {
        if !there {
            Some(match what {
                Use::Listen => format!("There is no model file at {id}."),
                Use::Read => format!("There is no model in the folder {id}."),
            })
        } else if !place.starts(what).is_file() {
            Some("The engine is not on this computer yet.".to_owned())
        } else {
            None
        }
    });
    Chosen {
        id,
        path,
        own: true,
        english: false,
        trouble,
    }
}

impl Inner {
    fn getting(&self) -> std::sync::MutexGuard<'_, Option<Getting>> {
        self.getting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self, ctx: &ModuleContext) -> R<Value> {
        let place = place(ctx)?;
        let now = self.getting().clone();
        let of = |what: Use| {
            let c = chosen(ctx, &place, what);
            json!({ "id": c.id, "own": c.own, "ready": c.trouble.is_none(), "trouble": c.trouble })
        };
        let packs: Vec<Value> = kit::PACKS
            .iter()
            .map(|p| {
                json!({
                    "id": p.id, "use": p.what, "title": p.title, "about": p.about,
                    "licence": p.licence, "licence_url": p.licence_url, "english": p.english,
                    "bytes": p.parts.iter().map(|f| f.bytes).sum::<u64>(),
                    "missing": place.missing(p), "here": place.has(p),
                    "from": p.parts.first().and_then(|f| core_fetch::target_of(f.url).ok())
                        .map(|(h, _)| h.trim_end_matches(":443").to_owned()),
                })
            })
            .collect();
        let read = chosen(ctx, &place, Use::Read);
        let mut voices: Vec<String> = std::fs::read_dir(read.path.join("voices"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                (p.extension()? == "safetensors")
                    .then(|| p.file_stem()?.to_str().map(str::to_owned))?
            })
            .collect();
        voices.sort_unstable();
        Ok(json!({
            "on": flag(ctx, "voice.on"),
            "can": kit::engine_here(Use::Listen).is_some(),
            "listen": of(Use::Listen),
            "read": of(Use::Read),
            "packs": packs,
            "voices": voices,
            "getting": now.map(|g| json!({
                "id": g.id, "done": g.done.load(Ordering::Relaxed), "total": g.total,
                "error": g.error, "over": g.over,
            })),
        }))
    }

    /// Begins to fetch a pack; `voice.state` tells how far it is.
    fn get(self: &Arc<Self>, ctx: &ModuleContext, id: &str) -> R<Value> {
        allowed(ctx)?;
        let place = place(ctx)?;
        // One's own model needs the engine alone.
        let (what, parts) = match id {
            "engine:listen" => (Use::Listen, &[][..]),
            "engine:read" => (Use::Read, &[][..]),
            _ => {
                let p = kit::pack(id).ok_or_else(|| fail(format!("there is no model `{id}`")))?;
                (p.what, p.parts)
            }
        };
        let engine =
            kit::engine_here(what).ok_or_else(|| fail("there is no engine for this computer"))?;
        let dir = place.model(id);
        let mut todo: Vec<(kit::Part, PathBuf, bool)> = Vec::new();
        if !place.starts(what).is_file() {
            todo.push((engine, place.engine(what), true));
        }
        for p in parts {
            let to = dir.join(p.name);
            if std::fs::metadata(&to).map_or(true, |m| m.len() != p.bytes) {
                todo.push((*p, to, false));
            }
        }
        let g = Getting {
            id: id.to_owned(),
            total: todo.iter().map(|(p, _, _)| p.bytes).sum(),
            ..Getting::default()
        };
        {
            let mut now = self.getting();
            if now.as_ref().is_some_and(|g| !g.over) {
                return Err(fail("another model is being fetched"));
            }
            *now = Some(g.clone());
        }
        let allow = mod_toolchains::network_allow(ctx, engine.url);
        let (me, starts, downloads) = (Arc::clone(self), place.starts(what), place.downloads());
        tokio::task::spawn_blocking(move || {
            let r = fetch(&todo, &downloads, &g, &allow);
            let r = r.and_then(|()| {
                if starts.is_file() {
                    Ok(())
                } else {
                    Err("the engine was not in the archive".to_owned())
                }
            });
            let mut now = me.getting();
            if let Some(n) = now.as_mut().filter(|n| Arc::ptr_eq(&n.done, &g.done)) {
                n.over = true;
                n.error = r.err().filter(|_| !g.stop.load(Ordering::Relaxed));
            }
        });
        Ok(json!({ "getting": id }))
    }

    async fn remove(&self, ctx: &ModuleContext, id: &str) -> R<Value> {
        let p = kit::pack(id).ok_or_else(|| fail(format!("there is no model `{id}`")))?;
        if self
            .getting()
            .as_ref()
            .is_some_and(|g| !g.over && g.id == id)
        {
            return Err(fail("it is being fetched"));
        }
        if p.what == Use::Listen {
            self.rest(ctx).await;
        }
        let dir = place(ctx)?.model(p.id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        }
        Ok(json!({}))
    }

    /// Lets the helper go.
    async fn rest(&self, ctx: &ModuleContext) {
        let held = self.talk.lock().await.held.take();
        if held.is_some() {
            // Its input closes with it, and it ends by itself.
            drop(held);
            if let Err(e) = ctx.stop_service(HELPER, 1500).await {
                tracing::debug!(error = %e, "the voice helper was gone");
            }
        }
    }

    async fn open(self: &Arc<Self>, ctx: &ModuleContext, q: Open) -> R<Value> {
        allowed(ctx)?;
        let place = place(ctx)?;
        let c = chosen(ctx, &place, Use::Listen);
        if let Some(t) = c.trouble {
            return Err(fail(t));
        }
        let mut names = if flag(ctx, "voice.listen.names") && !q.roots.is_empty() {
            names_of(ctx, &q.roots).await
        } else {
            Names::default()
        };
        if q.expects.is_some() {
            names = names.with_folders(&q.roots);
        }
        let mut words = names.told();
        words.extend(q.expects.into_iter().flatten().take(EXPECTS));
        words.extend(tidy::TERMS.iter().map(|t| (*t).to_owned()));
        let language = if c.english {
            "en".to_owned()
        } else {
            text_of(ctx, "voice.listen.language", "en-US")
        };
        let begin = Begin {
            language: (language != "auto").then_some(language),
            words,
        };
        let id = self.used.fetch_add(1, Ordering::Relaxed) + 1;
        let with = (place.engine(Use::Listen), c.path);
        let mut talk = self.talk.lock().await;
        let old = talk.held.take();
        let mut held = match old {
            Some(h) if h.with == with && ctx.service_alive(HELPER) => h,
            old => {
                if old.is_some() {
                    drop(old);
                    let _ = ctx.stop_service(HELPER, 1500).await;
                }
                start(ctx, with).await?
            }
        };
        if let Err(e) = held.ask(b'b', &body(&begin)?).await {
            drop(held);
            let _ = ctx.stop_service(HELPER, 500).await;
            return Err(e);
        }
        *talk = Talk {
            id,
            roots: q.roots,
            names,
            begin,
            held: Some(held),
        };
        Ok(json!({ "id": id }))
    }

    async fn hear(self: &Arc<Self>, ctx: &ModuleContext, q: HearParams) -> R<Value> {
        let sound = BASE64
            .decode(&q.pcm)
            .map_err(|_| fail("the sound cannot be read"))?;
        let mut talk = self.talk.lock().await;
        let Talk {
            id,
            roots,
            names,
            begin,
            held,
        } = &mut *talk;
        let held = held
            .as_mut()
            .filter(|_| *id == q.id)
            .ok_or_else(|| fail("this talk is over"))?;
        if q.fresh {
            held.ask(b'b', &body(begin)?).await?;
        }
        let mut h = Heard::default();
        if !sound.is_empty() {
            h = held.ask(b'a', &sound).await?;
        }
        if q.end {
            h = held.ask(b'e', &[]).await?;
        }
        let raw = [h.done.as_str(), h.now.as_str()]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !roots.is_empty() && flag(ctx, "voice.listen.names") {
            for a in names.asks(&raw) {
                let got = symbols(ctx, roots, &a).await;
                names.learn(&a, &got);
            }
        }
        let ways = Ways {
            tidy: flag(ctx, "voice.listen.tidy"),
            code: begin
                .language
                .as_deref()
                .is_some_and(|l| l.starts_with("en")),
        };
        let m = meant(&raw, names, ways, q.end);
        drop(talk);
        if q.end {
            self.rest_later(ctx);
        }
        Ok(json!({ "text": m.text, "files": m.files, "lines": m.lines, "quiet_ms": h.quiet_ms }))
    }

    /// Lets the helper go when nobody has talked for a while.
    fn rest_later(self: &Arc<Self>, ctx: &ModuleContext) {
        let (me, ctx) = (Arc::clone(self), ctx.clone());
        let at = self.used.load(Ordering::Relaxed);
        self.time(Some(tokio::spawn(async move {
            tokio::time::sleep(REST).await;
            if me.used.load(Ordering::Relaxed) == at {
                me.rest(&ctx).await;
            }
        })));
    }

    /// One timer at a time: it holds the module, and would hold up the end.
    fn time(&self, new: Option<tokio::task::JoinHandle<()>>) {
        let mut now = self.timer.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = std::mem::replace(&mut *now, new) {
            old.abort();
        }
    }
}

fn allowed(ctx: &ModuleContext) -> R<()> {
    if flag(ctx, "voice.on") {
        Ok(())
    } else {
        Err(fail("The voice is switched off in Settings"))
    }
}
fn body(b: &Begin) -> R<Vec<u8>> {
    serde_json::to_vec(b).map_err(|e| fail(e.to_string()))
}

fn fetch(
    todo: &[(kit::Part, PathBuf, bool)],
    downloads: &Path,
    g: &Getting,
    allow: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let net = core_fetch::Fetcher::new(&mod_toolchains::user_agent());
    let mut before = 0;
    for (part, to, archive) in todo {
        let file = if *archive {
            downloads.join(part.name)
        } else {
            to.clone()
        };
        let go_on = |n: u64| {
            g.done.store(before + n, Ordering::Relaxed);
            !g.stop.load(Ordering::Relaxed)
        };
        let r = net
            .download_watched(part.url, &file, part.sha256, part.bytes, allow, &go_on)
            .and_then(|_| {
                if !*archive {
                    return Ok(());
                }
                let format = core_fetch::Format::of(part.name)
                    .ok_or_else(|| core_fetch::FetchError::Archive(part.name.to_owned()))?;
                // What an attempt before left half done.
                if to.exists() {
                    std::fs::remove_dir_all(to)?;
                }
                core_fetch::install(&file, format, to, core_fetch::Limits::default())
            });
        if *archive {
            let _ = std::fs::remove_file(&file);
        }
        r.map_err(|e| e.to_string())?;
        before += part.bytes;
    }
    Ok(())
}

async fn start(ctx: &ModuleContext, with: (PathBuf, PathBuf)) -> R<Held> {
    let program = std::env::var_os(core_product::env_var("VOICE_HELPER"))
        .map_or_else(std::env::current_exe, |p| Ok(p.into()))
        .map_err(|e| fail(e.to_string()))?;
    let io = ctx
        .spawn_service(ServiceSpec {
            name: HELPER.to_owned(),
            program,
            args: vec![
                helper::WORD.to_owned(),
                with.0.to_string_lossy().into_owned(),
                with.1.to_string_lossy().into_owned(),
            ],
            memory_bytes: Some(LISTEN_MEMORY),
            log_lines: 100,
            ..ServiceSpec::default()
        })
        .await?;
    Ok(Held {
        with,
        stdin: io.stdin,
        stdout: BufReader::new(io.stdout),
    })
}

/// The files of the project, for their names.
async fn names_of(ctx: &ModuleContext, roots: &[String]) -> Names {
    #[derive(Deserialize)]
    struct File {
        root: String,
        path: String,
    }
    let asked = ctx.invoke(
        "search.files",
        json!({ "query": "", "roots": roots, "limit": names::MOST }),
    );
    // A project that is only being read in now is no reason to wait.
    let r = tokio::time::timeout(Duration::from_millis(1500), asked).await;
    let list: Vec<File> = match r {
        Ok(Ok(mut v)) => v
            .get_mut("files")
            .map(Value::take)
            .and_then(|f| serde_json::from_value(f).ok())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    Names::of(list.into_iter().map(|f| format!("{}/{}", f.root, f.path)))
}

async fn symbols(ctx: &ModuleContext, roots: &[String], name: &str) -> Vec<String> {
    let whole = named(ctx, roots, name, 8).await;
    if !whole.is_empty() {
        return whole;
    }
    // A letter was heard wrong: what begins like it, and is compared then.
    let start: String = name.chars().take(4).collect();
    named(ctx, roots, &start, 60).await
}

async fn named(ctx: &ModuleContext, roots: &[String], name: &str, limit: usize) -> Vec<String> {
    let asked = ctx.invoke(
        "search.symbols",
        json!({ "query": name, "roots": roots, "limit": limit }),
    );
    let Ok(Ok(v)) = tokio::time::timeout(Duration::from_millis(400), asked).await else {
        return Vec::new();
    };
    v.get("symbols")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("name")?.as_str().map(str::to_owned))
        .collect()
}

/// One piece as a WAV file.
async fn say(ctx: &ModuleContext, text: &str) -> R<Value> {
    allowed(ctx)?;
    let place = place(ctx)?;
    let c = chosen(ctx, &place, Use::Read);
    if let Some(t) = c.trouble {
        return Err(fail(t));
    }
    let text: String = text.chars().take(MOST_LETTERS).collect();
    if text.trim().is_empty() {
        return Err(fail("there is nothing to read"));
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = place.downloads();
    std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let (words, wav) = (
        dir.join(format!("say-{n}.txt")),
        dir.join(format!("say-{n}.wav")),
    );
    let done = async {
        // In a file: what is read is not to stand in the list of processes.
        std::fs::write(&words, &text).map_err(|e| fail(e.to_string()))?;
        let mut args: Vec<String> = ["--device", "cpu", "--threads", "2", "--lang"]
            .map(str::to_owned)
            .to_vec();
        args.push(text_of(ctx, "voice.read.language", "en"));
        for (flag, path) in [("-m", &c.path), ("-f", &words), ("-o", &wav)] {
            args.push(flag.to_owned());
            args.push(path.to_string_lossy().into_owned());
        }
        if c.path.join("model.q8.gguf").is_file() {
            args.extend(["--weights", "model.q8.gguf"].map(str::to_owned));
        }
        let voice = text_of(ctx, "voice.read.voice", "Easton");
        let own = c.path.join("voices").join(format!("{voice}.safetensors"));
        if own.is_file() {
            args.push("-v".to_owned());
            args.push(own.to_string_lossy().into_owned());
        }
        let r = ctx
            .run_job(JobSpec {
                name: "read-aloud".to_owned(),
                program: place.starts(Use::Read),
                args,
                // It never looks for anything on the network by itself.
                env: [("HF_HUB_OFFLINE".to_owned(), "1".to_owned())].into(),
                timeout_ms: 60_000,
                memory_bytes: Some(READ_MEMORY),
                tail_lines: 10,
                ..JobSpec::default()
            })
            .await?;
        if !r.success() {
            return Err(fail(format!(
                "it could not be read aloud: {}",
                r.output.last().map_or("the engine ended", String::as_str)
            )));
        }
        let sound = std::fs::read(&wav).map_err(|e| fail(e.to_string()))?;
        Ok(json!({ "wav": BASE64.encode(sound) }))
    }
    .await;
    let _ = std::fs::remove_file(&words);
    let _ = std::fs::remove_file(&wav);
    done
}

#[async_trait]
impl Module for VoiceModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.voice".to_owned(),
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
                on: strings(&["command:voice.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(kit::HOSTS),
                secrets: Vec::new(),
                fs: Vec::new(),
                process: true,
                commands: strings(&["search.files", "search.symbols"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        let me = &self.inner;
        match command {
            "voice.state" => me.state(ctx),
            "voice.get" => me.get(ctx, &params::<Id>(p)?.id),
            "voice.halt" => {
                if let Some(g) = me.getting().as_ref() {
                    g.stop.store(true, Ordering::Relaxed);
                }
                Ok(json!({}))
            }
            "voice.remove" => me.remove(ctx, &params::<Id>(p)?.id).await,
            "voice.open" => me.open(ctx, params(p)?).await,
            "voice.hear" => me.hear(ctx, params(p)?).await,
            // Thrown away: what was said is not looked at.
            "voice.shut" => {
                me.rest_later(ctx);
                Ok(json!({}))
            }
            "voice.pieces" => Ok(json!({ "pieces": aloud::pieces(&params::<Text>(p)?.text) })),
            "voice.say" => say(ctx, &params::<Text>(p)?.text).await,
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn deactivate(&self) {
        self.inner.time(None);
        if let Some(g) = self.inner.getting().as_ref() {
            g.stop.store(true, Ordering::Relaxed);
        }
        // Its input closes, and it goes.
        self.inner.talk.lock().await.held.take();
    }
}
