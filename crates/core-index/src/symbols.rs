//! Symbol index on tantivy: one document per declaration, keyed by the
//! content id of its file so worktrees share it like the trigram index.
//!
//! Name search uses pre-computed lower-case prefixes of the whole name and
//! of each camel hump, so `PayRou`, `payme` and `router` all find
//! `PaymentRouter`; candidates are then ranked with the fuzzy scorer.
//! Exact lookups by fully qualified name or by parent drive import
//! resolution.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use core_syntax::{FileInfo, SymbolDef, SymbolKind};
use serde::Serialize;
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, BoostQuery, Occur, Query, TermQuery, TermSetQuery};
use tantivy::schema::{Field, IndexRecordOption, STORED, STRING, Schema, TantivyDocument, Value};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, Term};

use crate::IndexError;
use crate::fuzzy::{self, Wild};
use crate::oid::Oid;

#[derive(Debug, Clone, Copy)]
struct Fields {
    oid: Field,
    name: Field,
    grams: Field,
    kind: Field,
    package: Field,
    container: Field,
    parent: Field,
    fqn: Field,
    detail: Field,
    lang: Field,
    pos: Field,
}

fn schema() -> (Schema, Fields) {
    let mut b = Schema::builder();
    let f = Fields {
        oid: b.add_text_field("oid", STRING | STORED),
        name: b.add_text_field("name", STRING | STORED),
        grams: b.add_text_field("grams", STRING),
        kind: b.add_text_field("kind", STRING | STORED),
        package: b.add_text_field("package", STRING | STORED),
        container: b.add_text_field("container", STRING | STORED),
        parent: b.add_text_field("parent", STRING),
        fqn: b.add_text_field("fqn", STRING | STORED),
        detail: b.add_text_field("detail", STORED),
        lang: b.add_text_field("lang", STORED),
        pos: b.add_u64_field("pos", STORED),
    };
    (b.build(), f)
}

/// A declaration as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SymbolRecord {
    /// Name.
    pub name: String,
    /// Kind.
    pub kind: SymbolKind,
    /// Package of its file.
    pub package: String,
    /// Enclosing types, dotted.
    pub container: String,
    /// Fully qualified name.
    pub fqn: String,
    /// Detail such as the parameters.
    pub detail: String,
    /// Language id.
    pub lang: String,
    /// Line of the name.
    pub line: u32,
    /// UTF-16 column of the name.
    pub col: u32,
    /// Column where the name ends.
    pub end_col: u32,
    #[serde(skip)]
    pub(crate) oid: Option<Oid>,
}

