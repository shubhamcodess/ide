//! Search indexes for worktrees (northstar §11 "Search", §10.1 Tier 0).
//!
//! - **Pools.** All worktrees of one repository share a pool keyed by the
//!   repository's git directory. Inside a pool every distinct file content
//!   (git blob id) is indexed once, so ten worktrees of one service cost
//!   about as much as one plus their differences.
//! - **Text.** A trigram index narrows regex and literal searches to
//!   candidate files, which are then checked against the real file.
//! - **Symbols.** Declarations from the syntax engine go into a tantivy
//!   index for fuzzy symbol search and import resolution.
//! - **Files.** A fuzzy file-name finder over every view.
//!
//! Everything lives under the disposable `cache/index/` directory and is
//! rebuilt from the worktrees if lost (rule L5).

mod fuzzy;
mod glob;
mod oid;
mod plan;
mod resolve;
mod search;
mod symbols;
mod trigram;
mod view;

pub use glob::Globs;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Instant;

use core_git::Git;
use core_syntax::{Document, Registry};
use serde::Serialize;

pub use oid::Oid;
pub use resolve::{Member, Resolution, ResolutionStatus, ResolvedVia};
pub use search::{
    FileHit, FileMatches, LineMatch, Location, Named, SymbolHit, TextQuery, TextResults,
};
pub use symbols::SymbolRecord;

use trigram::ContentIndex;
use view::View;

/// Errors from the index.
#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    /// File system failure.
    #[error("{path}: {source}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Cause.
        #[source]
        source: std::io::Error,
    },
    /// Git failure.
    #[error(transparent)]
    Git(#[from] core_git::GitError),
    /// Symbol index failure.
    #[error("symbol index: {0}")]
    Symbols(String),
    /// The search pattern is invalid.
    #[error("invalid pattern: {0}")]
    BadPattern(String),
    /// The worktree is not indexed.
    #[error("{0} is not indexed")]
    NotIndexed(PathBuf),
    /// Syntax engine failure.
    #[error(transparent)]
    Syntax(#[from] core_syntax::SyntaxError),
}

impl IndexError {
    pub(crate) fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Index settings.
#[derive(Debug, Clone)]
pub struct IndexConfig {
    /// Root directory (`cache/index`).
    pub root: PathBuf,
    /// Worker threads for indexing and search.
    pub threads: usize,
    /// Larger files are listed but not searched or parsed.
    pub max_file_bytes: u64,
    /// Most files taken from a non-git directory.
    pub max_walk_files: usize,
}

impl IndexConfig {
    /// Defaults: threads = available cores (at most 8), 1 MiB file limit.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        let threads = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(2)
            .min(8);
        Self {
            root,
            threads,
            max_file_bytes: 1024 * 1024,
            max_walk_files: 200_000,
        }
    }
}

/// What an indexing pass did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct IndexReport {
    /// Files in the worktree after the pass.
    pub files: usize,
    /// Contents indexed for the first time.
    pub indexed: usize,
    /// Contents already in the pool (shared with another worktree or
    /// unchanged).
    pub reused: usize,
    /// Binary or oversized contents (listed, not searched).
    pub skipped: usize,
    /// Declarations added to the symbol index.
    pub symbols: usize,
    /// Wall time.
    pub elapsed_ms: u64,
    /// Files that say something else now, are new or are gone, and which of
    /// them are new (after `update_paths` only).
    #[serde(skip)]
    pub changed: Vec<(String, bool)>,
}

/// One worktree's index status.
#[derive(Debug, Clone, Serialize)]
pub struct ViewStatus {
    /// Root.
    pub root: PathBuf,
    /// Pool key.
    pub pool: String,
    /// Whether it is a git worktree.
    pub git: bool,
    /// Files.
    pub files: usize,
}

/// A pool's size.
#[derive(Debug, Clone, Serialize)]
pub struct PoolStatus {
    /// Key.
    pub key: String,
    /// Live documents.
    pub docs: usize,
    /// Distinct trigrams.
    pub trigrams: usize,
    /// Encoded posting bytes.
    pub posting_bytes: usize,
    /// Symbol entries.
    pub symbols: u64,
}

/// A pool with the views that use it.
pub(crate) type PoolViews = (Arc<Pool>, Vec<Arc<RwLock<View>>>);

