//! The review copy of a pull request (northstar §9.7, ADR-0058): a linked
//! worktree at the fetched head, what the person ticked as viewed, moving to
//! the author's newer commits, copying settings in, and removing it.
//!
//! What is known about it lies in `review.json` in the worktree's own git
//! directory: it goes when the worktree goes, and no file tree shows it.
//! The code in it is somebody else's: nothing of it runs here, no hook of the
//! repository included, and nothing is ever written through a link in it.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ops::short;
use crate::repo::{Repo, inside};
use crate::travel::worktrees;
use crate::{Outcome, R, fail, params};

const RECORD: &str = "review.json";
/// Settings files are small; anything bigger is not one.
const MOST_BYTES: u64 = 1 << 20;

/// What a review copy is of, and how far the person got.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Record {
    pub(crate) number: u64,
    pub(crate) remote: String,
    #[serde(default)]
    server: String,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    fork: bool,
    /// The branch it goes into.
    #[serde(default)]
    base: String,
    /// Where it left that branch: what its changes are compared with.
    from: String,
    /// The commit of the pull request the copy is at.
    head: String,
    /// The newest head the person opened a file of.
    #[serde(default)]
    looked: Option<String>,
    /// The head looked at before it moved: *since my last look*.
    #[serde(default)]
    since: Option<String>,
    /// Path to the blob that was ticked; another blob is not viewed.
    #[serde(default)]
    viewed: BTreeMap<String, String>,
    /// Settings copied in, path to blob, so that removing knows them.
    #[serde(default)]
    copied: BTreeMap<String, String>,
}

/// The git directory of a linked worktree, read from its `.git` file.
fn linked_git_dir(folder: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(folder.join(".git")).ok()?;
    let at = PathBuf::from(text.strip_prefix("gitdir:")?.trim());
    Some(if at.is_absolute() {
        at
    } else {
        folder.join(at)
    })
}

/// The record of the review copy whose top folder this is.
pub(crate) fn record_at(folder: &Path) -> Option<Record> {
    let text = std::fs::read(linked_git_dir(folder)?.join(RECORD)).ok()?;
    serde_json::from_slice(&text).ok()
}

fn save(folder: &Path, record: &Record) -> R<()> {
    let dir = linked_git_dir(folder).ok_or_else(|| fail("this is not a review copy"))?;
    let part = dir.join(format!("{RECORD}.part"));
    serde_json::to_vec(record)
        .map_err(|e| fail(e.to_string()))
        .and_then(|b| std::fs::write(&part, b).map_err(|e| fail(e.to_string())))?;
    std::fs::rename(&part, dir.join(RECORD)).map_err(|e| fail(e.to_string()))
}

fn record(repo: &Repo) -> R<Record> {
    record_at(&repo.root).ok_or_else(|| fail("this is not a review copy"))
}

fn is_sha(s: &str) -> bool {
    s.len() >= 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn refs(r: &Record) -> (String, String) {
    let at = format!("refs/pulls/{}/{}", r.remote, r.number);
    (format!("{at}/head"), format!("{at}/base"))
}

/// Git that runs no hook: a hooks folder named in the repository's settings
/// could be one the pull request brings.
fn quiet_hooks<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut all = vec!["-c", "core.hooksPath=/dev/null"];
    all.extend_from_slice(args);
    all
}

