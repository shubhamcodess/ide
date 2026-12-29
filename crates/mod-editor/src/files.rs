//! File operations: read, atomic write with a version check, create,
//! rename or move, duplicate, delete to a trash that can be restored.
//!
//! A file's version is its git blob id, so it matches what git and the
//! search index see and costs one hash to check.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use core_index::Oid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::encoding::{self, Encoding};
use crate::paths::{inside, normal};
use crate::{R, fail};

/// Files over this size are not returned as text.
pub(crate) const MAX_TEXT: u64 = 16 * 1024 * 1024;
/// Trash entries older than this are dropped.
const TRASH_KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

static SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn version(bytes: &[u8]) -> String {
    Oid::of_blob(bytes).to_string()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn io(path: &Path, e: &std::io::Error) -> plugin_sdk::PluginError {
    fail(format!("{}: {e}", path.display()))
}

/// Whether most lines end the Windows way.
pub(crate) fn crlf(text: &str) -> bool {
    text.matches("\r\n").count() * 2 > text.matches('\n').count()
}

/// The text with every line ending the one way or the other.
pub(crate) fn line_ends(text: &str, crlf: bool) -> String {
    let unix = text.replace("\r\n", "\n");
    if crlf {
        unix.replace('\n', "\r\n")
    } else {
        unix
    }
}

#[cfg(unix)]
fn executable(full: &Path) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(full).ok()?.permissions().mode();
    Some(mode & 0o111 != 0)
}
#[cfg(not(unix))]
fn executable(_: &Path) -> Option<bool> {
    None
}

/// How a file is kept: its line ends (`null` when it has no lines or is not
/// text), its encoding (`null` when it is not text) and whether it may be run
/// (`null` where the system does not say).
pub(crate) fn info(root: &Path, rel: &str) -> R<Value> {
    let full = inside(root, rel)?;
    let FileText {
        text,
        encoding,
        broken,
        ..
    } = read(root, rel)?;
    let eol = text
        .as_deref()
        .filter(|t| t.contains('\n'))
        .map(|t| if crlf(t) { "crlf" } else { "lf" });
    let encoding = text.is_some().then(|| encoding_json(&encoding));
    Ok(
        json!({ "eol": eol, "encoding": encoding, "broken": broken, "executable": executable(&full) }),
    )
}

pub(crate) fn encoding_json(e: &Encoding) -> Value {
    json!({ "name": e.name, "bom": e.bom })
}

/// The text in the encoding, or what stands in the way.
fn encoded(text: &str, e: &Encoding) -> R<Vec<u8>> {
    encoding::encode(text, e).map_err(|c| {
        fail(format!(
            "`{c}` does not exist in {}: convert the file to UTF-8 to keep it",
            e.name
        ))
    })
}

fn unreadable(rel: &str, e: &Encoding) -> plugin_sdk::PluginError {
    fail(format!(
        "`{rel}` is not all {}: writing it would lose characters. Open it with its own encoding first",
        e.name
    ))
}

#[derive(Debug, Deserialize)]
pub(crate) struct SetParams {
    root: PathBuf,
    path: String,
    /// `lf` or `crlf`.
    #[serde(default)]
    eol: Option<String>,
    /// Convert the file to this encoding.
    #[serde(default)]
    encoding: Option<String>,
    /// Read the file with this encoding from now on; empty finds it again.
    #[serde(default)]
    read_as: Option<String>,
    #[serde(default)]
    executable: Option<bool>,
}

impl SetParams {
    pub(crate) fn at(&self) -> (PathBuf, String) {
        (self.root.clone(), self.path.clone())
    }
}

