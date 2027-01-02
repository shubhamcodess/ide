//! Trusted folders (ADR-0043): only in them does code of a repository run by itself.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Whether `root` lies in a folder the person trusts (`trust.folders`). Only
/// then may the app run the repository's build by itself (ADR-0043), or an
/// agent or git start what the folder names (ADR-0147). A copy that git made
/// of a trusted repository counts as well. A review copy holds somebody
/// else's code, so a trusted folder around it does not count: it has to be
/// trusted itself (ADR-0058).
#[must_use]
pub fn trusted(folders: Option<&Value>, root: &Path) -> bool {
    let root = real(root);
    let folders: Vec<PathBuf> = folders
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|f| !f.trim().is_empty())
        .map(|f| real(Path::new(f)))
        .collect();
    if let Some(own) = root.ancestors().find(|at| review_copy(at)) {
        return folders
            .iter()
            .any(|f| root.starts_with(f) && f.starts_with(own));
    }
    let under = |p: &Path| folders.iter().any(|f| p.starts_with(f));
    under(&root)
        || root
            .ancestors()
            .find(|at| at.join(".git").exists())
            .and_then(copied_from)
            .is_some_and(|home| under(&home))
}

fn real(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Where git keeps what it knows of a linked worktree.
fn own_dir(folder: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(folder.join(".git")).ok()?;
    Some(folder.join(text.strip_prefix("gitdir:")?.trim()))
}

/// The top folder of a worktree made to review a pull request.
fn review_copy(folder: &Path) -> bool {
    own_dir(folder).is_some_and(|dir| dir.join("review.json").is_file())
}

/// The repository that `folder` is a worktree of. A folder can name any
/// repository, so that one has to name the folder as well.
fn copied_from(folder: &Path) -> Option<PathBuf> {
    let dir = own_dir(folder)?;
    let back = std::fs::read_to_string(dir.join("gitdir")).ok()?;
    if dir.join(back.trim()).canonicalize().ok()? != folder.join(".git").canonicalize().ok()? {
        return None;
    }
    let dir = dir.canonicalize().ok()?;
    let trees = dir.parent().filter(|p| p.ends_with("worktrees"))?;
    let git = trees.parent().filter(|p| p.ends_with(".git"))?;
    git.parent().map(Path::to_path_buf)
}