/// A worktree listing: pool key, whether it is git, files with content
/// ids, and contents already read.
struct Scan {
    key: String,
    git: bool,
    files: Vec<(String, Oid)>,
    read: HashMap<String, Vec<u8>>,
}

/// A changed path with its new content, or `None` when it is gone.
type Change = (String, Option<(Oid, Vec<u8>)>);

pub(crate) struct Pool {
    pub(crate) key: String,
    dir: PathBuf,
    pub(crate) content: RwLock<ContentIndex>,
    pub(crate) symbols: symbols::SymbolIndex,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl Pool {
    fn trigram_path(&self) -> PathBuf {
        self.dir.join("content.bin")
    }
}

/// Prepared content for one new document.
struct Prepared {
    oid: Oid,
    trigrams: Option<Vec<u32>>,
    symbols: Option<(String, core_syntax::FileInfo, Vec<core_syntax::SymbolDef>)>,
}

/// Folders of one worktree that searches leave out.
pub(crate) struct LeftOut(Vec<String>);

impl LeftOut {
    pub(crate) fn has(&self, path: &str) -> bool {
        self.0.iter().any(|f| {
            f.is_empty()
                || path
                    .strip_prefix(f.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        })
    }
}

/// The index of every registered worktree.
pub struct Indexer {
    cfg: IndexConfig,
    registry: Registry,
    git: Git,
    pools: Mutex<HashMap<String, Arc<Pool>>>,
    views: RwLock<HashMap<PathBuf, Arc<RwLock<View>>>>,
    left_out: RwLock<Vec<PathBuf>>,
}

impl std::fmt::Debug for Indexer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Indexer")
            .field("root", &self.cfg.root)
            .finish_non_exhaustive()
    }
}

fn r<T>(l: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(PoisonError::into_inner)
}

fn w<T>(l: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(PoisonError::into_inner)
}

fn key_of(path: &Path) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(path.to_string_lossy().as_bytes());
    h.digest().to_string().chars().take(16).collect()
}

/// Normalises a worktree root for use as a key.
#[must_use]
pub fn canonical(root: &Path) -> PathBuf {
    plain(std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()))
}

/// Drops Windows' `\\?\` verbatim prefix, which git and many tools reject.
#[cfg(windows)]
fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(unc) => PathBuf::from(format!(r"\\{unc}")),
            None => PathBuf::from(rest),
        },
        None => p,
    }
}

#[cfg(not(windows))]
fn plain(p: PathBuf) -> PathBuf {
    p
}

fn is_binary(content: &[u8]) -> bool {
    content.iter().take(8000).any(|b| *b == 0)
}

fn millis(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// What the index stores per file; raised when the symbols read from the same
/// content change, so a cache of an older version is built again.
const FORMAT: &str = "2";

fn fresh_format(dir: &Path) -> Result<(), IndexError> {
    let mark = dir.join("format");
    if std::fs::read_to_string(&mark).is_ok_and(|v| v == FORMAT) {
        return Ok(());
    }
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| IndexError::io(dir, e))?;
    }
    std::fs::create_dir_all(dir).map_err(|e| IndexError::io(dir, e))?;
    std::fs::write(&mark, FORMAT).map_err(|e| IndexError::io(&mark, e))
}

impl Indexer {
    /// Creates an indexer. Pools load lazily when their first worktree is
    /// indexed.
    #[must_use]
    pub fn new(cfg: IndexConfig, registry: Registry) -> Self {
        Self {
            cfg,
            registry,
            git: Git::new().without_filters(),
            pools: Mutex::new(HashMap::new()),
            views: RwLock::new(HashMap::new()),
            left_out: RwLock::new(Vec::new()),
        }
    }

    /// Folders whose files no search shows. They stay indexed, so taking one
    /// off the list needs no new pass.
    pub fn leave_out(&self, folders: Vec<PathBuf>) {
        if *r(&self.left_out) != folders {
            *w(&self.left_out) = folders;
        }
    }

    /// The left-out folders of a worktree, relative to it.
    pub(crate) fn left_out(&self, root: &Path) -> LeftOut {
        LeftOut(
            r(&self.left_out)
                .iter()
                .filter_map(|f| {
                    if root.starts_with(f) {
                        return Some(String::new());
                    }
                    let rel = f.strip_prefix(root).ok()?;
                    let parts: Vec<_> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect();
                    Some(parts.join("/"))
                })
                .collect(),
        )
    }