/// Changes how a file is kept, not what it says.
pub(crate) fn set(p: &SetParams) -> R<Value> {
    let full = inside(&p.root, &p.path)?;
    let known = |name: &str| {
        encoding::named(name).ok_or_else(|| fail(format!("unknown encoding `{name}`")))
    };
    if let Some(name) = &p.read_as {
        if name.is_empty() {
            encoding::choose(&full, None);
        } else {
            known(name)?;
            encoding::choose(&full, Some(name));
        }
    }
    if let Some(name) = &p.encoding {
        let to = known(name)?;
        let old = std::fs::read(&full).map_err(|e| io(&full, &e))?;
        let was = encoding::chosen(&full);
        if encoding::binary(&old, was.as_ref()) {
            return Err(fail(format!("`{}` is not a text file", p.path)));
        }
        let d = encoding::decode(&old, was.as_ref());
        if d.broken {
            return Err(unreadable(&p.path, &d.encoding));
        }
        let new = encoded(&d.text, &to)?;
        if new != old {
            atomic_write(&full, &new)?;
        }
        // What is found without being told needs no note.
        let found = encoding::decode(&new, None).encoding == to;
        encoding::choose(&full, (!found).then_some(name));
    }
    if let Some(eol) = &p.eol {
        let crlf = match eol.as_str() {
            "lf" => false,
            "crlf" => true,
            other => return Err(fail(format!("unknown line ends `{other}`"))),
        };
        // Bytes, as text that is not UTF-8 must come through whole.
        let old = std::fs::read(&full).map_err(|e| io(&full, &e))?;
        let was = encoding::chosen(&full);
        if encoding::binary(&old, was.as_ref()) {
            return Err(fail(format!("`{}` is not a text file", p.path)));
        }
        let d = encoding::decode(&old, was.as_ref());
        let new = if d.encoding.name.starts_with("UTF-16") {
            if d.broken {
                return Err(unreadable(&p.path, &d.encoding));
            }
            encoded(&line_ends(&d.text, crlf), &d.encoding)?
        } else {
            let mut new = Vec::with_capacity(old.len());
            for (i, b) in old.iter().enumerate() {
                if *b == b'\r' && old.get(i + 1) == Some(&b'\n') {
                    continue;
                }
                if *b == b'\n' && crlf {
                    new.push(b'\r');
                }
                new.push(*b);
            }
            new
        };
        if new != old {
            atomic_write(&full, &new)?;
        }
    }
    if let Some(on) = p.executable {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perm = std::fs::metadata(&full)
                .map_err(|e| io(&full, &e))?
                .permissions();
            let mode = perm.mode();
            // Whoever may read it may run it.
            perm.set_mode(if on {
                mode | (mode & 0o444) >> 2
            } else {
                mode & !0o111
            });
            std::fs::set_permissions(&full, perm).map_err(|e| io(&full, &e))?;
        }
        #[cfg(not(unix))]
        {
            let _ = on;
            return Err(fail(
                "this system decides by the file's name what may be run",
            ));
        }
    }
    info(&p.root, &p.path)
}

/// Contents of a file.
#[derive(Debug, Serialize)]
pub(crate) struct FileText {
    pub(crate) path: String,
    pub(crate) version: String,
    pub(crate) size: u64,
    pub(crate) binary: bool,
    pub(crate) text: Option<String>,
    #[serde(skip)]
    pub(crate) encoding: Encoding,
    /// Some bytes have no character in it.
    pub(crate) broken: bool,
}

pub(crate) fn read(root: &Path, rel: &str) -> R<FileText> {
    let full = inside(root, rel)?;
    let meta = std::fs::metadata(&full).map_err(|e| io(&full, &e))?;
    if !meta.is_file() {
        return Err(fail(format!("`{rel}` is not a file")));
    }
    if meta.len() > MAX_TEXT {
        return Ok(FileText {
            path: normal(rel),
            version: String::new(),
            size: meta.len(),
            binary: false,
            text: None,
            encoding: Encoding::default(),
            broken: false,
        });
    }
    let bytes = std::fs::read(&full).map_err(|e| io(&full, &e))?;
    let chosen = encoding::chosen(&full);
    let binary = encoding::binary(&bytes, chosen.as_ref());
    let version = version(&bytes);
    let (text, encoding, broken) = if binary {
        (None, Encoding::default(), false)
    } else {
        let d = encoding::decode(&bytes, chosen.as_ref());
        (Some(d.text), d.encoding, d.broken)
    };
    Ok(FileText {
        path: normal(rel),
        version,
        size: meta.len(),
        binary,
        text,
        encoding,
        broken,
    })
}

/// What stands at whole paths: size and time of change, null where there is
/// nothing. Nothing is read.
pub(crate) fn here(paths: &[std::path::PathBuf]) -> Value {
    const MOST: usize = 200;
    let one = |p: &std::path::PathBuf| {
        let m = p.is_absolute().then(|| std::fs::metadata(p).ok()).flatten();
        m.map_or(Value::Null, |m| {
            let at = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
            json!({ "size": m.len(), "dir": m.is_dir(), "modified": at })
        })
    };
    json!(paths.iter().take(MOST).map(one).collect::<Vec<_>>())
}

