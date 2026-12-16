//! One worktree as the module sees it: its top-level directory, the git
//! CLI to run there, and the questions every operation asks first (where
//! is HEAD, which branch, is a rebase or merge in progress).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use core_git::{Exec, Git, GitError};

use crate::{R, fail};

/// Arguments every command gets: stable output whatever the user's config.
const BASE: [&str; 6] = [
    "-c",
    "core.quotepath=false",
    "-c",
    "color.ui=false",
    "-c",
    "advice.detachedHead=false",
];

pub(crate) fn g(e: GitError) -> crate::PluginError {
    fail(e.to_string())
}

/// A worktree.
#[derive(Debug, Clone)]
pub(crate) struct Repo {
    pub(crate) root: PathBuf,
    git: Git,
}

/// A merge, rebase, cherry-pick or revert that stopped half way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InProgress {
    Rebase,
    Merge,
    CherryPick,
    Revert,
}

impl InProgress {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Rebase => "rebase",
            Self::Merge => "merge",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

impl Repo {
    /// Opens the worktree containing `root`.
    pub(crate) fn open(root: &str, git: Git) -> R<Self> {
        let dir = PathBuf::from(root);
        if !dir.is_dir() {
            return Err(fail(format!("{root} is not a directory")));
        }
        let top = git
            .run(Some(&dir), ["rev-parse", "--show-toplevel"])
            .map_err(|_| fail(format!("{root} is not inside a git worktree")))?;
        let top = PathBuf::from(top.trim());
        Ok(Self { root: top, git })
    }

    /// Same worktree, another set of credentials.
    pub(crate) fn with_git(&self, git: Git) -> Self {
        Self {
            root: self.root.clone(),
            git,
        }
    }

    fn args<I, S>(args: I) -> Vec<std::ffi::OsString>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        BASE.iter()
            .map(std::ffi::OsString::from)
            .chain(args.into_iter().map(|a| a.as_ref().to_owned()))
            .collect()
    }

