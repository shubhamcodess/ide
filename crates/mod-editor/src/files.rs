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

/// Contents of a file.
#[derive(Debug, Serialize)]
pub(crate) struct FileText {
    pub(crate) path: String,
    pub(crate) version: String,
    pub(crate) size: u64,
    pub(crate) binary: bool,
    pub(crate) text: Option<String>,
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
        });
    }
    let bytes = std::fs::read(&full).map_err(|e| io(&full, &e))?;
    let binary = bytes.iter().take(8000).any(|b| *b == 0);
    let version = version(&bytes);
    let text = if binary {
        None
    } else {
        Some(
            String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        )
    };
    Ok(FileText {
        path: normal(rel),
        version,
        size: meta.len(),
        binary,
        text,
    })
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
    let current = match std::fs::read(&full) {
        Ok(b) => Some(version(&b)),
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
    atomic_write(&full, p.text.as_bytes())?;
    Ok(
        json!({ "path": normal(&p.path), "version": version(p.text.as_bytes()), "created": current.is_none() }),
    )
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
    std::fs::rename(&src, &dst).map_err(|e| io(&src, &e))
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

pub(crate) fn list(root: &Path, rel: &str) -> R<Vec<Entry>> {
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
            })
        })
        .filter(|e| e.name != ".git")
        .collect();
    out.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}
