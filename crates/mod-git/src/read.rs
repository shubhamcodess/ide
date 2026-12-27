//! Read-only views: status, log with graph lanes, commit details, blame,
//! branches, tags, stashes, submodules, conflicts and the operation in
//! progress. Parsers are pure functions so they are tested without git.

use std::path::Path;

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Value, json};

use crate::R;
use crate::diff;
use crate::repo::Repo;

/// Largest file shown whole in the conflict view.
const MAX_TEXT: usize = 4 * 1024 * 1024;

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub(crate) struct StatusFile {
    pub(crate) path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) orig_path: Option<String>,
    /// Index state: `.` unchanged, `M`, `A`, `D`, `R`, `C`, `T`, `U`; `?` untracked.
    pub(crate) index: char,
    /// Worktree state, same letters.
    pub(crate) worktree: char,
    pub(crate) conflicted: bool,
    pub(crate) untracked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) submodule: bool,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub(crate) struct Status {
    pub(crate) head: Option<String>,
    pub(crate) branch: Option<String>,
    pub(crate) upstream: Option<String>,
    pub(crate) ahead: u32,
    pub(crate) behind: u32,
    /// It follows a branch that is not on the server any more.
    pub(crate) gone: bool,
    pub(crate) files: Vec<StatusFile>,
}

fn flags(xy: &str) -> (char, char) {
    let mut c = xy.chars();
    (c.next().unwrap_or('.'), c.next().unwrap_or('.'))
}

