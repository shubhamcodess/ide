//! A worktree's view of its repository pool: which path has which content.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::oid::Oid;

/// Paths of one worktree with their content ids.
#[derive(Debug, Default)]
pub(crate) struct View {
    pub(crate) root: PathBuf,
    pub(crate) pool: String,
    pub(crate) git: bool,
    pub(crate) files: BTreeMap<String, Oid>,
    pub(crate) by_oid: HashMap<Oid, Vec<String>>,
}

impl View {
    pub(crate) fn new(root: PathBuf, pool: String, git: bool) -> Self {
        Self {
            root,
            pool,
            git,
            ..Self::default()
        }
    }

    pub(crate) fn set(&mut self, path: String, oid: Oid) -> Option<Oid> {
        let old = self.files.insert(path.clone(), oid);
        if let Some(o) = old {
            if o == oid {
                return old;
            }
            self.unlink(&o, &path);
        }
        self.by_oid.entry(oid).or_default().push(path);
        old
    }

    pub(crate) fn remove(&mut self, path: &str) -> Option<Oid> {
        let old = self.files.remove(path)?;
        self.unlink(&old, path);
        Some(old)
    }

    fn unlink(&mut self, oid: &Oid, path: &str) {
        if let Some(v) = self.by_oid.get_mut(oid) {
            v.retain(|p| p != path);
            if v.is_empty() {
                self.by_oid.remove(oid);
            }
        }
    }

    pub(crate) fn abs(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.root.clone(), |p, seg| p.join(seg))
    }
}

/// Directory names never indexed outside git (inside git, ignore rules
/// decide).
const SKIP_DIRS: &[&str] = &[
    ".git",
    ".gradle",
    ".idea",
    "build",
    "target",
    "out",
    "node_modules",
    "dist",
    ".cache",
];

/// Lists files under a non-git root (relative, `/` separated).
pub(crate) fn walk(root: &Path, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(ft) = entry.file_type() else { continue };
            let rel_child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push((entry.path(), rel_child));
                }
            } else if ft.is_file() {
                out.push(rel_child);
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}
