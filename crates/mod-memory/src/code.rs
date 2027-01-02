//! Notes against the code (ADR-0144, D-456): a note that names a class, a
//! method or a file remembers where it stood, and is looked up before an agent
//! gets it. Only what was there once can be gone: a class of a library or a
//! word that only looks like a name is never missed. Nothing is deleted here;
//! a note that is set aside comes back with its code.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use plugin_sdk::ModuleContext;
use serde_json::{Value, json};

use crate::book::{Away, Missing};
use crate::note::{Note, Rest, Scope, State};
use crate::place::{Project, Where};
use crate::words::{Named, code_names};
use crate::{Inner, R, fail, held};

/// A message does not wait longer than this to learn of a new name.
const WAIT: Duration = Duration::from_millis(300);
/// A name that Git did not know is asked about again after so long.
const AGAIN: Duration = Duration::from_secs(60);
/// The largest file that is read to see whether a name is still in it.
const MOST: u64 = 1024 * 1024;
/// New files that may be the old one under another name.
const MOST_NEW: usize = 20;

/// What the index knows of some names in a project.
#[derive(Debug, Default, Clone)]
struct Known {
    /// It is indexed; otherwise nothing is known to be gone.
    ready: bool,
    symbols: HashMap<String, Vec<String>>,
    files: HashMap<String, Vec<String>>,
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn stem(path: &str) -> &str {
    let l = last(path);
    l.split_once('.').map_or(l, |(a, _)| a)
}
fn on(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_owned(), |p, s| p.join(s))
}

/// Whether the file that had it still has it. The index may be behind, or the
/// person left the folder out of searches.
fn still_there(root: &Path, r: &Rest) -> bool {
    let at = on(root, &r.file);
    if r.name == r.file || last(&r.file) == r.name {
        return at.exists();
    }
    let small = std::fs::metadata(&at).is_ok_and(|m| m.is_file() && m.len() <= MOST);
    small && std::fs::read_to_string(&at).is_ok_and(|t| has_word(&t, &r.name))
}
fn has_word(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word)
        .any(|(i, w)| !text[..i].ends_with(part) && !text[i + w.len()..].starts_with(part))
}

/// What a look at one note came to.
#[derive(Debug, Default, PartialEq, Eq)]
struct Found {
    rests: Vec<Rest>,
    /// Those of them that are gone and matter.
    gone: Vec<Rest>,
    /// All that it is about is gone.
    aside: bool,
}

/// Compares what a note names with what is there.
fn judge(root: &Path, n: &Note, names: &[(Named, bool)], known: &Known) -> Found {
    let mut out = Found::default();
    // What a note turns down counts only where it is about nothing else:
    // `use PaymentClient, not LegacyClient` holds without the latter.
    let mut turned_down: HashSet<String> = HashSet::new();
    let mut gone: Vec<Rest> = Vec::new();
    for (named, no) in names {
        let name = named.name();
        let old = n.rests_on.iter().find(|r| r.name == name);
        let among = |all: Option<&Vec<String>>, like: &str| {
            let all = all?;
            let same = old
                .filter(|o| all.contains(&o.file))
                .map(|o| o.file.clone());
            same.or_else(|| all.iter().find(|p| stem(p) == like).cloned())
                .or_else(|| all.first().cloned())
        };
        let place = match named {
            Named::Path(p) if on(root, p).exists() => Some(p.clone()),
            // Moved: another folder has a file of this name.
            Named::Path(p) if old.is_some() => among(known.files.get(last(p)), stem(p)),
            Named::Path(_) => None,
            Named::File(f) => among(known.files.get(f), stem(f)),
            Named::Symbol(s) => among(known.symbols.get(s), s),
        };
        let rest = match (place, old) {
            (Some(file), _) => Rest {
                name: name.to_owned(),
                file,
            },
            (None, Some(o)) => {
                if known.ready && !still_there(root, o) {
                    gone.push(o.clone());
                }
                o.clone()
            }
            (None, None) => continue,
        };
        if *no {
            turned_down.insert(rest.name.clone());
        }
        out.rests.push(rest);
    }
    let about: Vec<&Rest> = out
        .rests
        .iter()
        .filter(|r| !turned_down.contains(&r.name))
        .collect();
    let about = if about.is_empty() {
        out.rests.iter().collect()
    } else {
        about
    };
    out.gone = about
        .iter()
        .filter(|r| gone.iter().any(|g| g.name == r.name))
        .map(|r| (*r).clone())
        .collect();
    out.aside = !out.gone.is_empty() && out.gone.len() == about.len();
    out
}

