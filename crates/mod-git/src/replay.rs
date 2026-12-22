//! What surrounds a replay: what a rebase would run into (tried on objects
//! kept apart from the repository), who stands on each side of a conflict,
//! opening a settled file again, splitting a commit, and finding the commit
//! that broke something (bisect).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::history_ops::TodoItem;
use crate::repo::{InProgress, Repo};
use crate::{Outcome, R, fail, params};

/// More commits than this are not tried beforehand.
const MAX_PREVIEW: usize = 200;
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A folder for objects made while trying; gone when dropped.
struct Scratch {
    dir: PathBuf,
    real: PathBuf,
}

impl Scratch {
    fn new(repo: &Repo) -> R<Self> {
        let real = repo.common_dir()?.join("objects");
        let real = std::fs::canonicalize(&real).map_err(|e| fail(e.to_string()))?;
        let dir = repo.git_dir()?.join(format!(
            "preview-objects-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        Ok(Self { dir, real })
    }

    fn exec(&self, repo: &Repo, args: &[&str]) -> R<core_git::Exec> {
        let who = OsStr::new("preview");
        repo.exec(
            args,
            &[
                ("GIT_OBJECT_DIRECTORY", self.dir.as_os_str()),
                ("GIT_ALTERNATE_OBJECT_DIRECTORIES", self.real.as_os_str()),
                ("GIT_AUTHOR_NAME", who),
                ("GIT_AUTHOR_EMAIL", who),
                ("GIT_COMMITTER_NAME", who),
                ("GIT_COMMITTER_EMAIL", who),
            ],
            None,
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Deserialize)]
struct PreviewP {
    onto: String,
    todo: Vec<TodoItem>,
}

/// Tries a rebase step by step without touching files, branches or the
/// repository's objects. Each step says which files would clash; after a
/// first clash later ones are only likely (`sure: false`).
pub(crate) fn preview(repo: &Repo, p: Value) -> R<Value> {
    let p: PreviewP = params(p)?;
    crate::read::reject_option(&p.onto)?;
    let onto = repo
        .sha(&p.onto)?
        .ok_or_else(|| fail(format!("`{}` is not a commit", p.onto)))?;
    if p.todo.len() > MAX_PREVIEW {
        return Ok(json!({ "supported": false, "steps": [] }));
    }
    let scratch = Scratch::new(repo)?;
    let mut tree = repo
        .run(["rev-parse", &format!("{onto}^{{tree}}")])?
        .trim()
        .to_owned();
    let mut steps = Vec::new();
    let mut clashed = false;
    for item in &p.todo {
        crate::read::reject_option(&item.sha)?;
        if item.action == "drop" {
            steps.push(json!({ "sha": item.sha, "clash": [], "sure": true }));
            continue;
        }
        let sha = repo
            .sha(&item.sha)?
            .ok_or_else(|| fail(format!("`{}` is not a commit", item.sha)))?;
        let Some(parent) = repo.sha(&format!("{sha}^"))? else {
            return Ok(json!({ "supported": false, "steps": [] }));
        };
        // A stand-in for "here so far" that shares the commit's parent, so
        // the merge has exactly the base a pick uses.
        let here = scratch
            .exec(
                repo,
                &["commit-tree", &tree, "-p", &parent, "-m", "preview"],
            )?
            .into_result()
            .map_err(crate::repo::g)?;
        let out = scratch.exec(
            repo,
            &[
                "merge-tree",
                "--write-tree",
                "--name-only",
                "--no-messages",
                "-z",
                here.trim(),
                &sha,
            ],
        )?;
        // 0 is clean and 1 a clash; anything else is a git without this form.
        if !matches!(out.code, Some(0 | 1)) {
            return Ok(json!({ "supported": false, "steps": [] }));
        }
        let mut fields = out.stdout.split('\0').filter(|s| !s.is_empty());
        let Some(next) = fields.next() else {
            return Ok(json!({ "supported": false, "steps": [] }));
        };
        next.clone_into(&mut tree);
        let mut files: Vec<&str> = if out.ok() {
            Vec::new()
        } else {
            fields.collect()
        };
        files.dedup();
        steps.push(json!({ "sha": item.sha, "clash": files, "sure": !clashed }));
        clashed |= !files.is_empty();
    }
    // How the files end up, against how they are now.
    let changed = if clashed {
        None
    } else {
        let out = scratch.exec(
            repo,
            &["diff-tree", "-r", "--name-only", "-z", "HEAD^{tree}", &tree],
        )?;
        out.ok()
            .then(|| out.stdout.split('\0').filter(|s| !s.is_empty()).count())
    };
    Ok(json!({ "supported": true, "steps": steps, "files_differ": changed }))
}

fn first_line(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.lines().next().map(|l| l.trim().to_owned()))
        .filter(|l| !l.is_empty())
}

/// A branch at `rev`, or its id and subject.
fn name_of(repo: &Repo, rev: &str) -> R<String> {
    let refs = repo
        .try_run([
            "for-each-ref",
            "--points-at",
            rev,
            "--format=%(refname:short)",
            "refs/heads",
            "refs/remotes",
        ])?
        .unwrap_or_default();
    if let Some(name) = refs.lines().find(|l| !l.is_empty()) {
        return Ok(name.to_owned());
    }
    commit_name(repo, rev)
}

fn commit_name(repo: &Repo, rev: &str) -> R<String> {
    Ok(repo
        .try_run(["log", "-1", "--format=%h %s", rev, "--"])?
        .map(|s| s.trim().to_owned())
        .unwrap_or_default())
}

/// Who stands on each side. In a rebase git calls the branch being built
/// "ours" and the person's own commit "theirs"; `mine` puts that right.
pub(crate) fn sides(repo: &Repo) -> R<Value> {
    let dir = repo.git_dir()?;
    let head = repo.head()?.unwrap_or_default();
    let here = repo.branch()?.unwrap_or_else(|| "this commit".into());
    let side = |name: String, rev: Option<String>, mine: bool| json!({ "name": name, "rev": rev, "mine": mine });
    let at = |name: &str| first_line(&dir.join(name));
    Ok(match repo.in_progress()? {
        Some(InProgress::Rebase) => {
            let onto = first_line(&dir.join("rebase-merge").join("onto"));
            let base = match &onto {
                Some(o) => name_of(repo, o)?,
                None => "the new base".into(),
            };
            let own = repo.sha("REBASE_HEAD")?;
            let name = match &own {
                Some(s) => commit_name(repo, s)?,
                None => "your commit".into(),
            };
            json!({ "ours": side(base, Some(head), false), "theirs": side(name, own, true) })
        }
        Some(InProgress::Merge) => {
            let rev = at("MERGE_HEAD");
            let name = match &rev {
                Some(r) => name_of(repo, r)?,
                None => "the other branch".into(),
            };
            json!({ "ours": side(here, Some(head), true), "theirs": side(name, rev, false) })
        }
        Some(InProgress::CherryPick) => {
            let rev = at("CHERRY_PICK_HEAD");
            let name = match &rev {
                Some(r) => commit_name(repo, r)?,
                None => "the commit brought here".into(),
            };
            json!({ "ours": side(here, Some(head), true), "theirs": side(name, rev, false) })
        }
        Some(InProgress::Revert) => {
            let rev = at("REVERT_HEAD");
            let name = match &rev {
                Some(r) => format!("before {}", commit_name(repo, r)?),
                None => "before the commit".into(),
            };
            json!({ "ours": side(here, Some(head), true), "theirs": side(name, rev.map(|r| format!("{r}^")), false) })
        }
        None => {
            json!({ "ours": side(here, Some(head), true), "theirs": side("the changes brought back".into(), None, false) })
        }
    })
}

#[derive(Deserialize)]
struct ReopenP {
    path: String,
    /// Also forget the answer remembered for this conflict.
    #[serde(default)]
    forget: bool,
}

/// Puts a file back to its conflict, also after it was settled.
pub(crate) fn reopen(repo: &Repo, p: Value) -> R<Outcome> {
    let p: ReopenP = params(p)?;
    repo.file(&p.path)?;
    if repo.in_progress()?.is_none() && !repo.conflicted()?.contains(&p.path) {
        return Err(fail("nothing is half way any more"));
    }
    let spec = format!(":(literal){}", p.path);
    repo.run(["checkout", "--merge", "--", &spec])?;
    if p.forget {
        // Fails when nothing was remembered, which is as good.
        repo.try_run(["rerere", "forget", "--", &spec])?;
    }
    if !repo.conflicted()?.contains(&p.path) {
        return Err(fail(format!(
            "git no longer knows the conflict in {}",
            p.path
        )));
    }
    Ok(Outcome::reply(json!({ "reopened": p.path })))
}

/// Whether a rebase stands on a commit it was asked to stop at, untouched.
pub(crate) fn can_split(repo: &Repo) -> R<bool> {
    let amend = first_line(&repo.git_dir()?.join("rebase-merge").join("amend"));
    Ok(amend.is_some() && amend == repo.head()? && repo.conflicted()?.is_empty())
}

/// Takes the commit a rebase stopped at apart: its changes are loose again,
/// to be committed in parts.
pub(crate) fn split(repo: &Repo) -> R<Outcome> {
    if repo.in_progress()? != Some(InProgress::Rebase) || !can_split(repo)? {
        return Err(fail("the rebase is not standing on a commit to split"));
    }
    if !repo
        .run(["status", "--porcelain", "--untracked-files=no"])?
        .is_empty()
    {
        return Err(fail("commit or put away the changes made here first"));
    }
    let message = repo.run(["log", "-1", "--format=%B"])?;
    repo.run(["reset", "--quiet", "--mixed", "--intent-to-add", "HEAD^"])?;
    Ok(Outcome::reply(
        json!({ "split": true, "message": message.trim() }),
    ))
}

#[derive(Deserialize)]
struct BisectP {
    good: String,
    #[serde(default)]
    bad: Option<String>,
}

#[derive(Deserialize)]
struct MarkP {
    verdict: String,
}

/// Where a search for the commit that broke something stands.
pub(crate) fn bisect_state(repo: &Repo) -> R<Option<Value>> {
    let dir = repo.git_dir()?;
    let Ok(log) = std::fs::read_to_string(dir.join("BISECT_LOG")) else {
        return Ok(None);
    };
    let mut marks = Vec::new();
    let mut first_bad = None;
    let mut possible = Vec::new();
    for line in log.lines() {
        // `# good: [sha] subject`
        let Some((word, rest)) = line.strip_prefix("# ").and_then(|l| l.split_once(": [")) else {
            continue;
        };
        let Some((sha, subject)) = rest.split_once(']') else {
            continue;
        };
        let commit = json!({ "sha": sha, "subject": subject.trim(), "verdict": word });
        match word {
            "first bad commit" => first_bad = Some(commit),
            "possible first bad commit" => possible.push(commit),
            "good" | "bad" | "skip" => marks.push(commit),
            _ => {}
        }
    }
    let good = repo.run([
        "for-each-ref",
        "--format=%(objectname)",
        "refs/bisect/good-*",
    ])?;
    let mut args: Vec<&str> = vec!["rev-list", "--bisect-vars", "refs/bisect/bad", "--not"];
    args.extend(good.lines());
    let vars = if good.trim().is_empty() {
        None
    } else {
        repo.try_run(args)?
    };
    let var = |name: &str| {
        vars.as_deref().and_then(|v| {
            v.lines()
                .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
                .and_then(|n| n.trim_matches('\'').parse::<u32>().ok())
        })
    };
    Ok(Some(json!({
        "from": first_line(&dir.join("BISECT_START")),
        "marks": marks,
        "first_bad": first_bad,
        "possible": possible,
        "left": var("bisect_all"),
        "steps": var("bisect_steps"),
        "at": repo.try_run(["log", "-1", "--format=%s"])?.map(|s| s.trim().to_owned()),
    })))
}

/// `git.bisect.start`, `.mark` and `.stop`. No commit is made or lost.
pub(crate) fn bisect(repo: &Repo, cmd: &str, p: Value) -> R<Outcome> {
    let running = bisect_state(repo)?.is_some();
    let started = cmd == "git.bisect.start";
    if !started && !running {
        return Err(fail("no search for a broken commit is running"));
    }
    let args: Vec<String> = match cmd {
        "git.bisect.start" => {
            repo.ensure_idle()?;
            if running {
                return Err(fail("a search is running already; stop it first"));
            }
            let p: BisectP = params(p)?;
            let bad = p.bad.unwrap_or_else(|| "HEAD".into());
            let mut shas = Vec::new();
            for r in [&bad, &p.good] {
                crate::read::reject_option(r)?;
                shas.push(
                    repo.sha(r)?
                        .ok_or_else(|| fail(format!("`{r}` is not a commit")))?,
                );
            }
            if repo
                .try_run(["merge-base", "--is-ancestor", &shas[1], &shas[0]])?
                .is_none()
                || shas[0] == shas[1]
            {
                return Err(fail(
                    "the good commit has to be an older one on the way to the bad one",
                ));
            }
            let mut a = vec!["bisect".to_owned(), "start".to_owned()];
            a.extend(shas);
            a.push("--".into());
            a
        }
        "git.bisect.mark" => {
            let p: MarkP = params(p)?;
            if !matches!(p.verdict.as_str(), "good" | "bad" | "skip") {
                return Err(fail("the verdict is good, bad or skip"));
            }
            vec!["bisect".into(), p.verdict]
        }
        _ => vec!["bisect".into(), "reset".into()],
    };
    let out = repo.exec(&args, &[], None)?;
    let now = bisect_state(repo)?;
    // Only skipped commits left: git ends with an error, but it is an answer.
    let answered = now
        .as_ref()
        .and_then(|v| v.get("possible"))
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    if !out.ok() && !answered {
        if started && !running {
            // Never leave a search behind that did not begin.
            repo.exec(["bisect", "reset"], &[], None)?;
        }
        return Err(fail(out.stderr));
    }
    Ok(Outcome::reply(json!({ "bisect": now })))
}