/// Splits a name into camel humps: `HTTPServerConfig2` gives `HTTP`,
/// `Server`, `Config`, `2`.
pub(crate) fn humps(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '$' || c == '.' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let prev = i.checked_sub(1).and_then(|p| chars.get(p)).copied();
        let next = chars.get(i + 1).copied();
        let boundary = match prev {
            None => false,
            Some(p) => {
                (p.is_lowercase() && c.is_uppercase())
                    || (p.is_uppercase()
                        && c.is_uppercase()
                        && next.is_some_and(char::is_lowercase))
                    || (p.is_ascii_digit() != c.is_ascii_digit())
            }
        };
        if boundary && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn prefixes(s: &str, max: usize, out: &mut Vec<String>) {
    let lower = s.to_lowercase();
    let mut end = 0;
    for (n, (i, c)) in lower.char_indices().enumerate() {
        if n >= max {
            break;
        }
        end = i + c.len_utf8();
        out.push(lower[..end].to_owned());
    }
    let _ = end;
}

fn grams(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    prefixes(name, 32, &mut out);
    for h in humps(name) {
        prefixes(&h, 16, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

fn join(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_owned(),
        (_, true) => a.to_owned(),
        _ => format!("{a}.{b}"),
    }
}

/// Symbol index of one repository pool.
pub(crate) struct SymbolIndex {
    index: Index,
    reader: IndexReader,
    f: Fields,
    writer: Mutex<Option<IndexWriter>>,
}

impl std::fmt::Debug for SymbolIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SymbolIndex").finish_non_exhaustive()
    }
}

/// Writer heap while indexing (tantivy needs at least ~15 MB per thread).
const WRITER_BUDGET: usize = 20_000_000;

fn tv(e: tantivy::TantivyError) -> IndexError {
    IndexError::Symbols(e.to_string())
}

impl SymbolIndex {
    /// Opens or creates the index in `dir`; an incompatible index is wiped
    /// (it is a cache).
    pub(crate) fn open(dir: &Path) -> Result<Self, IndexError> {
        std::fs::create_dir_all(dir).map_err(|e| IndexError::io(dir, e))?;
        let (schema, f) = schema();
        let open = || -> Result<Index, IndexError> {
            let mmap = tantivy::directory::MmapDirectory::open(dir)
                .map_err(|e| IndexError::Symbols(e.to_string()))?;
            Index::open_or_create(mmap, schema.clone()).map_err(tv)
        };
        let index = match open() {
            Ok(i) => i,
            Err(e) => {
                tracing::warn!(dir = %dir.display(), error = %e, "symbol index unusable; recreating");
                let _ = std::fs::remove_dir_all(dir);
                std::fs::create_dir_all(dir).map_err(|e| IndexError::io(dir, e))?;
                open()?
            }
        };
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(tv)?;
        Ok(Self {
            index,
            reader,
            f,
            writer: Mutex::new(None),
        })
    }

    fn with_writer<T>(
        &self,
        op: impl FnOnce(&mut IndexWriter) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        let mut guard = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            let w = self
                .index
                .writer_with_num_threads(1, WRITER_BUDGET)
                .map_err(tv)?;
            *guard = Some(w);
        }
        match guard.as_mut() {
            Some(w) => op(w),
            None => Err(IndexError::Symbols("writer unavailable".to_owned())),
        }
    }

    /// Adds the declarations of one file.
    pub(crate) fn add(
        &self,
        oid: Oid,
        lang: &str,
        info: &FileInfo,
        syms: &[SymbolDef],
    ) -> Result<(), IndexError> {
        let f = self.f;
        let key = oid.to_string();
        self.with_writer(|w| {
            for s in syms {
                if s.kind == SymbolKind::Package {
                    continue;
                }
                let parent = join(&info.package, &s.container);
                let mut d = TantivyDocument::default();
                d.add_text(f.oid, &key);
                d.add_text(f.name, &s.name);
                for g in grams(&s.name) {
                    d.add_text(f.grams, &g);
                }
                d.add_text(f.kind, s.kind.name());
                d.add_text(f.package, &info.package);
                d.add_text(f.container, &s.container);
                d.add_text(f.parent, &parent);
                d.add_text(f.fqn, join(&parent, &s.name));
                d.add_text(f.detail, &s.detail);
                d.add_text(f.lang, lang);
                let sel = s.selection;
                d.add_u64(
                    f.pos,
                    (u64::from(sel.start.line) << 40)
                        | (u64::from(sel.start.col) << 20)
                        | u64::from(sel.end.col.min(0xF_FFFF)),
                );
                w.add_document(d).map_err(tv)?;
            }
            Ok(())
        })
    }

    pub(crate) fn delete(&self, oid: &Oid) -> Result<(), IndexError> {
        let t = Term::from_field_text(self.f.oid, &oid.to_string());
        self.with_writer(|w| {
            w.delete_term(t);
            Ok(())
        })
    }

    /// Commits pending changes and frees the writer's memory.
    pub(crate) fn commit(&self) -> Result<(), IndexError> {
        let mut guard = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(mut w) = guard.take() {
            w.commit().map_err(tv)?;
            w.wait_merging_threads().map_err(tv)?;
            self.reader.reload().map_err(tv)?;
        }
        Ok(())
    }

    pub(crate) fn count(&self) -> u64 {
        self.reader.searcher().num_docs()
    }

    fn record(&self, d: &TantivyDocument) -> Option<SymbolRecord> {
        let f = self.f;
        let s = |field| {
            d.get_first(field)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let pos = d.get_first(f.pos).and_then(|v| v.as_u64()).unwrap_or(0);
        let low = |shift: u32| u32::try_from((pos >> shift) & 0xF_FFFF).unwrap_or(0);
        Some(SymbolRecord {
            name: s(f.name),
            kind: SymbolKind::from_name(&s(f.kind))?,
            package: s(f.package),
            container: s(f.container),
            fqn: s(f.fqn),
            detail: s(f.detail),
            lang: s(f.lang),
            line: u32::try_from(pos >> 40).unwrap_or(0),
            col: low(20),
            end_col: low(0),
            oid: Oid::from_hex(&s(f.oid)),
        })
    }

    fn run(&self, q: &dyn Query, limit: usize) -> Result<Vec<SymbolRecord>, IndexError> {
        let searcher = self.reader.searcher();
        let top = searcher
            .search(q, &TopDocs::with_limit(limit).order_by_score())
            .map_err(tv)?;
        let mut out = Vec::with_capacity(top.len());
        for (_, addr) in top {
            let d: TantivyDocument = searcher.doc(addr).map_err(tv)?;
            if let Some(r) = self.record(&d) {
                out.push(r);
            }
        }
        Ok(out)
    }

    fn term(&self, field: Field, v: &str) -> Box<dyn Query> {
        Box::new(TermQuery::new(
            Term::from_field_text(field, v),
            IndexRecordOption::Basic,
        ))
    }

    /// Fuzzy name search, best first.
    pub(crate) fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<(i32, SymbolRecord)>, IndexError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(w) = Wild::new(q) {
            return self.search_wild(q, &w, limit);
        }
        let whole = q.to_lowercase();
        let hs: Vec<String> = humps(q).iter().map(|h| h.to_lowercase()).collect();
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = vec![(
            Occur::Should,
            Box::new(BoostQuery::new(self.term(self.f.grams, &whole), 3.0)),
        )];
        if hs.len() > 1 {
            let all: Vec<(Occur, Box<dyn Query>)> = hs
                .iter()
                .map(|h| (Occur::Must, self.term(self.f.grams, h)))
                .collect();
            clauses.push((Occur::Should, Box::new(BooleanQuery::new(all))));
        }
        if hs.len() == 1 && (3..=24).contains(&whole.chars().count()) {
            // `ordhan` for `OrderHandler`: try each split into a name
            // prefix and a hump prefix.
            let chars: Vec<char> = whole.chars().collect();
            for i in 2..chars.len().saturating_sub(1) {
                let head: String = chars.iter().take(i).collect();
                let tail: String = chars.iter().skip(i).collect();
                clauses.push((
                    Occur::Should,
                    Box::new(BooleanQuery::new(vec![
                        (Occur::Must, self.term(self.f.grams, &head)),
                        (Occur::Must, self.term(self.f.grams, &tail)),
                    ])),
                ));
            }
        }
        clauses.push((
            Occur::Should,
            Box::new(BoostQuery::new(self.term(self.f.name, q), 6.0)),
        ));
        let bq = BooleanQuery::new(clauses);
        let pool = (limit * 4).max(200);
        let chars = fuzzy::prepare(q);
        let mut scored: Vec<(i32, SymbolRecord)> = self
            .run(&bq, pool)?
            .into_iter()
            .filter_map(|r| {
                let mut s = fuzzy::score(&chars, &r.name)?;
                if r.name == q {
                    s += 1000;
                } else if r.name.eq_ignore_ascii_case(q) {
                    s += 500;
                }
                if r.kind.is_type() {
                    s += 20;
                }
                Some((s, r))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.fqn.cmp(&b.1.fqn)));
        Ok(scored)
    }

    /// Names with wildcards: every name is looked at, the best are read.
    /// With a dot the whole goes for the full name, `visits.*Resource`.
    fn search_wild(
        &self,
        query: &str,
        wild: &Wild,
        limit: usize,
    ) -> Result<Vec<(i32, SymbolRecord)>, IndexError> {
        const NAMES: usize = 1000;
        let last = query.rsplit('.').next().unwrap_or(query);
        let dotted = last.len() < query.len();
        let of_name = if dotted { Wild::new(last) } else { None };
        let plain = fuzzy::prepare(last);
        let rate = |name: &str| match (&of_name, dotted) {
            (Some(w), _) => w.score(name),
            (None, true) => fuzzy::score(&plain, name),
            (None, false) => wild.score(name),
        };
        let mut names: HashMap<String, i32> = HashMap::new();
        for seg in self.reader.searcher().segment_readers() {
            let inv = seg.inverted_index(self.f.name).map_err(tv)?;
            let mut all = inv.terms().stream().map_err(|e| tv(e.into()))?;
            while all.advance() {
                let Ok(name) = std::str::from_utf8(all.key()) else {
                    continue;
                };
                if let Some(s) = rate(name) {
                    names.insert(name.to_owned(), s);
                }
            }
        }
        let mut best: Vec<(String, i32)> = names.into_iter().collect();
        best.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        best.truncate(NAMES);
        let terms = best
            .iter()
            .map(|(n, _)| Term::from_field_text(self.f.name, n));
        let found = self.run(&TermSetQuery::new(terms), (limit * 4).max(2000))?;
        let rated: HashMap<String, i32> = best.into_iter().collect();
        let mut out: Vec<(i32, SymbolRecord)> = found
            .into_iter()
            .filter(|r| !dotted || wild.score(&r.fqn).is_some())
            .filter_map(|r| {
                let s = rated.get(&r.name)?;
                Some((s + if r.kind.is_type() { 20 } else { 0 }, r))
            })
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.fqn.cmp(&b.1.fqn)));
        Ok(out)
    }

    /// Declarations with this fully qualified name.
    pub(crate) fn by_fqn(&self, fqn: &str) -> Result<Vec<SymbolRecord>, IndexError> {
        self.run(self.term(self.f.fqn, fqn).as_ref(), 64)
    }

    /// Declarations named `name` directly inside `parent` (a package, or a
    /// package plus enclosing types).
    pub(crate) fn in_parent(
        &self,
        parent: &str,
        name: &str,
    ) -> Result<Vec<SymbolRecord>, IndexError> {
        let q = BooleanQuery::new(vec![
            (Occur::Must, self.term(self.f.parent, parent)),
            (Occur::Must, self.term(self.f.name, name)),
        ]);
        self.run(&q, 64)
    }

    /// Whether any declaration lives in `package`.
    pub(crate) fn has_package(&self, package: &str) -> Result<bool, IndexError> {
        Ok(!self
            .run(self.term(self.f.package, package).as_ref(), 1)?
            .is_empty())
    }

    /// Declarations with exactly this name.
    pub(crate) fn by_name(
        &self,
        name: &str,
        limit: usize,
    ) -> Result<Vec<SymbolRecord>, IndexError> {
        self.run(self.term(self.f.name, name).as_ref(), limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hump_split() {
        assert_eq!(
            humps("HTTPServerConfig2"),
            vec!["HTTP", "Server", "Config", "2"]
        );
        assert_eq!(humps("paymentRouter"), vec!["payment", "Router"]);
        assert_eq!(humps("MAX_RETRIES"), vec!["MAX", "RETRIES"]);
        let g = grams("PaymentRouter");
        assert!(g.contains(&"payme".to_owned()));
        assert!(g.contains(&"rou".to_owned()));
        assert!(g.contains(&"paymentrouter".to_owned()));
    }
}