    /// The language registry.
    #[must_use]
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    fn pool(&self, key: &str) -> Result<Arc<Pool>, IndexError> {
        let mut pools = self.pools.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = pools.get(key) {
            return Ok(Arc::clone(p));
        }
        let dir = self.cfg.root.join(key);
        fresh_format(&dir)?;
        let symbols = symbols::SymbolIndex::open(&dir.join("symbols"))?;
        let content = ContentIndex::load(&dir.join("content.bin"));
        // Symbols and trigrams are committed separately; if they disagree
        // (crash between the two), start the pool over.
        let pool = if (content.len_alive() == 0) != (symbols.count() == 0) && symbols.count() > 0 {
            drop(symbols);
            let _ = std::fs::remove_dir_all(&dir);
            fresh_format(&dir)?;
            Pool {
                key: key.to_owned(),
                symbols: symbols::SymbolIndex::open(&dir.join("symbols"))?,
                content: RwLock::new(ContentIndex::default()),
                dir,
            }
        } else {
            Pool {
                key: key.to_owned(),
                symbols,
                content: RwLock::new(content),
                dir,
            }
        };
        let pool = Arc::new(pool);
        pools.insert(key.to_owned(), Arc::clone(&pool));
        Ok(pool)
    }

    pub(crate) fn view(&self, root: &Path) -> Option<Arc<RwLock<View>>> {
        r(&self.views).get(&canonical(root)).cloned()
    }

