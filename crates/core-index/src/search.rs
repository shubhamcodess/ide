//! Text, symbol and file search over registered worktrees.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Instant;

use core_syntax::SymbolKind;
use serde::{Deserialize, Serialize};

use crate::glob::Globs;
use crate::oid::Oid;
use crate::view::View;
use crate::{IndexError, Indexer, Pool, fuzzy, plan, r};

/// A text search request.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct TextQuery {
    /// Pattern: a regular expression, or literal text when `literal`.
    pub pattern: String,
    /// Treat the pattern as plain text.
    pub literal: bool,
    /// Match case exactly.
    pub case_sensitive: bool,
    /// Match whole words only.
    pub whole_word: bool,
    /// Only paths matching one of these globs (all when empty).
    pub include: Vec<String>,
    /// Skip paths matching any of these globs.
    pub exclude: Vec<String>,
    /// Stop after this many matches in total.
    pub max_results: usize,
    /// Most matches reported per file.
    pub max_per_file: usize,
}

impl Default for TextQuery {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            literal: false,
            case_sensitive: false,
            whole_word: false,
            include: Vec::new(),
            exclude: Vec::new(),
            max_results: 2000,
            max_per_file: 100,
        }
    }
}

/// One matching line.
#[derive(Debug, Clone, Serialize)]
pub struct LineMatch {
    /// Line (0-based).
    pub line: u32,
    /// Start column (UTF-16).
    pub col: u32,
    /// End column (UTF-16, on the same line; clipped at the line end).
    pub end_col: u32,
    /// The line's text, cut at 300 characters.
    pub text: String,
}

/// Matches in one file.
#[derive(Debug, Clone, Serialize)]
pub struct FileMatches {
    /// Worktree root.
    pub root: PathBuf,
    /// Path relative to the root.
    pub path: String,
    /// Matches, in order.
    pub matches: Vec<LineMatch>,
}

/// Text search results.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TextResults {
    /// Files with matches, by root then path.
    pub files: Vec<FileMatches>,
    /// Matches reported.
    pub total: usize,
    /// Whether limits cut the results short.
    pub truncated: bool,
    /// Files the index could not rule out (before reading them).
    pub candidates: usize,
    /// Wall time.
    pub elapsed_ms: u64,
}

/// A place in a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Location {
    /// Worktree root.
    pub root: PathBuf,
    /// Path relative to the root.
    pub path: String,
    /// Line (0-based).
    pub line: u32,
    /// Start column (UTF-16).
    pub col: u32,
    /// End column (UTF-16).
    pub end_col: u32,
}

/// A symbol search hit; the same declaration in several worktrees is one
/// hit with several locations.
#[derive(Debug, Clone, Serialize)]
pub struct SymbolHit {
    /// Name.
    pub name: String,
    /// Kind.
    pub kind: SymbolKind,
    /// Fully qualified name.
    pub fqn: String,
    /// Enclosing types.
    pub container: String,
    /// Package.
    pub package: String,
    /// Detail.
    pub detail: String,
    /// Language id.
    pub lang: String,
    /// Rank (higher is better).
    pub score: i32,
    /// Where it is declared.
    pub locations: Vec<Location>,
}

/// A file finder hit.
#[derive(Debug, Clone, Serialize)]
pub struct FileHit {
    /// Worktree root.
    pub root: PathBuf,
    /// Path relative to the root.
    pub path: String,
    /// Rank (higher is better).
    pub score: i32,
}

const LINE_CAP: usize = 300;

/// One content to read, with every (root, path) that has it.
type Job = ((String, Oid), Vec<(PathBuf, String)>);

