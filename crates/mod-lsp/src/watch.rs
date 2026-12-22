//! Watches a language server's folder and tells the server about files
//! changed outside the editor (git, other editors, code generators), so it
//! does not work from stale copies (ADR-0035).
//!
//! One watch per running server, started with it and dropped when it stops.
//! Changes are debounced; build output, dependencies and VCS folders are left
//! out. Files the editor holds open stay with the editor's copy.

use std::path::{Path, PathBuf};
use std::time::Duration;

use core_lsp::path_to_uri;
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};
use serde_json::{Value, json};

const DEBOUNCE: Duration = Duration::from_millis(300);

/// Folders never announced, wherever they are.
const NEVER: [&str; 5] = [".git", "node_modules", ".gradle", ".idea", ".svn"];
/// Build output folders, left out unless inside a source tree (`src/.../build/`
/// is a package).
const OUTPUT: [&str; 4] = ["target", "build", "out", "bin"];

/// Whether a path inside `root` is worth announcing.
#[must_use]
pub fn announced(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let mut in_src = false;
    for c in rel.components() {
        let s = c.as_os_str().to_string_lossy();
        if NEVER.contains(&s.as_ref()) {
            return false;
        }
        if s == "src" {
            in_src = true;
        }
        if !in_src && OUTPUT.contains(&s.as_ref()) {
            return false;
        }
    }
    rel.components().next().is_some()
}

/// The `didChangeWatchedFiles` changes for a batch of paths: a path that
/// exists now is changed (or created when it is young), one that does not is
/// deleted. A folder stands for the files in it: one moved here is announced
/// by the system as itself alone.
#[must_use]
pub fn changes(root: &Path, paths: &[PathBuf]) -> Vec<Value> {
    let mut seen = std::collections::BTreeSet::new();
    paths
        .iter()
        .filter(|p| announced(root, p) && seen.insert((*p).clone()))
        .flat_map(|p| match std::fs::metadata(p) {
            Ok(m) if m.is_dir() => inside(root, p, 1),
            Ok(m) => vec![json!({ "uri": path_to_uri(p), "type": if young(&m) { 1 } else { 2 } })],
            Err(_) => vec![json!({ "uri": path_to_uri(p), "type": 3 })],
        })
        .collect()
}

/// Made within the last moments, as far as the file system tells.
fn young(m: &std::fs::Metadata) -> bool {
    m.created()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(5))
}

/// The most files of one folder that are announced one by one.
const MOST: usize = 5000;

/// The files in a folder, all as `kind`.
#[must_use]
pub fn inside(root: &Path, dir: &Path, kind: u8) -> Vec<Value> {
    let (mut out, mut open) = (Vec::new(), vec![dir.to_path_buf()]);
    while let Some(d) = open.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            // Links are not followed: they may lead round in a circle.
            let Ok(t) = e.file_type() else { continue };
            if !announced(root, &path) {
                continue;
            }
            if t.is_dir() {
                open.push(path);
            } else if out.len() < MOST {
                out.push(json!({ "uri": path_to_uri(&path), "type": kind }));
            }
        }
    }
    out
}

/// A running watch; dropping it stops watching.
pub struct RootWatch {
    _debouncer: Debouncer<RecommendedWatcher>,
}

impl std::fmt::Debug for RootWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RootWatch").finish_non_exhaustive()
    }
}

/// Starts watching `root`; `send` gets the paths of each batch worth telling.
/// `None` when the platform watcher cannot start (logged; refactorings then
/// rely on the editor's own announcements).
pub fn start<F>(root: &Path, send: F) -> Option<RootWatch>
where
    F: Fn(&[PathBuf]) + Send + 'static,
{
    // Events name real paths (`/private/var/...` on macOS), as do the server's.
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let root = real.as_path();
    let root_owned = root.to_path_buf();
    let handler = move |batch: DebounceEventResult| match batch {
        Ok(DebouncedEventBatch::Events(events)) => {
            let paths: Vec<PathBuf> = events
                .into_iter()
                .map(|e| e.path)
                .filter(|p| announced(&root_owned, p))
                .collect();
            if !paths.is_empty() {
                send(&paths);
            }
        }
        Ok(_) => tracing::warn!(root = %root_owned.display(), "file watcher missed changes"),
        Err(e) => tracing::warn!(root = %root_owned.display(), error = %e, "file watcher error"),
    };
    let mut deb = match new_debouncer(DEBOUNCE, handler) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(root = %root.display(), error = %e, "file watcher unavailable");
            return None;
        }
    };
    if let Err(e) = deb.watcher().watch(root, RecursiveMode::Recursive) {
        tracing::warn!(root = %root.display(), error = %e, "file watcher unavailable");
        return None;
    }
    Some(RootWatch { _debouncer: deb })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn build_output_and_vcs_are_left_out() {
        let r = Path::new("/w");
        assert!(announced(r, Path::new("/w/src/main/java/a/A.java")));
        assert!(announced(r, Path::new("/w/pom.xml")));
        assert!(announced(
            r,
            Path::new("/w/mod/src/main/java/x/build/B.java")
        ));
        assert!(!announced(r, Path::new("/w/target/classes/a/A.class")));
        assert!(!announced(r, Path::new("/w/mod/build/tmp/x")));
        assert!(!announced(r, Path::new("/w/.git/index")));
        assert!(!announced(r, Path::new("/w/src/node_modules/x.js")));
        assert!(!announced(r, Path::new("/elsewhere/A.java")));
        assert!(!announced(r, Path::new("/w")));
    }

    #[test]
    fn existing_files_change_missing_ones_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let kept = root.join("src/A.java");
        std::fs::write(&kept, "class A {}").unwrap();
        let gone = root.join("src/B.java");
        let list = changes(
            &root,
            &[kept.clone(), gone.clone(), kept.clone(), root.join("src")],
        );
        // The folder stands for what is in it.
        assert_eq!(list.len(), 3, "{list:?}");
        assert_eq!(list[0]["uri"], path_to_uri(&kept));
        assert_ne!(list[0]["type"], 3);
        assert_eq!(list[1]["type"], 3);
        assert_eq!(list[2]["uri"], path_to_uri(&kept));
    }

    #[test]
    fn a_change_on_disk_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let w = start(&root, move |c| {
            let _ = tx.send(c.to_vec());
        })
        .expect("watcher");
        std::thread::sleep(Duration::from_millis(200));
        std::fs::write(root.join("src/C.java"), "class C {}").unwrap();
        std::fs::write(root.join("target.txt"), "x").unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("a batch");
        assert!(got.iter().any(|c| c.ends_with("src/C.java")), "{got:?}");
        drop(w);
    }
}
