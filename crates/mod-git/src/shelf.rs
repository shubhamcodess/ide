//! The shelf: changes of chosen files put aside under a name, and what lies in
//! the stashes. A shelf is a commit made like a stash's, kept under a ref of its
//! own (`refs/shelf`): git never throws it away, nothing pushes it, and git's own
//! three-way merge brings it back (ADR-0114).

use crate::diff::unquote;
use crate::repo::Repo;
use crate::{Outcome, R, fail, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const OPEN: &str = "refs/shelf/open/";
const DONE: &str = "refs/shelf/done/";
/// Seconds a shelf stays after it was brought back or removed.
const KEPT: u64 = 30 * 24 * 3600;
const NOTHING: &str = "0000000000000000000000000000000000000000";

fn millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Runs git for exactly these paths, whatever signs their names hold.
fn on_paths(repo: &Repo, args: &[&str], index: Option<&Path>, paths: &[String]) -> R<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut all = args.to_vec();
    all.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
    let mut env = vec![("GIT_LITERAL_PATHSPECS", OsStr::new("1"))];
    if let Some(i) = index {
        env.push(("GIT_INDEX_FILE", i.as_os_str()));
    }
    let out = repo.exec(&all, &env, Some(paths.join("\0").as_bytes()))?;
    if out.ok() {
        Ok(())
    } else {
        Err(fail(out.stderr.trim()))
    }
}

/// A tree made in an index of its own, so that the person's stays as it is.
fn tree_of(repo: &Repo, from: &str, fill: impl FnOnce(&Path) -> R<()>) -> R<String> {
    let at = repo
        .git_dir()?
        .join(format!("shelf-index-{}-{}", std::process::id(), millis()));
    let env = [("GIT_INDEX_FILE", at.as_os_str())];
    let made = (|| {
        let out = repo.exec(["read-tree", from], &env, None)?;
        if !out.ok() {
            return Err(fail(out.stderr));
        }
        fill(&at)?;
        let out = repo.exec(["write-tree"], &env, None)?;
        if out.ok() {
            Ok(out.stdout.trim().to_owned())
        } else {
            Err(fail(out.stderr))
        }
    })();
    let _ = std::fs::remove_file(&at);
    made
}

/// A commit in the form of a stash, which `git stash apply` takes.
fn commit(repo: &Repo, tree: &str, base: &str, message: &str) -> R<String> {
    let who = OsStr::new("shelf");
    let env = [
        ("GIT_AUTHOR_NAME", who),
        ("GIT_AUTHOR_EMAIL", who),
        ("GIT_COMMITTER_NAME", who),
        ("GIT_COMMITTER_EMAIL", who),
    ];
    let make = |args: &[&str]| -> R<String> {
        let out = repo.exec(args, &env, None)?;
        if out.ok() {
            Ok(out.stdout.trim().to_owned())
        } else {
            Err(fail(out.stderr))
        }
    };
    let whole = format!("{base}^{{tree}}");
    let index = make(&["commit-tree", &whole, "-p", base, "-m", "index"])?;
    make(&["commit-tree", tree, "-p", base, "-p", &index, "-m", message])
}

struct Piece {
    path: String,
    status: char,
    mode: String,
    blob: String,
}

/// What a shelf or a stash holds.
fn pieces(repo: &Repo, sha: &str) -> R<Vec<Piece>> {
    let out = repo.run([
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-abbrev",
        "--no-renames",
        &format!("{sha}^1"),
        sha,
    ])?;
    let mut list = Vec::new();
    let mut parts = out.split('\0');
    while let (Some(head), Some(path)) = (parts.next(), parts.next()) {
        let f: Vec<&str> = head.split(' ').collect();
        if let [_, mode, _, blob, status] = f[..] {
            list.push(Piece {
                path: path.to_owned(),
                status: status.chars().next().unwrap_or('M'),
                mode: mode.to_owned(),
                blob: blob.to_owned(),
            });
        }
    }
    let new = format!("{sha}^3");
    if repo.sha(&new)?.is_some() {
        let out = repo.run(["ls-tree", "-r", "-z", &new])?;
        for line in out.split('\0') {
            let Some((head, path)) = line.split_once('\t') else {
                continue;
            };
            let f: Vec<&str> = head.split(' ').collect();
            if let [mode, _, blob] = f[..] {
                list.push(Piece {
                    path: path.to_owned(),
                    status: 'A',
                    mode: mode.to_owned(),
                    blob: blob.to_owned(),
                });
            }
        }
    }
    Ok(list)
}

