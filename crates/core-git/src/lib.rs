//! A thin, typed wrapper over the `git` command line.
//!
//! The CLI is used rather than a library binding because partial clones
//! (`--filter=blob:none`), worktrees and credential handling must behave
//! exactly like the user's own git (ADR-0008). Every call is blocking; async
//! callers run them on a blocking thread.
//!
//! Credentials never appear in arguments: a token is passed to git through
//! `GIT_CONFIG_*` environment variables as an HTTP header, visible only to
//! the user's own processes.

#[cfg(feature = "fixtures")]
pub mod fixture;
mod guard;
mod remote;
pub mod trust;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::SystemTime;

use core_secrets::Secret;
use serde::Serialize;

pub use remote::{RemoteParts, remote_parts, token_origin};

/// Errors from running git.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// git could not be started.
    #[error("cannot run git: {0}")]
    Spawn(#[source] std::io::Error),
    /// git exited with an error.
    #[error("git {command} failed ({code:?}): {stderr}")]
    Failed {
        /// Sub-command and arguments, without credentials.
        command: String,
        /// Exit code.
        code: Option<i32>,
        /// Trimmed stderr.
        stderr: String,
    },
    /// Output git produced could not be understood.
    #[error("unexpected git output: {0}")]
    Parse(String),
    /// The folder would start programs of its own, and is not trusted.
    #[error("{0}: trust the folder first")]
    Untrusted(String),
}

/// Result of [`Git::exec`].
#[derive(Debug, Clone)]
pub struct Exec {
    /// Sub-command and arguments, without credentials.
    pub command: String,
    /// Exit code (`None` when killed by a signal).
    pub code: Option<i32>,
    /// Standard output.
    pub stdout: String,
    /// Trimmed standard error.
    pub stderr: String,
}

impl Exec {
    /// Whether git exited with 0.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// Stdout on success, otherwise a [`GitError::Failed`].
    ///
    /// # Errors
    /// Non-zero exit.
    pub fn into_result(self) -> Result<String, GitError> {
        if self.ok() {
            Ok(self.stdout)
        } else {
            Err(GitError::Failed {
                command: self.command,
                code: self.code,
                stderr: self.stderr,
            })
        }
    }
}

/// How a new worktree's branch starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// Branch exists on the remote: create a local branch tracking it.
    Track,
    /// Local branch already exists (no worktree has it checked out).
    Existing,
    /// New branch from a commit-ish such as `origin/main` or a SHA.
    From(String),
}

/// One entry of `git worktree list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorktreeEntry {
    /// Absolute path.
    pub path: PathBuf,
    /// Checked-out commit.
    pub head: Option<String>,
    /// Short branch name, when not detached.
    pub branch: Option<String>,
    /// The bare repository itself.
    pub bare: bool,
}

/// Working-tree status of one worktree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    /// Current commit.
    pub head: Option<String>,
    /// Short branch name.
    pub branch: Option<String>,
    /// Upstream, for example `origin/main`.
    pub upstream: Option<String>,
    /// Commits ahead of upstream.
    pub ahead: u32,
    /// Commits behind upstream.
    pub behind: u32,
    /// Files with staged changes.
    pub staged: u32,
    /// Files with unstaged changes.
    pub unstaged: u32,
    /// Untracked files.
    pub untracked: u32,
    /// Files with merge conflicts.
    pub conflicted: u32,
}

impl Status {
    /// Uncommitted work of any kind.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.staged + self.unstaged + self.untracked + self.conflicted > 0
    }
}

/// A changed file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileChange {
    /// `A`dded, `M`odified, `D`eleted, `R`enamed, `C`opied, `T`ype change.
    pub status: char,
    /// Path (the new path for renames).
    pub path: String,
    /// Old path for renames and copies.
    pub old_path: Option<String>,
}

/// A file in the git index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexFile {
    /// Path relative to the worktree, `/` separated.
    pub path: String,
    /// Blob id (hex).
    pub oid: String,
}

