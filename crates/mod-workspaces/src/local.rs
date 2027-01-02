//! Repositories in a plain folder (opened without the catalog), and the GitHub
//! CLI's sign-in, reused when the person says so (ADR-0042).

use std::path::{Path, PathBuf};

use core_git::Git;
use futures_util::StreamExt;
use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::repos::{epoch_secs, inspect};
use crate::{R, blocking, fail, params};

const MAX_REPOS: usize = 200;
const MAX_DEPTH: usize = 2;
/// `git status` processes at a time: more only makes the disk wait.
const AT_ONCE: usize = 8;

#[derive(Deserialize)]
struct Folder {
    path: PathBuf,
}

/// Folders holding a git checkout, at most `MAX_DEPTH` levels down. A
/// repository is not looked into, so submodules and nested checkouts stay out.
#[must_use]
pub fn checkouts(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if out.len() >= MAX_REPOS {
            return;
        }
        if dir.join(".git").exists() {
            out.push(dir.to_path_buf());
            return;
        }
        if depth == MAX_DEPTH {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                !n.starts_with('.') && n != "node_modules" && n != "target"
            })
            .map(|e| e.path())
            .collect();
        dirs.sort();
        for d in dirs {
            walk(&d, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(root, 0, &mut out);
    out
}

/// The repositories of a folder in the shape of `repo.dashboard`.
pub(crate) async fn scan(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Folder = params(p)?;
    let root = p.path.clone();
    let found = tokio::task::spawn_blocking(move || checkouts(&root))
        .await
        .map_err(|e| fail(e.to_string()))?;
    let git = crate::git_in(ctx);
    let repos: Vec<Value> = futures_util::stream::iter(found.into_iter().map(|path| (path, git.clone())).map(|(path, git)| async move {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let at = path.clone();
        let (status, stashes, on) = blocking(move || {
            let url = git
                .run(Some(&at), ["config", "--get", "remote.origin.url"])
                .unwrap_or_default();
            Ok((
                inspect(&git, &at),
                git.stash_count(&at).ok(),
                core_git::remote_parts(&url),
            ))
        })
        .await
        .unwrap_or_else(|e| (json!({ "error": e.to_string() }), None, core_git::RemoteParts::default()));
        let last_fetch = Git::last_fetch(&path.join(".git")).map(epoch_secs);
        json!({
            "repo": name, "host": on.host, "owner": on.owner, "worktree_count": 1, "stashes": stashes, "last_fetch": last_fetch,
            "worktrees": [{
                "branch": status["branch"], "path": path, "linked": false, "status": status,
            }],
        })
    }))
    .buffered(AT_ONCE)
    .collect()
    .await;
    Ok(json!({ "path": p.path, "repos": repos }))
}

/// The GitHub CLI, also where a desktop app's short PATH does not look.
#[must_use]
pub fn gh() -> Option<PathBuf> {
    let name = if cfg!(windows) { "gh.exe" } else { "gh" };
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from))
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

#[derive(Deserialize)]
struct FromCli {
    #[serde(default)]
    host: Option<String>,
}

/// Adds a catalog source with the GitHub CLI's token. The token goes straight
/// to the secret store; it is never returned, logged or recorded.
pub(crate) async fn source_from_cli(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: FromCli = params(p)?;
    let host = p.host.unwrap_or_else(|| "github.com".to_owned());
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
        || host.starts_with('-')
    {
        return Err(fail(format!("`{host}` is not a host name")));
    }
    let gh = gh().ok_or_else(|| fail("the GitHub CLI (gh) is not installed"))?;
    let asked = host.clone();
    let out = tokio::task::spawn_blocking(move || {
        std::process::Command::new(gh)
            .args(["auth", "token", "--hostname", &asked])
            .stdin(std::process::Stdio::null())
            .output()
    })
    .await
    .map_err(|e| fail(e.to_string()))?
    .map_err(|e| fail(format!("cannot run the GitHub CLI: {e}")))?;
    let token = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || token.is_empty() {
        return Err(fail(format!(
            "the GitHub CLI is not signed in to {host}; run `gh auth login`"
        )));
    }
    let api_base = (host != "github.com").then(|| format!("https://{host}/api/v3"));
    crate::catalog::source_add(
        ctx,
        json!({ "id": host.replace([':', '.'], "-"), "api_base": api_base, "token": token }),
    )
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn finds_checkouts_two_levels_down_and_not_inside_them() {
        let t = tempfile::tempdir().unwrap();
        for d in [
            "a/.git",
            "a/nested/.git",
            "group/b/.git",
            "group/deep/c/.git",
            "node_modules/x/.git",
            ".hidden/.git",
        ] {
            std::fs::create_dir_all(t.path().join(d)).unwrap();
        }
        std::fs::create_dir_all(t.path().join("wt")).unwrap();
        std::fs::write(t.path().join("wt/.git"), "gitdir: /elsewhere\n").unwrap();
        let got: Vec<String> = checkouts(t.path())
            .iter()
            .map(|p| {
                p.strip_prefix(t.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(got, ["a", "group/b", "wt"]);
        assert_eq!(checkouts(&t.path().join("a")).len(), 1);
    }
}
