//! Local "remote" repositories for tests: no network, no credentials.
//!
//! Enabled with the `fixtures` feature; only used from tests.

use std::path::{Path, PathBuf};

use crate::{Git, GitError};

const IDENTITY: [&str; 4] = [
    "-c",
    "user.name=Fixture",
    "-c",
    "user.email=fixture@example.invalid",
];

/// A directory of bare repositories served over `file://` with partial
/// clone support, plus scratch clones used to push changes into them.
#[derive(Debug)]
pub struct Fixture {
    root: PathBuf,
    git: Git,
}

/// `file://` URL for a local path on any platform.
#[must_use]
pub fn file_url(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

/// Commits a file in a working tree with a fixed test identity.
///
/// # Errors
/// git failure.
pub fn commit_file(
    dir: &Path,
    file: &str,
    content: &str,
    message: &str,
) -> Result<String, GitError> {
    let git = Git::new();
    std::fs::write(dir.join(file), content).map_err(GitError::Spawn)?;
    git.run(Some(dir), ["add", file])?;
    let mut args: Vec<&str> = IDENTITY.to_vec();
    args.extend(["commit", "--quiet", "-m", message]);
    git.run(Some(dir), args)?;
    Ok(git.run(Some(dir), ["rev-parse", "HEAD"])?.trim().to_owned())
}

impl Fixture {
    /// Uses `root` for remotes and scratch clones.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            git: Git::new(),
        }
    }

    fn remote_path(&self, name: &str) -> PathBuf {
        self.root.join("remotes").join(format!("{name}.git"))
    }

    fn scratch(&self, name: &str) -> PathBuf {
        self.root.join("scratch").join(name)
    }

    /// URL of a remote.
    #[must_use]
    pub fn url(&self, name: &str) -> String {
        file_url(&self.remote_path(name))
    }

    /// Creates a remote with `main` and the given extra branches, each with
    /// one commit of its own.
    ///
    /// # Errors
    /// git failure.
    pub fn create_remote(&self, name: &str, branches: &[&str]) -> Result<String, GitError> {
        let remote = self.remote_path(name);
        std::fs::create_dir_all(&remote).map_err(GitError::Spawn)?;
        self.git
            .run(Some(&remote), ["init", "--quiet", "--bare", "-b", "main"])?;
        for (k, v) in [
            ("uploadpack.allowFilter", "true"),
            ("uploadpack.allowAnySHA1InWant", "true"),
        ] {
            self.git.run(Some(&remote), ["config", k, v])?;
        }
        let work = self.scratch(name);
        std::fs::create_dir_all(&work).map_err(GitError::Spawn)?;
        self.git
            .run(Some(&work), ["init", "--quiet", "-b", "main"])?;
        commit_file(&work, "README.md", &format!("# {name}\n"), "initial")?;
        self.git.run(
            Some(&work),
            ["remote", "add", "origin", &remote.to_string_lossy()],
        )?;
        self.git
            .run(Some(&work), ["push", "--quiet", "origin", "main"])?;
        for b in branches {
            self.git
                .run(Some(&work), ["checkout", "--quiet", "-b", b, "main"])?;
            commit_file(&work, &format!("{}.txt", b.replace('/', "_")), b, b)?;
            self.git
                .run(Some(&work), ["push", "--quiet", "origin", b])?;
        }
        self.git.run(Some(&work), ["checkout", "--quiet", "main"])?;
        Ok(self.url(name))
    }

    /// Pushes a new commit to `branch` (created from `main` if missing).
    ///
    /// # Errors
    /// git failure.
    pub fn push_commit(
        &self,
        name: &str,
        branch: &str,
        file: &str,
        content: &str,
    ) -> Result<String, GitError> {
        let work = self.scratch(name);
        self.git.run(Some(&work), ["fetch", "--quiet", "origin"])?;
        if self.git.check(
            Some(&work),
            [
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("origin/{branch}"),
            ],
        )? {
            self.git.run(
                Some(&work),
                [
                    "checkout",
                    "--quiet",
                    "-B",
                    branch,
                    &format!("origin/{branch}"),
                ],
            )?;
        } else {
            self.git.run(
                Some(&work),
                ["checkout", "--quiet", "-B", branch, "origin/main"],
            )?;
        }
        let sha = commit_file(&work, file, content, &format!("update {file}"))?;
        self.git
            .run(Some(&work), ["push", "--quiet", "origin", branch])?;
        Ok(sha)
    }

    /// Merges `branch` into `main` on the remote and deletes `branch`.
    ///
    /// # Errors
    /// git failure.
    pub fn merge_and_delete(&self, name: &str, branch: &str) -> Result<(), GitError> {
        let work = self.scratch(name);
        self.git.run(Some(&work), ["fetch", "--quiet", "origin"])?;
        self.git.run(
            Some(&work),
            ["checkout", "--quiet", "-B", "main", "origin/main"],
        )?;
        let mut args: Vec<&str> = IDENTITY.to_vec();
        let target = format!("origin/{branch}");
        args.extend([
            "merge",
            "--quiet",
            "--no-ff",
            "-m",
            "merge",
            target.as_str(),
        ]);
        self.git.run(Some(&work), args)?;
        self.git
            .run(Some(&work), ["push", "--quiet", "origin", "main"])?;
        self.delete_branch(name, branch)
    }

    /// Deletes a branch on the remote.
    ///
    /// # Errors
    /// git failure.
    pub fn delete_branch(&self, name: &str, branch: &str) -> Result<(), GitError> {
        let work = self.scratch(name);
        self.git.run(
            Some(&work),
            ["push", "--quiet", "origin", "--delete", branch],
        )?;
        Ok(())
    }
}