/// A picture as a `data:` address, for pages that show it; null where the
/// file is no picture or a very large one.
pub(crate) fn picture(root: &Path, rel: &str) -> R<serde_json::Value> {
    use base64::Engine;
    const MOST: u64 = 8 * 1024 * 1024;
    let full = inside(root, rel)?;
    let kind = match full
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "png",
        Some("jpg" | "jpeg") => "jpeg",
        Some("gif") => "gif",
        Some("webp") => "webp",
        Some("avif") => "avif",
        Some("bmp") => "bmp",
        Some("ico") => "x-icon",
        Some("svg") => "svg+xml",
        _ => return Ok(serde_json::json!({ "data": null })),
    };
    let meta = std::fs::metadata(&full).map_err(|e| io(&full, &e))?;
    if !meta.is_file() || meta.len() > MOST {
        return Ok(serde_json::json!({ "data": null }));
    }
    let bytes = std::fs::read(&full).map_err(|e| io(&full, &e))?;
    let text = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(serde_json::json!({ "data": format!("data:image/{kind};base64,{text}") }))
}

/// Writes `bytes` to `full` atomically: a temporary file in the same
/// directory, flushed, then renamed over the target. Permissions of an
/// existing file are kept.
pub(crate) fn atomic_write(full: &Path, bytes: &[u8]) -> R<()> {
    use std::io::Write;
    let dir = full.parent().ok_or_else(|| fail("no parent directory"))?;
    std::fs::create_dir_all(dir).map_err(|e| io(dir, &e))?;
    let name = full
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        if let Ok(meta) = std::fs::metadata(full) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, full)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(full, &e));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub(crate) struct WriteParams {
    pub(crate) root: PathBuf,
    pub(crate) path: String,
    pub(crate) text: String,
    /// Version the client last read; `null` for a file that must not exist
    /// yet; missing to overwrite unconditionally.
    #[serde(default, deserialize_with = "some")]
    pub(crate) expected_version: Option<Option<String>>,
    /// Keep the line ends the file has, whatever `text` has.
    #[serde(default)]
    pub(crate) keep_eol: bool,
    /// Write it so; without it a file keeps the encoding it has, and a new one is UTF-8.
    #[serde(skip)]
    pub(crate) encoding: Option<Encoding>,
}

fn some<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// Writes text if the file still has the expected version.
pub(crate) fn write(p: &WriteParams) -> R<Value> {
    let full = inside(&p.root, &p.path)?;
    if full.is_dir() {
        return Err(fail(format!("`{}` is a directory", p.path)));
    }
    let mut as_it_was = None;
    let mut encoding = p.encoding.clone();
    let chosen = encoding::chosen(&full);
    let current = match std::fs::read(&full) {
        Ok(b) => {
            if !encoding::binary(&b, chosen.as_ref()) {
                let d = encoding::decode(&b, chosen.as_ref());
                if d.broken {
                    return Err(unreadable(&p.path, &d.encoding));
                }
                if p.keep_eol {
                    as_it_was = Some(crlf(&d.text));
                }
                encoding.get_or_insert(d.encoding);
            }
            Some(version(&b))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(&full, &e)),
    };
    if let Some(expected) = &p.expected_version
        && *expected != current
    {
        return Err(fail(format!(
            "conflict: `{}` changed on disk (now {})",
            p.path,
            current.as_deref().unwrap_or("deleted")
        )));
    }
    let text = as_it_was.map_or_else(|| p.text.clone(), |crlf| line_ends(&p.text, crlf));
    let bytes = encoded(&text, &encoding.or(chosen).unwrap_or_default())?;
    atomic_write(&full, &bytes)?;
    Ok(json!({ "path": normal(&p.path), "version": version(&bytes), "created": current.is_none() }))
}

pub(crate) fn create(root: &Path, rel: &str, text: Option<&str>, dir: bool) -> R<()> {
    let full = inside(root, rel)?;
    if full.exists() {
        return Err(fail(format!("`{rel}` already exists")));
    }
    if dir {
        std::fs::create_dir_all(&full).map_err(|e| io(&full, &e))
    } else {
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&full)
            .map_err(|e| io(&full, &e))?;
        atomic_write(&full, text.unwrap_or_default().as_bytes())
    }
}

pub(crate) fn rename(root: &Path, from: &str, to: &str) -> R<()> {
    let src = inside(root, from)?;
    let dst = inside(root, to)?;
    if !src.exists() {
        return Err(fail(format!("`{from}` does not exist")));
    }
    // Case-only renames on case-insensitive file systems hit the same file.
    let same_file = dst.exists() && core_index::canonical(&dst) == core_index::canonical(&src);
    if dst.exists() && !same_file {
        return Err(fail(format!("`{to}` already exists")));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
    }
    std::fs::rename(&src, &dst).map_err(|e| io(&src, &e))?;
    encoding::moved(&src, &dst);
    Ok(())
}

