//! Who changed what and when (U4c): the history of a file or of some of its
//! lines through renames, and a file's, folder's or repository's timeline.
//! All of it is read from the local repository.

use crate::R;
use crate::diff::{self, FileDiff};
use crate::read::{Commit, LOG_FORMAT, parse_log, reject_option};
use crate::repo::Repo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Commits one timeline reads at most.
const TIMELINE: usize = 5000;
/// Files one timeline names at most.
const FILES: usize = 200;

/// What one commit did to one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Touch {
    /// `A`, `M`, `D`, `R` or `C`; empty when only the counts were asked for.
    status: String,
    old: Option<String>,
    path: String,
    added: u64,
    removed: u64,
}

/// Parses what `--raw --numstat -z` prints below one commit.
fn touches(text: &str) -> Vec<Touch> {
    let mut out: Vec<Touch> = Vec::new();
    let mut it = text.split('\0').map(|t| t.trim_start_matches('\n'));
    while let Some(t) = it.next() {
        if let Some(raw) = t.strip_prefix(':') {
            let status = raw
                .rsplit(' ')
                .next()
                .and_then(|s| s.get(..1))
                .unwrap_or("")
                .to_owned();
            let first = it.next().unwrap_or("").to_owned();
            let (old, path) = if status == "R" || status == "C" {
                (Some(first), it.next().unwrap_or("").to_owned())
            } else {
                (None, first)
            };
            out.push(Touch {
                status,
                old,
                path,
                ..Touch::default()
            });
            continue;
        }
        let mut f = t.splitn(3, '\t');
        let (Some(a), Some(r), Some(name)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        // Binary files have `-` for both.
        let (added, removed) = (a.parse().unwrap_or(0), r.parse().unwrap_or(0));
        let (old, path) = if name.is_empty() {
            let old = it.next().unwrap_or("").to_owned();
            (Some(old), it.next().unwrap_or("").to_owned())
        } else {
            (None, name.to_owned())
        };
        if let Some(known) = out.iter_mut().find(|x| x.path == path) {
            known.added = added;
            known.removed = removed;
        } else {
            out.push(Touch {
                old,
                path,
                added,
                removed,
                ..Touch::default()
            });
        }
    }
    out
}

/// A commit in the history of a file or of lines.
#[derive(Debug, Serialize)]
struct Version {
    #[serde(flatten)]
    commit: Commit,
    /// The file's path in this commit.
    path: String,
    /// Its path before, when this commit renamed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    old_path: Option<String>,
    status: &'static str,
    added: u64,
    removed: u64,
    /// For lines: only those lines, as they were changed here.
    #[serde(skip_serializing_if = "Option::is_none")]
    part: Option<FileDiff>,
}

#[derive(Deserialize)]
pub(crate) struct HistoryQuery {
    path: String,
    #[serde(default)]
    rev: Option<String>,
    /// First and last line, 1-based, as they are at `rev`.
    #[serde(default)]
    from: Option<u32>,
    #[serde(default)]
    to: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}

/// The name a file has in the last commit, when it was moved since and the move is staged.
fn name_before_move(repo: &Repo, path: &str) -> R<Option<String>> {
    let out = repo.run(["diff", "--cached", "-M", "--raw", "-z", "HEAD", "--"])?;
    Ok(touches(&out)
        .into_iter()
        .find(|t| t.path == path)
        .and_then(|t| t.old))
}

fn records(out: &str) -> impl Iterator<Item = (&str, &str)> {
    out.split('\x1e')
        .skip(1)
        .map(|r| r.split_once('\x1f').unwrap_or((r, "")))
}

pub(crate) fn history(repo: &Repo, q: &HistoryQuery) -> R<Value> {
    let file = repo.file(&q.path)?;
    let rev = q.rev.as_deref().unwrap_or("HEAD");
    reject_option(rev)?;
    if repo.head()?.is_none() {
        return Ok(json!({ "commits": [], "more": false }));
    }
    let limit = q.limit.unwrap_or(200).clamp(1, 5000) as usize;
    let mut path = q.path.clone();
    let folder = file.is_dir();
    if !folder && q.rev.is_none() {
        let known = repo
            .try_run(["cat-file", "-e", &format!("HEAD:{path}")])?
            .is_some();
        if !known && let Some(old) = name_before_move(repo, &path)? {
            path = old;
        }
    }
    let format = format!("{LOG_FORMAT}%x1f");
    let count = format!("--max-count={}", limit + 1);
    let mut list = match (q.from, q.to) {
        (Some(from), Some(to)) => {
            lines(repo, &path, rev, from.max(1), to.max(from), &format, &count)?
        }
        _ => {
            let mut args = vec!["log", "-M", "--raw", "--numstat", "-z", &format, &count];
            if !folder {
                args.push("--follow");
            }
            // `[id].ts` is a name here, not a pattern.
            let only = format!(":(literal){path}");
            args.extend([rev, "--", &only]);
            let out = repo.run(&args)?;
            whole(&out, &path, folder)
        }
    };
    let more = list.len() > limit;
    list.truncate(limit);
    Ok(json!({ "commits": list, "more": more, "path": path }))
}

/// The versions of a whole file (or the commits of a folder), newest first.
fn whole(out: &str, path: &str, folder: bool) -> Vec<Version> {
    // The name the file has in the commit being read: it changes at a rename.
    let mut name = path.to_owned();
    records(out)
        .filter_map(|(head, rest)| {
            let commit = parse_log(head).into_iter().next()?;
            let all = touches(rest);
            if folder {
                return Some(Version {
                    commit,
                    path: path.to_owned(),
                    old_path: None,
                    status: "modified",
                    added: all.iter().map(|t| t.added).sum(),
                    removed: all.iter().map(|t| t.removed).sum(),
                    part: None,
                });
            }
            // A merge says nothing about its files.
            let t = all.into_iter().next().unwrap_or_else(|| Touch {
                path: name.clone(),
                ..Touch::default()
            });
            name = t.old.clone().unwrap_or_else(|| t.path.clone());
            Some(Version {
                commit,
                status: match t.status.as_str() {
                    "A" => "added",
                    "D" => "deleted",
                    "R" => "renamed",
                    "C" => "copied",
                    _ => "modified",
                },
                path: t.path,
                old_path: t.old,
                added: t.added,
                removed: t.removed,
                part: None,
            })
        })
        .collect()
}

/// The commits that changed some lines, each with those lines before and after.
fn lines(
    repo: &Repo,
    path: &str,
    rev: &str,
    from: u32,
    to: u32,
    format: &str,
    count: &str,
) -> R<Vec<Version>> {
    let out = repo.run([
        "log",
        "--no-ext-diff",
        format,
        count,
        &format!("-L{from},{to}:{path}"),
        rev,
    ])?;
    let mut name = path.to_owned();
    Ok(records(&out)
        .filter_map(|(head, rest)| {
            let commit = parse_log(head).into_iter().next()?;
            let mut part = diff::parse(rest).into_iter().next();
            if let Some(p) = &mut part {
                p.path.clone_into(&mut name);
            }
            let old_path = part.as_ref().and_then(|p| p.old_path.clone());
            let v = Version {
                commit,
                path: name.clone(),
                status: match &part {
                    Some(p) if p.status == "added" => "added",
                    _ if old_path.is_some() => "renamed",
                    _ => "modified",
                },
                added: part.as_ref().map_or(0, |p| p.added.into()),
                removed: part.as_ref().map_or(0, |p| p.removed.into()),
                old_path,
                part,
            };
            if let Some(old) = &v.old_path {
                name.clone_from(old);
            }
            Some(v)
        })
        .collect())
}

// ------------------------------------------------------------- timeline

#[derive(Deserialize)]
pub(crate) struct TimelineQuery {
    /// A file, a folder, or nothing for the whole repository.
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    since: Option<String>,
}

#[derive(Debug, Serialize)]
struct Person {
    name: String,
    /// Every address this person committed with.
    emails: Vec<String>,
    commits: u32,
    added: u64,
    removed: u64,
    first: i64,
    last: i64,
}

#[derive(Debug, Serialize)]
struct Moment {
    sha: String,
    time: i64,
    subject: String,
    /// Index into `people`.
    who: usize,
    files: usize,
    added: u64,
    removed: u64,
}

#[derive(Debug, Serialize)]
struct Part {
    path: String,
    commits: u32,
    added: u64,
    removed: u64,
    /// Commits by person: index into `people`, how many.
    by: Vec<(usize, u32)>,
    last: i64,
}

#[derive(Default)]
struct Tally {
    commits: u32,
    added: u64,
    removed: u64,
    by: BTreeMap<usize, u32>,
    last: i64,
}

/// One person often commits under several addresses. A full name joins them;
/// a single word (`root`, `admin`) may be anyone, so the address decides there.
fn person_key(name: &str, email: &str) -> String {
    if name.trim().contains(char::is_whitespace) {
        name.trim().to_lowercase()
    } else {
        email.to_lowercase()
    }
}

fn tally(out: &str) -> (Vec<Moment>, Vec<Person>, HashMap<String, Tally>) {
    let mut people: Vec<Person> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    let mut parts: HashMap<String, Tally> = HashMap::new();
    // Older names point to the name the file has now: newest commits come first.
    let mut now: HashMap<String, String> = HashMap::new();
    let mut moments = Vec::new();
    for (head, rest) in records(out) {
        let f: Vec<&str> = head.splitn(5, '\0').collect();
        let [sha, name, email, time, subject] = f[..] else {
            continue;
        };
        let time = time.parse().unwrap_or(0);
        let who = *known.entry(person_key(name, email)).or_insert_with(|| {
            people.push(Person {
                name: name.to_owned(),
                emails: Vec::new(),
                commits: 0,
                added: 0,
                removed: 0,
                first: time,
                last: time,
            });
            people.len() - 1
        });
        let all = touches(rest);
        let added = all.iter().map(|t| t.added).sum();
        let removed = all.iter().map(|t| t.removed).sum();
        if let Some(p) = people.get_mut(who) {
            if !p.emails.iter().any(|e| e.eq_ignore_ascii_case(email)) {
                p.emails.push(email.to_owned());
            }
            p.commits += 1;
            p.added += added;
            p.removed += removed;
            p.first = p.first.min(time);
            p.last = p.last.max(time);
        }
        let files = all.len();
        for t in all {
            let name = now.get(&t.path).cloned().unwrap_or(t.path);
            let at = parts.entry(name.clone()).or_default();
            at.commits += 1;
            at.added += t.added;
            at.removed += t.removed;
            *at.by.entry(who).or_default() += 1;
            at.last = at.last.max(time);
            if let Some(old) = t.old {
                now.insert(old, name);
            }
        }
        moments.push(Moment {
            sha: sha.to_owned(),
            time,
            subject: subject.to_owned(),
            who,
            files,
            added,
            removed,
        });
    }
    (moments, people, parts)
}

pub(crate) fn timeline(repo: &Repo, q: &TimelineQuery) -> R<Value> {
    let path = q.path.as_deref().filter(|p| !p.is_empty());
    let file = path.map(|p| repo.file(p)).transpose()?;
    if repo.head()?.is_none() {
        return Ok(json!({ "commits": [], "people": [], "files": [], "more": false }));
    }
    let count = format!("--max-count={}", TIMELINE + 1);
    let mut args = vec![
        "log",
        "--no-merges",
        "-M",
        "--numstat",
        "-z",
        "--format=%x1e%H%x00%aN%x00%aE%x00%at%x00%s%x1f",
        &count,
    ];
    let since = q.since.as_ref().map(|s| format!("--since={s}"));
    if let Some(s) = &since {
        args.push(s);
    }
    let single = file.as_ref().is_some_and(|f| !f.is_dir());
    if single {
        args.push("--follow");
    }
    args.extend(["HEAD", "--"]);
    let only = path.map(|p| format!(":(literal){p}"));
    args.extend(only.as_deref());
    let out = repo.run(&args)?;
    let (mut moments, people, parts) = tally(&out);
    let more = moments.len() > TIMELINE;
    moments.truncate(TIMELINE);
    let mut files: Vec<Part> = parts
        .into_iter()
        .map(|(path, t)| Part {
            path,
            commits: t.commits,
            added: t.added,
            removed: t.removed,
            by: t.by.into_iter().collect(),
            last: t.last,
        })
        .collect();
    files.sort_by(|a, b| {
        (b.commits, b.added + b.removed)
            .cmp(&(a.commits, a.added + a.removed))
            .then_with(|| a.path.cmp(&b.path))
    });
    // What is gone by now is no part of the repository any more.
    let files: Vec<Part> = files
        .into_iter()
        .filter(|f| repo.root.join(&f.path).symlink_metadata().is_ok())
        .take(FILES)
        .collect();
    Ok(json!({ "commits": moments, "people": people, "files": files, "more": more }))
}

/// Where this repository's pages are: `https://host/owner/name`, from its remote.
pub(crate) fn web(repo: &Repo) -> R<Value> {
    let remotes = repo.run(["remote"])?;
    let mut names: Vec<&str> = remotes.lines().collect();
    // The original of a fork numbers the pull requests that its history names.
    names.sort_by_key(|n| match *n {
        "upstream" => 0,
        "origin" => 1,
        _ => 2,
    });
    let Some(name) = names.first() else {
        return Ok(json!({ "web": null }));
    };
    let url = repo.run(["remote", "get-url", name])?;
    let at = core_git::remote_parts(&url);
    let web = match (&at.host, at.full()) {
        (Some(h), Some(full)) if h.contains('.') => Some(format!("https://{h}/{full}")),
        _ => None,
    };
    // The address without a name or a password somebody wrote into it.
    let clean = at.full().and_then(|full| {
        let origin = core_git::token_origin(&url)
            .or_else(|| at.host.as_ref().map(|h| format!("https://{h}")))?;
        Some(format!("{origin}/{full}"))
    });
    // Branches are pushed to a fork, where there is one.
    let own = if *name == "origin" || !names.contains(&"origin") {
        at.full()
    } else {
        core_git::remote_parts(&repo.run(["remote", "get-url", "origin"])?).full()
    };
    Ok(
        json!({ "web": web, "host": at.host, "remote": name, "repo": at.full(), "url": clean, "pushes": own }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_renames_binaries_and_odd_names() {
        let t = touches(
            "\0\n:100644 100644 a b R090\0old name.txt\0new\tname.txt\0:000000 100644 a b A\0x.png\x002\t1\t\0old name.txt\0new\tname.txt\0-\t-\tx.png\0",
        );
        assert_eq!(
            t,
            [
                Touch {
                    status: "R".into(),
                    old: Some("old name.txt".into()),
                    path: "new\tname.txt".into(),
                    added: 2,
                    removed: 1,
                },
                Touch {
                    status: "A".into(),
                    old: None,
                    path: "x.png".into(),
                    added: 0,
                    removed: 0,
                },
            ]
        );
    }

    #[test]
    fn a_full_name_joins_addresses_and_a_single_word_does_not() {
        assert_eq!(
            person_key("Asha Rao", "a@x.example"),
            person_key("asha rao", "asha@home.example")
        );
        assert_ne!(
            person_key("root", "root@a.example"),
            person_key("root", "root@b.example")
        );
    }
}
