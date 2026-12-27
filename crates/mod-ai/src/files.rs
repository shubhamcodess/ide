//! What the files of a session were before (ADR-0094).
//!
//! An agent writes through us, with its own tools, or by a command in a
//! shell. In a Git repository we therefore look at the files themselves: once
//! when a turn begins and again after each step that may have written.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use plugin_sdk::{ModuleContext, PluginError};
use serde_json::{Value, json};

use crate::peer::fail;
use crate::session::{Store, below};

/// A larger file is not compared.
const MAX_FILE: u64 = 2 * 1024 * 1024;
/// Files with changes looked at in one repository.
const MAX_FILES: usize = 400;
/// Repositories below a folder that is none itself.
const MAX_REPOS: usize = 30;

/// The text of a file; none when there is no file, or it is no text for us.
pub(crate) fn text_of(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// There is something at `path` that we do not compare.
pub(crate) fn odd(path: &Path) -> bool {
    path.exists() && text_of(path).is_none()
}

/// The repositories a session can write in.
pub(crate) fn repos(root: &Path) -> Vec<PathBuf> {
    if let Some(top) = root.ancestors().find(|a| a.join(".git").exists()) {
        return vec![top.to_path_buf()];
    }
    let below = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect()
    };
    let mut out = Vec::new();
    for one in below(root) {
        if one.join(".git").exists() {
            out.push(one);
        } else {
            out.extend(below(&one).into_iter().filter(|p| p.join(".git").exists()));
        }
        if out.len() >= MAX_REPOS {
            break;
        }
    }
    out.truncate(MAX_REPOS);
    out
}

fn real(p: &Path) -> PathBuf {
    p.canonicalize().map_or_else(
        |_| p.to_path_buf(),
        |r| PathBuf::from(core_lsp::strip_verbatim(&r.to_string_lossy())),
    )
}

struct Seen {
    head: Option<String>,
    /// Path and whether Git does not know it.
    files: Vec<(PathBuf, bool)>,
}

async fn status(ctx: &ModuleContext, repo: &Path) -> Result<Seen, PluginError> {
    let v = ctx.invoke("git.status", json!({ "root": repo })).await?;
    let top = v
        .get("root")
        .and_then(Value::as_str)
        .map_or_else(|| repo.to_path_buf(), PathBuf::from);
    let top = real(&top);
    let mut files = Vec::new();
    for f in v
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if f.get("submodule") == Some(&Value::Bool(true)) {
            continue;
        }
        let new = f.get("untracked") == Some(&Value::Bool(true));
        for (k, new) in [("path", new), ("orig_path", false)] {
            if let Some(p) = f.get(k).and_then(Value::as_str)
                && !p.ends_with('/')
            {
                files.push((top.join(p), new));
            }
        }
        if files.len() >= MAX_FILES {
            break;
        }
    }
    Ok(Seen {
        head: v.get("head").and_then(Value::as_str).map(str::to_owned),
        files,
    })
}

/// Remembers how the files stand as a turn begins.
pub(crate) async fn begin(ctx: &ModuleContext, store: &Store, chat: &str, roots: &[PathBuf]) {
    let mut dirty = HashMap::new();
    let mut heads = HashMap::new();
    let all: std::collections::BTreeSet<PathBuf> = roots.iter().flat_map(|r| repos(r)).collect();
    for repo in all {
        match status(ctx, &repo).await {
            Ok(seen) => {
                for (path, _) in seen.files {
                    let text = text_of(&path);
                    dirty.insert(path, text);
                }
                heads.insert(repo, seen.head);
            }
            Err(e) => tracing::debug!(error = %e, "a repository was not looked at"),
        }
    }
    store.with(chat, |c, _| {
        // Texts of files that are not written stay among them.
        c.dirty.retain(|k, _| k.to_string_lossy().starts_with('\0'));
        c.dirty.extend(dirty);
        c.heads = heads;
    });
}

fn within(roots: &[PathBuf], path: &Path) -> bool {
    roots.iter().any(|r| path.starts_with(r))
}