fn copy_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_all(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

/// Copies a file or folder to `to` inside the root. `from` is a path inside it
/// too, or a full path: what was copied in the system's file manager.
pub(crate) fn copy(root: &Path, from: &str, to: &str) -> R<bool> {
    let src = if Path::new(from).is_absolute() {
        PathBuf::from(from)
    } else {
        inside(root, from)?
    };
    let dst = inside(root, to)?;
    if !src.exists() {
        return Err(fail(format!("`{from}` does not exist")));
    }
    if dst.exists() {
        return Err(fail(format!("`{to}` already exists")));
    }
    let dir = src.is_dir();
    if dir && dst.starts_with(core_index::canonical(&src)) {
        return Err(fail(format!("`{from}` cannot go into itself")));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
    }
    copy_all(&src, &dst).map_err(|e| {
        // Half a copy helps no one; there was nothing here before.
        let _ = if dir {
            std::fs::remove_dir_all(&dst)
        } else {
            std::fs::remove_file(&dst)
        };
        io(&dst, &e)
    })?;
    Ok(dir)
}

/// Copies to `Name copy.ext` (or `Name copy 2.ext`, ...) next to it.
pub(crate) fn duplicate(root: &Path, rel: &str) -> R<String> {
    let src = inside(root, rel)?;
    if !src.exists() {
        return Err(fail(format!("`{rel}` does not exist")));
    }
    let rel = normal(rel);
    let (dir, name) = rel
        .rsplit_once('/')
        .map_or(("", rel.as_str()), |(d, n)| (d, n));
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !src.is_dir() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    for n in 1..1000 {
        let suffix = if n == 1 {
            " copy".to_owned()
        } else {
            format!(" copy {n}")
        };
        let candidate = format!("{stem}{suffix}{ext}");
        let target = if dir.is_empty() {
            candidate
        } else {
            format!("{dir}/{candidate}")
        };
        let full = inside(root, &target)?;
        if !full.exists() {
            copy_all(&src, &full).map_err(|e| io(&full, &e))?;
            return Ok(target);
        }
    }
    Err(fail("too many copies"))
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct TrashMeta {
    pub(crate) id: String,
    pub(crate) root: PathBuf,
    pub(crate) path: String,
    pub(crate) dir: bool,
    pub(crate) deleted_ms: u64,
}

/// Moves a file or directory into the trash; returns the entry id.
pub(crate) fn delete(trash: &Path, root: &Path, rel: &str) -> R<TrashMeta> {
    let full = inside(root, rel)?;
    if !full.exists() {
        return Err(fail(format!("`{rel}` does not exist")));
    }
    prune(trash);
    let id = format!("{}-{}", now_ms(), SEQ.fetch_add(1, Ordering::Relaxed));
    let slot = trash.join(&id);
    std::fs::create_dir_all(&slot).map_err(|e| io(&slot, &e))?;
    let meta = TrashMeta {
        id,
        root: core_index::canonical(root),
        path: normal(rel),
        dir: full.is_dir(),
        deleted_ms: now_ms(),
    };
    let meta_json = serde_json::to_vec_pretty(&meta).map_err(|e| fail(e.to_string()))?;
    atomic_write(&slot.join("meta.json"), &meta_json)?;
    let item = slot.join("item");
    if std::fs::rename(&full, &item).is_err() {
        // Another volume: copy, then remove the original.
        copy_all(&full, &item).map_err(|e| io(&item, &e))?;
        let removed = if meta.dir {
            std::fs::remove_dir_all(&full)
        } else {
            std::fs::remove_file(&full)
        };
        removed.map_err(|e| io(&full, &e))?;
    }
    Ok(meta)
}

pub(crate) fn trash_list(trash: &Path) -> Vec<TrashMeta> {
    let mut out: Vec<TrashMeta> = std::fs::read_dir(trash)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read(e.path().join("meta.json")).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect();
    out.sort_by_key(|m| std::cmp::Reverse(m.deleted_ms));
    out
}

/// Puts a trashed item back where it was.
pub(crate) fn restore(trash: &Path, id: &str) -> R<TrashMeta> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err(fail("invalid trash id"));
    }
    let slot = trash.join(id);
    let meta: TrashMeta = std::fs::read(slot.join("meta.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| fail(format!("no trash entry `{id}`")))?;
    let full = inside(&meta.root, &meta.path)?;
    if full.exists() {
        return Err(fail(format!(
            "`{}` exists again; rename it first",
            meta.path
        )));
    }
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
    }
    let item = slot.join("item");
    if std::fs::rename(&item, &full).is_err() {
        copy_all(&item, &full).map_err(|e| io(&full, &e))?;
    }
    let _ = std::fs::remove_dir_all(&slot);
    Ok(meta)
}

fn prune(trash: &Path) {
    let cutoff = now_ms().saturating_sub(u64::try_from(TRASH_KEEP.as_millis()).unwrap_or(u64::MAX));
    for m in trash_list(trash) {
        if m.deleted_ms < cutoff {
            let _ = std::fs::remove_dir_all(trash.join(&m.id));
        }
    }
}

/// One directory entry.
#[derive(Debug, Serialize)]
pub(crate) struct Entry {
    name: String,
    dir: bool,
    size: u64,
    /// The folders below that hold nothing but the next one: `corp/shop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    only: Option<String>,
    /// A folder with a build file or a repository in it: a project of its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    project: bool,
}

/// Files whose folder is a project.
const PROJECT: [&str; 9] = [
    ".git",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
];

/// Follows folders that hold one folder and nothing else.
fn only(dir: &Path) -> Option<String> {
    let mut at = dir.to_path_buf();
    let mut out: Vec<String> = Vec::new();
    while out.len() < 32 {
        let mut one = None;
        for e in std::fs::read_dir(&at).ok()?.flatten() {
            if e.file_name() == ".DS_Store" {
                continue;
            }
            if one.is_some() || !e.file_type().is_ok_and(|t| t.is_dir()) {
                one = None;
                break;
            }
            one = Some(e.file_name());
        }
        let Some(name) = one else { break };
        at.push(&name);
        out.push(name.to_string_lossy().into_owned());
    }
    (!out.is_empty()).then(|| out.join("/"))
}

/// Lists a directory (`""` for the root), directories first.
/// A mark of a file or folder that differs once it changed: a folder's when
/// something in it is made, renamed or deleted. `None` when there is nothing.
fn stamp_at(path: &Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    let at = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some(format!("{at}-{}", if m.is_dir() { 0 } else { m.len() }))
}

pub(crate) fn stamp(root: &Path, rel: &str) -> Option<String> {
    if normal(rel).is_empty() {
        return stamp_at(&core_index::canonical(root));
    }
    stamp_at(&inside(root, rel).ok()?)
}

/// The paths whose mark is another than the one given, with their mark now.
pub(crate) fn changed(
    root: &Path,
    known: &BTreeMap<String, Option<String>>,
) -> BTreeMap<String, Option<String>> {
    known
        .iter()
        .filter_map(|(path, was)| {
            let now = stamp(root, path);
            (now != *was).then(|| (path.clone(), now))
        })
        .collect()
}

/// Type of a file by the person's own patterns (`files.types`: pattern to
/// type): a name of that type, to choose the reader by.
pub fn read_as(types: Option<&Value>, path: &str) -> Option<String> {
    let (_, kind) = types?.as_object()?.iter().find(|(pattern, kind)| {
        kind.is_string() && core_index::Globs::new(&[(*pattern).clone()]).matches(path)
    })?;
    let kind = kind.as_str()?;
    Some(match kind {
        "dockerfile" => "Dockerfile".to_owned(),
        // `file.text` is no known name: plain text.
        _ => format!("file.{kind}"),
    })
}

/// Patterns of `files.hidden`.
pub(crate) fn hidden(setting: Option<&Value>) -> core_index::Globs {
    let list: Vec<String> = setting
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    core_index::Globs::new(&list)
}

pub(crate) fn list(
    root: &Path,
    rel: &str,
    chains: bool,
    hidden: &core_index::Globs,
) -> R<Vec<Entry>> {
    let above = normal(rel);
    let dir = if normal(rel).is_empty() {
        core_index::canonical(root)
    } else {
        inside(root, rel)?
    };
    let rd = std::fs::read_dir(&dir).map_err(|e| io(&dir, &e))?;
    let mut out: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some(Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                project: meta.is_dir() && PROJECT.iter().any(|f| e.path().join(f).exists()),
                only: (chains && meta.is_dir()).then(|| only(&e.path())).flatten(),
            })
        })
        .filter(|e| {
            let at = if above.is_empty() {
                e.name.clone()
            } else {
                format!("{above}/{}", e.name)
            };
            e.name != ".git" && !hidden.matches(&at)
        })
        .collect();
    out.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}