async fn look_up(ctx: &ModuleContext, root: &Path, names: &[String]) -> Option<Known> {
    let q = json!({ "root": root, "names": names });
    let v = match ctx.invoke("search.named", q).await {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!(error = %e, "notes are not looked up in the code");
            return None;
        }
    };
    let all = |k: &str| serde_json::from_value(v[k].clone()).unwrap_or_default();
    Some(Known {
        ready: v["ready"] == true,
        symbols: all("symbols"),
        files: all("files"),
    })
}

/// The files of what a message names, by full path. Nobody waits for an index.
pub(crate) async fn files_of(
    ctx: &ModuleContext,
    root: &Path,
    names: &[(Named, bool)],
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = names
        .iter()
        .filter_map(|(n, _)| match n {
            Named::Path(p) => Some(on(root, p)),
            _ => None,
        })
        .collect();
    let others: Vec<String> = names
        .iter()
        .filter(|(n, _)| !matches!(n, Named::Path(_)))
        .map(|(n, _)| n.name().to_owned())
        .collect();
    if !others.is_empty()
        && let Some(k) = look_up(ctx, root, &others).await
    {
        // A name that stands in many files says nothing about one of them.
        let few = k.symbols.values().chain(k.files.values());
        out.extend(few.filter(|f| f.len() <= 3).flatten().map(|f| on(root, f)));
    }
    out
}

/// How much of a file is in another one, line by line.
fn shared(a: &str, b: &str) -> f64 {
    let lines = |t: &str| -> Vec<String> {
        t.lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| l.len() > 1)
            .collect()
    };
    let (a, b) = (lines(a), lines(b));
    let mut left: HashMap<&str, i32> = HashMap::new();
    for l in &b {
        *left.entry(l).or_default() += 1;
    }
    let mut same = 0_u32;
    for l in &a {
        if let Some(n) = left.get_mut(l.as_str()).filter(|n| **n > 0) {
            *n -= 1;
            same += 1;
        }
    }
    let most = u32::try_from(a.len().max(b.len()).max(1)).unwrap_or(u32::MAX);
    f64::from(same) / f64::from(most)
}

/// Where a file went, as Git has it: with a commit, or not committed yet.
async fn moved(ctx: &ModuleContext, root: &Path, file: &str) -> Option<String> {
    let mut file = file.to_owned();
    // A file may have been moved more than once.
    for _ in 0..3 {
        let to = match moved_now(ctx, root, &file).await {
            Some(to) => to,
            None => moved_before(ctx, root, &file).await?,
        };
        if on(root, &to).exists() {
            return Some(to);
        }
        file = to;
    }
    None
}
async fn moved_now(ctx: &ModuleContext, root: &Path, file: &str) -> Option<String> {
    let s = ctx
        .invoke("git.status", json!({ "root": root }))
        .await
        .ok()?;
    let files = s["files"].as_array()?;
    if let Some(f) = files.iter().find(|f| f["orig_path"] == file) {
        return f["path"].as_str().map(str::to_owned);
    }
    if !files.iter().any(|f| f["path"] == file) {
        return None;
    }
    // Moved on the disk only: Git has a file that is gone and one it does not know.
    let end = file.rsplit_once('.').map(|(_, e)| e)?;
    let q = json!({ "root": root, "rev": "HEAD", "path": file });
    let v = ctx.invoke("git.file", q).await.ok()?;
    let old = v["text"].as_str()?;
    let mut best: Option<(f64, String)> = None;
    let new = files
        .iter()
        .filter(|f| f["untracked"] == true || f["index"] == "A")
        .filter_map(|f| f["path"].as_str())
        .filter(|p| p.rsplit_once('.').is_some_and(|(_, e)| e == end))
        .take(MOST_NEW);
    for p in new {
        let at = on(root, p);
        if std::fs::metadata(&at).map_or(u64::MAX, |m| m.len()) > MOST {
            continue;
        }
        let Ok(text) = tokio::fs::read_to_string(&at).await else {
            continue;
        };
        let alike = shared(&old.replace(stem(file), stem(p)), &text);
        if alike >= 0.5 && best.as_ref().is_none_or(|(b, _)| alike > *b) {
            best = Some((alike, p.to_owned()));
        }
    }
    best.map(|(_, p)| p)
}
async fn moved_before(ctx: &ModuleContext, root: &Path, file: &str) -> Option<String> {
    let q = json!({ "root": root, "path": file, "limit": 1 });
    let v = ctx.invoke("git.history", q).await.ok()?;
    let sha = v["commits"][0]["sha"].as_str()?;
    let q = json!({ "root": root, "rev": sha, "context": 0 });
    let v = ctx.invoke("git.show", q).await.ok()?;
    let to = v["files"]
        .as_array()?
        .iter()
        .find(|f| f["old_path"] == file && f["status"] == "renamed")?;
    to["path"].as_str().map(str::to_owned)
}