/// A shelf of only some files of another, or of all but them.
fn part(repo: &Repo, sha: &str, paths: &[String], message: &str, rest: bool) -> R<Option<String>> {
    let want: HashSet<&str> = paths.iter().map(String::as_str).collect();
    let all = pieces(repo, sha)?;
    if let Some(p) = paths.iter().find(|p| !all.iter().any(|x| x.path == **p)) {
        return Err(fail(format!("{p} is not in it")));
    }
    let list: String = all
        .iter()
        .filter(|x| want.contains(x.path.as_str()) != rest)
        .map(|x| {
            if x.status == 'D' {
                format!("0 {NOTHING}\t{}\0", x.path)
            } else {
                format!("{} {}\t{}\0", x.mode, x.blob, x.path)
            }
        })
        .collect();
    if list.is_empty() {
        return Ok(None);
    }
    let base = repo
        .sha(&format!("{sha}^1"))?
        .ok_or_else(|| fail("the commit it was made on is gone"))?;
    let tree = tree_of(repo, &base, |at| {
        let out = repo.exec(
            ["update-index", "-z", "--index-info"],
            &[("GIT_INDEX_FILE", at.as_os_str())],
            Some(list.as_bytes()),
        )?;
        if out.ok() {
            Ok(())
        } else {
            Err(fail(out.stderr))
        }
    })?;
    commit(repo, &tree, &base, message).map(Some)
}

/// The chosen files as they are now, in a commit; nothing on disk changes.
fn snapshot(repo: &Repo, paths: &[String], message: &str) -> R<Option<String>> {
    let base = repo
        .head()?
        .ok_or_else(|| fail("make the first commit before putting changes aside"))?;
    if !repo.conflicted()?.is_empty() {
        return Err(fail("solve the files in conflict first"));
    }
    let mut want: Vec<String> = Vec::new();
    for p in paths {
        repo.file(p)?;
        want.push(p.clone());
    }
    // A renamed file goes with its old name.
    let out = repo.run(["diff", "--cached", "-M", "--name-status", "-z", "HEAD"])?;
    let mut parts = out.split('\0');
    while let Some(status) = parts.next() {
        let Some(path) = parts.next() else { break };
        if status.starts_with(['R', 'C']) {
            let to = parts.next().unwrap_or_default();
            if status.starts_with('R') && paths.iter().any(|p| p == to) {
                want.push(path.to_owned());
            }
        }
    }
    // Git refuses all when one path is neither there nor in the last commit.
    if want.iter().any(|p| !there(repo, p)) {
        let known = repo.run(["ls-tree", "-r", "-z", "--name-only", "HEAD"])?;
        let known: HashSet<&str> = known.split('\0').collect();
        want.retain(|p| there(repo, p) || known.contains(p.as_str()));
    }
    if want.is_empty() {
        return Ok(None);
    }
    let tree = tree_of(repo, "HEAD", |at| {
        on_paths(repo, &["add", "-A"], Some(at), &want)
    })?;
    if tree == repo.run(["rev-parse", "HEAD^{tree}"])?.trim() {
        return Ok(None);
    }
    commit(repo, &tree, &base, message).map(Some)
}

fn there(repo: &Repo, path: &str) -> bool {
    repo.file(path)
        .is_ok_and(|f| std::fs::symlink_metadata(f).is_ok())
}

