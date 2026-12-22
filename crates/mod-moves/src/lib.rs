//! Built-in module that moves files with their code (northstar §20 FA3,
//! ADR-0051): packages, imports and full names follow, in Java, Kotlin and
//! configuration. It answers with edits; the editor writes them, so a move
//! can be looked at first and undone as one step.
//!
//! - `move.plan {root, moves: [{from, to}], copy?, twins?, texts?}`: paths
//!   inside `root`, files or folders. `twins` takes the same package in the
//!   module's other source folders along (`src/test/java`). `texts` holds
//!   unsaved text by path. Answers `{changes, moves, notes, others}`:
//!   text edits by the path before the move, everything that goes somewhere,
//!   what the person should know, and how many other files change.
//! - `move.uses {root, paths, texts?}`: where other files use what these
//!   declare. Answers `{uses: [{path, line, col, name, text}], files, cut}`.

pub mod plan;
pub mod source;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_index::canonical;
use core_syntax::LineIndex;
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use plan::File;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &["move.plan", "move.uses"];

/// Most files of moved folders that are read.
const MOST_FILES: usize = 20_000;
/// Larger files are no source anyone wrote.
const LARGEST: u64 = 1024 * 1024;
/// Most uses listed; the count goes on.
const MOST_USES: usize = 200;

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
}

#[derive(Debug, Deserialize)]
struct Go {
    from: String,
    to: String,
}

#[derive(Debug, Deserialize)]
struct PlanParams {
    root: PathBuf,
    moves: Vec<Go>,
    #[serde(default)]
    copy: bool,
    #[serde(default)]
    twins: bool,
    #[serde(default)]
    texts: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct UsesParams {
    root: PathBuf,
    paths: Vec<String>,
    #[serde(default)]
    texts: BTreeMap<String, String>,
}

/// A path inside the root; never one that climbs out of it.
fn inside(root: &Path, rel: &str) -> R<PathBuf> {
    let mut out = root.to_path_buf();
    for s in rel.split('/').filter(|s| !s.is_empty()) {
        if s == "." || s == ".." || s.contains('\\') {
            return Err(fail(format!("`{rel}` is not a path in this folder")));
        }
        out.push(s);
    }
    Ok(out)
}

/// The repository a path is in, or the workspace folder.
fn repo_of(path: &Path, root: &Path) -> PathBuf {
    path.ancestors()
        .find(|a| a.join(".git").exists())
        .map_or_else(|| root.to_path_buf(), Path::to_path_buf)
}

fn is_code(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| source::Lang::of(n).is_some())
}

/// Every file below a folder.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> R<()> {
    let list = std::fs::read_dir(dir).map_err(|e| fail(format!("{}: {e}", dir.display())))?;
    for e in list.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            walk(&e.path(), out)?;
        } else if kind.is_file() {
            out.push(e.path());
        }
        if out.len() > MOST_FILES {
            return Err(fail(format!(
                "more than {MOST_FILES} files: move parts of it one by one"
            )));
        }
    }
    Ok(())
}

fn below(path: &Path) -> R<Vec<PathBuf>> {
    if path.is_dir() {
        let mut out = Vec::new();
        walk(path, &mut out)?;
        return Ok(out);
    }
    if path.exists() {
        return Ok(vec![path.to_path_buf()]);
    }
    Err(fail(format!("`{}` does not exist", path.display())))
}

/// The same package in the module's other source folders.
fn twins(from: &Path, to: &Path) -> Vec<(PathBuf, PathBuf)> {
    let find = || -> Option<Vec<(PathBuf, PathBuf)>> {
        let mine = plan::conventional(from)?;
        let rel = from.strip_prefix(&mine).ok()?;
        let to_rel = to.strip_prefix(&mine).ok()?;
        let (set, sets) = (mine.parent()?, mine.parent()?.parent()?);
        if rel.as_os_str().is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for s in std::fs::read_dir(sets).ok()?.flatten() {
            for lang in ["java", "kotlin"] {
                let root = s.path().join(lang);
                let (a, b) = (root.join(rel), root.join(to_rel));
                if (s.path() != set || root != mine) && a.is_dir() && !b.exists() {
                    out.push((a, b));
                }
            }
        }
        out.sort();
        Some(out)
    };
    find().unwrap_or_default()
}

fn read(path: &Path, texts: &HashMap<PathBuf, String>) -> Option<File> {
    let text = match texts.get(path) {
        Some(t) => t.clone(),
        None => {
            if std::fs::metadata(path).ok()?.len() > LARGEST {
                return None;
            }
            std::fs::read_to_string(path).ok()?.replace("\r\n", "\n")
        }
    };
    Some(File {
        path: path.to_path_buf(),
        text,
    })
}