fn other_worktrees(repo: &Repo) -> R<Vec<Value>> {
    Ok(worktrees(repo)?["worktrees"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}

/// The repository's own folder, which its worktrees belong to.
fn home_of(repo: &Repo) -> R<PathBuf> {
    let own = repo.common_dir()?;
    Ok(match own.parent() {
        Some(p) if own.ends_with(".git") => p.to_path_buf(),
        _ => repo.root.clone(),
    })
}

#[derive(Deserialize)]
struct OpenP {
    number: u64,
    remote: String,
    head: String,
    from: String,
    #[serde(default)]
    base: String,
    #[serde(default)]
    server: String,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    fork: bool,
}

/// Opens the review copy of a pull request whose commits are fetched
/// (`git.fetch.pull`). One that is there already is answered as it is.
pub(crate) fn open(repo: &Repo, p: Value) -> R<Outcome> {
    let q: OpenP = params(p)?;
    if !is_sha(&q.head) || !is_sha(&q.from) {
        return Err(fail("fetch the pull request first"));
    }
    if q.remote.is_empty()
        || q.remote.starts_with('-')
        || !q
            .remote
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(fail(format!("invalid remote `{}`", q.remote)));
    }
    for w in other_worktrees(repo)? {
        let path = w["path"].as_str().unwrap_or_default();
        if record_at(Path::new(path)).is_some_and(|r| r.number == q.number && r.remote == q.remote)
        {
            return Ok(Outcome::reply(json!({ "path": path, "created": false })));
        }
    }
    if repo.sha(&q.head)?.is_none() {
        return Err(fail("fetch the pull request first"));
    }
    let home = home_of(repo)?;
    let name = home
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| fail("the repository's folder has no usable name"))?;
    let leaf = if q.remote == "origin" {
        format!("pr-{}", q.number)
    } else {
        format!("pr-{}-{}", q.remote, q.number)
    };
    let dir = home.with_file_name(format!("{name}.worktrees")).join(leaf);
    // A folder deleted by hand is still on git's list.
    repo.run(["worktree", "prune"])?;
    if dir.exists() {
        return Err(fail(format!(
            "{} exists already and is not this review",
            dir.display()
        )));
    }
    let at = dir.to_string_lossy().into_owned();
    repo.run(quiet_hooks(&[
        "worktree", "add", "--quiet", "--detach", &at, &q.head,
    ]))?;
    save(
        &dir,
        &Record {
            number: q.number,
            remote: q.remote,
            server: q.server,
            repo: q.repo,
            title: q.title,
            fork: q.fork,
            base: q.base,
            from: q.from,
            head: q.head,
            ..Record::default()
        },
    )?;
    Ok(Outcome::with(
        json!({ "path": at, "created": true }),
        "git.worktree.created",
        json!({ "summary": format!("Opened pull request #{} to review it", q.number) }),
    ))
}

/// A file the pull request changes.
struct Change {
    path: String,
    old: Option<String>,
    status: &'static str,
    blob: String,
}

/// `git diff --raw -z`: what changed between two commits, with the new blobs.
fn changes(repo: &Repo, from: &str, to: &str) -> R<Vec<Change>> {
    let out = repo.run([
        "diff",
        "--raw",
        "-z",
        "--no-abbrev",
        "--find-renames",
        from,
        to,
        "--",
    ])?;
    let mut parts = out.split('\0');
    let mut list = Vec::new();
    while let Some(meta) = parts.next() {
        let fields: Vec<&str> = meta.split(' ').collect();
        let [_, _, _, blob, kind] = fields[..] else {
            continue;
        };
        let Some(first) = parts.next() else { break };
        let (status, old) = match kind.chars().next() {
            Some('A') => ("added", None),
            Some('D') => ("deleted", None),
            Some('R') => ("renamed", Some(first)),
            Some('C') => ("copied", Some(first)),
            _ => ("modified", None),
        };
        let path = match old {
            Some(_) => parts.next().unwrap_or(first),
            None => first,
        };
        list.push(Change {
            path: path.to_owned(),
            old: old.map(str::to_owned),
            status,
            blob: blob.to_owned(),
        });
    }
    Ok(list)
}

