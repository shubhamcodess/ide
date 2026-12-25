//! File watching: keeps indexed worktrees current.
//!
//! Changes are debounced (250 ms) and applied as path updates. A change
//! under `.git/` (checkout, rebase, reset) or to a directory triggers a
//! re-scan of the worktree, which reuses every unchanged content.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use core_index::Indexer;
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};

const DEBOUNCE: Duration = Duration::from_millis(250);
/// More at once is a tool at work, such as another branch: Git has it.
const MOST_TOLD: usize = 2000;
const FLUSH_EVERY: Duration = Duration::from_secs(60);

/// Hears which files changed, and which of them are new.
pub(crate) type Told = Arc<dyn Fn(&Path, Vec<(String, bool)>) + Send + Sync>;

/// Active watchers by worktree root.
#[derive(Default)]
pub(crate) struct Watchers {
    active: Mutex<HashMap<PathBuf, Debouncer<RecommendedWatcher>>>,
}

impl std::fmt::Debug for Watchers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watchers").finish_non_exhaustive()
    }
}

fn rel(root: &Path, path: &Path) -> Option<String> {
    let r = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = r
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn apply(
    ix: &Indexer,
    root: &Path,
    paths: BTreeSet<PathBuf>,
    last_flush: &mut Instant,
    told: &Told,
) {
    let mut rescan = false;
    let mut rels = Vec::new();
    for p in paths {
        let Some(r) = rel(root, &p) else { continue };
        if r == ".git" || r.starts_with(".git/") {
            // Lock files come and go on every git command.
            if !r.ends_with(".lock") {
                rescan = true;
            }
            continue;
        }
        if p.is_dir() {
            rescan = true;
            continue;
        }
        rels.push(r);
    }
    // By name first, so that it is known what changed; a scan does not say.
    let named = if rels.is_empty() || (rescan && rels.len() > MOST_TOLD) {
        Ok(())
    } else {
        ix.update_paths(root, &rels).map(|r| {
            if !r.changed.is_empty() && r.changed.len() <= MOST_TOLD {
                told(root, r.changed);
            }
        })
    };
    let res = if rescan {
        ix.index_worktree(root).map(|_| ())
    } else {
        named
    };
    if let Err(e) = res {
        tracing::warn!(root = %root.display(), error = %e, "index update failed");
        return;
    }
    if last_flush.elapsed() >= FLUSH_EVERY {
        if let Err(e) = ix.flush() {
            tracing::warn!(error = %e, "search index not saved");
        }
        *last_flush = Instant::now();
    }
}

impl Watchers {
    /// Starts watching `root` (idempotent). Failures are logged: search
    /// still works, it just needs `index.refresh` after outside changes.
    pub(crate) fn watch(&self, ix: &Arc<Indexer>, root: &Path, told: Told) {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if active.contains_key(root) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel::<DebounceEventResult>();
        let mut deb = match new_debouncer(DEBOUNCE, tx) {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!(root = %root.display(), error = %e, "file watcher unavailable");
                return;
            }
        };
        if let Err(e) = deb.watcher().watch(root, RecursiveMode::Recursive) {
            tracing::warn!(root = %root.display(), error = %e, "file watcher unavailable");
            return;
        }
        let ix = Arc::clone(ix);
        let root_owned = root.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("index-watch".to_owned())
            .spawn(move || {
                let mut last_flush = Instant::now();
                // Ends when the debouncer (and with it the sender) is dropped.
                for batch in rx {
                    match batch {
                        Ok(DebouncedEventBatch::Events(events)) => {
                            let paths: BTreeSet<PathBuf> =
                                events.into_iter().map(|e| e.path).collect();
                            apply(&ix, &root_owned, paths, &mut last_flush, &told);
                        }
                        Ok(_) => {
                            // Events were missed: re-scan (cheap, contents are reused).
                            if let Err(e) = ix.index_worktree(&root_owned) {
                                tracing::warn!(error = %e, "re-scan failed");
                            }
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "file watcher error; re-scanning");
                            let _ = ix.index_worktree(&root_owned);
                        }
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "file watcher thread not started");
            return;
        }
        active.insert(root.to_path_buf(), deb);
    }

    pub(crate) fn unwatch(&self, root: &Path) {
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(root);
    }

    pub(crate) fn stop_all(&self) {
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}