/// What has to be said with a note of which something is gone.
pub(crate) fn remark(a: &Away) -> String {
    let all: Vec<String> = a
        .names
        .iter()
        .map(|m| match &m.now {
            Some(now) => format!("`{}` is `{now}` now", m.name),
            None => format!("`{}` is not in the code here any more", m.name),
        })
        .collect();
    all.join(", ")
}

impl Inner {
    /// Looks notes of projects up in their code. Answers with those of which
    /// something is gone; the others are as they say, or cannot be looked up.
    pub(crate) async fn check(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        at: &Where,
        notes: &[Note],
    ) -> R<HashMap<String, Away>> {
        let mut out = HashMap::new();
        for p in at.projects.iter().filter(|p| p.whole) {
            let mine: Vec<(Note, Vec<(Named, bool)>)> = notes
                .iter()
                .filter(|n| n.scope == Scope::Project && !n.holds && p.keys.contains(&n.project))
                .map(|n| (n.clone(), code_names(&n.text)))
                .filter(|(_, names)| !names.is_empty())
                .collect();
            if !mine.is_empty() {
                out.extend(self.check_in(ctx, p, mine).await?);
            }
        }
        Ok(out)
    }

    async fn check_in(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        p: &Project,
        mine: Vec<(Note, Vec<(Named, bool)>)>,
    ) -> R<HashMap<String, Away>> {
        let root = p.root.clone();
        let folder = root.to_string_lossy().into_owned();
        let before: HashMap<String, Away> = self.book(ctx, |b| {
            Ok(mine
                .iter()
                .filter_map(|(n, _)| Some((n.id.clone(), b.away(&n.id, &folder)?.clone())))
                .collect())
        })?;
        let mut names: Vec<String> = mine
            .iter()
            .flat_map(|(_, all)| all)
            .map(|(n, _)| last(n.name()).to_owned())
            .chain(
                before
                    .values()
                    .flat_map(|a| a.names.iter().filter_map(|m| m.now.clone())),
            )
            .collect();
        names.sort();
        names.dedup();
        let Some(known) = look_up(ctx, &root, &names).await else {
            return Ok(before);
        };
        if !known.ready {
            self.index_soon(ctx, &root);
        }
        let (at, k) = (root.clone(), known.clone());
        let found: Vec<(Note, Found)> = tokio::task::spawn_blocking(move || {
            mine.into_iter()
                .map(|(n, names)| {
                    let f = judge(&at, &n, &names, &k);
                    (n, f)
                })
                .collect()
        })
        .await
        .map_err(|e| fail(e.to_string()))?;
        if !known.ready {
            // What was found out before stands until one can look again.
            self.keep_look(ctx, &folder, &found, None)?;
            return Ok(before);
        }
        let there = |now: &str| {
            known.symbols.contains_key(now) || (now.contains(['/', '.']) && on(&root, now).exists())
        };
        let mut away: HashMap<String, Away> = HashMap::new();
        let mut asked: Vec<Rest> = Vec::new();
        for (n, f) in found.iter().filter(|(_, f)| !f.gone.is_empty()) {
            let old = before.get(&n.id);
            let names: Vec<Missing> = f
                .gone
                .iter()
                .map(|r| {
                    let now = old
                        .and_then(|o| o.names.iter().find(|m| m.name == r.name)?.now.clone())
                        .filter(|now| there(now));
                    if now.is_none() && !asked.contains(r) {
                        asked.push(r.clone());
                    }
                    Missing {
                        name: r.name.clone(),
                        now,
                    }
                })
                .collect();
            away.insert(
                n.id.clone(),
                Away {
                    since: old.map_or_else(crate::note::today, |o| o.since.clone()),
                    aside: f.aside,
                    names,
                },
            );
        }
        // A new name that is gone, too, is asked about again.
        let old_news: Vec<String> = before
            .values()
            .flat_map(|a| a.names.iter().filter_map(|m| m.now.clone()))
            .filter(|now| !there(now))
            .collect();
        let renamed = self.renamed(ctx, &root, asked, &old_news).await;
        for a in away.values_mut() {
            a.learn(&renamed);
        }
        self.keep_look(ctx, &folder, &found, Some(&away))?;
        Ok(away)
    }