/// The first part of the packages of some files, without those another holds.
fn packages(files: &[File]) -> BTreeSet<String> {
    let all: BTreeSet<String> = files
        .iter()
        .filter_map(|f| {
            let name = f.path.file_name()?.to_str()?;
            Some(source::read(&f.text, source::Lang::of(name)?)?.package)
        })
        .filter(|p| !p.is_empty())
        .collect();
    all.iter()
        .filter(|p| {
            !all.iter()
                .any(|q| q != *p && p.starts_with(q.as_str()) && p[q.len()..].starts_with('.'))
        })
        .cloned()
        .collect()
}

/// Files of a repository that name one of the packages, by the index.
async fn naming(ctx: &ModuleContext, repo: &Path, packages: &BTreeSet<String>) -> R<Vec<PathBuf>> {
    if packages.is_empty() {
        return Ok(Vec::new());
    }
    let any: Vec<String> = packages.iter().map(|p| p.replace('.', r"\.")).collect();
    let found = ctx
        .invoke(
            "search.text",
            json!({
                "roots": [repo], "pattern": format!("(?:{})", any.join("|")),
                "case_sensitive": true, "max_results": 1_000_000, "max_per_file": 1,
            }),
        )
        .await?;
    Ok(found["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let rel = f["path"].as_str()?;
            Some(
                rel.split('/')
                    .fold(PathBuf::from(f["root"].as_str()?), |a, s| a.join(s)),
            )
        })
        .collect())
}

/// The moved files with all that may use them, their unsaved text first.
async fn gather(
    ctx: &ModuleContext,
    root: PathBuf,
    mine: Vec<PathBuf>,
    texts: HashMap<PathBuf, String>,
) -> R<Vec<File>> {
    let texts = Arc::new(texts);
    let (t, m) = (Arc::clone(&texts), mine.clone());
    let (own, near) = blocking(move || {
        let own: Vec<File> = m
            .iter()
            .filter(|p| is_code(p))
            .filter_map(|p| read(p, &t))
            .collect();
        // Beside them: the index may not have what was just made.
        let dirs: BTreeSet<&Path> = own.iter().filter_map(|f| f.path.parent()).collect();
        let near: Vec<PathBuf> = dirs
            .into_iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(|l| l.flatten().map(|e| e.path()))
            .filter(|p| is_code(p))
            .collect();
        Ok((own, near))
    })
    .await?;
    let names = packages(&own);
    let mut paths: BTreeSet<PathBuf> = mine.iter().chain(&near).cloned().collect();
    let repos: BTreeSet<PathBuf> = own.iter().map(|f| repo_of(&f.path, &root)).collect();
    for repo in repos {
        paths.extend(naming(ctx, &repo, &names).await?);
    }
    paths.extend(texts.keys().cloned());
    blocking(move || {
        Ok(paths
            .iter()
            .filter(|p| p.starts_with(&root))
            .filter_map(|p| read(p, &texts))
            .collect())
    })
    .await
}

fn unsaved(root: &Path, texts: BTreeMap<String, String>) -> R<HashMap<PathBuf, String>> {
    texts
        .into_iter()
        .map(|(p, t)| Ok((inside(root, &p)?, t.replace("\r\n", "\n"))))
        .collect()
}

/// A path as the caller knows it: below the root it gave.
fn shown(path: &Path, real: &Path, given: &Path) -> String {
    path.strip_prefix(real)
        .map_or_else(|_| path.to_path_buf(), |r| given.join(r))
        .to_string_lossy()
        .into_owned()
}