/// Parses `git status --porcelain=v2 --branch -z`.
pub(crate) fn parse_status(out: &str) -> Status {
    let mut st = Status::default();
    let mut tokens = out.split('\0');
    while let Some(t) = tokens.next() {
        if let Some(h) = t.strip_prefix("# ") {
            let (k, v) = h.split_once(' ').unwrap_or((h, ""));
            match k {
                "branch.oid" if v != "(initial)" => st.head = Some(v.to_owned()),
                "branch.head" if v != "(detached)" => st.branch = Some(v.to_owned()),
                "branch.upstream" => {
                    st.upstream = Some(v.to_owned());
                    st.gone = true;
                }
                "branch.ab" => {
                    st.gone = false;
                    for part in v.split(' ') {
                        if let Some(n) = part.strip_prefix('+') {
                            st.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            st.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = t.chars().next();
        match kind {
            Some('1') => {
                let f: Vec<&str> = t.splitn(9, ' ').collect();
                if f.len() == 9 {
                    let (i, w) = flags(f[1]);
                    st.files.push(StatusFile {
                        path: f[8].to_owned(),
                        index: i,
                        worktree: w,
                        submodule: f[2].starts_with('S'),
                        ..StatusFile::default()
                    });
                }
            }
            Some('2') => {
                let f: Vec<&str> = t.splitn(10, ' ').collect();
                let orig = tokens.next().map(str::to_owned);
                if f.len() == 10 {
                    let (i, w) = flags(f[1]);
                    st.files.push(StatusFile {
                        path: f[9].to_owned(),
                        orig_path: orig,
                        index: i,
                        worktree: w,
                        submodule: f[2].starts_with('S'),
                        ..StatusFile::default()
                    });
                }
            }
            Some('u') => {
                let f: Vec<&str> = t.splitn(11, ' ').collect();
                if f.len() == 11 {
                    let (i, w) = flags(f[1]);
                    st.files.push(StatusFile {
                        path: f[10].to_owned(),
                        index: i,
                        worktree: w,
                        conflicted: true,
                        ..StatusFile::default()
                    });
                }
            }
            Some('?') => st.files.push(StatusFile {
                path: t.get(2..).unwrap_or("").to_owned(),
                index: '?',
                worktree: '?',
                untracked: true,
                ..StatusFile::default()
            }),
            _ => {}
        }
    }
    st
}

pub(crate) fn status(repo: &Repo) -> R<Value> {
    let out = repo.run([
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=all",
    ])?;
    let st = parse_status(&out);
    let staged = st
        .files
        .iter()
        .filter(|f| !f.untracked && !f.conflicted && f.index != '.')
        .count();
    let unstaged = st
        .files
        .iter()
        .filter(|f| !f.untracked && !f.conflicted && f.worktree != '.')
        .count();
    let state = repo.in_progress()?.map(crate::repo::InProgress::name);
    let stashes = repo
        .try_run(["rev-list", "--walk-reflogs", "--count", "refs/stash"])?
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let mut v = serde_json::to_value(&st).unwrap_or(Value::Null);
    if let Value::Object(map) = &mut v {
        map.insert("root".into(), json!(repo.root.to_string_lossy()));
        map.insert("state".into(), json!(state));
        map.insert("staged".into(), json!(staged));
        map.insert("unstaged".into(), json!(unstaged));
        map.insert(
            "untracked".into(),
            json!(st.files.iter().filter(|f| f.untracked).count()),
        );
        map.insert(
            "conflicts".into(),
            json!(st.files.iter().filter(|f| f.conflicted).count()),
        );
        map.insert("stashes".into(), json!(stashes));
        map.insert("rewritten".into(), json!(rewritten(repo, &st)?));
        // Only asked when there is nowhere to push to yet.
        let remote = st.upstream.is_some()
            || repo
                .try_run(["remote"])?
                .is_some_and(|r| !r.trim().is_empty());
        map.insert("remote".into(), json!(remote));
    }
    Ok(v)
}

/// Whether the newest commit of the server was made here, on this branch: the
/// person changed commits that were pushed, and nobody added to them since.
/// One that came by a pull does not count: it is somebody else's work.
fn rewritten(repo: &Repo, st: &Status) -> R<bool> {
    let (Some(branch), Some(upstream)) = (&st.branch, &st.upstream) else {
        return Ok(false);
    };
    if st.ahead == 0 || st.behind == 0 {
        return Ok(false);
    }
    let Some(theirs) = repo.sha(&format!("refs/remotes/{upstream}"))? else {
        return Ok(false);
    };
    Ok(repo
        .try_run([
            "log",
            "-g",
            "--format=%H %gs",
            &format!("refs/heads/{branch}"),
            "--",
        ])?
        .is_some_and(|l| {
            l.lines()
                .filter_map(|l| l.split_once(' '))
                .any(|(sha, did)| {
                    sha == theirs
                        && (did.starts_with("commit")
                        || did.starts_with("rebase")
                        // One's own, put on top by a pull; a plain pull brings others'.
                        || (did.starts_with("pull") && did.contains("(finish)")))
                })
        }))
}

/// One commit of the log.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Commit {
    pub(crate) sha: String,
    pub(crate) parents: Vec<String>,
    pub(crate) author: String,
    pub(crate) email: String,
    pub(crate) date: String,
    pub(crate) committer: String,
    pub(crate) committer_email: String,
    pub(crate) committed: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) refs: Vec<String>,
    pub(crate) subject: String,
    /// Graph column of this commit.
    pub(crate) col: usize,
    /// Graph column each parent continues in.
    pub(crate) parent_cols: Vec<usize>,
}

pub(crate) const LOG_FORMAT: &str =
    "--format=%x1e%H%x00%P%x00%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI%x00%D%x00%s";

/// Parses the [`LOG_FORMAT`] records.
pub(crate) fn parse_log(out: &str) -> Vec<Commit> {
    out.split('\x1e')
        .filter_map(|rec| {
            let rec = rec.trim_matches('\n');
            if rec.is_empty() {
                return None;
            }
            let f: Vec<&str> = rec.splitn(10, '\0').collect();
            if f.len() < 10 {
                return None;
            }
            Some(Commit {
                sha: f[0].to_owned(),
                parents: f[1]
                    .split(' ')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
                author: f[2].to_owned(),
                email: f[3].to_owned(),
                date: f[4].to_owned(),
                committer: f[5].to_owned(),
                committer_email: f[6].to_owned(),
                committed: f[7].to_owned(),
                refs: f[8]
                    .split(", ")
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
                subject: f[9].lines().next().unwrap_or("").to_owned(),
                col: 0,
                parent_cols: Vec::new(),
            })
        })
        .collect()
}

/// Assigns graph columns: each column waits for one commit; a commit takes
/// the first column waiting for it, its first parent continues there and
/// other parents take an existing or free column.
pub(crate) fn lanes(commits: &mut [Commit]) {
    let mut cols: Vec<Option<String>> = Vec::new();
    for c in commits.iter_mut() {
        let col = match cols
            .iter()
            .position(|w| w.as_deref() == Some(c.sha.as_str()))
        {
            Some(i) => i,
            None => match cols.iter().position(Option::is_none) {
                Some(i) => i,
                None => {
                    cols.push(None);
                    cols.len() - 1
                }
            },
        };
        for w in &mut cols {
            if w.as_deref() == Some(c.sha.as_str()) {
                *w = None;
            }
        }
        c.col = col;
        c.parent_cols.clear();
        for (i, p) in c.parents.iter().enumerate() {
            let pc = if i == 0 {
                match cols.iter().position(|w| w.as_deref() == Some(p.as_str())) {
                    Some(existing) => existing,
                    None => {
                        cols[col] = Some(p.clone());
                        col
                    }
                }
            } else if let Some(existing) =
                cols.iter().position(|w| w.as_deref() == Some(p.as_str()))
            {
                existing
            } else if let Some(free) = cols.iter().position(Option::is_none) {
                cols[free] = Some(p.clone());
                free
            } else {
                cols.push(Some(p.clone()));
                cols.len() - 1
            };
            c.parent_cols.push(pc);
        }
        while cols.last().is_some_and(Option::is_none) {
            cols.pop();
        }
    }
}

pub(crate) struct LogQuery {
    pub(crate) rev: Option<String>,
    pub(crate) all: bool,
    pub(crate) path: Option<String>,
    pub(crate) limit: u32,
    pub(crate) skip: u32,
    pub(crate) author: Option<String>,
    pub(crate) grep: Option<String>,
    /// Nothing older: `2026-12-01`, or `7 days ago`.
    pub(crate) since: Option<String>,
    /// Nothing newer.
    pub(crate) until: Option<String>,
    /// Only commits that added or removed this text.
    pub(crate) changed: Option<String>,
}

/// Which commits are on one side only: made here and on no server yet, and
/// on the server's side of the current branch but not in it.
fn standing(repo: &Repo, q: &LogQuery) -> R<Value> {
    let some = repo.run(["for-each-ref", "--count=1", "--format=x", "refs/remotes"])?;
    if some.trim().is_empty() {
        // Without a server nothing waits to be sent.
        return Ok(json!({}));
    }
    let ids = |args: &[&str]| -> R<Vec<String>> {
        let mut all = vec!["rev-list", "--max-count=2000"];
        all.extend(args);
        // A branch without an upstream, or one whose upstream is gone, has none.
        Ok(repo
            .try_run(&all)?
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect())
    };
    let scope = match &q.rev {
        _ if q.all => "--branches",
        Some(rev) => rev.as_str(),
        None => "HEAD",
    };
    Ok(json!({
        "unpushed": ids(&[scope, "--not", "--remotes"])?,
        "incoming": ids(&["HEAD..@{upstream}"])?,
        "ahead": ids(&["@{upstream}..HEAD"])?.len(),
    }))
}

/// The branches, here and on the server, that hold a commit.
pub(crate) fn containing(repo: &Repo, rev: &str) -> R<Value> {
    reject_option(rev)?;
    let out = repo.run([
        "for-each-ref",
        &format!("--contains={rev}"),
        "--format=%(refname)",
        "refs/heads",
        "refs/remotes",
    ])?;
    let of = |prefix: &str| -> Vec<&str> {
        out.lines()
            .filter_map(|l| l.strip_prefix(prefix))
            .filter(|n| !n.ends_with("/HEAD"))
            .collect()
    };
    Ok(json!({ "local": of("refs/heads/"), "remote": of("refs/remotes/") }))
}

pub(crate) fn log(repo: &Repo, q: &LogQuery) -> R<Value> {
    if repo.head()?.is_none() {
        return Ok(json!({ "commits": [] }));
    }
    let mut args: Vec<String> = vec![
        "log".into(),
        "--topo-order".into(),
        "--decorate=short".into(),
        LOG_FORMAT.into(),
        format!("--max-count={}", q.limit.clamp(1, 5000)),
        format!("--skip={}", q.skip),
    ];
    if q.author.is_some() || q.grep.is_some() {
        // What a person types is text, not a pattern: `[ABC-1]` finds itself.
        args.push("--regexp-ignore-case".into());
        args.push("--fixed-strings".into());
    }
    if let Some(a) = &q.author {
        args.push(format!("--author={a}"));
    }
    if let Some(g) = &q.grep {
        args.push(format!("--grep={g}"));
    }
    if let Some(s) = &q.since {
        args.push(format!("--since={s}"));
    }
    if let Some(u) = &q.until {
        args.push(format!("--until={u}"));
    }
    if let Some(t) = &q.changed {
        args.push(format!("-S{t}"));
    }
    if q.all {
        // A stash is made of helper commits; it is shown as a stash, not here.
        args.push("--exclude=refs/stash".into());
        // Nor what was fetched to look at a pull request.
        args.push("--exclude=refs/pulls/*".into());
        // Nor what lies on the shelf.
        args.push("--exclude=refs/shelf/*".into());
        args.push("--all".into());
    } else if let Some(rev) = &q.rev {
        reject_option(rev)?;
        args.push(rev.clone());
    }
    args.push("--".into());
    if let Some(p) = &q.path {
        repo.file(p)?;
        // `[id].ts` is a name here, not a pattern.
        args.push(format!(":(literal){p}"));
    }
    let mut commits = parse_log(&repo.run(&args)?);
    lanes(&mut commits);
    let mut reply = standing(repo, q)?;
    reply["commits"] = json!(commits);
    Ok(reply)
}

/// Refuses a revision that git would read as an option.
pub(crate) fn reject_option(rev: &str) -> R<()> {
    if rev.starts_with('-') || rev.is_empty() {
        return Err(crate::fail(format!("invalid revision `{rev}`")));
    }
    Ok(())
}

/// The empty tree's id in this repository's hash format.
pub(crate) fn empty_tree(repo: &Repo) -> R<String> {
    let out = repo.exec(["hash-object", "-t", "tree", "--stdin"], &[], Some(b""))?;
    Ok(out.into_result().map_err(crate::repo::g)?.trim().to_owned())
}

/// A commit with its whole message and its files; `context: None` leaves the files out.
pub(crate) fn show(repo: &Repo, rev: &str, context: Option<u32>) -> R<Value> {
    reject_option(rev)?;
    let out = repo.run(["show", "-s", LOG_FORMAT, rev])?;
    let commit = parse_log(&out)
        .into_iter()
        .next()
        .ok_or_else(|| crate::fail(format!("`{rev}` is not a commit")))?;
    let body = repo.run(["show", "-s", "--format=%B", &commit.sha])?;
    let Some(context) = context else {
        return Ok(json!({ "commit": commit, "message": body.trim_end() }));
    };
    let base = match commit.parents.first() {
        Some(p) => p.clone(),
        None => empty_tree(repo)?,
    };
    let patch = repo.run([
        "diff",
        "--no-ext-diff",
        "-M",
        &format!("-U{context}"),
        &base,
        &commit.sha,
    ])?;
    Ok(json!({
        "commit": commit,
        "message": body.trim_end(),
        "files": diff::parse(&patch),
    }))
}

#[derive(Debug, Clone, Serialize, Default)]
pub(crate) struct BlameCommit {
    author: String,
    email: String,
    time: i64,
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous: Option<String>,
    /// The file's path in this commit, and in the one before it.
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct BlameLine {
    line: u32,
    sha: String,
    orig_line: u32,
}

/// Parses `git blame --porcelain`.
pub(crate) fn parse_blame(out: &str) -> (Vec<BlameLine>, HashMap<String, BlameCommit>) {
    let mut lines = Vec::new();
    let mut commits: HashMap<String, BlameCommit> = HashMap::new();
    let mut current: Option<String> = None;
    for raw in out.split('\n') {
        if raw.starts_with('\t') {
            current = None;
            continue;
        }
        if current.is_none() {
            let f: Vec<&str> = raw.split(' ').collect();
            if f.len() >= 3 && f[0].len() >= 40 && f[0].chars().all(|c| c.is_ascii_hexdigit()) {
                let sha = f[0].to_owned();
                lines.push(BlameLine {
                    line: f[2].parse().unwrap_or(0),
                    sha: sha.clone(),
                    orig_line: f[1].parse().unwrap_or(0),
                });
                commits.entry(sha.clone()).or_default();
                current = Some(sha);
            }
            continue;
        }
        let Some(sha) = &current else { continue };
        let Some(c) = commits.get_mut(sha) else {
            continue;
        };
        let (k, v) = raw.split_once(' ').unwrap_or((raw, ""));
        match k {
            "author" => c.author = v.to_owned(),
            "author-mail" => c.email = v.trim_matches(['<', '>']).to_owned(),
            "author-time" => c.time = v.parse().unwrap_or(0),
            "summary" => c.summary = v.to_owned(),
            "previous" => {
                if let Some((sha, path)) = v.split_once(' ') {
                    c.previous = Some(sha.to_owned());
                    c.previous_path = Some(diff::unquote(path));
                }
            }
            // Lines may come from several files of a commit; the first one is kept.
            "filename" if c.path.is_empty() => c.path = diff::unquote(v),
            _ => {}
        }
    }
    (lines, commits)
}

pub(crate) fn blame(repo: &Repo, path: &str, rev: Option<&str>) -> R<Value> {
    repo.file(path)?;
    let mut args = vec!["blame", "--porcelain", "-w", "-M", "-C"];
    if let Some(r) = rev {
        reject_option(r)?;
        args.push(r);
    }
    args.push("--");
    args.push(path);
    let out = repo.run(&args)?;
    let (lines, commits) = parse_blame(&out);
    Ok(json!({ "path": path, "lines": lines, "commits": commits }))
}

fn records(out: &str) -> impl Iterator<Item = Vec<&str>> {
    out.split('\n')
        .filter(|l| !l.is_empty())
        .map(|l| l.split('\0').collect())
}

pub(crate) fn branches(repo: &Repo) -> R<Value> {
    let out = repo.run([
        "for-each-ref",
        "--sort=-committerdate",
        "--format=%(refname)%00%(objectname)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(committerdate:iso-strict)%00%(contents:subject)%00%(worktreepath)%00%(HEAD)%00%(authoremail:trim)",
        "refs/heads",
        "refs/remotes",
    ])?;
    // The branch the others come back to: what the remote says, else the usual names.
    let default = repo
        .try_run(["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])?
        .map(|s| s.trim().trim_start_matches("origin/").to_owned())
        .or_else(|| {
            ["main", "master", "trunk", "develop"]
                .into_iter()
                .find(|n| out.contains(&format!("refs/heads/{n}\0")))
                .map(str::to_owned)
        });
    // Work that the default branch holds completely, here or on the remote.
    let mut merged = std::collections::HashSet::new();
    for into in default.iter().flat_map(|d| {
        [
            format!("refs/heads/{d}"),
            format!("refs/remotes/origin/{d}"),
        ]
    }) {
        let found = repo.try_run([
            "for-each-ref",
            "--format=%(refname:lstrip=2)",
            &format!("--merged={into}"),
            "refs/heads",
        ])?;
        merged.extend(found.unwrap_or_default().lines().map(str::to_owned));
    }
    let me = repo
        .try_run(["config", "user.email"])?
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for f in records(&out) {
        if f.len() < 8 {
            continue;
        }
        if let Some(name) = f[0].strip_prefix("refs/heads/") {
            let (mut ahead, mut behind, mut gone) = (0u32, 0u32, false);
            for part in f[3].split(", ") {
                if let Some(n) = part.strip_prefix("ahead ") {
                    ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix("behind ") {
                    behind = n.parse().unwrap_or(0);
                } else if part == "gone" {
                    gone = true;
                }
            }
            local.push(json!({
                "name": name, "sha": f[1],
                "upstream": (!f[2].is_empty()).then_some(f[2]),
                "ahead": ahead, "behind": behind, "upstream_gone": gone,
                "date": f[4], "subject": f[5],
                "worktree": (!f[6].is_empty()).then_some(f[6]),
                "current": f[7] == "*",
                "merged": merged.contains(name),
                "mine": f.get(8).is_some_and(|e| !me.is_empty() && *e == me),
            }));
        } else if let Some(name) = f[0].strip_prefix("refs/remotes/") {
            if name.ends_with("/HEAD") {
                continue;
            }
            remote.push(json!({ "name": name, "sha": f[1], "date": f[4], "subject": f[5] }));
        }
    }
    Ok(json!({ "local": local, "remote": remote, "default": default }))
}

pub(crate) fn tags(repo: &Repo) -> R<Value> {
    let out = repo.run([
        "for-each-ref",
        "--sort=-creatordate",
        "--format=%(refname:short)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(creatordate:iso-strict)%00%(contents:subject)",
        "refs/tags",
    ])?;
    let list: Vec<Value> = records(&out)
        .filter(|f| f.len() >= 6)
        .map(|f| {
            let annotated = f[2] == "tag";
            json!({
                "name": f[0],
                "sha": if annotated { f[3] } else { f[1] },
                "object": f[1],
                "annotated": annotated,
                "date": f[4],
                "subject": f[5],
            })
        })
        .collect();
    Ok(json!({ "tags": list }))
}

pub(crate) fn stashes(repo: &Repo) -> R<Value> {
    let out = repo
        .try_run(["stash", "list", "--format=%gd%x00%H%x00%cI%x00%gs"])?
        .unwrap_or_default();
    let list: Vec<Value> = records(&out)
        .filter(|f| f.len() >= 4)
        .enumerate()
        .map(
            |(i, f)| json!({ "index": i, "ref": f[0], "sha": f[1], "date": f[2], "message": f[3] }),
        )
        .collect();
    Ok(json!({ "stashes": list }))
}

/// Parses `git submodule status --recursive`.
pub(crate) fn parse_submodules(out: &str) -> Vec<Value> {
    out.lines()
        .filter(|l| l.len() > 1)
        .filter_map(|l| {
            let mut chars = l.chars();
            let flag = chars.next()?;
            let rest = chars.as_str();
            let (sha, rest) = rest.split_once(' ')?;
            let (path, describe) = match rest.rsplit_once(" (") {
                Some((p, d)) => (p, Some(d.trim_end_matches(')'))),
                None => (rest, None),
            };
            let state = match flag {
                '-' => "uninitialized",
                '+' => "changed",
                'U' => "conflicted",
                _ => "current",
            };
            Some(json!({ "path": path, "sha": sha, "state": state, "describe": describe }))
        })
        .collect()
}

pub(crate) fn submodules(repo: &Repo) -> R<Value> {
    if !repo.root.join(".gitmodules").is_file() {
        return Ok(json!({ "submodules": [] }));
    }
    let out = repo.run(["submodule", "status", "--recursive"])?;
    let mut list = parse_submodules(&out);
    let urls = repo
        .try_run([
            "config",
            "-f",
            ".gitmodules",
            "--get-regexp",
            r"^submodule\..*\.(path|url)$",
        ])?
        .unwrap_or_default();
    let mut by_name: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
    for l in urls.lines() {
        let Some((key, val)) = l.split_once(' ') else {
            continue;
        };
        let Some(rest) = key.strip_prefix("submodule.") else {
            continue;
        };
        if let Some(name) = rest.strip_suffix(".path") {
            by_name.entry(name.to_owned()).or_default().0 = Some(val.to_owned());
        } else if let Some(name) = rest.strip_suffix(".url") {
            by_name.entry(name.to_owned()).or_default().1 = Some(val.to_owned());
        }
    }
    for s in &mut list {
        let path = s
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if let Some((_, url)) = by_name
            .values()
            .find(|(p, _)| p.as_deref() == Some(path.as_str()))
        {
            s["url"] = json!(url);
        }
    }
    Ok(json!({ "submodules": list }))
}

/// A file's text at a revision (`HEAD` by default; `:` for the index), for
/// comparing with the working copy. `path` is relative to the repository
/// folder given as `root` (`dir`), which may lie inside the worktree.
pub(crate) fn file_at(repo: &Repo, dir: &Path, rev: &str, path: &str) -> R<Value> {
    if path.is_empty() || path.split('/').any(|s| s == "..") {
        return Err(crate::fail(format!("invalid path `{path}`")));
    }
    // git runs at the top of the worktree: say where `dir` is below it.
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let below = real(dir)
        .strip_prefix(real(&repo.root))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let full = if below.is_empty() {
        path.to_owned()
    } else {
        format!("{below}/{path}")
    };
    let spec = if rev == ":" {
        format!(":./{full}")
    } else {
        format!("{rev}:./{full}")
    };
    let (text, binary) = blob_text(repo, &spec)?;
    Ok(json!({
        "rev": rev,
        "path": path,
        "repo": { "root": repo.root, "path": full },
        "exists": text.is_some() || binary,
        "binary": binary,
        "text": text,
    }))
}

fn blob_text(repo: &Repo, spec: &str) -> R<(Option<String>, bool)> {
    let out = repo.exec(["cat-file", "blob", spec], &[], None)?;
    if !out.ok() {
        return Ok((None, false));
    }
    // Text in another encoding would be damaged by saving it: a side is taken whole.
    let binary = out.stdout.contains(['\0', '\u{fffd}']) || out.stdout.len() > MAX_TEXT;
    Ok(if binary {
        (None, true)
    } else {
        (Some(out.stdout), false)
    })
}

pub(crate) fn conflicts(repo: &Repo) -> R<Value> {
    let state = repo.in_progress()?.map(crate::repo::InProgress::name);
    let mut list = Vec::new();
    for path in repo.conflicted()? {
        let (base, b1) = blob_text(repo, &format!(":1:{path}"))?;
        let (ours, b2) = blob_text(repo, &format!(":2:{path}"))?;
        let (theirs, b3) = blob_text(repo, &format!(":3:{path}"))?;
        let file = repo.file(&path)?;
        let merged = std::fs::read(&file).ok();
        let binary = b1
            || b2
            || b3
            || merged.as_ref().is_some_and(|m| {
                std::str::from_utf8(m).is_err() || m.contains(&0) || m.len() > MAX_TEXT
            });
        let kind = match (
            base.is_some() || b1,
            ours.is_some() || b2,
            theirs.is_some() || b3,
        ) {
            (_, true, true) => "both_modified",
            (false, true, false) | (false, false, true) => "both_added",
            (true, true, false) => "deleted_by_them",
            (true, false, true) => "deleted_by_us",
            _ => "other",
        };
        list.push(json!({
            "path": path,
            "kind": kind,
            "binary": binary,
            "base": base,
            "ours": ours,
            "theirs": theirs,
            "merged": if binary { None } else { merged.map(|m| String::from_utf8_lossy(&m).into_owned()) },
        }));
    }
    Ok(json!({ "state": state, "sides": crate::replay::sides(repo)?, "files": list }))
}

pub(crate) fn state(repo: &Repo) -> R<Value> {
    let op = repo.in_progress()?;
    let dir = repo.git_dir()?;
    let mut todo: Vec<String> = Vec::new();
    let mut done: Vec<String> = Vec::new();
    let mut stopped_at: Option<String> = None;
    if op == Some(crate::repo::InProgress::Rebase) {
        let read = |name: &str| -> Vec<String> {
            std::fs::read_to_string(dir.join("rebase-merge").join(name))
                .unwrap_or_default()
                .lines()
                .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
                .map(str::to_owned)
                .collect()
        };
        todo = read("git-rebase-todo");
        done = read("done");
        stopped_at = std::fs::read_to_string(dir.join("rebase-merge").join("stopped-sha"))
            .ok()
            .map(|s| s.trim().to_owned());
    }
    let stopped_subject = match &stopped_at {
        Some(s) => repo
            .try_run(["log", "-1", "--format=%s", s, "--"])?
            .map(|t| t.trim().to_owned()),
        None => None,
    };
    let can_split = op == Some(crate::repo::InProgress::Rebase) && crate::replay::can_split(repo)?;
    Ok(json!({
        "state": op.map(crate::repo::InProgress::name),
        "head": repo.head()?,
        "branch": repo.branch()?,
        "previous_branch": crate::travel::previous_branch(repo)?,
        "detached_only": crate::travel::detached_only(repo)?,
        "conflicts": repo.conflicted()?,
        "todo": todo,
        "done": done,
        "stopped_at": stopped_at,
        "stopped_subject": stopped_subject,
        "can_split": can_split,
        "bisect": crate::replay::bisect_state(repo)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_v2() {
        let out = "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 1111 1111 src/a b.txt\0\
2 R. N... 100644 100644 100644 2222 2222 R100 new.txt\0old.txt\0\
u UU N... 100644 100644 100644 100644 3 4 5 conf.txt\0\
? new file.txt\0";
        let st = parse_status(out);
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!((st.ahead, st.behind), (2, 1));
        assert_eq!(st.files.len(), 4);
        assert_eq!(st.files[0].path, "src/a b.txt");
        assert_eq!(st.files[0].worktree, 'M');
        assert_eq!(st.files[1].orig_path.as_deref(), Some("old.txt"));
        assert!(st.files[2].conflicted);
        assert!(st.files[3].untracked);
        assert_eq!(st.files[3].path, "new file.txt");
    }

    fn c(sha: &str, parents: &[&str]) -> Commit {
        Commit {
            sha: sha.into(),
            parents: parents.iter().map(|s| (*s).to_owned()).collect(),
            author: String::new(),
            email: String::new(),
            date: String::new(),
            committer: String::new(),
            committer_email: String::new(),
            committed: String::new(),
            refs: vec![],
            subject: String::new(),
            col: 9,
            parent_cols: vec![],
        }
    }

    #[test]
    fn lanes_for_a_merge() {
        // m merges b into a; both come from r.
        let mut v = vec![
            c("m", &["a", "b"]),
            c("b", &["r"]),
            c("a", &["r"]),
            c("r", &[]),
        ];
        lanes(&mut v);
        assert_eq!((v[0].col, v[0].parent_cols.clone()), (0, vec![0, 1]));
        assert_eq!((v[1].col, v[1].parent_cols.clone()), (1, vec![1]));
        assert_eq!((v[2].col, v[2].parent_cols.clone()), (0, vec![1]));
        assert_eq!(v[3].col, 1);
    }

    #[test]
    fn blame_porcelain() {
        let sha = "a".repeat(40);
        let out = format!(
            "{sha} 1 1 2\nauthor Ann\nauthor-mail <ann@example.com>\nauthor-time 1700000000\nsummary first\nfilename f\n\tone\n{sha} 2 2\n\ttwo\n"
        );
        let (lines, commits) = parse_blame(&out);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].line, 2);
        assert_eq!(commits[&sha].email, "ann@example.com");
        assert_eq!(commits[&sha].summary, "first");
    }

    #[test]
    fn submodule_status() {
        let v = parse_submodules(" 1234 libs/a (v1.0)\n-5678 libs/b\n+9abc libs/c (heads/main)\n");
        assert_eq!(v.len(), 3);
        assert_eq!(v[0]["path"], "libs/a");
        assert_eq!(v[1]["state"], "uninitialized");
        assert_eq!(v[2]["describe"], "heads/main");
    }
}