    pub(crate) fn pool_of(&self, key: &str) -> Option<Arc<Pool>> {
        self.pools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    /// Roots of every indexed worktree.
    #[must_use]
    pub fn worktrees(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = r(&self.views).keys().cloned().collect();
        v.sort();
        v
    }

    /// Status of every view.
    #[must_use]
    pub fn status(&self) -> Vec<ViewStatus> {
        let mut out: Vec<ViewStatus> = r(&self.views)
            .values()
            .map(|v| {
                let v = r(v);
                ViewStatus {
                    root: v.root.clone(),
                    pool: v.pool.clone(),
                    git: v.git,
                    files: v.files.len(),
                }
            })
            .collect();
        out.sort_by(|a, b| a.root.cmp(&b.root));
        out
    }

    /// Size of every loaded pool.
    #[must_use]
    pub fn pools(&self) -> Vec<PoolStatus> {
        let pools = self.pools.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out: Vec<PoolStatus> = pools
            .values()
            .map(|p| {
                let c = r(&p.content);
                PoolStatus {
                    key: p.key.clone(),
                    docs: c.len_alive(),
                    trigrams: c.trigram_count(),
                    posting_bytes: c.posting_bytes(),
                    symbols: p.symbols.count(),
                }
            })
            .collect();
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    }

    /// Lists a worktree's files with content ids. Contents read along the
    /// way (modified and untracked files) are returned so they are not
    /// read twice.
    ///
    /// Where Git is held back, as its settings would start a program in a
    /// folder nobody trusts yet, the files are found without it.
    fn scan(&self, root: &Path) -> Result<Scan, IndexError> {
        if let Ok(common) = self.git.common_dir(root) {
            match self.scan_git(root, &common) {
                Err(IndexError::Git(core_git::GitError::Untrusted(_))) => {}
                done => return done,
            }
        }
        let mut read = HashMap::new();
        let mut v = Vec::new();
        for path in view::walk(root, self.cfg.max_walk_files) {
            let full = path.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
            if let Ok(bytes) = std::fs::read(&full) {
                v.push((path.clone(), Oid::of_blob(&bytes)));
                read.insert(path, bytes);
            }
        }
        Ok(Scan {
            key: key_of(&canonical(root)),
            git: false,
            files: v,
            read,
        })
    }

    fn scan_git(&self, root: &Path, common: &Path) -> Result<Scan, IndexError> {
        let mut read = HashMap::new();
        let mut files: HashMap<String, Oid> = self
            .git
            .index_files(root)?
            .into_iter()
            .filter_map(|f| Oid::from_hex(&f.oid).map(|o| (f.path, o)))
            .collect();
        for path in self.git.changed_files(root)? {
            let full = path.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
            match std::fs::read(&full) {
                Ok(bytes) if full.is_file() => {
                    files.insert(path.clone(), Oid::of_blob(&bytes));
                    read.insert(path, bytes);
                }
                _ => {
                    files.remove(&path);
                }
            }
        }
        let mut v: Vec<(String, Oid)> = files.into_iter().collect();
        v.sort();
        Ok(Scan {
            key: key_of(common),
            git: true,
            files: v,
            read,
        })
    }

    fn prepare(&self, oid: Oid, path: &str, content: Option<Vec<u8>>, root: &Path) -> Prepared {
        let bytes = content.or_else(|| {
            let full = path.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
            let meta = std::fs::metadata(&full).ok()?;
            if meta.len() > self.cfg.max_file_bytes {
                return None;
            }
            std::fs::read(&full).ok()
        });
        let Some(bytes) = bytes else {
            return Prepared {
                oid,
                trigrams: None,
                symbols: None,
            };
        };
        if bytes.len() as u64 > self.cfg.max_file_bytes || is_binary(&bytes) {
            return Prepared {
                oid,
                trigrams: None,
                symbols: None,
            };
        }
        let trigrams = Some(trigram::trigrams(&bytes));
        let symbols = self.registry.for_path(Path::new(path)).and_then(|lang| {
            let text = String::from_utf8(bytes).ok()?;
            let id = lang.id().to_owned();
            let doc = Document::new(lang, text).ok()?;
            Some((id, doc.file_info(), doc.symbols()))
        });
        Prepared {
            oid,
            trigrams,
            symbols,
        }
    }

    /// Indexes contents the pool does not have yet, in parallel, merging in
    /// batches so searches are not blocked for long.
    fn ingest(
        &self,
        pool: &Pool,
        root: &Path,
        todo: Vec<(Oid, String, Option<Vec<u8>>)>,
        report: &mut IndexReport,
    ) -> Result<(), IndexError> {
        if todo.is_empty() {
            return Ok(());
        }
        let threads = self.cfg.threads.max(1).min(todo.len());
        let (tx, rx) = std::sync::mpsc::sync_channel::<Prepared>(256);
        let queue = Mutex::new(todo.into_iter());
        let result = std::thread::scope(|s| -> Result<(), IndexError> {
            for _ in 0..threads {
                let tx = tx.clone();
                let queue = &queue;
                s.spawn(move || {
                    loop {
                        let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                        let Some((oid, path, content)) = next else {
                            break;
                        };
                        if tx.send(self.prepare(oid, &path, content, root)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            let mut batch = Vec::with_capacity(64);
            let flush =
                |batch: &mut Vec<Prepared>, report: &mut IndexReport| -> Result<(), IndexError> {
                    let mut c = w(&pool.content);
                    for p in batch.drain(..) {
                        if c.lookup(&p.oid).is_some() {
                            continue;
                        }
                        if p.trigrams.is_some() {
                            report.indexed += 1;
                        } else {
                            report.skipped += 1;
                        }
                        c.add(p.oid, p.trigrams.as_deref());
                        if let Some((lang, info, syms)) = p.symbols {
                            report.symbols += syms.len();
                            pool.symbols.add(p.oid, &lang, &info, &syms)?;
                        }
                    }
                    Ok(())
                };
            for p in rx {
                batch.push(p);
                if batch.len() >= 64 {
                    flush(&mut batch, report)?;
                }
            }
            flush(&mut batch, report)
        });
        result?;
        pool.symbols.commit()
    }

    /// Applies a new file list to a view: retains new contents first, then
    /// releases old ones, deleting symbols of contents no view uses.
    fn swap_refs(pool: &Pool, adds: &[Oid], drops: &[Oid]) -> Result<(), IndexError> {
        let dead: Vec<Oid> = {
            let mut c = w(&pool.content);
            for o in adds {
                c.retain(o);
            }
            drops.iter().filter_map(|o| c.release(o)).collect()
        };
        for o in &dead {
            pool.symbols.delete(o)?;
        }
        if !dead.is_empty() {
            pool.symbols.commit()?;
        }
        w(&pool.content).compact_if_needed();
        Ok(())
    }

    /// Indexes (or fully refreshes) a worktree.
    ///
    /// # Errors
    /// Git, file system or symbol index failures.
    pub fn index_worktree(&self, root: &Path) -> Result<IndexReport, IndexError> {
        let t = Instant::now();
        let root = canonical(root);
        let Scan {
            key,
            git,
            files,
            mut read,
        } = self.scan(&root)?;
        let pool = self.pool(&key)?;
        let mut report = IndexReport::default();

        let todo: Vec<(Oid, String, Option<Vec<u8>>)> = {
            let c = r(&pool.content);
            let mut seen = std::collections::HashSet::new();
            files
                .iter()
                .filter(|(_, o)| c.lookup(o).is_none() && seen.insert(*o))
                .map(|(p, o)| (*o, p.clone(), read.remove(p)))
                .collect()
        };
        report.reused = files.len().saturating_sub(todo.len());
        drop(read);
        self.ingest(&pool, &root, todo, &mut report)?;

        let mut new_view = View::new(root.clone(), key, git);
        for (p, o) in &files {
            new_view.set(p.clone(), *o);
        }
        let adds: Vec<Oid> = files.iter().map(|(_, o)| *o).collect();
        let old = w(&self.views).insert(root.clone(), Arc::new(RwLock::new(new_view)));
        let drops: Vec<Oid> = old
            .map(|v| r(&v).files.values().copied().collect())
            .unwrap_or_default();
        // A worktree that moved to another pool releases in the old one.
        Self::swap_refs(&pool, &adds, &[])?;
        if !drops.is_empty() {
            Self::swap_refs(&pool, &[], &drops)?;
        }
        report.files = files.len();
        report.elapsed_ms = millis(t);
        tracing::info!(root = %root.display(), files = report.files, indexed = report.indexed, reused = report.reused, ms = report.elapsed_ms, "worktree indexed");
        Ok(report)
    }

    /// Re-indexes changed paths of an indexed worktree (from the file
    /// watcher). Paths are relative and `/` separated; deleted paths are
    /// removed, new ignored paths are left out.
    ///
    /// # Errors
    /// [`IndexError::NotIndexed`], git, file system or symbol failures.
    pub fn update_paths(&self, root: &Path, paths: &[String]) -> Result<IndexReport, IndexError> {
        let t = Instant::now();
        let view = self
            .view(root)
            .ok_or_else(|| IndexError::NotIndexed(root.to_path_buf()))?;
        let (vroot, key, git) = {
            let v = r(&view);
            (v.root.clone(), v.pool.clone(), v.git)
        };
        let pool = self.pool(&key)?;
        let mut report = IndexReport::default();
        let paths: Vec<String> = paths
            .iter()
            .filter(|p| !p.starts_with(".git/") && p.as_str() != ".git")
            .cloned()
            .collect();
        let new_paths: Vec<String> = {
            let v = r(&view);
            paths
                .iter()
                .filter(|p| !v.files.contains_key(*p))
                .cloned()
                .collect()
        };
        let ignored: std::collections::HashSet<String> = if git {
            self.git.ignored(&vroot, &new_paths)?.into_iter().collect()
        } else {
            new_paths
                .iter()
                .filter(|p| {
                    p.split('/').any(|s| {
                        s.starts_with('.')
                            || ["build", "target", "out", "node_modules"].contains(&s)
                    })
                })
                .cloned()
                .collect()
        };
        // A deleted or renamed directory arrives as one path: expand it to
        // the files the view had under it.
        let paths: Vec<String> = {
            let v = r(&view);
            let mut out = Vec::with_capacity(paths.len());
            for p in paths {
                let full = p.split('/').fold(vroot.clone(), |acc, s| acc.join(s));
                if !v.files.contains_key(&p) && !full.exists() {
                    let prefix = format!("{p}/");
                    out.extend(
                        v.files
                            .range(prefix.clone()..)
                            .take_while(|(k, _)| k.starts_with(&prefix))
                            .map(|(k, _)| k.clone()),
                    );
                }
                out.push(p);
            }
            out
        };
        let mut changes: Vec<Change> = Vec::new();
        for p in paths {
            if ignored.contains(&p) {
                continue;
            }
            let full = p.split('/').fold(vroot.clone(), |acc, s| acc.join(s));
            match std::fs::read(&full) {
                Ok(bytes) if full.is_file() => {
                    changes.push((p, Some((Oid::of_blob(&bytes), bytes))))
                }
                _ => changes.push((p, None)),
            }
        }
        let todo: Vec<(Oid, String, Option<Vec<u8>>)> = {
            let c = r(&pool.content);
            changes
                .iter()
                .filter_map(|(p, ch)| ch.as_ref().map(|(o, b)| (p, o, b)))
                .filter(|(_, o, _)| c.lookup(o).is_none())
                .map(|(p, o, b)| (*o, p.clone(), Some(b.clone())))
                .collect()
        };
        self.ingest(&pool, &vroot, todo, &mut report)?;
        let (mut adds, mut drops) = (Vec::new(), Vec::new());
        {
            let mut v = w(&view);
            for (p, ch) in changes {
                match ch {
                    Some((oid, _)) => {
                        let old = v.set(p.clone(), oid);
                        if old != Some(oid) {
                            report.changed.push((p, old.is_none()));
                            adds.push(oid);
                            drops.extend(old);
                        } else {
                            report.reused += 1;
                        }
                    }
                    None => {
                        if let Some(old) = v.remove(&p) {
                            drops.push(old);
                            report.changed.push((p, false));
                        }
                    }
                }
            }
            report.files = v.files.len();
        }
        Self::swap_refs(&pool, &adds, &drops)?;
        report.elapsed_ms = millis(t);
        Ok(report)
    }

    /// Drops a worktree from the index.
    ///
    /// # Errors
    /// Symbol index failure.
    pub fn remove_worktree(&self, root: &Path) -> Result<bool, IndexError> {
        let Some(view) = w(&self.views).remove(&canonical(root)) else {
            return Ok(false);
        };
        let (key, drops): (String, Vec<Oid>) = {
            let v = r(&view);
            (v.pool.clone(), v.files.values().copied().collect())
        };
        if let Some(pool) = self.pool_of(&key) {
            Self::swap_refs(&pool, &[], &drops)?;
        }
        Ok(true)
    }

    /// Drops contents no registered worktree uses (call after re-adding
    /// the worktrees of a session).
    ///
    /// # Errors
    /// Symbol index failure.
    pub fn sweep(&self) -> Result<usize, IndexError> {
        let pools: Vec<Arc<Pool>> = self
            .pools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        let mut n = 0;
        for p in pools {
            let gone = w(&p.content).sweep();
            for o in &gone {
                p.symbols.delete(o)?;
            }
            p.symbols.commit()?;
            n += gone.len();
            w(&p.content).compact_if_needed();
        }
        Ok(n)
    }

    /// Writes changed trigram indexes to disk.
    ///
    /// # Errors
    /// File system failure.
    pub fn flush(&self) -> Result<(), IndexError> {
        let pools: Vec<Arc<Pool>> = self
            .pools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for p in pools {
            let mut c = w(&p.content);
            if c.dirty {
                c.save(&p.trigram_path())?;
            }
        }
        Ok(())
    }

    /// Views for the given roots (all views when `roots` is empty), with
    /// their pools.
    pub(crate) fn scope(&self, roots: &[PathBuf]) -> Vec<(Arc<RwLock<View>>, Arc<Pool>)> {
        let views: Vec<Arc<RwLock<View>>> = if roots.is_empty() {
            r(&self.views).values().cloned().collect()
        } else {
            roots.iter().filter_map(|p| self.view(p)).collect()
        };
        let mut out: Vec<(Arc<RwLock<View>>, Arc<Pool>)> = views
            .into_iter()
            .filter_map(|v| {
                let key = r(&v).pool.clone();
                self.pool_of(&key).map(|p| (v, p))
            })
            .collect();
        out.sort_by(|a, b| r(&a.0).root.cmp(&r(&b.0).root));
        out
    }

    /// Pools in scope, each with its views in scope.
    pub(crate) fn by_pool(&self, roots: &[PathBuf]) -> Vec<PoolViews> {
        let mut grouped: std::collections::BTreeMap<String, PoolViews> =
            std::collections::BTreeMap::new();
        for (v, p) in self.scope(roots) {
            grouped
                .entry(p.key.clone())
                .or_insert_with(|| (Arc::clone(&p), Vec::new()))
                .1
                .push(v);
        }
        grouped.into_values().collect()
    }

    pub(crate) fn threads(&self) -> usize {
        self.cfg.threads.max(1)
    }
}
