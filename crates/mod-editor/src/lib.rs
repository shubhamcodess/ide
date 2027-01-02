//! Built-in module for files and documents (northstar §11, §12).
//!
//! - `file.picture`: a picture beside a document, as a `data:` address.
//! - `file.read|write|create|rename|duplicate|delete|restore|trash|list`:
//!   paths are relative to a worktree root and can never leave it. Writes
//!   are atomic and check the version the client last read (the git blob
//!   id). Deletes go to a trash in the cache and can be restored.
//!   Structural changes are recorded as `file.*` ledger events.
//!   `file.info|set`: line ends, and whether a file may be run.
//!   `file.changed` waits until something shown on screen changed on disk.
//! - `doc.around|ending`: the ranges a selection grows through, and the
//!   values that end at a place (for templates typed behind them).
//! - `doc.open|edit|tokens|outline|folding|issues|symbols|save|close|list`:
//!   open documents parsed incrementally for highlighting, outline,
//!   folding and syntax errors.
//! - `nav.push|back|forward|history`: per-workspace navigation history and
//!   recent files.
//! - `diff.texts|file|changes`: hunks with word emphasis; a file against
//!   HEAD, the index or any revision; files changed since a base.
//! - `review.note.add|list|resolve|reopen|delete`: line comments on a
//!   branch that follow moved lines.

mod diff;
mod docs;
mod encoding;
mod files;
mod nav;
mod paths;
mod review;
mod versions;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use core_git::Git;
use core_syntax::Registry;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use versions::Act;

pub use files::read_as;
pub use review::ReviewProjector;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "file.read",
    "file.write",
    "file.create",
    "file.rename",
    "file.copy",
    "file.duplicate",
    "file.delete",
    "file.restore",
    "file.trash",
    "file.list",
    "file.changed",
    "file.picture",
    "file.here",
    "file.info",
    "file.set",
    "doc.open",
    "doc.edit",
    "doc.tokens",
    "doc.outline",
    "doc.folding",
    "doc.issues",
    "doc.symbols",
    "doc.save",
    "doc.close",
    "doc.list",
    "doc.complete",
    "doc.about",
    "doc.around",
    "doc.ending",
    "nav.push",
    "nav.back",
    "nav.forward",
    "nav.history",
    "diff.texts",
    "diff.file",
    "diff.changes",
    "review.note.add",
    "review.note.list",
    "review.note.resolve",
    "review.note.reopen",
    "review.note.delete",
];

pub(crate) type R<T> = Result<T, PluginError>;

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

/// A place in the text of a file whose keys are known.
#[derive(Debug, serde::Deserialize)]
struct Typed {
    path: String,
    text: String,
    /// In UTF-16 units, as everywhere in the editor.
    at: usize,
}

impl Typed {
    fn byte(&self) -> usize {
        let mut units = 0;
        self.text
            .char_indices()
            .find(|(_, c)| {
                let here = units >= self.at;
                units += c.len_utf16();
                here
            })
            .map_or(self.text.len(), |(i, _)| i)
    }
}

/// What the key there does; nothing for files whose keys are not known.
fn explain(q: &Typed) -> Value {
    json!({ "text": mod_lang_config::about(&q.path, &q.text, q.byte()) })
}

/// What may be typed there; an empty list for files nothing is known of.
fn complete(q: &Typed) -> R<Value> {
    let at = q.byte();
    let found = mod_lang_config::suggest(&q.path, &q.text, at).unwrap_or_default();
    let units = |byte: usize| {
        q.text
            .get(..byte)
            .map_or(q.at, |t| t.encode_utf16().count())
    };
    let choices: Vec<Value> = found
        .choices
        .iter()
        .map(|c| {
            json!({ "label": c.label, "insert": c.insert, "detail": c.detail,
                "kind": c.kind, "doc": c.about })
        })
        .collect();
    Ok(json!({ "from": units(found.from), "to": units(found.to), "choices": choices }))
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

async fn blocking<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: FnOnce() -> R<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
}