async fn plan_moves(ctx: &ModuleContext, q: PlanParams) -> R<Value> {
    let given = q.root;
    let root = canonical(&given);
    let mut dirs: Vec<(PathBuf, PathBuf)> = Vec::new();
    for m in &q.moves {
        let (a, b) = (inside(&root, &m.from)?, inside(&root, &m.to)?);
        if a == root {
            return Err(fail("the workspace folder itself stays where it is"));
        }
        if b != a && b.starts_with(&a) {
            return Err(fail(format!("`{}` cannot go into itself", m.from)));
        }
        if q.twins && !q.copy && a.is_dir() {
            dirs.extend(twins(&a, &b));
        }
        dirs.push((a, b));
    }
    // What goes along with a folder above it needs no move of its own.
    let all = dirs.clone();
    dirs.retain(|(a, _)| !all.iter().any(|(o, _)| o != a && a.starts_with(o)));
    let list = dirs.clone();
    let moved: BTreeMap<PathBuf, PathBuf> = blocking(move || {
        let mut out = BTreeMap::new();
        for (a, b) in &list {
            for f in below(a)? {
                let to = f
                    .strip_prefix(a)
                    .ok()
                    .filter(|r| !r.as_os_str().is_empty())
                    .map_or_else(|| b.clone(), |r| b.join(r));
                out.insert(f, to);
            }
        }
        Ok(out)
    })
    .await?;
    let files = gather(
        ctx,
        root.clone(),
        moved.keys().cloned().collect(),
        unsaved(&root, q.texts)?,
    )
    .await?;
    let copy = q.copy;
    blocking(move || {
        // Another repository gets a build of this one, not its source: code
        // that stays cannot follow there.
        let leaves: HashSet<PathBuf> = moved
            .iter()
            .filter(|(a, b)| is_code(a) && repo_of(a, &root) != repo_of(b, &root))
            .map(|(a, _)| a.clone())
            .collect();
        let alone = copy || !leaves.is_empty();
        let mut p = plan::plan(&files, &moved, &dirs, alone);
        if !copy && !leaves.is_empty() {
            let left: BTreeSet<PathBuf> = plan::uses(&files, &leaves)
                .into_iter()
                .map(|u| u.path)
                .collect();
            if !left.is_empty() {
                p.notes.insert(format!(
                    "{} in the old repository still use what goes to another one.",
                    count(left.len())
                ));
            }
        }
        let by: HashMap<&Path, &str> = files
            .iter()
            .map(|f| (f.path.as_path(), f.text.as_str()))
            .collect();
        let others = p.edits.keys().filter(|f| !moved.contains_key(*f)).count();
        let changes: Vec<Value> = p
            .edits
            .iter()
            .filter_map(|(path, edits)| {
                let text = by.get(path.as_path())?;
                let lines = LineIndex::new(text);
                let at = |b: usize| {
                    let p = lines.pos(text, b);
                    json!({ "line": p.line, "col": p.col })
                };
                // From the end, as the editor applies them one by one.
                let edits: Vec<Value> = edits
                    .iter()
                    .rev()
                    .map(|e| {
                        json!({
                            "range": { "start": at(e.at.start), "end": at(e.at.end) },
                            "text": e.text,
                        })
                    })
                    .collect();
                Some(json!({
                    "kind": "text", "path": shown(path, &root, &given), "edits": edits,
                }))
            })
            .collect();
        let moves: Vec<Value> = dirs
            .iter()
            .map(|(a, b)| json!({ "from": shown(a, &root, &given), "to": shown(b, &root, &given) }))
            .collect();
        Ok(json!({ "changes": changes, "moves": moves, "notes": p.notes, "others": others }))
    })
    .await
}

fn count(n: usize) -> String {
    if n == 1 {
        "1 file".to_owned()
    } else {
        format!("{n} files")
    }
}

async fn find_uses(ctx: &ModuleContext, q: UsesParams) -> R<Value> {
    let given = q.root;
    let root = canonical(&given);
    let paths: Vec<PathBuf> = q.paths.iter().map(|p| inside(&root, p)).collect::<R<_>>()?;
    let mine: Vec<PathBuf> = blocking(move || {
        let mut out = Vec::new();
        for p in &paths {
            out.extend(below(p)?);
        }
        Ok(out)
    })
    .await?;
    let gone: HashSet<PathBuf> = mine.iter().cloned().collect();
    let files = gather(ctx, root.clone(), mine, unsaved(&root, q.texts)?).await?;
    blocking(move || {
        let all = plan::uses(&files, &gone);
        let used: BTreeSet<&PathBuf> = all.iter().map(|u| &u.path).collect();
        let by: HashMap<&Path, &str> = files
            .iter()
            .map(|f| (f.path.as_path(), f.text.as_str()))
            .collect();
        let uses: Vec<Value> = all
            .iter()
            .take(MOST_USES)
            .filter_map(|u| {
                let text = by.get(u.path.as_path())?;
                let p = LineIndex::new(text).pos(text, u.at.start);
                let line = text.lines().nth(usize::try_from(p.line).ok()?)?;
                Some(json!({
                    "path": shown(&u.path, &root, &given), "line": p.line, "col": p.col,
                    "name": u.name, "text": line.trim().chars().take(200).collect::<String>(),
                }))
            })
            .collect();
        Ok(json!({ "uses": uses, "files": used.len(), "cut": all.len() > MOST_USES }))
    })
    .await
}

/// The module.
#[derive(Debug, Default)]
pub struct MovesModule;

impl MovesModule {
    /// The module, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self)
    }
}

#[async_trait]
impl Module for MovesModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.moves".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(5),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:move.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read"]),
                process: false,
                commands: strings(&["search.text"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "move.plan" => plan_moves(ctx, params(p)?).await,
            "move.uses" => find_uses(ctx, params(p)?).await,
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = MovesModule.manifest();
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
    }
}