    /// Keeps what a look came to. Who shows notes is told when that changed.
    fn keep_look(
        &self,
        ctx: &ModuleContext,
        folder: &str,
        found: &[(Note, Found)],
        away: Option<&HashMap<String, Away>>,
    ) -> R<()> {
        let news = self.book(ctx, |b| {
            let mut news = false;
            for (n, f) in found {
                // It may have been changed meanwhile.
                let Some(now) = b.get(&n.id).filter(|now| now.text == n.text).cloned() else {
                    continue;
                };
                if now.rests_on != f.rests {
                    b.put(Note {
                        rests_on: f.rests.clone(),
                        ..now
                    })?;
                }
                if let Some(away) = away {
                    news |= b.set_away(&n.id, folder, away.get(&n.id).cloned());
                }
            }
            Ok(news)
        })?;
        if news {
            Self::changed(ctx)?;
        }
        Ok(())
    }

    /// New names of what is gone. A message waits a moment for them; what
    /// takes longer is there with the next one.
    async fn renamed(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        root: &Path,
        gone: Vec<Rest>,
        old_news: &[String],
    ) -> HashMap<String, String> {
        let key = |r: &Rest| (root.to_owned(), r.name.clone());
        let mut out = HashMap::new();
        let mut look = Vec::new();
        {
            let mut all = held(&self.moved);
            all.retain(|_, (t, now)| {
                t.elapsed() < AGAIN && now.as_ref().is_none_or(|n| !old_news.contains(n))
            });
            for r in gone {
                match all.get(&key(&r)) {
                    Some((_, Some(now))) => {
                        out.insert(r.name.clone(), now.clone());
                    }
                    Some((_, None)) => {}
                    None => {
                        all.insert(key(&r), (Instant::now(), None));
                        look.push(r);
                    }
                }
            }
        }
        if look.is_empty() {
            return out;
        }
        let (me, ctx, root) = (Arc::clone(self), ctx.clone(), root.to_owned());
        let work = tokio::spawn(async move {
            let mut out = HashMap::new();
            for r in look {
                let Some(now) = new_name(&ctx, &root, &r).await else {
                    continue;
                };
                held(&me.moved).insert(
                    (root.clone(), r.name.clone()),
                    (Instant::now(), Some(now.clone())),
                );
                out.insert(r.name, now);
            }
            if !out.is_empty() {
                let folder = root.to_string_lossy().into_owned();
                let news = me.book(&ctx, |b| Ok(b.learn_names(&folder, &out)));
                if news.unwrap_or(false)
                    && let Err(e) = Self::changed(&ctx)
                {
                    tracing::debug!(error = %e, "nobody was told of a new name");
                }
            }
            out
        });
        if let Ok(Ok(more)) = tokio::time::timeout(WAIT, work).await {
            out.extend(more);
        }
        out
    }

    /// The code is indexed for the next message, once.
    fn index_soon(&self, ctx: &ModuleContext, root: &Path) {
        if !held(&self.indexed).insert(root.to_owned()) {
            return;
        }
        let (ctx, root) = (ctx.clone(), root.to_owned());
        tokio::spawn(async move {
            if let Err(e) = ctx.invoke("index.add", json!({ "path": root })).await {
                tracing::debug!(error = %e, "the code of a project could not be indexed");
            }
        });
    }

    /// Looks all notes up that count where one is, for the page.
    pub(crate) async fn check_all(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        roots: &[PathBuf],
    ) -> R<Value> {
        let at = self.at(ctx, roots).await?;
        let notes: Vec<Note> = self.book(ctx, |b| {
            Ok(b.all()
                .filter(|n| n.state == State::On && at.holds(n))
                .cloned()
                .collect())
        })?;
        let away = self.check(ctx, &at, &notes).await?;
        Ok(json!({ "aside": away.values().filter(|a| a.is_aside()).count() }))
    }
}