fn utf16_len(s: &[u8]) -> u32 {
    let n: usize = String::from_utf8_lossy(s)
        .chars()
        .map(char::len_utf16)
        .sum();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Matches of `re` in `content`, at most `cap`.
fn matches_in(re: &regex::bytes::Regex, content: &[u8], cap: usize) -> Vec<LineMatch> {
    let mut out = Vec::new();
    let mut line = 0u32;
    let mut line_start = 0usize;
    let mut scanned = 0usize;
    for m in re.find_iter(content) {
        if m.start() == m.end() && m.start() > 0 && m.start() == content.len() {
            break;
        }
        let Some(gap) = content.get(scanned..m.start()) else {
            break;
        };
        for (i, b) in gap.iter().enumerate() {
            if *b == b'\n' {
                line += 1;
                line_start = scanned + i + 1;
            }
        }
        scanned = m.start();
        let line_end = content
            .get(line_start..)
            .and_then(|rest| rest.iter().position(|b| *b == b'\n'))
            .map_or(content.len(), |p| line_start + p);
        let text_bytes = content.get(line_start..line_end).unwrap_or_default();
        let text_bytes = text_bytes.strip_suffix(b"\r").unwrap_or(text_bytes);
        let col = utf16_len(content.get(line_start..m.start()).unwrap_or_default());
        let end = m.end().min(line_end);
        let end_col = utf16_len(content.get(line_start..end).unwrap_or_default());
        let text: String = String::from_utf8_lossy(text_bytes)
            .chars()
            .take(LINE_CAP)
            .collect();
        out.push(LineMatch {
            line,
            col,
            end_col,
            text,
        });
        if out.len() >= cap {
            break;
        }
    }
    out
}

/// Builds the regex for a query.
pub(crate) fn compile(
    q: &TextQuery,
) -> Result<(regex::bytes::Regex, regex_syntax::hir::Hir), IndexError> {
    if q.pattern.is_empty() {
        return Err(IndexError::BadPattern("empty pattern".to_owned()));
    }
    let mut pat = if q.literal {
        regex::escape(&q.pattern)
    } else {
        q.pattern.clone()
    };
    if q.whole_word {
        pat = format!(r"\b(?:{pat})\b");
    }
    let flags = if q.case_sensitive { "(?m)" } else { "(?mi)" };
    let pat = format!("{flags}{pat}");
    let re = regex::bytes::RegexBuilder::new(&pat)
        .size_limit(20 * 1024 * 1024)
        .build()
        .map_err(|e| IndexError::BadPattern(e.to_string()))?;
    let hir = regex_syntax::ParserBuilder::new()
        .utf8(false)
        .build()
        .parse(&pat)
        .map_err(|e| IndexError::BadPattern(e.to_string()))?;
    Ok((re, hir))
}

impl Indexer {
    /// Searches file contents of the given worktrees (all when empty).
    ///
    /// # Errors
    /// [`IndexError::BadPattern`].
    pub fn search_text(&self, q: &TextQuery, roots: &[PathBuf]) -> Result<TextResults, IndexError> {
        let t = Instant::now();
        let (re, hir) = compile(q)?;
        let plan = plan::plan(&hir);
        let include = Globs::new(&q.include);
        let exclude = Globs::new(&q.exclude);
        let scope = self.scope(roots);

        // Unique contents to read, each with every (root, path) using it.
        let mut work: BTreeMap<(String, Oid), Vec<(PathBuf, String)>> = BTreeMap::new();
        let mut first_path: HashMap<(String, Oid), PathBuf> = HashMap::new();
        let mut cand_cache: HashMap<String, Option<HashSet<Oid>>> = HashMap::new();
        for (view, pool) in &scope {
            let cands = cand_cache
                .entry(pool.key.clone())
                .or_insert_with(|| candidates(pool, &plan));
            let v = r(view);
            let out = self.left_out(&v.root);
            let mut add = |path: &String, oid: &Oid| {
                if (!include.is_empty() && !include.matches(path))
                    || exclude.matches(path)
                    || out.has(path)
                {
                    return;
                }
                let key = (pool.key.clone(), *oid);
                first_path.entry(key.clone()).or_insert_with(|| v.abs(path));
                work.entry(key)
                    .or_default()
                    .push((v.root.clone(), path.clone()));
            };
            match cands {
                Some(set) => {
                    for oid in set.iter() {
                        if let Some(paths) = v.by_oid.get(oid) {
                            for p in paths {
                                add(p, oid);
                            }
                        }
                    }
                }
                None => {
                    let c = r(&pool.content);
                    for (p, oid) in &v.files {
                        if c.lookup(oid).and_then(|d| c.doc(d)).is_some_and(|d| d.text) {
                            add(p, oid);
                        }
                    }
                }
            }
        }
        let candidates_n = work.values().map(Vec::len).sum();
        let jobs: Vec<Job> = work.into_iter().collect();
        let next = Mutex::new(0usize);
        let found = Mutex::new(Vec::<(Vec<(PathBuf, String)>, Vec<LineMatch>)>::new());
        let budget = std::sync::atomic::AtomicUsize::new(0);
        let threads = self.threads().min(jobs.len().max(1));
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    loop {
                        if budget.load(std::sync::atomic::Ordering::Relaxed) > q.max_results {
                            break;
                        }
                        let i = {
                            let mut n = next.lock().unwrap_or_else(PoisonError::into_inner);
                            let i = *n;
                            *n += 1;
                            i
                        };
                        let Some((key, paths)) = jobs.get(i) else {
                            break;
                        };
                        let Some(file) = first_path.get(key) else {
                            continue;
                        };
                        let Ok(content) = std::fs::read(file) else {
                            continue;
                        };
                        let ms = matches_in(&re, &content, q.max_per_file.max(1));
                        if ms.is_empty() {
                            continue;
                        }
                        budget.fetch_add(
                            ms.len() * paths.len(),
                            std::sync::atomic::Ordering::Relaxed,
                        );
                        found
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push((paths.clone(), ms));
                    }
                });
            }
        });
        let mut files: Vec<FileMatches> = found
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .into_iter()
            .flat_map(|(paths, ms)| {
                paths.into_iter().map(move |(root, path)| FileMatches {
                    root,
                    path,
                    matches: ms.clone(),
                })
            })
            .collect();
        files.sort_by(|a, b| a.root.cmp(&b.root).then_with(|| a.path.cmp(&b.path)));
        let mut res = TextResults {
            candidates: candidates_n,
            ..TextResults::default()
        };
        for mut f in files {
            if res.total >= q.max_results {
                res.truncated = true;
                break;
            }
            let room = q.max_results - res.total;
            if f.matches.len() >= q.max_per_file.max(1) {
                res.truncated = true;
            }
            if f.matches.len() > room {
                f.matches.truncate(room);
                res.truncated = true;
            }
            res.total += f.matches.len();
            res.files.push(f);
        }
        res.elapsed_ms = crate::millis(t);
        Ok(res)
    }

    /// Fuzzy symbol search in the given worktrees (all when empty).
    ///
    /// # Errors
    /// Symbol index failure.
    pub fn search_symbols(
        &self,
        query: &str,
        roots: &[PathBuf],
        limit: usize,
    ) -> Result<Vec<SymbolHit>, IndexError> {
        let mut hits: HashMap<(String, SymbolKind, String), SymbolHit> = HashMap::new();
        for (pool, views) in self.by_pool(roots) {
            for (score, rec) in pool.symbols.search(query, limit.max(1) * 4)? {
                let locs = self.locate(&rec, &views);
                if locs.is_empty() {
                    continue;
                }
                let key = (rec.fqn.clone(), rec.kind, rec.detail.clone());
                let hit = hits.entry(key).or_insert_with(|| SymbolHit {
                    name: rec.name.clone(),
                    kind: rec.kind,
                    fqn: rec.fqn.clone(),
                    container: rec.container.clone(),
                    package: rec.package.clone(),
                    detail: rec.detail.clone(),
                    lang: rec.lang.clone(),
                    score,
                    locations: Vec::new(),
                });
                hit.score = hit.score.max(score);
                for l in locs {
                    if !hit.locations.contains(&l) {
                        hit.locations.push(l);
                    }
                }
            }
        }
        let mut out: Vec<SymbolHit> = hits.into_values().collect();
        for h in &mut out {
            h.locations
                .sort_by(|a, b| a.root.cmp(&b.root).then_with(|| a.path.cmp(&b.path)));
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.fqn.cmp(&b.fqn)));
        out.truncate(limit);
        Ok(out)
    }

    /// Locations of a stored declaration within some views.
    pub(crate) fn locate(
        &self,
        rec: &crate::SymbolRecord,
        views: &[Arc<RwLock<View>>],
    ) -> Vec<Location> {
        let Some(oid) = rec.oid else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for v in views {
            let v = r(v);
            if let Some(paths) = v.by_oid.get(&oid) {
                let left = self.left_out(&v.root);
                for p in paths.iter().filter(|p| !left.has(p)) {
                    out.push(Location {
                        root: v.root.clone(),
                        path: p.clone(),
                        line: rec.line,
                        col: rec.col,
                        end_col: rec.end_col,
                    });
                }
            }
        }
        out
    }

    /// Fuzzy file-name search in the given worktrees (all when empty).
    #[must_use]
    pub fn find_files(&self, query: &str, roots: &[PathBuf], limit: usize) -> Vec<FileHit> {
        let q = fuzzy::prepare(query);
        let wild = fuzzy::Wild::new(query);
        let mut out: Vec<FileHit> = Vec::new();
        for (v, _) in self.scope(roots) {
            let v = r(&v);
            let left = self.left_out(&v.root);
            for p in v.files.keys().filter(|p| !left.has(p)) {
                let score = match &wild {
                    Some(w) => w.score_path(p),
                    None => fuzzy::score_path(&q, p),
                };
                if let Some(score) = score {
                    out.push(FileHit {
                        root: v.root.clone(),
                        path: p.clone(),
                        score,
                    });
                }
            }
        }
        out.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.path.len().cmp(&b.path.len()))
                .then_with(|| a.path.cmp(&b.path))
                .then_with(|| a.root.cmp(&b.root))
        });
        out.truncate(limit);
        out
    }
}

