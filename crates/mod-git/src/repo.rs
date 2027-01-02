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

    /// Whether the folder's own settings and hooks may start programs.
    pub(crate) fn trusting(self, yes: bool) -> Self {
        Self {
            git: self.git.trusting(yes),
            ..self
        }
    }

    /// How git is run here, to run it in another worktree.
    pub(crate) fn git(&self) -> Git {
        self.git.clone()
    }

    /// Same worktree, another set of credentials.
    pub(crate) fn with_git(&self, git: Git) -> Self {
        Self {
            root: self.root.clone(),
            git: git.trusting(self.git.trusts()),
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

    /// Like [`Self::exec`] for what can stop in a conflict: git remembers how
    /// a conflict was solved and answers the same one by itself next time
    /// (`rerere`), unless the person turned that off.
    pub(crate) fn replay<S: AsRef<OsStr>>(
        &self,
        args: &[S],
        env: &[(&str, &OsStr)],
    ) -> R<core_git::Exec> {
        let mut all: Vec<&OsStr> = Vec::with_capacity(args.len() + 2);
        if self
            .try_run(["config", "--get", "rerere.enabled"])?
            .is_none()
        {
            all.extend([OsStr::new("-c"), OsStr::new("rerere.enabled=true")]);
        }
        all.extend(args.iter().map(AsRef::as_ref));
        self.exec(&all, env, None)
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
        self.upstream_of(None)
    }

    /// The same of any branch; `None` is the current one.
    pub(crate) fn upstream_of(&self, branch: Option<&str>) -> R<Option<String>> {
        // Git takes only the plain name of a branch here, not `refs/heads/…`.
        let at = branch.unwrap_or_default();
        Ok(self
            .try_run([
                "rev-parse",
                "--abbrev-ref",
                "--symbolic-full-name",
                &format!("{at}@{{upstream}}"),
            ])?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    /// Whether a certain SSH key was given to this repository's git.
    pub(crate) fn has_key(&self) -> bool {
        self.git.has_ssh_key()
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

#[cfg(test)]
mod tests {
    use super::*;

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