/// Files that change what running the code does: pointed out before it runs.
fn risky(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let folder = |f: &str| lower.starts_with(f) || lower.contains(&format!("/{f}"));
    matches!(
        name,
        "pom.xml"
            | "gradle.properties"
            | "libs.versions.toml"
            | "gradlew"
            | "gradlew.bat"
            | "mvnw"
            | "mvnw.cmd"
            | "package.json"
            | "build.rs"
            | "makefile"
            | "jenkinsfile"
            | ".gitlab-ci.yml"
            | ".gitattributes"
            | ".gitmodules"
    ) || name.ends_with(".gradle")
        || name.ends_with(".gradle.kts")
        || name.ends_with(".sh")
        || name.ends_with(".bat")
        || name.starts_with("dockerfile")
        || name.starts_with("docker-compose")
        || name.starts_with("compose.")
        || [
            "gradle/wrapper/",
            ".mvn/",
            "buildsrc/",
            ".github/workflows/",
            ".github/actions/",
            ".githooks/",
            ".husky/",
            ".vscode/",
            ".idea/runconfigurations/",
            ".run/",
        ]
        .iter()
        .any(|f| folder(f))
}

/// Untracked files, ignored ones too; what builds leave is never walked into.
fn untracked(repo: &Repo) -> R<Vec<String>> {
    let mut args = vec!["ls-files", "--others", "-z"];
    for skip in [
        "node_modules/",
        "target/",
        "build/",
        "out/",
        "dist/",
        ".gradle/",
    ] {
        args.extend(["-x", skip]);
    }
    Ok(repo
        .run(args)?
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

/// What the person made or changed here and would lose with the folder: what
/// is not committed, and settings of their own that git ignores. Settings only
/// copied in do not count.
fn local_changes(repo: &Repo, r: &Record) -> R<Vec<String>> {
    let out = repo.run(["status", "--porcelain", "-z", "--untracked-files=all"])?;
    let mut parts = out.split('\0');
    let mut list = Vec::new();
    while let Some(entry) = parts.next() {
        let (Some(state), Some(path)) = (entry.get(..2), entry.get(3..)) else {
            continue;
        };
        if state.starts_with('R') || state.starts_with('C') {
            parts.next();
        }
        if !(state == "??" && unchanged_copy(repo, r, path)?) {
            list.push(path.to_owned());
        }
    }
    for path in untracked(repo)? {
        if is_setting(&path) && !list.contains(&path) && !unchanged_copy(repo, r, &path)? {
            list.push(path);
        }
    }
    Ok(list)
}

fn blob_of(repo: &Repo, file: &Path) -> R<String> {
    Ok(repo
        .run([
            OsStr::new("hash-object"),
            OsStr::new("--no-filters"),
            OsStr::new("--"),
            file.as_os_str(),
        ])?
        .trim()
        .to_owned())
}

fn unchanged_copy(repo: &Repo, r: &Record, path: &str) -> R<bool> {
    let Some(was) = r.copied.get(path) else {
        return Ok(false);
    };
    let file = inside(&repo.root, path)?;
    if !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) {
        return Ok(false);
    }
    Ok(&blob_of(repo, &file)? == was)
}

/// What the screen of a review copy shows; `{"review": null}` elsewhere.
pub(crate) fn get(repo: &Repo) -> R<Value> {
    let Some(r) = record_at(&repo.root) else {
        return Ok(json!({ "review": null }));
    };
    let since: Option<BTreeSet<String>> = match &r.since {
        Some(s) if repo.sha(s)?.is_some() => Some(
            changes(repo, s, &r.head)?
                .into_iter()
                .map(|c| c.path)
                .collect(),
        ),
        _ => None,
    };
    let files: Vec<Value> = changes(repo, &r.from, &r.head)?
        .iter()
        .map(|c| {
            json!({
                "path": c.path, "old_path": c.old, "status": c.status,
                "viewed": r.viewed.get(&c.path) == Some(&c.blob),
                "since": since.as_ref().is_some_and(|s| s.contains(&c.path)),
                "risky": risky(&c.path) || c.old.as_deref().is_some_and(risky),
            })
        })
        .collect();
    let newer = repo.sha(&refs(&r).0)?.filter(|s| *s != r.head);
    let new_commits = match &newer {
        Some(n) => repo
            .run(["rev-list", "--count", &format!("{}..{n}", r.head)])?
            .trim()
            .parse::<u64>()
            .unwrap_or(0),
        None => 0,
    };
    // New commits that change what runs are looked at before they are trusted.
    let newer_risky = match &newer {
        Some(n) => changes(repo, &r.head, n)?
            .iter()
            .any(|c| risky(&c.path) || c.old.as_deref().is_some_and(risky)),
        None => false,
    };
    Ok(json!({ "review": {
        "number": r.number, "remote": r.remote, "server": r.server, "repo": r.repo,
        "title": r.title, "fork": r.fork, "base": r.base, "from": r.from, "head": r.head,
        "since": since.is_some().then_some(&r.since), "newer": newer, "new_commits": new_commits,
        "newer_risky": newer_risky, "home": home_of(repo)?,
        "changed": local_changes(repo, &r)?.len(), "files": files,
    }}))
}

#[derive(Deserialize)]
struct ViewedP {
    paths: Vec<String>,
    viewed: bool,
}

pub(crate) fn viewed(repo: &Repo, p: Value) -> R<Outcome> {
    let q: ViewedP = params(p)?;
    let mut r = record(repo)?;
    let now: BTreeMap<String, String> = changes(repo, &r.from, &r.head)?
        .into_iter()
        .map(|c| (c.path, c.blob))
        .collect();
    for path in q.paths {
        match now.get(&path).filter(|_| q.viewed) {
            Some(blob) => r.viewed.insert(path, blob.clone()),
            None => r.viewed.remove(&path),
        };
    }
    r.looked = Some(r.head.clone());
    save(&repo.root, &r)?;
    Ok(Outcome::reply(json!({ "ok": true })))
}

/// The person opened a file: this head is one they have seen.
pub(crate) fn looked(repo: &Repo) -> R<Outcome> {
    let mut r = record(repo)?;
    if r.looked.as_ref() != Some(&r.head) {
        r.looked = Some(r.head.clone());
        save(&repo.root, &r)?;
    }
    Ok(Outcome::reply(json!({ "ok": true })))
}

/// Moves the copy to the newest fetched commit of the pull request. Never
/// forced: uncommitted text that git cannot carry over, or commits made
/// here, leave everything as it is.
pub(crate) fn update(repo: &Repo) -> R<Outcome> {
    let mut r = record(repo)?;
    repo.ensure_idle()?;
    let (head_ref, base_ref) = refs(&r);
    let new = repo
        .sha(&head_ref)?
        .ok_or_else(|| fail("fetch the pull request first"))?;
    if new == r.head {
        return Ok(Outcome::reply(json!({ "moved": false })));
    }
    if repo.branch()?.is_some() || repo.head()?.as_deref() != Some(&r.head) {
        return Err(fail(
            "you moved this review copy or committed in it; keep that on a branch and check out the reviewed commit again",
        ));
    }
    let out = repo.exec(
        quiet_hooks(&["checkout", "--quiet", "--detach", &new]),
        &[],
        None,
    )?;
    if !out.ok() {
        return Err(fail(
            "your changes in this review copy are in the way of the new commits; commit them to a branch, stash or discard them first",
        ));
    }
    if r.looked.as_ref() == Some(&r.head) {
        r.since = Some(r.head.clone());
    }
    r.from = repo
        .try_run(["merge-base", &base_ref, &new])?
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or(r.from);
    let before = std::mem::replace(&mut r.head, new.clone());
    save(&repo.root, &r)?;
    Ok(Outcome::with(
        json!({ "moved": true, "head": new }),
        "git.detached",
        json!({ "before": before, "after": new,
                "summary": format!("Review of #{} moved to {}", r.number, short(&new)) }),
    ))
}

/// Files a person keeps beside the code and not in it.
fn is_setting(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let folder = |f: &str| lower.starts_with(f) || lower.contains(&format!("/{f}"));
    matches!(
        name,
        ".env"
            | "local.properties"
            | "gradle.properties"
            | ".sdkmanrc"
            | ".java-version"
            | ".tool-versions"
            | ".nvmrc"
            | "docker-compose.override.yml"
            | "compose.override.yaml"
    ) || name.starts_with(".env.")
        || name.ends_with(".env")
        || name.contains(".local.")
        || ((name.starts_with("application-") || name.starts_with("bootstrap-"))
            && [".yml", ".yaml", ".properties"]
                .iter()
                .any(|e| name.ends_with(e)))
        || folder(".vscode/")
        || folder(".idea/runconfigurations/")
        || folder(".run/")
}

/// Whether a settings file holds something that must not travel unnoticed.
fn holds_secrets(path: &str, text: &[u8]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return true;
    }
    let text = String::from_utf8_lossy(text).to_ascii_lowercase();
    [
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "api_key",
        "api-key",
        "private key",
        "credential",
    ]
    .iter()
    .any(|w| text.contains(w) || name.contains(w))
}