/// Takes from the worktree what a commit made by [`snapshot`] holds.
fn clear(repo: &Repo, list: &[Piece]) -> R<()> {
    let names = |new: bool| -> Vec<String> {
        list.iter()
            .filter(|p| (p.status == 'A') == new)
            .map(|p| p.path.clone())
            .collect()
    };
    let new = names(true);
    on_paths(
        repo,
        &["rm", "--cached", "--force", "--quiet", "--ignore-unmatch"],
        None,
        &new,
    )?;
    for p in &new {
        let file = repo.file(p)?;
        if let Err(e) = std::fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(fail(format!("{p} could not be taken away: {e}")));
        }
        // Folders that are empty now go too, as with git.
        let mut dir = file.parent();
        while let Some(d) = dir.filter(|d| *d != repo.root && d.starts_with(&repo.root)) {
            if std::fs::remove_dir(d).is_err() {
                break;
            }
            dir = d.parent();
        }
    }
    on_paths(
        repo,
        &["restore", "--source=HEAD", "--staged", "--worktree"],
        None,
        &names(false),
    )
}

/// Puts the chosen files into a commit, hands it to `keep`, and only then takes
/// them from the worktree. `None` when nothing in them is changed.
pub(crate) fn put_aside(
    repo: &Repo,
    paths: &[String],
    message: &str,
    keep: impl FnOnce(&str) -> R<()>,
) -> R<Option<(String, usize)>> {
    let Some(sha) = snapshot(repo, paths, message)? else {
        return Ok(None);
    };
    let list = pieces(repo, &sha)?;
    if let Some(p) = list.iter().find(|p| p.mode == "160000") {
        return Err(fail(format!(
            "{} is a repository of its own; put its changes aside there",
            p.path
        )));
    }
    keep(&sha)?;
    clear(repo, &list).map_err(|e| {
        fail(format!(
            "the changes are kept, but not all were taken from the files: {e}"
        ))
    })?;
    Ok(Some((sha, list.len())))
}

/// New files in it that were not ticked for a commit, and are not there now.
pub(crate) fn loose(repo: &Repo, sha: &str) -> R<Vec<String>> {
    let out = repo.run([
        "diff-tree",
        "-r",
        "-z",
        "--name-only",
        "--no-renames",
        "--diff-filter=A",
        &format!("{sha}^2"),
        sha,
    ])?;
    Ok(out
        .split('\0')
        .filter(|p| !p.is_empty() && !there(repo, p))
        .map(str::to_owned)
        .collect())
}

/// Git ticks new files when it brings them back; these were not.
pub(crate) fn untick(repo: &Repo, new: &[String]) -> R<()> {
    on_paths(repo, &["reset", "--quiet"], None, new)
}

/// Merges a shelf or a stash into the files; what clashes is marked in them.
fn merge(repo: &Repo, sha: &str) -> R<Vec<String>> {
    let new = loose(repo, sha)?;
    let out = repo.exec(["stash", "apply", "--quiet", sha], &[], None)?;
    let conflicts = repo.conflicted()?;
    if !out.ok() && conflicts.is_empty() {
        let said = out.stderr.trim();
        return Err(fail(if said.contains("would be overwritten") {
            format!("files in it were changed since; commit those or put them aside first.\n{said}")
        } else {
            said.to_owned()
        }));
    }
    if conflicts.is_empty() {
        untick(repo, &new)?;
    }
    Ok(conflicts)
}

/// Some files of a stash, or of any commit in its form.
pub(crate) fn bring_some(repo: &Repo, sha: &str, paths: &[String]) -> R<Vec<String>> {
    let one = part(repo, sha, paths, "part", false)?.ok_or_else(|| fail("nothing was chosen"))?;
    merge(repo, &one)
}

struct Kept {
    /// Name under `refs/shelf/open` or `done`; the latter ends in when it went.
    id: String,
    sha: String,
    done: bool,
}