/// Where names stand in one folder.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Named {
    /// Files that declare a class, a method or a field of this name.
    pub symbols: BTreeMap<String, Vec<String>>,
    /// Files that are called so, without their folder.
    pub files: BTreeMap<String, Vec<String>>,
}

impl Indexer {
    /// Looks names up as they are, in the folder that holds `root` if it is
    /// indexed already; `None` when it is not. Paths are below `root`.
    ///
    /// # Errors
    /// Symbol index failure.
    pub fn named(&self, root: &Path, names: &[String]) -> Result<Option<Named>, IndexError> {
        /// Paths that are told for one name.
        const MOST: usize = 20;
        let root = crate::canonical(root);
        let Some(top) = self
            .worktrees()
            .into_iter()
            .filter(|w| root.starts_with(w))
            .max_by_key(|w| w.as_os_str().len())
        else {
            return Ok(None);
        };
        let below = root
            .strip_prefix(&top)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let inside = |path: &str| {
            if below.is_empty() {
                return Some(path.to_owned());
            }
            let rest = path.strip_prefix(below.as_str())?.strip_prefix('/')?;
            Some(rest.to_owned())
        };
        let mut out = Named::default();
        for (pool, views) in self.by_pool(std::slice::from_ref(&top)) {
            for name in names {
                let all = out.symbols.entry(name.clone()).or_default();
                for rec in pool.symbols.by_name(name, 400)? {
                    for l in self.locate(&rec, &views) {
                        if let Some(p) = inside(&l.path).filter(|p| !all.contains(p)) {
                            all.push(p);
                        }
                    }
                    if all.len() >= MOST {
                        break;
                    }
                }
            }
            // A walk over all paths, so only for what looks like a file.
            let of_files: Vec<&String> = names.iter().filter(|n| n.contains('.')).collect();
            if of_files.is_empty() {
                continue;
            }
            for v in &views {
                for path in r(v).files.keys() {
                    let last = path.rsplit('/').next().unwrap_or(path);
                    if let Some(n) = of_files.iter().find(|n| n.as_str() == last)
                        && let Some(p) = inside(path)
                    {
                        let all = out.files.entry((*n).clone()).or_default();
                        if all.len() < MOST {
                            all.push(p);
                        }
                    }
                }
            }
        }
        out.symbols.retain(|_, v| !v.is_empty());
        Ok(Some(out))
    }
}

/// Candidate contents of a pool for a plan (`None` = every text file).
fn candidates(pool: &Pool, plan: &plan::Plan) -> Option<HashSet<Oid>> {
    let c = r(&pool.content);
    let ids = c.eval(plan)?;
    Some(
        ids.into_iter()
            .filter_map(|id| c.doc(id))
            .filter(|d| d.alive && d.text)
            .map(|d| d.oid)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_matches() {
        let re = regex::bytes::Regex::new("(?m)é?Router").unwrap_or_else(|_| unreachable!());
        let text = "a\n  héRouter x Router\r\nlast";
        let ms = matches_in(&re, text.as_bytes(), 10);
        assert_eq!(ms.len(), 2);
        assert_eq!((ms[0].line, ms[0].col, ms[0].end_col), (1, 3, 10));
        assert_eq!(ms[1].col, 13);
        assert_eq!(ms[0].text, "  héRouter x Router");
    }
}