/// What a class or a file is called now, if Git knows that its file was moved.
async fn new_name(ctx: &ModuleContext, root: &Path, r: &Rest) -> Option<String> {
    let of_file = r.name == r.file || last(&r.file) == r.name;
    // Of a class inside a file of another name nothing can be said.
    if !of_file && stem(&r.file) != r.name {
        return None;
    }
    let to = moved(ctx, root, &r.file).await?;
    if of_file {
        return Some(to);
    }
    let now = stem(&to).to_owned();
    if now == r.name {
        return None;
    }
    let known = look_up(ctx, root, std::slice::from_ref(&now)).await?;
    let in_file = || std::fs::read_to_string(on(root, &to)).is_ok_and(|t| has_word(&t, &now));
    (known.symbols.contains_key(&now) || in_file()).then_some(now)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn known(symbols: &[(&str, &str)]) -> Known {
        Known {
            ready: true,
            symbols: symbols
                .iter()
                .map(|(n, f)| ((*n).to_owned(), vec![(*f).to_owned()]))
                .collect(),
            files: HashMap::new(),
        }
    }
    fn look(root: &Path, text: &str, rests: &[(&str, &str)], k: &Known) -> Found {
        let n = Note {
            text: text.into(),
            rests_on: rests
                .iter()
                .map(|(n, f)| Rest {
                    name: (*n).into(),
                    file: (*f).into(),
                })
                .collect(),
            ..Note::default()
        };
        judge(root, &n, &code_names(text), k)
    }
    fn names(f: &[Rest]) -> Vec<&str> {
        f.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn only_what_was_there_once_can_be_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        let text = "OrderService calls RestTemplate through OrderGateway.sendOrder";
        // Seen for the first time: what the code has is remembered, a library is not.
        let k = known(&[
            ("OrderService", "a/OrderService.java"),
            ("sendOrder", "a/OrderGateway.java"),
        ]);
        let f = look(t, text, &[], &k);
        assert_eq!(names(&f.rests), ["OrderService", "sendOrder"]);
        assert!(f.gone.is_empty() && !f.aside);
        // One of two is gone: told with a remark. Both: set aside.
        let was = [
            ("OrderService", "a/OrderService.java"),
            ("sendOrder", "a/OrderGateway.java"),
        ];
        let f = look(t, text, &was, &known(&[("sendOrder", "a/X.java")]));
        assert_eq!((names(&f.gone), f.aside), (vec!["OrderService"], false));
        // A method that moved is remembered where it is now.
        assert_eq!(f.rests[1].file, "a/X.java");
        let f = look(t, text, &was, &known(&[]));
        assert_eq!((f.gone.len(), f.aside), (2, true));
        assert_eq!(f.rests.len(), 2);
        // An index that is not ready says nothing, and one that is behind is
        // asked twice: the file still has it.
        let f = look(t, text, &was, &Known::default());
        assert!(f.gone.is_empty());
        std::fs::create_dir_all(t.join("a")).unwrap();
        std::fs::write(t.join("a/OrderService.java"), "class OrderService {}").unwrap();
        let f = look(t, text, &was, &known(&[]));
        assert_eq!((names(&f.gone), f.aside), (vec!["sendOrder"], false));
    }

    #[test]
    fn what_a_note_turns_down_may_go() {
        let t = Path::new("/nowhere");
        let was = [("PaymentClient", "P.kt"), ("LegacyClient", "L.kt")];
        let text = "Use PaymentClient, not LegacyClient";
        let f = look(t, text, &was, &known(&[("PaymentClient", "P.kt")]));
        assert!(f.gone.is_empty() && !f.aside, "{f:?}");
        let f = look(t, text, &was, &known(&[("LegacyClient", "L.kt")]));
        assert!(f.aside);
        // About nothing else: then it has nothing to say any more.
        let f = look(t, "Never call LegacyClient", &was[1..], &known(&[]));
        assert!(f.aside);
    }

    #[test]
    fn files_are_looked_for_where_they_are() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        std::fs::create_dir_all(t.join("docs")).unwrap();
        std::fs::write(t.join("docs/start.md"), "x").unwrap();
        let text = "Start with docs/start.md and application-dev.yml";
        let mut k = known(&[]);
        k.files.insert(
            "application-dev.yml".into(),
            vec!["src/main/resources/application-dev.yml".into()],
        );
        let f = look(t, text, &[], &k);
        assert_eq!(names(&f.rests), ["docs/start.md", "application-dev.yml"]);
        std::fs::remove_file(t.join("docs/start.md")).unwrap();
        let was: Vec<(&str, &str)> = f
            .rests
            .iter()
            .map(|r| (r.name.as_str(), r.file.as_str()))
            .collect();
        let f = look(t, text, &was, &known(&[]));
        assert!(f.aside);
        // Moved to another folder is not gone.
        k.files
            .insert("start.md".into(), vec!["guide/start.md".into()]);
        let f = look(t, text, &was, &k);
        assert!(f.gone.is_empty());
    }

    #[test]
    fn the_same_file_under_another_name() {
        let a = "class OrderService {\n  int a;\n  void save() {}\n  void load() {}\n}\n";
        let b = "class PurchaseService {\n  int a;\n  void save() {}\n  void load(int x) {}\n}\n";
        assert!(shared(&a.replace("OrderService", "PurchaseService"), b) > 0.5);
        assert!(shared(a, "class Other {\n  String name;\n}\n") < 0.2);
        assert!(has_word("new OrderService()", "OrderService"));
        assert!(!has_word("new OrderServiceImpl()", "OrderService"));
    }
}