fn kept(repo: &Repo) -> R<Vec<Kept>> {
    let out = repo.run([
        "for-each-ref",
        "--format=%(refname) %(objectname)",
        "refs/shelf",
    ])?;
    let mut list: Vec<Kept> = out
        .lines()
        .filter_map(|l| {
            let (name, sha) = l.split_once(' ')?;
            let (id, done) = match name.strip_prefix(OPEN) {
                Some(id) => (id, false),
                None => (name.strip_prefix(DONE)?, true),
            };
            Some(Kept {
                id: id.to_owned(),
                sha: sha.to_owned(),
                done,
            })
        })
        .collect();
    list.reverse();
    Ok(list)
}

fn find(repo: &Repo, id: &str, done: bool) -> R<Kept> {
    kept(repo)?
        .into_iter()
        .find(|k| k.id == id && k.done == done)
        .ok_or_else(|| fail("that shelf is not there any more"))
}

/// Keeps a commit as a shelf; gives its id.
fn store(repo: &Repo, sha: &str) -> R<String> {
    let mut id = millis();
    while repo.sha(&format!("{OPEN}{id}"))?.is_some() {
        id += 1;
    }
    repo.run(["update-ref", &format!("{OPEN}{id}"), sha, ""])?;
    Ok(id.to_string())
}

/// From the open ones to those that went; gives its id there.
fn retire(repo: &Repo, k: &Kept) -> R<String> {
    let first = k.id.split('.').next().unwrap_or(&k.id);
    let id = format!("{first}.{}", millis());
    repo.run(["update-ref", &format!("{DONE}{id}"), &k.sha])?;
    repo.run(["update-ref", "-d", &format!("{OPEN}{}", k.id), &k.sha])?;
    Ok(id)
}

/// A shelf that went is an open one again.
pub(crate) fn revive(repo: &Repo, id: &str) -> R<String> {
    let k = find(repo, id, true)?;
    let now = store(repo, &k.sha)?;
    repo.run(["update-ref", "-d", &format!("{DONE}{id}"), &k.sha])?;
    Ok(now)
}

/// Undo of putting aside: the changes come back and the shelf goes.
pub(crate) fn take_back(repo: &Repo, id: &str) -> R<String> {
    let k = find(repo, id, false)?;
    if !merge(repo, &k.sha)?.is_empty() {
        return Err(fail("some files clash and are marked; the shelf is kept"));
    }
    retire(repo, &k)?;
    Ok(k.sha)
}

/// The ones that went long ago are let go.
fn tidy(repo: &Repo) -> R<()> {
    let now = millis();
    for k in kept(repo)?.iter().filter(|k| k.done) {
        let at = k.id.rsplit('.').next().and_then(|s| s.parse::<u64>().ok());
        if at.is_some_and(|at| now.saturating_sub(at) > KEPT * 1000) {
            repo.run(["update-ref", "-d", &format!("{DONE}{}", k.id), &k.sha])?;
        }
    }
    Ok(())
}

struct Box_ {
    sha: String,
    date: String,
    parents: usize,
    subject: String,
    body: String,
    files: Vec<Value>,
}

/// What each commit says and holds, in one run of git.
fn read(repo: &Repo, shas: &[String], untracked: bool) -> R<Vec<Box_>> {
    if shas.is_empty() {
        return Ok(Vec::new());
    }
    let out = repo.exec(
        [
            "-c",
            "log.showRoot=true",
            "log",
            "--no-walk=unsorted",
            "--stdin",
            "-m",
            "--first-parent",
            "--no-renames",
            "--no-show-signature",
            "--name-status",
            "--format=%x01%H%x00%cI%x00%P%x00%s%x00%b%x02",
        ],
        &[],
        Some(shas.join("\n").as_bytes()),
    )?;
    if !out.ok() {
        return Err(fail(out.stderr));
    }
    Ok(out
        .stdout
        .split('\u{1}')
        .filter_map(|one| {
            let (head, files) = one.split_once('\u{2}')?;
            let f: Vec<&str> = head.split('\0').collect();
            let [sha, date, parents, subject, body] = f[..] else {
                return None;
            };
            Some(Box_ {
                sha: sha.to_owned(),
                date: date.to_owned(),
                parents: parents.split(' ').filter(|p| !p.is_empty()).count(),
                subject: subject.to_owned(),
                body: body.trim().to_owned(),
                files: files
                    .lines()
                    .filter_map(|l| l.split_once('\t'))
                    .map(
                        |(s, p)| json!({ "path": unquote(p), "status": s, "untracked": untracked }),
                    )
                    .collect(),
            })
        })
        .collect())
}