/// Finds what was changed since [`begin`].
pub(crate) async fn look(ctx: &ModuleContext, store: &Store, chat: &str) {
    // Done with: known to the session and marked in this turn.
    let Some((heads, dirty, done, roots)) = store.see(chat, |c| {
        let files = c.about.files.keys();
        (
            c.heads.clone(),
            c.dirty.clone(),
            files.filter(|f| c.marked(f)).cloned().collect::<Vec<_>>(),
            c.about.roots(),
        )
    }) else {
        return;
    };
    let mut found: Vec<(PathBuf, Option<String>)> = Vec::new();
    for (repo, head) in &heads {
        let Ok(seen) = status(ctx, repo).await else {
            continue;
        };
        let now: Vec<(PathBuf, bool)> = seen
            .files
            .into_iter()
            .filter(|(p, _)| within(&roots, p) && !done.contains(p))
            .collect();
        // What had changes before and has none now was changed as well.
        let back = dirty
            .keys()
            .filter(|p| p.starts_with(repo) && !done.contains(p))
            .filter(|p| !now.iter().any(|(n, _)| n == *p))
            .map(|p| (p.clone(), false));
        for (path, new) in now.iter().cloned().chain(back.collect::<Vec<_>>()) {
            if odd(&path) {
                continue;
            }
            let before = match dirty.get(&path) {
                Some(t) => t.clone(),
                None if new => None,
                None => {
                    let Some(head) = head else { continue };
                    let rel = below(repo, &path);
                    let ask = json!({ "root": repo, "path": rel, "rev": head });
                    match ctx.invoke("git.file", ask).await {
                        Ok(f) if f.get("binary") == Some(&Value::Bool(true)) => continue,
                        Ok(f) => f.get("text").and_then(Value::as_str).map(str::to_owned),
                        Err(_) => continue,
                    }
                }
            };
            if before != text_of(&path) {
                found.push((path, before));
            }
        }
    }
    for (path, before) in found {
        store.mark(chat, &path, before.as_deref());
        store.remember(chat, &path, before.as_deref(), false);
    }
    tidy(store, chat);
    // A file known before may read differently now.
    store.with(chat, |c, _| c.edits += u64::from(!c.about.files.is_empty()));
}