/// No part of `path` under `root` is a link, so nothing leads elsewhere.
fn unlinked(root: &Path, path: &str) -> bool {
    let mut at = root.to_path_buf();
    path.split('/').all(|part| {
        at.push(part);
        !std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink())
    })
}

/// The settings files of a worktree that git does not track.
fn settings_of(repo: &Repo, from: &str) -> R<Vec<(String, PathBuf)>> {
    let w = other_worktrees(repo)?
        .into_iter()
        .find(|w| w["path"] == from && w["missing"] != true && w["review"].is_null())
        .ok_or_else(|| fail("not a worktree of this repository to copy from"))?;
    let root = PathBuf::from(w["path"].as_str().unwrap_or_default());
    let source = Repo::open(from, repo.git())?;
    Ok(untracked(&source)?
        .into_iter()
        .filter(|p| is_setting(p) && unlinked(&root, p))
        .filter_map(|p| Some((p.clone(), inside(&root, &p).ok()?)))
        .filter(|(_, f)| {
            std::fs::symlink_metadata(f).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES)
        })
        .collect())
}

#[derive(Deserialize)]
struct SettingsP {
    #[serde(default)]
    from: Option<String>,
}

/// What could be copied, from which worktree; the files are named, not read
/// out.
pub(crate) fn settings(repo: &Repo, p: Value) -> R<Value> {
    let q: SettingsP = params(p)?;
    let r = record(repo)?;
    let here = repo.root.to_string_lossy();
    let sources: Vec<Value> = other_worktrees(repo)?
        .into_iter()
        .filter(|w| w["missing"] != true && w["review"].is_null() && w["path"] != here.as_ref())
        .collect();
    let from = q
        .from
        .or_else(|| sources.first()?["path"].as_str().map(str::to_owned));
    let mut files = Vec::new();
    if let Some(from) = &from {
        for (path, file) in settings_of(repo, from)? {
            let text = std::fs::read(&file).map_err(|e| fail(e.to_string()))?;
            let target = inside(&repo.root, &path)?;
            let state = if !unlinked(&repo.root, &path) {
                "link"
            } else {
                match std::fs::read(&target) {
                    Ok(t) if t == text => "same",
                    Ok(_) => "differs",
                    Err(_) if target.exists() => "differs",
                    Err(_) => "new",
                }
            };
            files.push(
                json!({ "path": path, "secret": holds_secrets(&path, &text), "state": state }),
            );
        }
    }
    Ok(json!({
        "fork": r.fork, "from": from, "files": files,
        "sources": sources.iter()
            .map(|w| json!({ "path": w["path"], "branch": w["branch"] }))
            .collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct CopyP {
    from: String,
    files: Vec<String>,
}

/// Copies the chosen files. What is there already is never written over.
pub(crate) fn copy(repo: &Repo, p: Value) -> R<Outcome> {
    let q: CopyP = params(p)?;
    let mut r = record(repo)?;
    let there: BTreeMap<String, PathBuf> = settings_of(repo, &q.from)?.into_iter().collect();
    let (mut copied, mut left) = (Vec::new(), Vec::new());
    for path in q.files {
        let Some(source) = there.get(&path) else {
            left.push(json!({ "path": path, "why": "it is not a settings file there" }));
            continue;
        };
        let target = inside(&repo.root, &path)?;
        if !unlinked(&repo.root, &path) {
            left.push(json!({ "path": path, "why": "a link in the pull request is in the way" }));
            continue;
        }
        if target.exists() {
            left.push(json!({ "path": path, "why": "it is there already" }));
            continue;
        }
        let done = target
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::copy(source, &target).map(|_| ()));
        match done {
            Ok(()) => {
                r.copied.insert(path.clone(), blob_of(repo, &target)?);
                copied.push(path);
            }
            Err(e) => left.push(json!({ "path": path, "why": e.to_string() })),
        }
    }
    save(&repo.root, &r)?;
    Ok(Outcome::reply(json!({ "copied": copied, "left": left })))
}

/// Removes the review copy, only when nothing of the person's own is in it.
/// The fetched commits stay, so it can be opened again.
pub(crate) fn remove(repo: &Repo) -> R<Outcome> {
    let r = record(repo)?;
    let changed = local_changes(repo, &r)?;
    if !changed.is_empty() {
        return Err(fail(format!(
            "it holds changes of yours ({}); commit them to a branch or discard them first",
            changed.join(", ")
        )));
    }
    if repo.branch()?.is_none()
        && let Some(sha) = repo.head()?
    {
        let lone = repo.run([
            "rev-list",
            "--count",
            &sha,
            "--not",
            &r.head,
            "--branches",
            "--remotes",
            "--tags",
        ])?;
        if lone.trim() != "0" {
            return Err(fail(
                "it holds commits that are on no branch; make a branch of them first",
            ));
        }
    }
    let home = other_worktrees(repo)?
        .first()
        .and_then(|w| w["path"].as_str().map(PathBuf::from))
        .filter(|h| *h != repo.root)
        .ok_or_else(|| fail("the repository's own folder is not there"))?;
    for path in r.copied.keys() {
        if unchanged_copy(repo, &r, path)? {
            std::fs::remove_file(inside(&repo.root, path)?).map_err(|e| fail(e.to_string()))?;
        }
    }
    let gone = repo.root.to_string_lossy().into_owned();
    let main = Repo::open(&home.to_string_lossy(), repo.git())?;
    let out = main.exec(["worktree", "remove", &gone], &[], None)?;
    if !out.ok() {
        return Err(fail(out.stderr.trim().to_owned()));
    }
    Ok(Outcome::with(
        json!({ "removed": gone, "home": home }),
        "git.worktree.removed",
        json!({ "summary": format!("Removed the review copy of #{}", r.number) }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_runs_is_told_apart() {
        for p in [
            "pom.xml",
            "app/build.gradle.kts",
            "gradle/wrapper/gradle-wrapper.properties",
            ".github/workflows/ci.yml",
            "scripts/start.sh",
            "svc/.mvn/maven.config",
            "Dockerfile",
        ] {
            assert!(risky(p), "{p}");
        }
        assert!(!risky("src/main/java/Build.java"));
        assert!(!risky("docs/workflows.md"));
    }

    #[test]
    fn settings_and_secrets() {
        for p in [
            ".env",
            "svc/.env.local",
            "src/main/resources/application-local.yml",
            ".idea/runConfigurations/App.xml",
            ".vscode/launch.json",
        ] {
            assert!(is_setting(p), "{p}");
        }
        assert!(!is_setting("src/main/resources/application.yml"));
        assert!(!is_setting("README.md"));
        assert!(holds_secrets(".env", b""));
        assert!(holds_secrets(
            "application-local.yml",
            b"db:\n  Password: x\n"
        ));
        assert!(!holds_secrets(".java-version", b"21\n"));
    }
}