/// Everything that was put aside: the shelves, those that went, and the stashes.
pub(crate) fn list(repo: &Repo) -> R<Value> {
    let shelves = kept(repo)?;
    let stashes: Vec<(String, String)> = repo
        .try_run(["stash", "list", "--format=%H%x00%gs"])?
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\0'))
        .map(|(sha, says)| (sha.to_owned(), says.to_owned()))
        .collect();
    let mut shas: Vec<String> = shelves.iter().map(|k| k.sha.clone()).collect();
    shas.extend(stashes.iter().map(|s| s.0.clone()));
    let mut boxes = read(repo, &shas, false)?;
    let new: Vec<String> = boxes
        .iter()
        .filter(|b| b.parents > 2)
        .map(|b| format!("{}^3", b.sha))
        .collect();
    // In the order asked for: each belongs to the next box with three parents.
    let mut more = read(repo, &new, true)?.into_iter();
    for b in boxes.iter_mut().filter(|b| b.parents > 2) {
        if let Some(m) = more.next() {
            b.files.extend(m.files);
        }
    }
    let of = |sha: &str| boxes.iter().find(|b| b.sha == sha);
    let shelves: Vec<Value> = shelves
        .iter()
        .filter_map(|k| {
            let b = of(&k.sha)?;
            Some(json!({
                "id": k.id, "sha": k.sha, "done": k.done, "name": b.subject, "date": b.date,
                "branch": b.body.strip_prefix("branch: "), "files": b.files,
            }))
        })
        .collect();
    let stashes: Vec<Value> = stashes
        .iter()
        .enumerate()
        .filter_map(|(i, (sha, says))| {
            let b = of(sha)?;
            let (branch, name) = told(says);
            Some(json!({
                "index": i, "sha": sha, "name": name, "branch": branch, "date": b.date,
                "files": b.files,
            }))
        })
        .collect();
    Ok(json!({ "shelves": shelves, "stashes": stashes }))
}

/// `On main: words` and `WIP on main: 1a2b3c4 subject`, taken apart.
fn told(says: &str) -> (Option<&str>, String) {
    let (rest, own) = match (says.strip_prefix("On "), says.strip_prefix("WIP on ")) {
        (Some(r), _) => (r, true),
        (_, Some(r)) => (r, false),
        _ => return (None, says.to_owned()),
    };
    match rest.split_once(": ") {
        Some((branch, words)) if own => (Some(branch), words.to_owned()),
        Some((branch, words)) => {
            let subject = words.split_once(' ').map_or(words, |(_, s)| s);
            (Some(branch), format!("Changes after “{subject}”"))
        }
        None => (None, says.to_owned()),
    }
}

#[derive(Deserialize)]
struct ShelfP {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
    /// Bringing back leaves the shelf as it is.
    #[serde(default)]
    keep: bool,
    /// One that went already goes for good.
    #[serde(default)]
    done: bool,
}

fn message(name: &str, branch: Option<&str>) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    match branch {
        Some(b) => format!("{name}\n\nbranch: {b}"),
        None => name,
    }
}