    /// Runs git in the worktree; non-zero exit is an error.
    pub(crate) fn run<I, S>(&self, args: I) -> R<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.git.run(Some(&self.root), Self::args(args)).map_err(g)
    }

    /// Runs git and returns stdout bytes.
    pub(crate) fn run_bytes<I, S>(&self, args: I) -> R<Vec<u8>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.git
            .run_bytes(Some(&self.root), Self::args(args))
            .map_err(g)
    }

    /// Runs git with extra environment and optional stdin; any exit code.
    pub(crate) fn exec<I, S>(
        &self,
        args: I,
        env: &[(&str, &OsStr)],
        input: Option<&[u8]>,
    ) -> R<Exec>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.git
            .exec(Some(&self.root), Self::args(args), env, input)
            .map_err(g)
    }

    /// Like [`Repo::run`] but `None` when git exits non-zero.
    pub(crate) fn try_run<I, S>(&self, args: I) -> R<Option<String>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let out = self.exec(args, &[], None)?;
        Ok(out.ok().then_some(out.stdout))
    }

    /// Full SHA of a revision, if it resolves to a commit.
    pub(crate) fn sha(&self, rev: &str) -> R<Option<String>> {
        Ok(self
            .try_run([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ])?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    /// Full SHA of HEAD; `None` in an empty repository.
    pub(crate) fn head(&self) -> R<Option<String>> {
        self.sha("HEAD")
    }

    /// Current branch; `None` when detached.
    pub(crate) fn branch(&self) -> R<Option<String>> {
        Ok(self
            .try_run(["symbolic-ref", "--short", "-q", "HEAD"])?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    /// Upstream of the current branch, like `origin/main`.
    pub(crate) fn upstream(&self) -> R<Option<String>> {
        Ok(self
            .try_run([
                "rev-parse",
                "--abbrev-ref",
                "--symbolic-full-name",
                "@{upstream}",
            ])?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    /// This worktree's private git directory.
    pub(crate) fn git_dir(&self) -> R<PathBuf> {
        Ok(PathBuf::from(
            self.run(["rev-parse", "--absolute-git-dir"])?.trim(),
        ))
    }

    /// The repository's shared git directory.
    pub(crate) fn common_dir(&self) -> R<PathBuf> {
        let out = self.run(["rev-parse", "--git-common-dir"])?;
        let p = PathBuf::from(out.trim());
        Ok(if p.is_absolute() {
            p
        } else {
            self.root.join(p)
        })
    }

    /// Operation stopped half way, if any.
    pub(crate) fn in_progress(&self) -> R<Option<InProgress>> {
        let dir = self.git_dir()?;
        Ok(
            if dir.join("rebase-merge").is_dir() || dir.join("rebase-apply").is_dir() {
                Some(InProgress::Rebase)
            } else if dir.join("MERGE_HEAD").is_file() {
                Some(InProgress::Merge)
            } else if dir.join("CHERRY_PICK_HEAD").is_file() {
                Some(InProgress::CherryPick)
            } else if dir.join("REVERT_HEAD").is_file() {
                Some(InProgress::Revert)
            } else {
                None
            },
        )
    }

    /// Fails when an operation is half way.
    pub(crate) fn ensure_idle(&self) -> R<()> {
        match self.in_progress()? {
            Some(op) => Err(fail(format!(
                "a {} is in progress; continue or abort it first",
                op.name()
            ))),
            None => Ok(()),
        }
    }

    /// URL of a remote.
    pub(crate) fn remote_url(&self, remote: &str) -> R<Option<String>> {
        Ok(self
            .try_run(["config", "--get", &format!("remote.{remote}.url")])?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    /// Paths with unresolved conflicts.
    pub(crate) fn conflicted(&self) -> R<Vec<String>> {
        let out = self.run(["diff", "--name-only", "--diff-filter=U", "-z"])?;
        let mut v: Vec<String> = out
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        v.dedup();
        Ok(v)
    }

    /// Resolves `rel` inside the worktree, refusing anything that leaves it.
    pub(crate) fn file(&self, rel: &str) -> R<PathBuf> {
        inside(&self.root, rel)
    }
}

/// `rel` under `root`, refusing absolute paths and `..`.
pub(crate) fn inside(root: &Path, rel: &str) -> R<PathBuf> {
    let rel = rel.trim_end_matches(['/', '\\']);
    if rel.is_empty() {
        return Err(fail("empty path"));
    }
    let mut full = root.to_path_buf();
    for seg in rel.split(['/', '\\']) {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            return Err(fail(format!("invalid path `{rel}`")));
        }
        full.push(seg);
    }
    Ok(full)
}

/// `owner/name`, `owner` and `host` of a remote URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RemoteParts {
    pub(crate) host: Option<String>,
    pub(crate) owner: Option<String>,
    pub(crate) name: Option<String>,
}

impl RemoteParts {
    pub(crate) fn full(&self) -> Option<String> {
        match (&self.owner, &self.name) {
            (Some(o), Some(n)) => Some(format!("{o}/{n}")),
            _ => None,
        }
    }
}

/// Splits https, ssh (`git@host:owner/name.git`), `ssh://` and file URLs.
pub(crate) fn remote_parts(url: &str) -> RemoteParts {
    let url = url.trim();
    let (host, path) = if let Some(rest) = url.split_once("://").map(|(_, r)| r) {
        if url.starts_with("file://") {
            (None, rest.to_owned())
        } else {
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority.rsplit('@').next().unwrap_or(authority);
            let host = host.split(':').next().unwrap_or(host);
            (Some(host.to_ascii_lowercase()), path.to_owned())
        }
    } else if let Some((left, path)) = url.split_once(':').filter(|(l, _)| l.len() > 1) {
        let host = left.rsplit('@').next().unwrap_or(left);
        (Some(host.to_ascii_lowercase()), path.to_owned())
    } else {
        (None, url.to_owned())
    };
    let path = path.trim_matches('/').replace('\\', "/");
    let path = path.strip_suffix(".git").unwrap_or(&path);
    let mut segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let name = segs.pop().map(str::to_owned);
    let owner = if host.is_some() && !segs.is_empty() {
        Some(segs.join("/"))
    } else {
        segs.last().map(|s| (*s).to_owned())
    };
    RemoteParts { host, owner, name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_urls() {
        let p = remote_parts("https://github.com/acme/payments.git");
        assert_eq!(p.host.as_deref(), Some("github.com"));
        assert_eq!(p.full().as_deref(), Some("acme/payments"));
        let p = remote_parts("git@gitlab.corp.example:platform/kafka/orders.git");
        assert_eq!(p.host.as_deref(), Some("gitlab.corp.example"));
        assert_eq!(p.owner.as_deref(), Some("platform/kafka"));
        assert_eq!(p.name.as_deref(), Some("orders"));
        let p = remote_parts("ssh://git@host.example:7999/team/svc.git");
        assert_eq!(p.host.as_deref(), Some("host.example"));
        assert_eq!(p.full().as_deref(), Some("team/svc"));
        let p = remote_parts("https://user:tok@github.com/a/b");
        assert_eq!(p.host.as_deref(), Some("github.com"));
        assert_eq!(p.full().as_deref(), Some("a/b"));
        let p = remote_parts("file:///tmp/remotes/acme/svc.git");
        assert_eq!(p.host, None);
        assert_eq!(p.full().as_deref(), Some("acme/svc"));
    }

    #[test]
    fn paths_stay_inside() {
        let root = Path::new("/w");
        assert!(inside(root, "a/b.txt").is_ok());
        assert!(inside(root, "../x").is_err());
        assert!(inside(root, "a/../../x").is_err());
        assert!(inside(root, "").is_err());
        assert!(inside(root, "C:/x").is_err());
    }
}
