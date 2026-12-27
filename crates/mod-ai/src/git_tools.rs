//! What agents get of Git beyond the plain looks (ADR-0119): everything the
//! IDE knows of a repository, the local history of files, conflicts, the
//! search for a broken commit, pull requests, and other repositories to look
//! into. What changes history goes through a plan (`git_agent`), which `serve`
//! shows to the person.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::acp::inside;
use crate::does::{Do, name_of, patch, rows, s, short};

type R<T> = Result<T, String>;

/// Repositories whose worktrees are looked up.
const MOST: usize = 30;

/// A repository that is not of the session, and can be looked into.
#[derive(Debug, Clone)]
pub(crate) struct Other {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    branch: String,
    /// Another folder of a repository of the session.
    pub(crate) worktree: bool,
}

/// An act on a pull request, ready to be shown and then done.
#[derive(Debug)]
pub(crate) struct Ready {
    command: &'static str,
    params: Value,
    pub(crate) shown: String,
}

/// Where a repository comes from: its server and owner, out of its settings.
fn owner(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join(".git/config")).ok()?;
    let at = text.split("[remote \"origin\"]").nth(1)?;
    let url = at
        .lines()
        .take_while(|l| !l.starts_with('['))
        .find_map(|l| l.trim().strip_prefix("url")?.trim().strip_prefix('='))?;
    let url = url.trim().trim_end_matches('/').replace(':', "/");
    let (rest, _) = url.rsplit_once('/')?;
    // The server and the owner, whichever way the address is written.
    let mut parts = rest.rsplit('/');
    let owner = parts.next().filter(|o| !o.is_empty())?;
    let host = parts.next()?.rsplit('@').next()?;
    Some(format!("{host}/{owner}").to_lowercase())
}

fn ago(at: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    let min = (now - at).max(0) / 60_000;
    match min {
        0 => "just now".to_owned(),
        1..=119 => format!("{min} min ago"),
        120..=2879 => format!("{} h ago", min / 60),
        _ => format!("{} days ago", min / 1440),
    }
}

/// Lines that went and came, with a little around them.
fn difference(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let first = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let most = a.len().min(b.len()) - first;
    let last = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(most)
        .take_while(|(x, y)| x == y)
        .count();
    if first == a.len() && first == b.len() {
        return "No difference.".to_owned();
    }
    let from = first.saturating_sub(3);
    let mut out = format!("from line {}\n", from + 1);
    for l in &a[from..first] {
        let _ = writeln!(out, " {l}");
    }
    for l in &a[first..a.len() - last] {
        let _ = writeln!(out, "-{l}");
    }
    for l in &b[first..b.len() - last] {
        let _ = writeln!(out, "+{l}");
    }
    let end = b.len() - last;
    for l in b.iter().skip(end).take(3) {
        let _ = writeln!(out, " {l}");
    }
    out
}

fn problem(v: &Value) -> R<()> {
    if v["problem"].is_null() {
        return Ok(());
    }
    let why = s(&v["problem"], "message");
    Err(if why.is_empty() {
        "the server did not answer".to_owned()
    } else {
        why.to_owned()
    })
}

/// The answer of a plan that ran, for the agent.
pub(crate) fn plan_told(p: &Value) -> String {
    let mut out = String::new();
    for step in rows(p, "steps") {
        let _ = writeln!(out, "{}: {}", s(step, "status"), s(step, "title"));
        let r = &step["result"];
        for k in ["sha", "head", "after", "path", "id", "message", "error"] {
            if let Some(v) = r[k].as_str().filter(|v| !v.is_empty()) {
                let _ = writeln!(out, "  {k}: {v}");
            }
        }
    }
    let stop = &p["stop"];
    match s(stop, "kind") {
        "" => {
            let _ = writeln!(out, "The plan is {}.", s(p, "state"));
        }
        "conflicts" | "clashes" => {
            let files: Vec<&str> = rows(stop, "conflicts")
                .iter()
                .filter_map(|c| c.as_str().or_else(|| c["path"].as_str()))
                .collect();
            if files.is_empty() {
                out.push_str("It waits at a commit, as asked. Change what is to be changed, commit it, then `git_plan` with do: continue.\n");
            } else {
                let _ = writeln!(
                    out,
                    "It waits: these files clash: {}. Read both sides with `git_look` conflicts, edit the files, settle each with `git_solve`, then `git_plan` with do: continue; do: abort goes back to before.",
                    files.join(", ")
                );
            }
        }
        "rejected" => out.push_str(
            "It waits: the server has newer commits and did not take the push. Abort this plan, then plan sync and push.\n",
        ),
        "blocked" => {
            let _ = writeln!(
                out,
                "It waits: a rule does not allow this step: {}",
                crate::does::tidy(stop["details"].clone())
            );
        }
        _ => {
            let _ = writeln!(out, "It failed: {}. Nothing after this step ran.", s(stop, "message"));
        }
    }
    short(out)
}