/// Whole paths, such as an agent names them.
#[derive(Debug, Deserialize)]
struct Here {
    paths: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct At {
    root: PathBuf,
    path: String,
}

#[derive(Debug, Deserialize)]
struct CreateParams {
    root: PathBuf,
    path: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    dir: bool,
}

#[derive(Debug, Deserialize)]
struct RenameParams {
    root: PathBuf,
    from: String,
    to: String,
}

/// `file.changed`: waits until one of these files or folders of `root` has
/// another mark than the one given (from `file.list`, or an earlier answer).
#[derive(Debug, Deserialize)]
struct ChangedParams {
    root: PathBuf,
    paths: BTreeMap<String, Option<String>>,
    #[serde(default)]
    wait_ms: u64,
}

/// How often the marks are looked at: seen as at once, and a few hundred
/// lookups cost under a millisecond.
const LOOK_EVERY: Duration = Duration::from_millis(300);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize)]
struct ListParams {
    root: PathBuf,
    #[serde(default)]
    path: String,
    /// Follow folders that hold one folder and nothing else.
    #[serde(default)]
    chains: bool,
}

#[derive(Debug, Deserialize)]
struct Id {
    id: String,
}

#[derive(Debug, Deserialize)]
struct DocId {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct OpenParams {
    root: PathBuf,
    path: String,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NavParams {
    #[serde(default)]
    ws: Option<String>,
    #[serde(flatten)]
    place: Option<nav::Place>,
}

#[derive(Debug, Deserialize)]
struct DiffTexts {
    old: String,
    new: String,
    #[serde(default = "three")]
    context: usize,
}

fn three() -> usize {
    3
}

#[derive(Debug, Deserialize)]
struct DiffFile {
    root: PathBuf,
    path: String,
    /// `HEAD` (default), `index`, or any revision.
    #[serde(default)]
    against: Option<String>,
    /// Compare this text instead of the file on disk (unsaved changes).
    #[serde(default)]
    text: Option<String>,
    /// Old path when the file was renamed.
    #[serde(default)]
    old_path: Option<String>,
    #[serde(default = "three")]
    context: usize,
}

#[derive(Debug, Deserialize)]
struct Changes {
    root: PathBuf,
    /// Revision to compare with (default `HEAD`: uncommitted changes).
    #[serde(default)]
    base: Option<String>,
    /// Compare with the merge base of `base` and `HEAD` (branch review).
    #[serde(default)]
    merge_base: bool,
}

#[derive(Debug, Deserialize)]
struct NoteAdd {
    root: PathBuf,
    path: String,
    line: u32,
    body: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct NoteList {
    root: Option<PathBuf>,
    path: Option<String>,
    include_resolved: bool,
}

/// The files and documents module.
#[derive(Debug, Default)]
pub struct EditorModule {
    registry: OnceLock<Arc<Registry>>,
    trash: OnceLock<PathBuf>,
    docs: Arc<docs::Docs>,
    versions: versions::Watch,
    nav: nav::Navigation,
}

impl EditorModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The module and the projector it needs, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(ReviewProjector)])
    }

    fn registry(&self) -> R<Arc<Registry>> {
        self.registry
            .get()
            .cloned()
            .ok_or_else(|| fail("editor is not active"))
    }

    fn trash(&self) -> R<PathBuf> {
        self.trash
            .get()
            .cloned()
            .ok_or_else(|| fail("editor is not active"))
    }
}