pub(crate) fn run(repo: &Repo, cmd: &str, p: Value) -> R<Outcome> {
    let q: ShelfP = params(p)?;
    let branch = repo.branch()?;
    let say = |sha: &str| -> R<(String, String)> {
        let b = read(repo, &[sha.to_owned()], false)?
            .pop()
            .ok_or_else(|| fail("that shelf cannot be read"))?;
        let all = format!("{}\n\n{}", b.subject, b.body);
        Ok((b.subject, all.trim().to_owned()))
    };
    match cmd {
        "git.shelve" => {
            if q.paths.is_empty() {
                return Err(fail("`paths` is required"));
            }
            tidy(repo)?;
            let name = q
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "Changes".to_owned());
            let mut id = String::new();
            let put = put_aside(repo, &q.paths, &message(&name, branch.as_deref()), |sha| {
                id = store(repo, sha)?;
                Ok(())
            })?;
            let Some((sha, files)) = put else {
                return Ok(Outcome::reply(json!({ "shelved": false })));
            };
            Ok(Outcome::with(
                json!({ "shelved": true, "id": id, "sha": sha, "files": files }),
                "git.shelved",
                json!({ "branch": branch, "after": sha, "summary": format!("Shelved: {name}"),
                        "undo": { "unshelve": id } }),
            ))
        }
        "git.unshelve" => {
            let k = find(repo, &q.id, q.done)?;
            let (name, all) = say(&k.sha)?;
            let some = !q.paths.is_empty();
            let sha = if some {
                part(repo, &k.sha, &q.paths, &all, false)?
                    .ok_or_else(|| fail("nothing was chosen"))?
            } else {
                k.sha.clone()
            };
            let conflicts = merge(repo, &sha)?;
            // What clashes is kept: it may be wanted again.
            let kept = q.keep || q.done || !conflicts.is_empty();
            if !kept {
                let rest = if some {
                    part(repo, &k.sha, &q.paths, &all, true)?
                } else {
                    None
                };
                if let Some(rest) = rest {
                    repo.run(["update-ref", &format!("{OPEN}{}", k.id), &rest, &k.sha])?;
                    let taken = format!("{}.{}", k.id, millis());
                    repo.run(["update-ref", &format!("{DONE}{taken}"), &sha])?;
                } else {
                    retire(repo, &k)?;
                }
            }
            Ok(Outcome::with(
                json!({ "conflicts": conflicts, "kept": kept }),
                "git.unshelved",
                json!({ "branch": branch, "before": k.sha, "summary": format!("Unshelved: {name}"),
                        "undo": Value::Null }),
            ))
        }
        "git.shelf.rename" => {
            let k = find(repo, &q.id, false)?;
            let name = q
                .name
                .filter(|n| !n.trim().is_empty())
                .ok_or_else(|| fail("`name` is required"))?;
            let b = read(repo, std::slice::from_ref(&k.sha), false)?;
            let on = b.first().and_then(|b| b.body.strip_prefix("branch: "));
            let base = repo
                .sha(&format!("{}^1", k.sha))?
                .ok_or_else(|| fail("that shelf cannot be read"))?;
            let tree = format!("{}^{{tree}}", k.sha);
            let sha = commit(repo, &tree, &base, &message(&name, on))?;
            repo.run(["update-ref", &format!("{OPEN}{}", k.id), &sha, &k.sha])?;
            Ok(Outcome::reply(json!({ "id": k.id, "sha": sha })))
        }
        "git.shelf.restore" => Ok(Outcome::reply(json!({ "id": revive(repo, &q.id)? }))),
        _ => {
            let k = find(repo, &q.id, q.done)?;
            let (name, _) = say(&k.sha)?;
            let undo = if q.done {
                repo.run(["update-ref", "-d", &format!("{DONE}{}", k.id), &k.sha])?;
                Value::Null
            } else {
                json!({ "reshelve": retire(repo, &k)? })
            };
            Ok(Outcome::with(
                json!({ "removed": k.sha }),
                "git.shelf.removed",
                json!({ "branch": branch, "before": k.sha,
                        "summary": format!("Removed the shelf: {name}"), "undo": undo }),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::told;

    #[test]
    fn a_stash_says_its_branch_and_words() {
        assert_eq!(told("On main: wip: x"), (Some("main"), "wip: x".into()));
        assert_eq!(
            told("WIP on a/b: 1a2b3c4 Add it"),
            (Some("a/b"), "Changes after “Add it”".into())
        );
        assert_eq!(told("odd"), (None, "odd".into()));
    }
}