/// What a step asks that the plan did not say, for the person.
pub(crate) fn plan_asks(stop: &Value) -> String {
    let d = &stop["details"];
    if let Some(b) = d["protected"].as_str() {
        return format!("The branch {b} is protected. Do it all the same?");
    }
    if let Some(r) = d["reason"].as_str() {
        return r.to_owned();
    }
    let lose = &d["will_lose"];
    let mut out = String::new();
    for (key, says) in [
        ("remote_commits", "The server would lose these commits:"),
        ("commits", "These commits would be on no branch any more:"),
        ("files", "These files would lose their changes:"),
        ("resolved_files", "What was settled in these files is lost:"),
    ] {
        let l = rows(lose, key);
        if l.is_empty() {
            continue;
        }
        let _ = writeln!(out, "{says}");
        for x in l.iter().take(20) {
            let name = x.as_str().or_else(|| x["subject"].as_str());
            let _ = writeln!(
                out,
                "- {}",
                name.or_else(|| x["path"].as_str()).unwrap_or("?")
            );
        }
        if l.len() > 20 {
            let _ = writeln!(out, "- and {} more", l.len() - 20);
        }
    }
    if out.is_empty() {
        "Something would be lost by this step. Do it all the same?".to_owned()
    } else {
        out.trim_end().to_owned()
    }
}

/// The steps as text, where they cannot be drawn.
pub(crate) fn plan_says(p: &Value) -> String {
    let mut out = s(p, "summary").to_owned();
    for (i, step) in rows(p, "steps").iter().enumerate() {
        let _ = write!(out, "\n{}. {}", i + 1, s(step, "title"));
        for c in rows(step, "shown").iter().filter_map(Value::as_str) {
            let _ = write!(out, "\n   {c}");
        }
    }
    out
}