async fn active_ws(ctx: &ModuleContext) -> String {
    ctx.query("SELECT ws FROM workspace_active", vec![])
        .await
        .ok()
        .and_then(|rows| {
            rows.first()
                .and_then(|r| r.get("ws"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "default".to_owned())
}

fn root_str(root: &Path) -> String {
    core_index::canonical(root).to_string_lossy().into_owned()
}

fn git_text(root: &Path, against: &str, path: &str) -> R<Option<String>> {
    let rev = if against == "index" { "" } else { against };
    let bytes = Git::new()
        .show_file(root, rev, path)
        .map_err(|e| fail(e.to_string()))?;
    // Read as the file beside it is, or every line with an accent would seem changed.
    let chosen = paths::inside(root, path)
        .ok()
        .and_then(|f| encoding::chosen(&f));
    Ok(bytes.map(|b| encoding::decode(&b, chosen.as_ref()).text))
}

impl EditorModule {
    async fn file_cmd(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "file.read" => {
                let At { root, path } = params(p)?;
                let t = blocking(move || files::read(&root, &path)).await?;
                serde_json::to_value(t).map_err(|e| fail(e.to_string()))
            }
            "file.write" => {
                let act = Act::of(&p);
                let wp: files::WriteParams = params(p)?;
                let (root, path) = (wp.root.clone(), wp.path.clone());
                versions::before(ctx, &root, &path).await;
                let done = blocking(move || files::write(&wp)).await?;
                let cause = if done["created"] == true {
                    "created"
                } else {
                    "changed"
                };
                versions::seen(ctx, &root, &path, cause, &act).await;
                Ok(done)
            }
            "file.create" => {
                let act = Act::of(&p);
                let c: CreateParams = params(p)?;
                let (root, path, dir) = (c.root.clone(), c.path.clone(), c.dir);
                blocking(move || files::create(&c.root, &c.path, c.text.as_deref(), c.dir)).await?;
                if !dir {
                    versions::seen(ctx, &root, &path, "created", &act).await;
                }
                ctx.record(
                    "file.created",
                    None,
                    json!({ "root": root_str(&root), "path": paths::normal(&path), "dir": dir }),
                )
                .await?;
                Ok(json!({ "path": paths::normal(&path) }))
            }
            "file.rename" => {
                let act = Act::of(&p);
                let r: RenameParams = params(p)?;
                let (root, from, to) = (r.root.clone(), r.from.clone(), r.to.clone());
                versions::before(ctx, &root, &from).await;
                blocking(move || files::rename(&r.root, &r.from, &r.to)).await?;
                versions::moved(ctx, &root, &from, &to, &act).await;
                let ws = active_ws(ctx).await;
                let canon = core_index::canonical(&root);
                self.nav
                    .with(&ws, |h| h.forget(&canon, &paths::normal(&from)));
                ctx.record(
                    "file.renamed",
                    None,
                    json!({ "root": root_str(&root), "from": paths::normal(&from), "to": paths::normal(&to) }),
                )
                .await?;
                Ok(json!({ "path": paths::normal(&to) }))
            }
            "file.copy" => {
                let act = Act::of(&p);
                let r: RenameParams = params(p)?;
                let (root, to) = (r.root.clone(), r.to.clone());
                let dir = blocking(move || files::copy(&r.root, &r.from, &r.to)).await?;
                versions::seen(ctx, &root, &to, "created", &act).await;
                ctx.record(
                    "file.created",
                    None,
                    json!({ "root": root_str(&root), "path": paths::normal(&to), "dir": dir }),
                )
                .await?;
                Ok(json!({ "path": paths::normal(&to), "dir": dir }))
            }
            "file.duplicate" => {
                let At { root, path } = params(p)?;
                let r2 = root.clone();
                let copy = blocking(move || files::duplicate(&r2, &path)).await?;
                versions::seen(ctx, &root, &copy, "created", &Act::default()).await;
                ctx.record(
                    "file.created",
                    None,
                    json!({ "root": root_str(&root), "path": copy, "dir": false }),
                )
                .await?;
                Ok(json!({ "path": copy }))
            }
            "file.delete" => {
                let act = Act::of(&p);
                let At { root, path } = params(p)?;
                let trash = self.trash()?;
                versions::before(ctx, &root, &path).await;
                let meta = blocking(move || files::delete(&trash, &root, &path)).await?;
                versions::seen(ctx, &meta.root, &meta.path, "deleted", &act).await;
                let ws = active_ws(ctx).await;
                self.nav.with(&ws, |h| h.forget(&meta.root, &meta.path));
                ctx.record(
                    "file.deleted",
                    None,
                    json!({ "root": meta.root, "path": meta.path, "trash_id": meta.id }),
                )
                .await?;
                Ok(json!({ "trash_id": meta.id }))
            }
            "file.restore" => {
                let Id { id } = params(p)?;
                let trash = self.trash()?;
                let meta = blocking(move || files::restore(&trash, &id)).await?;
                versions::seen(ctx, &meta.root, &meta.path, "restored", &Act::default()).await;
                ctx.record(
                    "file.restored",
                    None,
                    json!({ "root": meta.root, "path": meta.path, "trash_id": meta.id }),
                )
                .await?;
                Ok(json!({ "path": meta.path, "root": meta.root }))
            }
            "file.trash" => {
                let trash = self.trash()?;
                Ok(json!({ "items": files::trash_list(&trash) }))
            }
            "file.list" => {
                let l: ListParams = params(p)?;
                let hidden = files::hidden(ctx.setting("files.hidden").as_ref());
                // The mark first: what changes while reading is then read again.
                let (stamp, entries) = blocking(move || {
                    let stamp = files::stamp(&l.root, &l.path);
                    Ok((stamp, files::list(&l.root, &l.path, l.chains, &hidden)?))
                })
                .await?;
                Ok(json!({ "entries": entries, "stamp": stamp }))
            }
            "file.changed" => {
                let c: ChangedParams = params(p)?;
                let deadline = Instant::now() + Duration::from_millis(c.wait_ms).min(LONGEST_WAIT);
                let c = Arc::new(c);
                loop {
                    let q = Arc::clone(&c);
                    let changed = blocking(move || Ok(files::changed(&q.root, &q.paths))).await?;
                    if !changed.is_empty() || Instant::now() >= deadline {
                        return Ok(json!({ "changed": changed }));
                    }
                    tokio::time::sleep(LOOK_EVERY).await;
                }
            }
            "file.picture" => {
                let At { root, path } = params(p)?;
                blocking(move || files::picture(&root, &path)).await
            }
            "file.here" => {
                let Here { paths } = params(p)?;
                blocking(move || Ok(files::here(&paths))).await
            }
            "file.info" => {
                let At { root, path } = params(p)?;
                blocking(move || files::info(&root, &path)).await
            }
            "file.set" => {
                let s: files::SetParams = params(p)?;
                let (root, path) = s.at();
                versions::before(ctx, &root, &path).await;
                let done = blocking(move || files::set(&s)).await?;
                versions::seen(ctx, &root, &path, "changed", &Act::default()).await;
                Ok(done)
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn doc_cmd(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "doc.open" => {
                let o: OpenParams = params(p)?;
                let root = core_index::canonical(&o.root);
                let path = paths::normal(&o.path);
                let (r2, p2) = (root.clone(), path.clone());
                let disk = blocking(move || match files::read(&r2, &p2) {
                    Ok(t) => Ok(Some(t)),
                    Err(_) if !paths::inside(&r2, &p2)?.exists() => Ok(None),
                    Err(e) => Err(e),
                })
                .await?;
                // Documents have `\n` alone; saving puts back what the file has.
                let given = o.text.as_deref();
                let crlf = disk
                    .as_ref()
                    .and_then(|d| d.text.as_deref())
                    .or(given)
                    .is_some_and(files::crlf);
                let encoding = disk
                    .as_ref()
                    .map(|d| d.encoding.clone())
                    .unwrap_or_default();
                let (text, disk_version) = match (o.text, disk) {
                    (Some(t), d) => (t, d.map(|d| d.version)),
                    (None, Some(d)) if d.binary => return Err(fail(format!("`{path}` is binary"))),
                    (None, Some(d)) => match d.text {
                        Some(t) => (t, Some(d.version)),
                        None => return Err(fail(format!("`{path}` is too large to open as text"))),
                    },
                    (None, None) => return Err(fail(format!("`{path}` does not exist"))),
                };
                let registry = self.registry()?;
                let read_as = files::read_as(ctx.setting("files.types").as_ref(), &path);
                let text = files::line_ends(&text, false);
                if disk_version.is_some() {
                    // As it was before anyone changes it; the editor does not wait.
                    let (ctx, root, path) = (ctx.clone(), root.clone(), path.clone());
                    tokio::spawn(async move {
                        versions::seen(&ctx, &root, &path, "opened", &Act::default()).await;
                    });
                }
                self.docs.open(
                    &registry,
                    (root, path, read_as),
                    text,
                    (encoding, crlf),
                    disk_version,
                )
            }
            "doc.edit" => {
                let done = self.docs.edit(&params(p)?)?;
                self.versions.typed(ctx, &self.docs);
                Ok(done)
            }
            "doc.tokens" => self.docs.tokens(&params(p)?),
            "doc.outline" | "doc.folding" | "doc.issues" | "doc.symbols" => {
                let DocId { id } = params(p)?;
                self.docs.view(id, command.trim_start_matches("doc."))
            }
            "doc.save" => {
                let DocId { id } = params(p)?;
                let wp = self.docs.content(id)?;
                let (root, path) = (wp.root.clone(), wp.path.clone());
                versions::before(ctx, &root, &path).await;
                let res = blocking(move || files::write(&wp)).await?;
                versions::seen(ctx, &root, &path, "saved", &Act::default()).await;
                let version = res
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                self.docs.saved(id, version)?;
                Ok(res)
            }
            "doc.close" => {
                let DocId { id } = params(p)?;
                let (closed, left) = self.docs.close(id);
                versions::unsaved(ctx, left.into_iter().collect()).await;
                Ok(json!({ "closed": closed }))
            }
            "doc.list" => Ok(json!({ "documents": self.docs.list() })),
            "doc.complete" => complete(&params(p)?),
            "doc.about" => Ok(explain(&params(p)?)),
            "doc.around" => self.docs.around(&params(p)?),
            "doc.ending" => {
                let registry = self.registry()?;
                let q = params(p)?;
                blocking(move || docs::ending_at(&registry, q)).await
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn nav_cmd(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        let np: NavParams = params(p)?;
        let ws = match np.ws {
            Some(w) => w,
            None => active_ws(ctx).await,
        };
        match command {
            "nav.push" => {
                let mut place = np
                    .place
                    .ok_or_else(|| fail("nav.push needs root, path and line"))?;
                place.root = core_index::canonical(&place.root);
                place.path = paths::normal(&place.path);
                Ok(self.nav.with(&ws, |h| {
                    h.push(place);
                    h.view()
                }))
            }
            "nav.back" => Ok(json!({ "place": self.nav.with(&ws, nav::History::back) })),
            "nav.forward" => Ok(json!({ "place": self.nav.with(&ws, nav::History::forward) })),
            "nav.history" => Ok(self.nav.with(&ws, |h| h.view())),
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn diff_cmd(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        let to_json =
            |v: diff::TextDiffResult| serde_json::to_value(v).map_err(|e| fail(e.to_string()));
        match command {
            "diff.texts" => {
                let d: DiffTexts = params(p)?;
                to_json(blocking(move || Ok(diff::texts(&d.old, &d.new, d.context))).await?)
            }
            "diff.file" => {
                let d: DiffFile = params(p)?;
                blocking(move || {
                    let against = d.against.clone().unwrap_or_else(|| "HEAD".to_owned());
                    let path = paths::normal(&d.path);
                    let old_path = d.old_path.as_deref().map_or(path.clone(), paths::normal);
                    let old = git_text(&d.root, &against, &old_path)?;
                    let new = match d.text {
                        Some(t) => Some(t),
                        None => {
                            let full = paths::inside(&d.root, &path)?;
                            if full.exists() {
                                files::read(&d.root, &path)?
                                    .text
                                    .or_else(|| Some("\0".to_owned()))
                            } else {
                                None
                            }
                        }
                    };
                    let status = match (&old, &new) {
                        (None, Some(_)) => "added",
                        (Some(_), None) => "deleted",
                        (None, None) => "missing",
                        _ => "modified",
                    };
                    let res = diff::texts(
                        old.as_deref().unwrap_or(""),
                        new.as_deref().unwrap_or(""),
                        d.context,
                    );
                    let mut v = serde_json::to_value(res).map_err(|e| fail(e.to_string()))?;
                    if let Some(o) = v.as_object_mut() {
                        o.insert("status".into(), json!(status));
                        o.insert("against".into(), json!(against));
                    }
                    Ok(v)
                })
                .await
            }
            "diff.changes" => {
                let c: Changes = params(p)?;
                let trusted =
                    core_git::trust::trusted(ctx.setting("trust.folders").as_ref(), &c.root);
                blocking(move || {
                    let git = Git::new().trusting(trusted);
                    let base = c.base.unwrap_or_else(|| "HEAD".to_owned());
                    let base = if c.merge_base {
                        git.merge_base(&c.root, &base, "HEAD")
                            .map_err(|e| fail(e.to_string()))?
                            .ok_or_else(|| fail(format!("no common history with `{base}`")))?
                    } else {
                        base
                    };
                    let files = git
                        .changes_since(&c.root, &base)
                        .map_err(|e| fail(e.to_string()))?;
                    Ok(json!({ "base": base, "files": files }))
                })
                .await
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn review_cmd(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "review.note.add" => {
                let n: NoteAdd = params(p)?;
                if n.body.trim().is_empty() {
                    return Err(fail("empty note"));
                }
                let root = core_index::canonical(&n.root);
                let path = paths::normal(&n.path);
                let (r2, p2, line) = (root.clone(), path.clone(), n.line);
                let (anchor, branch) = blocking(move || {
                    let text = files::read(&r2, &p2)?.text.unwrap_or_default();
                    let anchor = text
                        .lines()
                        .nth(line as usize)
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    let branch = Git::new()
                        .run(Some(&r2), ["rev-parse", "--abbrev-ref", "HEAD"])
                        .map(|s| s.trim().to_owned())
                        .unwrap_or_default();
                    Ok((anchor, branch))
                })
                .await?;
                let id = format!(
                    "note-{}",
                    core_index::Oid::of_blob(
                        format!(
                            "{}{path}{line}{}{:?}",
                            root.display(),
                            n.body,
                            std::time::SystemTime::now()
                        )
                        .as_bytes()
                    )
                    .to_string()
                    .chars()
                    .take(12)
                    .collect::<String>()
                );
                ctx.record(
                    "review.note.added",
                    None,
                    json!({ "id": id, "root": root, "branch": branch, "path": path, "line": n.line, "anchor": anchor, "body": n.body }),
                )
                .await?;
                Ok(json!({ "id": id }))
            }
            "review.note.list" => {
                let l: NoteList = params(p)?;
                let mut sql = "SELECT id, root, branch, path, line, anchor, body, resolved, ts FROM review_notes WHERE 1=1".to_owned();
                let mut args = Vec::new();
                if let Some(r) = &l.root {
                    args.push(json!(root_str(r)));
                    sql.push_str(&format!(" AND root = ?{}", args.len()));
                }
                if let Some(p) = &l.path {
                    args.push(json!(paths::normal(p)));
                    sql.push_str(&format!(" AND path = ?{}", args.len()));
                }
                if !l.include_resolved {
                    sql.push_str(" AND resolved = 0");
                }
                sql.push_str(" ORDER BY path, line, seq");
                let rows = ctx.query(&sql, args).await?;
                blocking(move || Ok(json!({ "notes": with_current_lines(rows) }))).await
            }
            "review.note.resolve" | "review.note.reopen" | "review.note.delete" => {
                let Id { id } = params(p)?;
                let event = match command {
                    "review.note.resolve" => "review.note.resolved",
                    "review.note.reopen" => "review.note.reopened",
                    _ => "review.note.deleted",
                };
                let found = ctx
                    .query("SELECT id FROM review_notes WHERE id = ?1", vec![json!(id)])
                    .await?;
                if found.is_empty() {
                    return Err(fail(format!("no note `{id}`")));
                }
                ctx.record(event, None, json!({ "id": id })).await?;
                Ok(json!({ "id": id }))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

/// Adds `current_line` to each note: where its line is now, or null when
/// the line is gone (outdated).
fn with_current_lines(rows: Vec<Value>) -> Vec<Value> {
    let mut cache: std::collections::HashMap<(String, String), Option<String>> =
        std::collections::HashMap::new();
    rows.into_iter()
        .map(|mut row| {
            let root = row
                .get("root")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let path = row
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let line = row.get("line").and_then(Value::as_u64).unwrap_or(0);
            let anchor = row
                .get("anchor")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let text = cache
                .entry((root.clone(), path.clone()))
                .or_insert_with(|| {
                    files::read(Path::new(&root), &path)
                        .ok()
                        .and_then(|t| t.text)
                });
            let current = text.as_ref().and_then(|t| {
                let lines: Vec<&str> = t.lines().collect();
                review::reanchor(&lines, usize::try_from(line).unwrap_or(0), &anchor)
            });
            if let Some(o) = row.as_object_mut() {
                o.insert("current_line".into(), json!(current));
                let resolved = o.get("resolved").and_then(Value::as_i64).unwrap_or(0) != 0;
                o.insert("resolved".into(), json!(resolved));
            }
            row
        })
        .collect()
}

#[async_trait]
impl Module for EditorModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.editor".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(1),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["panel:editor", "command:file.*", "command:doc.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:write", "cache:write"]),
                process: true,
                commands: strings(&["localhistory.keep", "localhistory.moved"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["file.*", "review.*"]),
            },
        }
    }

    async fn activate(&self, ctx: &ModuleContext) -> Result<(), PluginError> {
        if self.registry.get().is_some() {
            return Ok(());
        }
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("host provides no cache directory"))?;
        // XML is for reading and editing only: its tags are no names to search for.
        let registry = mod_index::languages()
            .and_then(|r| r.with(&mod_lang_xml::spec()))
            .map_err(|e| fail(e.to_string()))?
            .with_plain(&mod_lang_config::languages());
        let _ = self.trash.set(cache.join("trash"));
        encoding::remember_in(cache.join("encodings.json"));
        self.nav.set_dir(cache.join("session"));
        let _ = self.registry.set(Arc::new(registry));
        Ok(())
    }

    async fn deactivate(&self) {
        self.versions.stop();
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        self.activate(ctx).await?;
        match command.split('.').next() {
            Some("file") => self.file_cmd(ctx, command, p).await,
            Some("doc") => self.doc_cmd(ctx, command, p).await,
            Some("nav") => self.nav_cmd(ctx, command, p).await,
            Some("diff") => self.diff_cmd(ctx, command, p).await,
            Some("review") => self.review_cmd(ctx, command, p).await,
            _ => Err(PluginError::UnknownCommand(command.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = EditorModule::new().manifest();
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
    }
}
