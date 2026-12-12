//! Paths inside a worktree: relative, `/` separated, never escaping the
//! root (no `..`, no absolute paths, no symlink leading outside).

use std::path::{Component, Path, PathBuf};

use crate::{R, fail};

/// Resolves `rel` under `root`, checking it stays inside.
pub(crate) fn inside(root: &Path, rel: &str) -> R<PathBuf> {
    let root = core_index::canonical(root);
    if !root.is_dir() {
        return Err(fail(format!("{} is not a directory", root.display())));
    }
    let rel = rel.trim_end_matches(['/', '\\']);
    if rel.is_empty() {
        return Err(fail("empty path"));
    }
    let mut full = root.clone();
    for seg in rel.split(['/', '\\']) {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || Path::new(seg)
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(fail(format!("invalid path `{rel}`")));
        }
        full.push(seg);
    }
    // The deepest existing ancestor must resolve inside the root.
    let mut probe = full.as_path();
    loop {
        if probe.exists() {
            let real = core_index::canonical(probe);
            if !real.starts_with(&root) {
                return Err(fail(format!("`{rel}` leads outside the worktree")));
            }
            break;
        }
        match probe.parent() {
            Some(p) => probe = p,
            None => break,
        }
    }
    Ok(full)
}

/// `rel` with `/` separators.
pub(crate) fn normal(rel: &str) -> String {
    rel.trim_end_matches(['/', '\\']).replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside() {
        let tmp = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
        let root = tmp.path();
        assert!(inside(root, "a/b.txt").is_ok());
        for bad in ["", "../x", "a/../../x", "/etc/passwd", "a//b", "./a"] {
            assert!(inside(root, bad).is_err(), "{bad}");
        }
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
            std::os::unix::fs::symlink(outside.path(), root.join("link"))
                .unwrap_or_else(|e| unreachable!("{e}"));
            assert!(inside(root, "link/x.txt").is_err());
        }
    }
}