impl Do<'_> {
    /// The repositories in the folders of the session.
    fn repos(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for r in &self.roots {
            for p in crate::files::repos(r) {
                if !out.contains(&p) && out.len() < MOST {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Repositories besides those of the session: other worktrees of the same
    /// ones, those of the same workspace, and those beside them from the same
    /// owner on the same server.
    pub(crate) async fn others(&self) -> Vec<Other> {
        let own = self.repos();
        let mut out: Vec<Other> = Vec::new();
        let mut add = |path: PathBuf, branch: &str, worktree: bool| {
            let known = |p: &Path| self.roots.iter().any(|r| p.starts_with(r));
            if path.is_dir() && !known(&path) && !out.iter().any(|o| o.path == path) {
                out.push(Other {
                    name: name_of(&path),
                    path,
                    branch: branch.to_owned(),
                    worktree,
                });
            }
        };
        for r in &own {
            if let Ok(v) = self.ask("git.worktrees", json!({ "root": r })).await {
                for w in rows(&v, "worktrees") {
                    add(PathBuf::from(s(w, "path")), s(w, "branch"), true);
                }
            }
        }
        for r in &own {
            let sql = "SELECT DISTINCT o.path, o.branch FROM workspace_worktrees w
                       JOIN workspace_worktrees o ON o.ws = w.ws WHERE w.path = ?1";
            // Without that module there are no workspaces.
            for w in self
                .ctx
                .query(sql, vec![json!(r)])
                .await
                .unwrap_or_default()
            {
                add(PathBuf::from(s(&w, "path")), s(&w, "branch"), false);
            }
        }
        for r in own.iter().take(4) {
            let (Some(from), Some(beside)) = (owner(r), r.parent()) else {
                continue;
            };
            for p in crate::files::repos(beside) {
                if owner(&p).as_ref() == Some(&from) {
                    add(p, "", false);
                }
            }
        }
        out
    }

    /// The repository that `project` means, when it is not one of the session.
    pub(crate) async fn other(&self) -> Option<Other> {
        let want = self.text("project");
        if want.is_empty() || self.root().is_ok() {
            return None;
        }
        self.others().await.into_iter().find(|o| {
            o.path == Path::new(want) || o.name == want || (o.worktree && o.branch == want)
        })
    }

    async fn repositories(&self) -> R<String> {
        let mut out = String::from("In this session:\n");
        for r in self.repos() {
            let git = self.ask("git.status", json!({ "root": r })).await?;
            let _ = writeln!(
                out,
                "- {} on {}: {}, {} changed",
                name_of(&r),
                git["branch"].as_str().unwrap_or("no branch"),
                r.display(),
                rows(&git, "files").len()
            );
        }
        let others = self.others().await;
        for (worktree, head) in [
            (true, "Other worktrees of these, to read with `project`:"),
            (
                false,
                "Others that belong to them, to read with `project`; the person is asked once:",
            ),
        ] {
            let l: Vec<&Other> = others.iter().filter(|o| o.worktree == worktree).collect();
            if l.is_empty() {
                continue;
            }
            let _ = writeln!(out, "{head}");
            for o in l {
                let on = if o.branch.is_empty() {
                    String::new()
                } else {
                    format!(" on {}", o.branch)
                };
                let _ = writeln!(out, "- {}{on}: {}", o.name, o.path.display());
            }
        }
        Ok(short(out))
    }

    pub(crate) async fn git_look(&self) -> R<String> {
        let what = self.text("what");
        if what == "repositories" {
            return self.repositories().await;
        }
        let root = self.root()?;
        let q = json!({ "root": root });
        let commit = self.text("commit");
        let named = || {
            if commit.is_empty() {
                Err(format!("`{what}` needs `commit`"))
            } else {
                Ok(commit)
            }
        };
        let command = match what {
            "state" => "git.state",
            "branches" => "git.branches",
            "aside" => "git.kept",
            "tags" => "git.tags",
            "worktrees" => "git.worktrees",
            "reflog" => "git.reflog",
            "submodules" => "git.submodules",
            "undo" => {
                let q = json!({ "root": root, "limit": self.limit(30) });
                return Ok(Self::told(self.ask("git.ops", q).await?));
            }
            "holds" => {
                let q = json!({ "root": root, "rev": named()? });
                return Ok(Self::told(self.ask("git.containing", q).await?));
            }
            "rules" => {
                let (rules, who) = tokio::join!(
                    self.ask("git.commit_rules", q.clone()),
                    self.ask("git.identity.check", q)
                );
                return Ok(Self::told(
                    json!({ "commit_messages": rules?, "identity": who.ok() }),
                ));
            }
            "conflicts" => return self.conflicts(&root).await,
            "file" => return self.file_at(&root).await,
            "rebase" => {
                let onto = named()?;
                let list = json!({ "root": root, "rev": format!("{onto}..HEAD"), "limit": 100 });
                let log = self.ask("git.log", list).await?;
                let todo: Vec<Value> = rows(&log, "commits")
                    .iter()
                    .rev()
                    .filter(|c| rows(c, "parents").len() < 2)
                    .map(|c| json!({ "action": "pick", "sha": c["sha"] }))
                    .collect();
                if todo.is_empty() {
                    return Ok(format!("There is nothing to bring onto {onto}."));
                }
                let q = json!({ "root": root, "onto": onto, "todo": todo });
                return Ok(Self::told(self.ask("git.rebase.preview", q).await?));
            }
            other => return Err(format!("unknown `{other}`")),
        };
        Ok(Self::told(self.ask(command, q).await?))
    }

    /// Files that clash; one of them with all its sides.
    async fn conflicts(&self, root: &Path) -> R<String> {
        let mut v = self.ask("git.conflicts", json!({ "root": root })).await?;
        let file = self.text("file");
        if let Some(l) = v["files"].as_array_mut() {
            if file.is_empty() {
                for f in l.iter_mut().filter_map(Value::as_object_mut) {
                    f.retain(|k, _| matches!(k.as_str(), "path" | "kind" | "binary"));
                }
            } else {
                l.retain(|f| f["path"] == file);
                if l.is_empty() {
                    return Err(format!("`{file}` does not clash"));
                }
            }
        }
        Ok(Self::told(v))
    }

    /// A file as a commit, branch or tag has it, or as it lies there now.
    async fn file_at(&self, root: &Path) -> R<String> {
        let file = self.text("file");
        if file.is_empty() {
            return Err("`file` is missing".to_owned());
        }
        let rev = self.text("commit");
        if rev.is_empty() {
            let p = inside(root, &root.join(file), true)?;
            return std::fs::read_to_string(&p)
                .map(short)
                .map_err(|e| format!("{file}: {e}"));
        }
        let q = json!({ "root": root, "rev": rev, "path": file });
        let v = self.ask("git.file", q).await?;
        match v["text"].as_str() {
            Some(t) => Ok(short(t.to_owned())),
            None if v["exists"] == true => Err(format!("{file} is not a text")),
            None => Err(format!("{rev} has no {file}")),
        }
    }

    /// Settles a file that clashes.
    pub(crate) async fn git_solve(&self) -> R<String> {
        let root = self.root()?;
        let file = self.text("file");
        let how = self.text("how");
        let q = match how {
            "reopen" => json!({ "root": root, "path": file }),
            "solved" => {
                let p = inside(&root, &root.join(file), true)?;
                let text = std::fs::read_to_string(&p).map_err(|e| format!("{file}: {e}"))?;
                if text
                    .lines()
                    .any(|l| l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> "))
                {
                    return Err(format!("{file} still has marks of the conflict"));
                }
                json!({ "root": root, "path": file, "text": text, "expect": text })
            }
            side => json!({ "root": root, "path": file, "take": side }),
        };
        let command = if how == "reopen" {
            "git.reopen"
        } else {
            "git.resolve"
        };
        self.ask(command, q).await?;
        let v = self.ask("git.status", json!({ "root": root })).await?;
        let left: Vec<&str> = rows(&v, "files")
            .iter()
            .filter(|f| f["conflicted"] == true)
            .map(|f| s(f, "path"))
            .collect();
        Ok(if left.is_empty() {
            "No file clashes any more. Go on with `git_plan`, do: continue.".to_owned()
        } else {
            format!("Still to settle: {}", left.join(", "))
        })
    }

    /// The search for the commit that broke something.
    pub(crate) async fn git_bisect(&self) -> R<String> {
        let root = self.root()?;
        let v = match self.text("how") {
            "start" => {
                let good = self.text("good");
                if good.is_empty() {
                    return Err("`good` is missing: a commit where it still worked".to_owned());
                }
                let q = json!({ "root": root, "good": good, "bad": self.given("bad") });
                self.ask("git.bisect.start", q).await?
            }
            "stop" => self.ask("git.bisect.stop", json!({ "root": root })).await?,
            verdict => {
                let q = json!({ "root": root, "verdict": verdict });
                self.ask("git.bisect.mark", q).await?
            }
        };
        Ok(Self::told(v))
    }

    // --- local history -------------------------------------------------------

    pub(crate) async fn local_history(&self) -> R<String> {
        let id = || {
            self.number("id")
                .ok_or_else(|| "`id` is missing: the number of a version".to_owned())
        };
        let what = self.text("what");
        if matches!(what, "version" | "change") {
            let q = json!({ "id": id()?, "previous": what == "change" });
            let v = self.ask("localhistory.version", q).await?;
            let text = v["text"].as_str();
            return Ok(match (what, text) {
                (_, None) => "The file was not there then, or is not a text.".to_owned(),
                ("version", Some(t)) => short(t.to_owned()),
                (_, Some(t)) => short(difference(s(&v["previous"], "text"), t)),
            });
        }
        let root = self.root()?;
        let file = self.text("file");
        // One that was deleted is looked for as well.
        let path = if file.is_empty() {
            root.clone()
        } else {
            inside(&root, &root.join(file), false)?
        };
        let command = if what == "deleted" {
            "localhistory.deleted"
        } else {
            "localhistory.timeline"
        };
        let q = json!({ "path": path, "limit": self.limit(40) });
        let v = self.ask(command, q).await?;
        let mut out = String::new();
        for l in rows(&v, "labels") {
            let _ = writeln!(
                out,
                "label “{}”, {}",
                s(l, "name"),
                ago(l["at"].as_i64().unwrap_or(0))
            );
        }
        for x in rows(&v, "versions") {
            let what = x["what"].as_str().unwrap_or_else(|| s(x, "cause"));
            let gone = if x["gone"] == true {
                ", gone from then on"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "id {}: {}, {}, {what}{gone}",
                x["id"],
                ago(x["at"].as_i64().unwrap_or(0)),
                self.shown(s(x, "path")),
            );
        }
        Ok(if out.is_empty() {
            "The local history has nothing of it.".to_owned()
        } else {
            short(out)
        })
    }

    pub(crate) async fn local_history_restore(&self) -> R<String> {
        let (root, rel) = {
            let root = self.root()?;
            let file = self.text("file");
            let p = inside(&root, &root.join(file), false)?;
            let rel = p.strip_prefix(&root).unwrap_or(&p).to_string_lossy();
            (root.clone(), rel.replace('\\', "/"))
        };
        if rel.is_empty() {
            return Err("name one file".to_owned());
        }
        let q = json!({ "id": self.number("id") });
        let v = self.ask("localhistory.version", q).await?;
        let Some(text) = v["text"].as_str() else {
            return Err("the file was not there then, or is not a text".to_owned());
        };
        let act = json!({ "root": root, "path": rel, "text": text,
                          "what": "Brought back from the local history" });
        self.ask("file.write", act).await?;
        Ok(format!(
            "{rel} is as it was then. What it was before is in the local history as well."
        ))
    }

    // --- pull requests -------------------------------------------------------

    /// The commits a review is about; they are fetched when they are not here.
    async fn pull_at(&self, root: &Path, number: u64) -> R<(Value, Value)> {
        let v = self
            .ask("pulls.get", json!({ "root": root, "number": number }))
            .await?;
        problem(&v)?;
        let p = v["pull"].clone();
        let q =
            json!({ "root": root, "number": number, "base": p["base"], "base_sha": p["base_sha"] });
        let at = self.ask("git.fetch.pull", q).await?;
        if at["head"].is_null() {
            return Err(format!(
                "its commits could not be fetched: {}",
                crate::does::tidy(at)
            ));
        }
        Ok((p, at))
    }

    /// The changes of a pull request, without its branch in one's own folder.
    pub(crate) async fn pull_changes(&self, number: u64) -> R<String> {
        let root = self.root()?;
        let (_, at) = self.pull_at(&root, number).await?;
        let q = json!({ "root": root, "from": at["from"], "to": at["head"], "path": self.given("file") });
        let v = self.ask("git.diff", q).await?;
        Ok(short(patch(rows(&v, "files"))))
    }

    /// Writes a part of a review. It waits in the IDE; nothing is sent.
    pub(crate) async fn pull_note(&self) -> R<String> {
        let root = self.root()?;
        let number = self.number("number").ok_or("`number` is missing")?;
        let text = self.text("text");
        let kind = self.text("kind");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = format!("agent-{stamp}");
        let item = match kind {
            "summary" => json!({ "kind": "summary", "id": "summary", "body": text }),
            "reply" => {
                let thread = self.text("thread");
                if thread.is_empty() {
                    return Err("a reply needs `thread`, from `pull_requests`".to_owned());
                }
                json!({ "kind": "reply", "id": id, "thread": thread, "body": text })
            }
            _ => {
                let from = self.number("line").ok_or("a comment needs `line`")?;
                let to = self.number("to").unwrap_or(from);
                let path = self.text("file");
                if path.is_empty() {
                    return Err("a comment needs `file`".to_owned());
                }
                let (_, at) = self.pull_at(&root, number).await?;
                let old = self.yes("old");
                let sha = if old { &at["from"] } else { &at["head"] };
                let q = json!({ "root": root, "rev": sha, "path": path });
                let v = self.ask("git.file", q).await?;
                let all: Vec<&str> = s(&v, "text").lines().collect();
                let n = |x: u64| usize::try_from(x).unwrap_or(usize::MAX);
                let Some(quote) = n(from)
                    .checked_sub(1)
                    .and_then(|a| all.get(a..n(to)))
                    .filter(|l| !l.is_empty())
                else {
                    return Err(format!("{path} has no such lines there"));
                };
                json!({
                    "kind": "comment", "id": id, "path": path, "side": if old { "old" } else { "new" },
                    "from": from, "to": to, "sha": sha, "body": text,
                    "suggestion": self.given("suggestion"), "quote": quote.join("\n"),
                })
            }
        };
        // One summary there is: what the person had is not lost without a word.
        let was = if kind == "summary" {
            let q = json!({ "root": root, "number": number });
            let v = self.ask("pulls.threads", q).await.unwrap_or_default();
            rows(&v, "drafts")
                .iter()
                .find(|d| d["kind"] == "summary")
                .map(|d| {
                    format!(
                        " It takes the place of this summary; tell the person: {}",
                        s(d, "body")
                    )
                })
        } else {
            None
        };
        let q = json!({ "root": root, "number": number, "item": item });
        self.ask("pulls.draft.save", q).await?;
        Ok("It waits in the review of the person, who can change it. Nothing is sent before `pull_request_act` with do: review.".to_owned() + &was.unwrap_or_default())
    }

    /// Reads what an act needs and says all of it for the person.
    pub(crate) async fn pull_ready(&self) -> R<Ready> {
        let root = self.root()?;
        let act = self.text("do");
        if act == "open" {
            return self.pull_new(&root).await;
        }
        if matches!(act, "resolve" | "unresolve") {
            let thread = self.text("thread");
            if thread.is_empty() {
                return Err("`thread` is missing".to_owned());
            }
            return Ok(Ready {
                command: "pulls.thread.resolve",
                params: json!({ "root": root, "thread": thread, "resolved": act == "resolve" }),
                shown: if act == "resolve" {
                    "Mark a discussion of the pull request as resolved".to_owned()
                } else {
                    "Open a resolved discussion of the pull request again".to_owned()
                },
            });
        }
        let number = self.number("number").ok_or("`number` is missing")?;
        let which = json!({ "root": root, "number": number });
        if act == "rerun" {
            let run = self
                .number("run")
                .ok_or("`run` is missing: the run of the checks, from `pull_requests`")?;
            return Ok(Ready {
                command: "pulls.checks.rerun",
                params: json!({ "root": root, "run": run }),
                shown: format!("Run the failed checks of #{number} again"),
            });
        }
        if act == "review" {
            return self.pull_review(&root, number).await;
        }
        let stands = self.ask("pulls.merge.plan", which).await?;
        problem(&stands)?;
        let head = &stands["head"];
        if !act.starts_with("merge") {
            let says = match act {
                "ready" => "Say that it is ready for review",
                "draft" => "Make it a draft again",
                "close" => "Close it without a merge",
                "reopen" => "Open it again",
                _ => "Bring the newest of its base into it",
            };
            return Ok(Ready {
                command: "pulls.change",
                params: json!({ "root": root, "number": number, "head": head, "to": act }),
                shown: format!("Pull request #{number}: {says}"),
            });
        }
        let later = act == "merge_later";
        if !later && stands["queue"] != true && stands["now"] != true {
            return Err(format!("it cannot be merged now: {}", s(&stands, "why")));
        }
        let how = match self.text("how") {
            "" => s(&stands, "usual"),
            h => h,
        };
        if !rows(&stands, "ways").iter().any(|w| w == how) {
            return Err(format!(
                "the repository does not allow `{how}`: {}",
                stands["ways"]
            ));
        }
        let texts = &stands["texts"][how];
        let or = |k: &str, own: &str| match self.text(own) {
            "" => s(texts, k).to_owned(),
            t => t.to_owned(),
        };
        let (title, body) = (or("title", "title"), or("body", "text"));
        let mut shown = format!(
            "{} pull request #{number}, {} into {}, by {how}",
            if later {
                "Merge, once the rules allow it,"
            } else {
                "Merge"
            },
            s(&stands, "branch"),
            s(&stands, "base"),
        );
        if let Some(why) = stands["why"].as_str() {
            let _ = write!(shown, "\n{why}");
        }
        if self.yes("delete_branch") {
            shown.push_str("\nThe branch on the server is deleted.");
        }
        if how != "rebase" {
            let _ = write!(shown, "\n\n{title}\n\n{body}");
        }
        Ok(Ready {
            command: "pulls.merge",
            params: json!({ "root": root, "number": number, "head": head, "how": how, "title": title,
                            "body": body, "later": later, "delete_branch": self.yes("delete_branch") }),
            shown,
        })
    }

    async fn pull_new(&self, root: &Path) -> R<Ready> {
        let title = self.text("title");
        if title.is_empty() {
            return Err("a pull request needs `title`".to_owned());
        }
        let git = self.ask("git.status", json!({ "root": root })).await?;
        let branch = git["branch"].as_str().ok_or("no branch is checked out")?;
        if git["upstream"].is_null() || git["ahead"].as_u64() > Some(0) {
            return Err(format!(
                "{branch} is not pushed as it is here; push it first"
            ));
        }
        let v = self
            .ask("pulls.new", json!({ "root": root, "branch": branch }))
            .await?;
        problem(&v)?;
        let base = match self.text("base") {
            "" => s(&v, "default"),
            b => b,
        };
        if base == branch {
            return Err(format!("{branch} cannot be merged into itself"));
        }
        if let Some(p) = rows(&v, "there").iter().find(|p| p["base"] == base) {
            return Err(format!(
                "there is one already: #{} {}",
                p["number"],
                s(p, "url")
            ));
        }
        let ids = |arg: &str, list: &str, by: &str| -> R<Vec<Value>> {
            let want = self.given(arg).and_then(Value::as_array).cloned();
            want.into_iter()
                .flatten()
                .map(|w| {
                    let one = rows(&v, list).iter().find(|x| x[by] == w);
                    one.map(|x| x["id"].clone())
                        .ok_or_else(|| format!("the server does not know {w} among `{arg}`"))
                })
                .collect()
        };
        let (reviewers, labels) = (
            ids("reviewers", "people", "login")?,
            ids("labels", "labels", "name")?,
        );
        let mut shown = format!(
            "Open a {}pull request in {}: {branch} into {base}\n\n{title}\n\n{}",
            if self.yes("draft") { "draft " } else { "" },
            s(&v, "repo"),
            self.text("text")
        );
        for (says, arg) in [("Reviewers", "reviewers"), ("Labels", "labels")] {
            let l: Vec<&str> = self
                .given(arg)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if !l.is_empty() {
                let _ = write!(shown, "\n\n{says}: {}", l.join(", "));
            }
        }
        Ok(Ready {
            command: "pulls.open",
            params: json!({ "root": root, "branch": branch, "head": git["head"], "base": base,
                            "title": title, "body": self.text("text"), "draft": self.yes("draft"),
                            "reviewers": reviewers, "labels": labels }),
            shown,
        })
    }

    /// The whole review as it waits, the person's own words in it included.
    async fn pull_review(&self, root: &Path, number: u64) -> R<Ready> {
        let verdict = match self.text("verdict") {
            "" => "comment",
            v => v,
        };
        let (p, at) = self.pull_at(root, number).await?;
        let mut q = json!({ "root": root, "number": number, "head": at["head"], "from": at["from"],
                            "verdict": verdict });
        let plan = self.ask("pulls.review.plan", q.clone()).await?;
        if let Some(why) = plan["problems"][0].as_str() {
            return Err(why.to_owned());
        }
        q["stamp"] = plan["stamp"].clone();
        let mut shown = format!(
            "Send a review of #{number}, {}: {}",
            s(&p, "title"),
            match verdict {
                "approve" => "approve it",
                "request_changes" => "ask for changes",
                _ => "comments only",
            }
        );
        let body = s(&plan, "body");
        if !body.is_empty() {
            let _ = write!(shown, "\n\n{body}");
        }
        for t in rows(&plan, "threads") {
            let c = &t["send"];
            let _ = write!(
                shown,
                "\n\n{}:{}\n{}",
                s(c, "path"),
                c["line"],
                s(c, "body")
            );
        }
        for r in rows(&plan, "replies") {
            let _ = write!(shown, "\n\nReply\n{}", s(r, "body"));
        }
        Ok(Ready {
            command: "pulls.review.send",
            params: q,
            shown,
        })
    }

    pub(crate) async fn pull_do(&self, r: Ready) -> R<String> {
        let v = self.ask(r.command, r.params).await?;
        problem(&v)?;
        Ok(Self::told(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_shows_only_what_differs() {
        let d = difference("a\nb\nc\nd\n", "a\nx\nc\nd\n");
        assert_eq!(d, "from line 1\n a\n-b\n+x\n c\n d\n");
        assert_eq!(difference("a\n", "a\n"), "No difference.");
        assert!(difference("a\na\n", "a\n").contains("-a"));
        assert!(difference("", "a\n").contains("+a"));
    }

    #[test]
    fn the_owner_is_read_from_any_address() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join(".git")).unwrap();
        for url in [
            "https://git.example.com/Team/shop.git",
            "git@git.example.com:team/shop.git",
            "ssh://git@git.example.com/team/shop",
        ] {
            let text = format!("[core]\n[remote \"origin\"]\n\turl = {url}\n[branch \"main\"]\n");
            std::fs::write(tmp.path().join(".git/config"), text).unwrap();
            assert_eq!(owner(tmp.path()).as_deref(), Some("git.example.com/team"));
        }
    }
}