/// Written and put back again: nothing to look at.
fn tidy(store: &Store, chat: &str) {
    let known = store
        .see(chat, |c| c.about.files.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    for path in known {
        if let Some(before) = store.before(chat, &path)
            && !odd(&path)
            && before == text_of(&path)
        {
            store.settle(chat, &path, before);
        }
    }
}

/// Outside of a repository only the agent knows what it changed: the old text
/// is made from the difference it told.
pub(crate) fn told(store: &Store, chat: &str, diffs: &[Value]) {
    let Some((roots, heads)) = store.see(chat, |c| {
        (c.about.roots(), c.heads.keys().cloned().collect::<Vec<_>>())
    }) else {
        return;
    };
    for d in diffs {
        let Some(path) = d.get("path").and_then(Value::as_str) else {
            continue;
        };
        let path = real(Path::new(path));
        if !within(&roots, &path) || heads.iter().any(|h| path.starts_with(h)) {
            continue;
        }
        let side = |k: &str| d.get(k).and_then(Value::as_str);
        let (Some(new), Some(now)) = (side("new"), text_of(&path)) else {
            continue;
        };
        let before = match side("old") {
            old if new == now => old.map(str::to_owned),
            // A part of the file.
            Some(old) if !new.is_empty() && now.matches(new).count() == 1 => {
                Some(now.replacen(new, old, 1))
            }
            _ => continue,
        };
        store.mark(chat, &path, before.as_deref());
        store.remember(chat, &path, before.as_deref(), false);
    }
}

/// The files of a session with both their texts.
pub(crate) fn changes(store: &Store, chat: &str) -> Result<Value, PluginError> {
    if !store.need(chat, |c| c.running)? {
        tidy(store, chat);
    }
    let (root, files) = store.need(chat, |c| {
        (
            c.about.root.clone(),
            c.about.files.keys().cloned().collect::<Vec<_>>(),
        )
    })?;
    let list: Vec<Value> = files
        .iter()
        .filter_map(|p| {
            let before = store.before(chat, p)?;
            let after = text_of(p);
            Some(json!({
                "path": below(&root, p),
                "file": p,
                "before": before,
                "after": after,
                "unreadable": odd(p),
            }))
        })
        .collect();
    Ok(json!({ "chat": chat, "root": root, "files": list }))
}

/// The files meant: one, or all.
fn chosen(store: &Store, chat: &str, path: Option<&str>) -> Result<Vec<PathBuf>, PluginError> {
    store.need(chat, |c| {
        let all = c.about.files.keys().cloned();
        match path {
            None => Ok(all.collect()),
            Some(p) => all
                .into_iter()
                .find(|f| below(&c.about.root, f) == p || f == Path::new(p))
                .map(|f| vec![f])
                .ok_or_else(|| fail(format!("`{p}` has no changes of this session"))),
        }
    })?
}

/// Keeps what an agent did: the text now, or `text` for a part of it, is what
/// later changes are measured against. Answers with the paths.
pub(crate) fn keep(
    store: &Store,
    chat: &str,
    path: Option<&str>,
    text: Option<&str>,
) -> Result<Vec<PathBuf>, PluginError> {
    let files = chosen(store, chat, path)?;
    for f in &files {
        let now = text_of(f);
        match text {
            Some(t) if now.as_deref() != Some(t) => store.remember(chat, f, Some(t), true),
            _ => store.settle(chat, f, now),
        }
    }
    store.save(chat);
    Ok(files)
}

/// Puts files back to what they were. `expect` is the text the person saw:
/// one that differs now is left alone.
pub(crate) fn undo(
    store: &Store,
    chat: &str,
    path: Option<&str>,
    expect: Option<&str>,
) -> Result<Vec<PathBuf>, PluginError> {
    let files = chosen(store, chat, path)?;
    let mut done = Vec::new();
    for f in files {
        let Some(before) = store.before(chat, &f) else {
            return Err(fail(format!(
                "the earlier text of {} is gone; look in its local history",
                f.display()
            )));
        };
        if expect.is_some_and(|e| text_of(&f).as_deref() != Some(e)) {
            return Err(fail(format!(
                "{} changed meanwhile; look at it again",
                f.display()
            )));
        }
        put(&f, before.as_deref())?;
        store.settle(chat, &f, before);
        done.push(f);
    }
    store.save(chat);
    Ok(done)
}

/// The files that a turn since the words `n` changed and that differ now from
/// what they were before them, with their text of then.
pub(crate) fn since(store: &Store, chat: &str, n: u64) -> Vec<(PathBuf, Option<String>)> {
    store
        .stood(chat, n)
        .into_iter()
        .filter(|(p, _)| !odd(p))
        .filter_map(|(p, b)| {
            let then = store.text(chat, &b)?;
            (then != text_of(&p)).then_some((p, then))
        })
        .collect()
}

/// Puts the files of [`since`] back. Local history has what they were.
pub(crate) fn back(store: &Store, chat: &str, n: u64) -> Result<Vec<PathBuf>, PluginError> {
    let mut done = Vec::new();
    for (f, then) in since(store, chat, n) {
        put(&f, then.as_deref())?;
        done.push(f);
    }
    tidy(store, chat);
    store.with(chat, |c, _| c.edits += 1);
    Ok(done)
}

fn put(f: &Path, text: Option<&str>) -> Result<(), PluginError> {
    match text {
        Some(text) => crate::acp::write_atomic(f, text),
        // Local history still has it.
        None if f.exists() => std::fs::remove_file(f).map_err(|e| e.to_string()),
        None => Ok(()),
    }
    .map_err(|e| fail(format!("{}: {e}", f.display())))
}
