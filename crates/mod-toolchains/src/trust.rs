//! Trusted folders (ADR-0043): only in them does code of a repository run by itself.

use std::path::Path;

use serde_json::Value;

/// Whether `root` lies in a folder the person trusts (`trust.folders`). Only
/// then may the app run the repository's build by itself (ADR-0043). A review
/// copy holds somebody else's code, so a trusted folder around it does not
/// count: it has to be trusted itself (ADR-0058).
#[must_use]
pub fn trusted(folders: Option<&Value>, root: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let root = real(root);
    let own = root
        .ancestors()
        .find(|at| review_copy(at))
        .map(Path::to_path_buf);
    folders
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|f| !f.trim().is_empty())
        .map(|f| real(Path::new(f)))
        .any(|f| root.starts_with(&f) && own.as_ref().is_none_or(|own| f.starts_with(own)))
}

/// The top folder of a worktree made to review a pull request.
fn review_copy(folder: &Path) -> bool {
    std::fs::read_to_string(folder.join(".git"))
        .ok()
        .and_then(|t| t.strip_prefix("gitdir:").map(|d| folder.join(d.trim())))
        .is_some_and(|dir| dir.join("review.json").is_file())
}
