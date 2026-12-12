//! Navigation history per workspace: back and forward like a browser,
//! nearby moves in the same file merged, plus recently opened files.
//! Kept in the session cache; losing it loses nothing important.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::files::atomic_write;

const MAX_ENTRIES: usize = 200;
const MAX_RECENT: usize = 100;
/// Moves within this many lines of the current entry replace it.
const NEARBY_LINES: u32 = 10;

/// A place in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Place {
    pub(crate) root: PathBuf,
    pub(crate) path: String,
    pub(crate) line: u32,
    #[serde(default)]
    pub(crate) col: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct History {
    entries: Vec<Place>,
    /// Index of the current entry.
    cur: usize,
    recent: Vec<(PathBuf, String)>,
}

impl History {
    pub(crate) fn push(&mut self, p: Place) {
        if let Some(c) = self.entries.get(self.cur)
            && c.root == p.root
            && c.path == p.path
            && c.line.abs_diff(p.line) <= NEARBY_LINES
        {
            if let Some(c) = self.entries.get_mut(self.cur) {
                *c = p.clone();
            }
        } else {
            if !self.entries.is_empty() {
                self.entries.truncate(self.cur + 1);
            }
            self.entries.push(p.clone());
            if self.entries.len() > MAX_ENTRIES {
                let drop = self.entries.len() - MAX_ENTRIES;
                self.entries.drain(..drop);
            }
            self.cur = self.entries.len() - 1;
        }
        let key = (p.root, p.path);
        self.recent.retain(|r| *r != key);
        self.recent.insert(0, key);
        self.recent.truncate(MAX_RECENT);
    }

    pub(crate) fn back(&mut self) -> Option<Place> {
        if self.cur == 0 {
            return None;
        }
        self.cur -= 1;
        self.entries.get(self.cur).cloned()
    }

    pub(crate) fn forward(&mut self) -> Option<Place> {
        if self.cur + 1 >= self.entries.len() {
            return None;
        }
        self.cur += 1;
        self.entries.get(self.cur).cloned()
    }

    pub(crate) fn view(&self) -> serde_json::Value {
        serde_json::json!({
            "entries": self.entries,
            "current": self.cur,
            "can_back": self.cur > 0,
            "can_forward": self.cur + 1 < self.entries.len(),
            "recent": self.recent.iter().map(|(r, p)| serde_json::json!({ "root": r, "path": p })).collect::<Vec<_>>(),
        })
    }

    /// Drops entries for a file that was deleted or renamed away.
    pub(crate) fn forget(&mut self, root: &Path, path: &str) {
        let cur = self.entries.get(self.cur).cloned();
        self.entries.retain(|e| {
            !(e.root == root && (e.path == path || e.path.starts_with(&format!("{path}/"))))
        });
        self.cur = cur
            .and_then(|c| self.entries.iter().position(|e| *e == c))
            .unwrap_or(self.entries.len().saturating_sub(1));
        self.recent
            .retain(|(r, p)| !(r == root && (p == path || p.starts_with(&format!("{path}/")))));
    }
}

/// Histories by workspace, persisted under `cache/session`.
#[derive(Debug, Default)]
pub(crate) struct Navigation {
    dir: Mutex<Option<PathBuf>>,
    by_ws: Mutex<HashMap<String, History>>,
}

fn file_name(ws: &str) -> String {
    let safe: String = ws
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("nav-{safe}.json")
}

impl Navigation {
    pub(crate) fn set_dir(&self, dir: PathBuf) {
        *self.dir.lock().unwrap_or_else(PoisonError::into_inner) = Some(dir);
    }

    /// Runs `f` on a workspace's history and saves it.
    pub(crate) fn with<T>(&self, ws: &str, f: impl FnOnce(&mut History) -> T) -> T {
        let dir = self
            .dir
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut all = self.by_ws.lock().unwrap_or_else(PoisonError::into_inner);
        let h = all.entry(ws.to_owned()).or_insert_with(|| {
            dir.as_ref()
                .and_then(|d| std::fs::read(d.join(file_name(ws))).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        });
        let out = f(h);
        if let Some(d) = dir
            && let Ok(bytes) = serde_json::to_vec(h)
            && let Err(e) = atomic_write(&d.join(file_name(ws)), &bytes)
        {
            tracing::debug!(error = %e, "navigation history not saved");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(path: &str, line: u32) -> Place {
        Place {
            root: PathBuf::from("/w"),
            path: path.to_owned(),
            line,
            col: 0,
        }
    }

    #[test]
    fn back_forward_and_merge() {
        let mut h = History::default();
        h.push(p("A.java", 1));
        h.push(p("A.java", 5)); // nearby: replaces
        h.push(p("B.java", 1));
        h.push(p("A.java", 100));
        assert_eq!(h.back().map(|x| x.path), Some("B.java".into()));
        assert_eq!(h.back().map(|x| x.line), Some(5));
        assert!(h.back().is_none());
        assert_eq!(h.forward().map(|x| x.path), Some("B.java".into()));
        h.push(p("C.java", 1)); // drops the forward entry
        assert!(h.forward().is_none());
        assert_eq!(h.entries.len(), 3);
        h.forget(Path::new("/w"), "B.java");
        assert_eq!(h.entries.len(), 2);
        assert_eq!(
            h.entries.get(h.cur).map(|x| x.path.as_str()),
            Some("C.java")
        );
        assert_eq!(h.recent.first().map(|r| r.1.as_str()), Some("C.java"));
    }
}