/// Runs git, optionally with a credential.
#[derive(Debug, Clone)]
pub struct Git {
    program: PathBuf,
    /// Where a token goes, and the token.
    auth: Option<(String, Secret)>,
    ssh_key: Option<PathBuf>,
    care: guard::Care,
    /// Trusted folders, where each folder is judged by itself.
    folders: Option<serde_json::Value>,
}

impl Default for Git {
    fn default() -> Self {
        Self::new()
    }
}

/// Basic-auth header value for a token, as GitHub expects for HTTPS git.
fn basic_header(token: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let raw = format!("x-access-token:{token}");
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    format!("Authorization: Basic {out}")
}

fn lines(s: &str) -> impl Iterator<Item = &str> {
    s.lines().map(str::trim_end).filter(|l| !l.is_empty())
}

impl Git {
    /// Uses `git` from `PATH`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            program: PathBuf::from("git"),
            auth: None,
            ssh_key: None,
            care: guard::Care::default(),
            folders: None,
        }
    }

    /// Lets the settings and hooks that lie in a folder start programs, when
    /// the person trusts it ([`trust::trusted`]). Without it git refuses.
    #[must_use]
    pub fn trusting(mut self, yes: bool) -> Self {
        self.care = if yes {
            guard::Care::Trust
        } else {
            guard::Care::Refuse
        };
        self
    }

    /// As [`Git::trusting`], for each folder that lies in one of these
    /// (the setting `trust.folders`).
    #[must_use]
    pub fn trusting_in(mut self, folders: Option<serde_json::Value>) -> Self {
        self.folders = folders;
        self
    }

    /// Reads on in any folder, and leaves its filters out.
    #[must_use]
    pub fn without_filters(mut self) -> Self {
        self.care = guard::Care::Mute;
        self
    }

    /// Whether [`Git::trusting`] said yes.
    #[must_use]
    pub fn trusts(&self) -> bool {
        self.care == guard::Care::Trust
    }

    /// Uses a token for the server of `url`, and for no other: git may talk to
    /// a second remote or a submodule's server in the same command.
    #[must_use]
    pub fn with_token(mut self, token: Option<Secret>, url: &str) -> Self {
        self.auth = remote::token_origin(url).zip(token);
        self
    }

    /// Uses this SSH key and no other. Its file is only named, never read here.
    #[must_use]
    pub fn with_ssh_key(mut self, key: Option<PathBuf>) -> Self {
        self.ssh_key = key;
        self
    }

    /// Whether [`Git::with_ssh_key`] named one.
    #[must_use]
    pub fn has_ssh_key(&self) -> bool {
        self.ssh_key.is_some()
    }

    fn command<I, S>(&self, dir: Option<&Path>, args: I) -> Result<Command, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<_> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let mut cmd = Command::new(&self.program);
        if let Some(dir) = dir {
            cmd.arg("-C").arg(dir);
            let care = match &self.folders {
                Some(f) if trust::trusted(Some(f), dir) => guard::Care::Trust,
                _ => self.care,
            };
            cmd.args(guard::before(&self.program, care, dir, &args)?);
        }
        cmd.args(&args);
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(key) = &self.ssh_key {
            let quoted = key.to_string_lossy().replace('\'', "'\\''");
            cmd.env(
                "GIT_SSH_COMMAND",
                format!("ssh -i '{quoted}' -o IdentitiesOnly=yes -o BatchMode=yes"),
            );
        }
        if let Some((origin, token)) = &self.auth {
            cmd.env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", format!("http.{origin}/.extraHeader"))
                .env("GIT_CONFIG_VALUE_0", basic_header(token.expose()));
        }
        Ok(cmd)
    }

    fn output<I, S>(&self, dir: Option<&Path>, args: I) -> Result<(String, Output), GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<_> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let shown = args
            .iter()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let out = self
            .command(dir, &args)?
            .output()
            .map_err(GitError::Spawn)?;
        tracing::debug!(command = %shown, code = ?out.status.code(), "git");
        Ok((shown, out))
    }

    /// Runs git and returns stdout, failing on a non-zero exit.
    ///
    /// # Errors
    /// Spawn failure or non-zero exit.
    pub fn run<I, S>(&self, dir: Option<&Path>, args: I) -> Result<String, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let (shown, out) = self.output(dir, args)?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(GitError::Failed {
                command: shown,
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            })
        }
    }

    /// Runs git with extra environment variables and optional stdin, and
    /// returns the exit code with both streams. A non-zero exit is not an
    /// error here: callers that drive rebases and merges read conflicts
    /// from it.
    ///
    /// # Errors
    /// Spawn or I/O failure.
    pub fn exec<I, S>(
        &self,
        dir: Option<&Path>,
        args: I,
        env: &[(&str, &OsStr)],
        input: Option<&[u8]>,
    ) -> Result<Exec, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        use std::io::Write as _;
        let args: Vec<_> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let mut cmd = self.command(dir, &args)?;
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = if let Some(data) = input {
            cmd.stdin(Stdio::piped());
            let mut child = cmd.spawn().map_err(GitError::Spawn)?;
            let writer = child.stdin.take().map(|mut stdin| {
                let data = data.to_vec();
                std::thread::spawn(move || stdin.write_all(&data))
            });
            let out = child.wait_with_output().map_err(GitError::Spawn)?;
            if let Some(w) = writer {
                let _ = w.join();
            }
            out
        } else {
            cmd.output().map_err(GitError::Spawn)?
        };
        let shown = args
            .iter()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        tracing::debug!(command = %shown, code = ?out.status.code(), "git");
        Ok(Exec {
            command: shown,
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        })
    }

    /// Runs git and returns stdout as bytes (blob contents), failing on a
    /// non-zero exit.
    ///
    /// # Errors
    /// Spawn failure or non-zero exit.
    pub fn run_bytes<I, S>(&self, dir: Option<&Path>, args: I) -> Result<Vec<u8>, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let (shown, out) = self.output(dir, args)?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(GitError::Failed {
                command: shown,
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            })
        }
    }

    /// Runs git and reports only whether it succeeded.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn check<I, S>(&self, dir: Option<&Path>, args: I) -> Result<bool, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        Ok(self.output(dir, args)?.1.status.success())
    }

    /// Runs git with `input` on stdin and returns stdout (non-zero exit
    /// allowed: `check-ignore` exits 1 when nothing matches).
    ///
    /// # Errors
    /// Spawn or I/O failure.
    pub fn run_with_input<I, S>(
        &self,
        dir: Option<&Path>,
        args: I,
        input: &[u8],
    ) -> Result<(Option<i32>, Vec<u8>), GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        use std::io::Write as _;
        let mut cmd = self.command(dir, args)?;
        cmd.stdin(Stdio::piped());
        let mut child = cmd.spawn().map_err(GitError::Spawn)?;
        if let Some(mut stdin) = child.stdin.take() {
            // A writer thread avoids a pipe deadlock on large inputs.
            let data = input.to_vec();
            let writer = std::thread::spawn(move || stdin.write_all(&data));
            let out = child.wait_with_output().map_err(GitError::Spawn)?;
            let _ = writer.join();
            return Ok((out.status.code(), out.stdout));
        }
        let out = child.wait_with_output().map_err(GitError::Spawn)?;
        Ok((out.status.code(), out.stdout))
    }

    /// Files in the index of `worktree` (stage 0) with their blob ids.
    /// Submodules and symlinks are left out.
    ///
    /// # Errors
    /// Git failure.
    pub fn index_files(&self, worktree: &Path) -> Result<Vec<IndexFile>, GitError> {
        let out = self.run(Some(worktree), ["ls-files", "-s", "-z"])?;
        let mut files = Vec::new();
        for rec in out.split('\0').filter(|r| !r.is_empty()) {
            // "<mode> <oid> <stage>\t<path>"
            let Some((meta, path)) = rec.split_once('\t') else {
                continue;
            };
            let mut parts = meta.split(' ');
            let (Some(mode), Some(oid), Some(stage)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if stage != "0" || mode == "160000" || mode == "120000" {
                continue;
            }
            files.push(IndexFile {
                path: path.to_owned(),
                oid: oid.to_owned(),
            });
        }
        Ok(files)
    }

    /// Paths that differ from the index (modified or deleted) and untracked
    /// paths that are not ignored, relative to `worktree`.
    ///
    /// # Errors
    /// Git failure.
    pub fn changed_files(&self, worktree: &Path) -> Result<Vec<String>, GitError> {
        let out = self.run(
            Some(worktree),
            ["ls-files", "-m", "-o", "--exclude-standard", "-z"],
        )?;
        let mut v: Vec<String> = out
            .split('\0')
            .filter(|r| !r.is_empty())
            .map(str::to_owned)
            .collect();
        v.sort();
        v.dedup();
        Ok(v)
    }

    /// The shared git directory of a worktree (the bare store for linked
    /// worktrees), canonicalised.
    ///
    /// # Errors
    /// Git failure or not a repository.
    pub fn common_dir(&self, dir: &Path) -> Result<PathBuf, GitError> {
        let out = self.run(
            Some(dir),
            ["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let p = PathBuf::from(out.trim());
        Ok(std::fs::canonicalize(&p).unwrap_or(p))
    }

    /// Which of `paths` (relative to `worktree`) are ignored.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn ignored(&self, worktree: &Path, paths: &[String]) -> Result<Vec<String>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = Vec::new();
        for p in paths {
            input.extend_from_slice(p.as_bytes());
            input.push(0);
        }
        let (_, out) =
            self.run_with_input(Some(worktree), ["check-ignore", "--stdin", "-z"], &input)?;
        Ok(String::from_utf8_lossy(&out)
            .split('\0')
            .filter(|r| !r.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Contents of `rev:path` (`rev` empty means the index), or `None`
    /// when the path does not exist there.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn show_file(
        &self,
        dir: &Path,
        rev: &str,
        path: &str,
    ) -> Result<Option<Vec<u8>>, GitError> {
        let spec = format!("{rev}:{path}");
        let out = self
            .command(Some(dir), ["cat-file", "blob", &spec])?
            .output()
            .map_err(GitError::Spawn)?;
        Ok(out.status.success().then_some(out.stdout))
    }

    /// The best common ancestor of two revisions.
    ///
    /// # Errors
    /// [`GitError::Spawn`].
    pub fn merge_base(&self, dir: &Path, a: &str, b: &str) -> Result<Option<String>, GitError> {
        let out = self
            .command(Some(dir), ["merge-base", a, b])?
            .output()
            .map_err(GitError::Spawn)?;
        let sha = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((out.status.success() && !sha.is_empty()).then_some(sha))
    }

    /// Files that differ between `base` and the working tree (tracked
    /// files, renames detected), plus untracked files as added.
    ///
    /// # Errors
    /// Git failure.
    pub fn changes_since(&self, worktree: &Path, base: &str) -> Result<Vec<FileChange>, GitError> {
        let raw = self.run(
            Some(worktree),
            [
                "diff",
                "--name-status",
                "-z",
                "-M",
                "--no-ext-diff",
                base,
                "--",
            ],
        )?;
        let mut parts = raw.split('\0').filter(|p| !p.is_empty());
        let mut out = Vec::new();
        while let Some(status) = parts.next() {
            let code = status.chars().next().unwrap_or('M');
            if code == 'R' || code == 'C' {
                let (Some(from), Some(to)) = (parts.next(), parts.next()) else {
                    break;
                };
                out.push(FileChange {
                    status: code,
                    path: to.to_owned(),
                    old_path: Some(from.to_owned()),
                });
            } else if let Some(path) = parts.next() {
                out.push(FileChange {
                    status: code,
                    path: path.to_owned(),
                    old_path: None,
                });
            }
        }
        let untracked = self.run(
            Some(worktree),
            ["ls-files", "-o", "--exclude-standard", "-z"],
        )?;
        for p in untracked.split('\0').filter(|p| !p.is_empty()) {
            out.push(FileChange {
                status: 'A',
                path: p.to_owned(),
                old_path: None,
            });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// Partial bare clone (`--filter=blob:none`) laid out for worktrees:
    /// remote branches live under `refs/remotes/origin/*` and no local
    /// branches are kept, so every worktree branch is created deliberately.
    ///
    /// # Errors
    /// Clone or configuration failure; a half-made directory is removed.
    pub fn clone_bare_partial(&self, url: &str, dest: &Path) -> Result<(), GitError> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(GitError::Spawn)?;
        }
        let result = (|| {
            self.run(
                None,
                [
                    OsStr::new("clone"),
                    OsStr::new("--bare"),
                    OsStr::new("--filter=blob:none"),
                    OsStr::new("--no-tags"),
                    OsStr::new(url),
                    dest.as_os_str(),
                ],
            )?;
            self.run(
                Some(dest),
                [
                    "config",
                    "remote.origin.fetch",
                    "+refs/heads/*:refs/remotes/origin/*",
                ],
            )?;
            self.fetch(dest)?;
            for line in lines(&self.run(
                Some(dest),
                ["for-each-ref", "--format=%(refname)", "refs/heads/"],
            )?) {
                self.run(Some(dest), ["update-ref", "-d", line])?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(dest);
        }
        result
    }

    /// An ordinary clone with its whole history, as every other tool expects
    /// one. Git takes a clone that failed away itself.
    ///
    /// # Errors
    /// Git's refusal.
    pub fn clone_to(&self, url: &str, dest: &Path, branch: Option<&str>) -> Result<(), GitError> {
        let mut args = vec![OsStr::new("clone")];
        if let Some(b) = branch {
            args.extend([OsStr::new("--branch"), OsStr::new(b)]);
        }
        args.extend([OsStr::new("--"), OsStr::new(url), dest.as_os_str()]);
        self.run(None, args).map(|_| ())
    }

    /// Fetches all branches, pruning deleted ones, and refreshes `origin/HEAD`.
    ///
    /// # Errors
    /// Network or repository failure.
    pub fn fetch(&self, repo: &Path) -> Result<(), GitError> {
        self.run(Some(repo), ["fetch", "--prune", "--no-tags", "origin"])?;
        let _ = self.check(Some(repo), ["remote", "set-head", "origin", "--auto"]);
        Ok(())
    }

    /// Default branch of the remote, from `origin/HEAD`.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn default_branch(&self, repo: &Path) -> Result<Option<String>, GitError> {
        let (_, out) = self.output(
            Some(repo),
            ["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok(name
            .strip_prefix("origin/")
            .map(str::to_owned)
            .filter(|_| out.status.success()))
    }

    /// Resolves a revision to a full SHA.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn rev_parse(&self, dir: &Path, rev: &str) -> Result<Option<String>, GitError> {
        let (_, out) = self.output(
            Some(dir),
            [
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ],
        )?;
        Ok(out
            .status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()))
    }

    /// Whether `origin/<branch>` exists locally (after a fetch).
    ///
    /// # Errors
    /// Spawn failure.
    pub fn remote_branch_exists(&self, repo: &Path, branch: &str) -> Result<bool, GitError> {
        Ok(self
            .rev_parse(repo, &format!("refs/remotes/origin/{branch}"))?
            .is_some())
    }

    /// Whether a local branch exists.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn local_branch_exists(&self, repo: &Path, branch: &str) -> Result<bool, GitError> {
        Ok(self
            .rev_parse(repo, &format!("refs/heads/{branch}"))?
            .is_some())
    }

    /// Adds a worktree at `path` for `branch`.
    ///
    /// # Errors
    /// Git refuses (branch checked out elsewhere, path exists, …).
    pub fn worktree_add(
        &self,
        repo: &Path,
        path: &Path,
        branch: &str,
        start: &Start,
    ) -> Result<(), GitError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(GitError::Spawn)?;
        }
        let p = path.as_os_str();
        match start {
            Start::Track => self.run(
                Some(repo),
                [
                    OsStr::new("worktree"),
                    OsStr::new("add"),
                    OsStr::new("--track"),
                    OsStr::new("-b"),
                    OsStr::new(branch),
                    p,
                    OsStr::new(&format!("origin/{branch}")),
                ],
            )?,
            Start::Existing => self.run(
                Some(repo),
                [
                    OsStr::new("worktree"),
                    OsStr::new("add"),
                    p,
                    OsStr::new(branch),
                ],
            )?,
            Start::From(base) => self.run(
                Some(repo),
                [
                    OsStr::new("worktree"),
                    OsStr::new("add"),
                    OsStr::new("--no-track"),
                    OsStr::new("-b"),
                    OsStr::new(branch),
                    p,
                    OsStr::new(base),
                ],
            )?,
        };
        Ok(())
    }

    /// Lists worktrees of a repository.
    ///
    /// # Errors
    /// Repository failure or unparsable output.
    pub fn worktree_list(&self, repo: &Path) -> Result<Vec<WorktreeEntry>, GitError> {
        let out = self.run(Some(repo), ["worktree", "list", "--porcelain"])?;
        let mut entries = Vec::new();
        let mut cur: Option<WorktreeEntry> = None;
        for line in out.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                if let Some(e) = cur.take() {
                    entries.push(e);
                }
                cur = Some(WorktreeEntry {
                    path: PathBuf::from(path),
                    head: None,
                    branch: None,
                    bare: false,
                });
            } else if let Some(e) = cur.as_mut() {
                if let Some(h) = line.strip_prefix("HEAD ") {
                    e.head = Some(h.to_owned());
                } else if let Some(b) = line.strip_prefix("branch ") {
                    e.branch = Some(b.trim_start_matches("refs/heads/").to_owned());
                } else if line == "bare" {
                    e.bare = true;
                }
            }
        }
        entries.extend(cur);
        Ok(entries)
    }

    /// Removes a worktree. `force` discards uncommitted changes.
    ///
    /// # Errors
    /// Git refuses (dirty without force, …).
    pub fn worktree_remove(&self, repo: &Path, path: &Path, force: bool) -> Result<(), GitError> {
        let mut args = vec![OsStr::new("worktree"), OsStr::new("remove")];
        if force {
            args.push(OsStr::new("--force"));
        }
        args.push(path.as_os_str());
        self.run(Some(repo), args)?;
        let _ = self.check(Some(repo), ["worktree", "prune"]);
        Ok(())
    }

    /// Status of a worktree (`status --porcelain=v2 --branch`).
    ///
    /// # Errors
    /// Not a worktree or unparsable output.
    pub fn status(&self, worktree: &Path) -> Result<Status, GitError> {
        let out = self.run(
            Some(worktree),
            [
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=normal",
            ],
        )?;
        let mut s = Status::default();
        for line in out.lines() {
            if let Some(rest) = line.strip_prefix("# branch.oid ") {
                s.head = (rest != "(initial)").then(|| rest.to_owned());
            } else if let Some(rest) = line.strip_prefix("# branch.head ") {
                s.branch = (rest != "(detached)").then(|| rest.to_owned());
            } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
                s.upstream = Some(rest.to_owned());
            } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
                let mut it = rest.split_whitespace();
                let parse = |v: Option<&str>| -> Result<u32, GitError> {
                    v.and_then(|x| x.get(1..))
                        .and_then(|x| x.parse().ok())
                        .ok_or_else(|| GitError::Parse(line.to_owned()))
                };
                s.ahead = parse(it.next())?;
                s.behind = parse(it.next())?;
            } else if line.starts_with("1 ") || line.starts_with("2 ") {
                let xy = line.get(2..4).unwrap_or("..");
                let mut chars = xy.chars();
                if chars.next().is_some_and(|c| c != '.') {
                    s.staged += 1;
                }
                if chars.next().is_some_and(|c| c != '.') {
                    s.unstaged += 1;
                }
            } else if line.starts_with("u ") {
                s.conflicted += 1;
            } else if line.starts_with("? ") {
                s.untracked += 1;
            }
        }
        Ok(s)
    }

    /// Commits on `HEAD` that no remote branch contains. With an upstream
    /// this equals "ahead"; without one it counts everything unpublished.
    ///
    /// # Errors
    /// Repository failure.
    pub fn unpushed(&self, worktree: &Path) -> Result<u32, GitError> {
        let out = self.run(
            Some(worktree),
            ["rev-list", "--count", "HEAD", "--not", "--remotes"],
        )?;
        out.trim()
            .parse()
            .map_err(|_| GitError::Parse(out.trim().to_owned()))
    }

    /// Number of stash entries (shared by all worktrees of a repository).
    ///
    /// # Errors
    /// Repository failure.
    pub fn stash_count(&self, dir: &Path) -> Result<u32, GitError> {
        let out = self.run(Some(dir), ["stash", "list"])?;
        Ok(u32::try_from(lines(&out).count()).unwrap_or(u32::MAX))
    }

    /// Fast-forwards a clean worktree to its upstream. Returns `false`
    /// when a fast-forward is not possible; never rewrites local work.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn fast_forward(&self, worktree: &Path) -> Result<bool, GitError> {
        self.check(
            Some(worktree),
            ["merge", "--ff-only", "--quiet", "@{upstream}"],
        )
    }

    /// Pushes the current branch and sets its upstream.
    ///
    /// # Errors
    /// Push rejected or network failure.
    pub fn push_set_upstream(&self, worktree: &Path, branch: &str) -> Result<(), GitError> {
        self.run(Some(worktree), ["push", "--set-upstream", "origin", branch])?;
        Ok(())
    }

    /// Saves uncommitted changes (including untracked files) to a ref that
    /// git's garbage collection keeps, then clears them from the worktree.
    /// Returns the saved commit, or `None` when there was nothing to save.
    ///
    /// # Errors
    /// Repository failure.
    pub fn stash_to_ref(&self, worktree: &Path, refname: &str) -> Result<Option<String>, GitError> {
        let before = self.stash_count(worktree)?;
        self.run(
            Some(worktree),
            ["stash", "push", "--include-untracked", "-m", refname],
        )?;
        if self.stash_count(worktree)? == before {
            return Ok(None);
        }
        let sha = self
            .run(Some(worktree), ["rev-parse", "stash@{0}"])?
            .trim()
            .to_owned();
        self.run(Some(worktree), ["update-ref", refname, &sha])?;
        self.run(Some(worktree), ["stash", "drop", "--quiet", "stash@{0}"])?;
        Ok(Some(sha))
    }

    /// Asks the remote for a branch's current SHA (`ls-remote`), without
    /// fetching. `None` when the branch no longer exists.
    ///
    /// # Errors
    /// Network or repository failure.
    pub fn ls_remote_branch(&self, repo: &Path, branch: &str) -> Result<Option<String>, GitError> {
        let out = self.run(
            Some(repo),
            ["ls-remote", "origin", &format!("refs/heads/{branch}")],
        )?;
        Ok(lines(&out)
            .next()
            .and_then(|l| l.split_whitespace().next())
            .map(str::to_owned))
    }

    /// Whether `ancestor` is reachable from `descendant`.
    ///
    /// # Errors
    /// Spawn failure.
    pub fn is_ancestor(
        &self,
        repo: &Path,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, GitError> {
        self.check(
            Some(repo),
            ["merge-base", "--is-ancestor", ancestor, descendant],
        )
    }

    /// Time of the last fetch into a bare store.
    #[must_use]
    pub fn last_fetch(repo: &Path) -> Option<SystemTime> {
        std::fs::metadata(repo.join("FETCH_HEAD"))
            .and_then(|m| m.modified())
            .ok()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Base64 back to bytes, written apart from the encoder it checks.
    fn decode(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let (mut held, mut bits) = (0_u32, 0);
        for c in text.bytes().filter(|c| *c != b'=') {
            let six = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                _ => 63,
            };
            held = (held << 6) | u32::from(six);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push(u8::try_from((held >> bits) & 0xff).unwrap());
            }
        }
        out
    }

    #[test]
    fn basic_header_encodes_token() {
        let header = basic_header("abc");
        let (name, value) = header.split_once(" Basic ").unwrap();
        assert_eq!(name, "Authorization:");
        let plain = decode(value);
        assert_eq!(plain, b"x-access-token:abc");
        for token in ["a", "ab"] {
            let header = basic_header(token);
            let value = header.rsplit(' ').next().unwrap();
            assert_eq!(value.len() % 4, 0);
            assert_eq!(decode(value), format!("x-access-token:{token}").as_bytes());
        }
    }
}
