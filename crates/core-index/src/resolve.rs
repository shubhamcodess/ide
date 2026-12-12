//! Tier 0 name resolution (ADR 0012): where does the name under the
//! cursor point, using only syntax and the cross-repository symbol index.
//!
//! Order of lookup for a simple name, Java and Kotlin alike:
//! 1. declarations in the same file (including nested types),
//! 2. explicit imports (Kotlin aliases, Java static imports),
//! 3. the file's own package,
//! 4. wildcard (star) imports,
//! 5. default imports (`java.lang`, `kotlin.*`).
//!
//! A qualified name (`Outer.Inner`, `com.acme.Type`, `Type.member`) is
//! tried as written, then by resolving its first segment. A member of an
//! expression (`service().send`) needs types, which Tier 0 does not have:
//! those get name-only candidates marked approximate.
//!
//! Nothing is guessed: several declarations give `Ambiguous`, an import of
//! something no worktree declares gives `External`, and anything else not
//! found is `Unresolved`, with the packages it could come from.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use core_syntax::{Document, FileInfo, Pos, SymbolDef};
use serde::Serialize;

use crate::search::{Location, SymbolHit};
use crate::symbols::SymbolIndex;
use crate::{IndexError, Indexer, PoolViews, SymbolRecord, canonical, r};

/// Outcome of a resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionStatus {
    /// Exactly one declaration (possibly in several worktrees of the same
    /// repository, or several overloads).
    Resolved,
    /// Several different declarations fit; `targets` lists them.
    Ambiguous,
    /// An import names it but no indexed worktree declares it (a library
    /// or the JDK).
    External,
    /// Name-only candidates for a member of an expression; the owner type
    /// is unknown without type information (Tier 1).
    Approximate,
    /// Not found.
    Unresolved,
}

/// Which rule found the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedVia {
    /// Declared in the same file.
    SameFile,
    /// An explicit import.
    Import,
    /// A Kotlin import alias.
    Alias,
    /// The file's own package.
    SamePackage,
    /// A wildcard (star) import.
    WildcardImport,
    /// A default import (`java.lang`, `kotlin.*`).
    DefaultImport,
    /// Written fully or partly qualified.
    Qualified,
    /// Matched by name only.
    NameOnly,
}

/// Result of resolving the name at a position.
#[derive(Debug, Clone, Serialize)]
pub struct Resolution {
    /// Outcome.
    pub status: ResolutionStatus,
    /// The name under the cursor.
    pub name: String,
    /// Its dotted qualifier, if any.
    pub qualifier: String,
    /// Rule that found the target(s).
    pub via: Option<ResolvedVia>,
    /// Declarations, best first. Locations within a target put the
    /// requesting worktree first.
    pub targets: Vec<SymbolHit>,
    /// For `External`: the imported name.
    pub import: Option<String>,
    /// For `Unresolved`: packages it may come from that no worktree
    /// declares anything in (wildcard and default imports).
    pub maybe_from: Vec<String>,
}

impl Resolution {
    fn new(status: ResolutionStatus, name: &str, qualifier: &str) -> Self {
        Self {
            status,
            name: name.to_owned(),
            qualifier: qualifier.to_owned(),
            via: None,
            targets: Vec::new(),
            import: None,
            maybe_from: Vec::new(),
        }
    }
}

/// A declaration found in one pool.
#[derive(Debug, Clone)]
struct Found {
    pool: String,
    rec: SymbolRecord,
    locs: Vec<Location>,
}

enum Step {
    Hits(ResolvedVia, Vec<Found>),
    External(String),
    Miss(Vec<String>),
}

struct Ctx<'a> {
    root: PathBuf,
    rel: &'a str,
    pool: Option<String>,
    pools: Vec<PoolViews>,
    info: FileInfo,
    local: Vec<SymbolDef>,
    lang: &'static str,
    defaults: &'static [&'static str],
}

fn join(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_owned(),
        (_, true) => a.to_owned(),
        _ => format!("{a}.{b}"),
    }
}

impl Indexer {
    /// Resolves the name at `pos` in a file of an indexed worktree.
    /// `text` is the file's current text (it may be unsaved).
    ///
    /// # Errors
    /// Syntax or symbol index failures. A file in an unknown language
    /// gives `Unresolved`.
    pub fn resolve(
        &self,
        root: &Path,
        rel_path: &str,
        text: &str,
        pos: Pos,
    ) -> Result<Resolution, IndexError> {
        let Some(lang) = self.registry().for_path(Path::new(rel_path)) else {
            return Ok(Resolution::new(ResolutionStatus::Unresolved, "", ""));
        };
        let doc = Document::new(lang, text.to_owned())?;
        let Some(reference) = doc.reference_at(pos) else {
            return Ok(Resolution::new(ResolutionStatus::Unresolved, "", ""));
        };
        let root = canonical(root);
        let pool = self.view(&root).map(|v| r(&v).pool.clone());
        let ctx = Ctx {
            root,
            rel: rel_path,
            pool,
            pools: self.by_pool(&[]),
            info: doc.file_info(),
            local: doc.symbols(),
            lang: doc.language().id(),
            defaults: doc.language().default_imports(),
        };
        let name = reference.name.as_str();
        let qualifier = reference.qualifier.join(".");
        let mut res = Resolution::new(ResolutionStatus::Unresolved, name, &qualifier);

        if reference.on_expression {
            return self.approximate(&ctx, res);
        }
        let step = if reference.qualifier.is_empty() {
            self.simple(&ctx, name)?
        } else {
            self.qualified(&ctx, &reference.qualifier, name)?
        };
        match step {
            Step::Hits(via, found) => {
                res.via = Some(via);
                let (status, targets) = finish(&ctx, found);
                res.status = status;
                res.targets = targets;
            }
            Step::External(import) => {
                res.status = ResolutionStatus::External;
                res.via = Some(ResolvedVia::Import);
                res.import = Some(import);
            }
            Step::Miss(maybe) => {
                if reference.qualifier.is_empty() {
                    res.maybe_from = maybe;
                } else {
                    // `value.member` where `value` is not a type: fall back
                    // to name-only candidates.
                    return self.approximate(&ctx, res);
                }
            }
        }
        Ok(res)
    }

    fn query(
        &self,
        ctx: &Ctx<'_>,
        f: impl Fn(&SymbolIndex) -> Result<Vec<SymbolRecord>, IndexError>,
    ) -> Result<Vec<Found>, IndexError> {
        let mut out = Vec::new();
        for (pool, views) in &ctx.pools {
            for rec in f(&pool.symbols)? {
                let locs = self.locate(&rec, views);
                if !locs.is_empty() {
                    out.push(Found {
                        pool: pool.key.clone(),
                        rec,
                        locs,
                    });
                }
            }
        }
        Ok(out)
    }

    fn has_package(&self, ctx: &Ctx<'_>, package: &str) -> Result<bool, IndexError> {
        for (pool, _) in &ctx.pools {
            if pool.symbols.has_package(package)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn local(ctx: &Ctx<'_>, name: &str) -> Vec<Found> {
        ctx.local
            .iter()
            .filter(|s| s.name == name)
            .map(|s| {
                let parent = join(&ctx.info.package, &s.container);
                Found {
                    pool: ctx.pool.clone().unwrap_or_default(),
                    rec: SymbolRecord {
                        name: s.name.clone(),
                        kind: s.kind,
                        package: ctx.info.package.clone(),
                        container: s.container.clone(),
                        fqn: join(&parent, &s.name),
                        detail: s.detail.clone(),
                        lang: ctx.lang.to_owned(),
                        line: s.selection.start.line,
                        col: s.selection.start.col,
                        end_col: s.selection.end.col,
                        oid: None,
                    },
                    locs: vec![Location {
                        root: ctx.root.clone(),
                        path: ctx.rel.to_owned(),
                        line: s.selection.start.line,
                        col: s.selection.start.col,
                        end_col: s.selection.end.col,
                    }],
                }
            })
            .collect()
    }

    /// Resolves a simple name by the precedence rules.
    fn simple(&self, ctx: &Ctx<'_>, name: &str) -> Result<Step, IndexError> {
        let local = Self::local(ctx, name);
        if !local.is_empty() {
            return Ok(Step::Hits(ResolvedVia::SameFile, local));
        }
        if let Some(imp) = ctx.info.imports.iter().find(|i| i.binds() == Some(name)) {
            let found = self.query(ctx, |s| s.by_fqn(&imp.path))?;
            let via = if imp.alias.is_some() {
                ResolvedVia::Alias
            } else {
                ResolvedVia::Import
            };
            if !found.is_empty() {
                return Ok(Step::Hits(via, found));
            }
            return Ok(Step::External(imp.path.clone()));
        }
        let pkg = self.query(ctx, |s| s.in_parent(&ctx.info.package, name))?;
        if !pkg.is_empty() {
            return Ok(Step::Hits(ResolvedVia::SamePackage, pkg));
        }
        let mut maybe = Vec::new();
        let mut wild = Vec::new();
        for imp in ctx.info.imports.iter().filter(|i| i.wildcard) {
            let found = self.query(ctx, |s| s.in_parent(&imp.path, name))?;
            if found.is_empty() {
                if !self.has_package(ctx, &imp.path)? {
                    maybe.push(imp.path.clone());
                }
            } else {
                wild.extend(found);
            }
        }
        if !wild.is_empty() {
            return Ok(Step::Hits(ResolvedVia::WildcardImport, wild));
        }
        let mut def = Vec::new();
        for pkg in ctx.defaults {
            let found = self.query(ctx, |s| s.in_parent(pkg, name))?;
            if found.is_empty() {
                maybe.push((*pkg).to_owned());
            }
            def.extend(found);
        }
        if !def.is_empty() {
            return Ok(Step::Hits(ResolvedVia::DefaultImport, def));
        }
        Ok(Step::Miss(maybe))
    }

    /// Resolves `a.b.Name`.
    fn qualified(
        &self,
        ctx: &Ctx<'_>,
        qualifier: &[String],
        name: &str,
    ) -> Result<Step, IndexError> {
        let q = qualifier.join(".");
        let full = join(&q, name);
        let found = self.query(ctx, |s| s.by_fqn(&full))?;
        if !found.is_empty() {
            return Ok(Step::Hits(ResolvedVia::Qualified, found));
        }
        let Some((head, rest)) = qualifier.split_first() else {
            return Ok(Step::Miss(Vec::new()));
        };
        let tail = join(&rest.join("."), name);
        match self.simple(ctx, head)? {
            Step::Hits(_, heads) => {
                let fqns: BTreeSet<String> = heads
                    .into_iter()
                    .filter(|h| h.rec.kind.is_type())
                    .map(|h| h.rec.fqn)
                    .collect();
                let mut out = Vec::new();
                for h in fqns {
                    out.extend(self.query(ctx, |s| s.by_fqn(&join(&h, &tail)))?);
                }
                if out.is_empty() {
                    Ok(Step::Miss(Vec::new()))
                } else {
                    Ok(Step::Hits(ResolvedVia::Qualified, out))
                }
            }
            Step::External(import) => Ok(Step::External(join(&import, &tail))),
            Step::Miss(_) => Ok(Step::Miss(Vec::new())),
        }
    }

    fn approximate(&self, ctx: &Ctx<'_>, mut res: Resolution) -> Result<Resolution, IndexError> {
        let found = self.query(ctx, |s| s.by_name(&res.name, 200))?;
        let (_, mut targets) = finish(ctx, found);
        targets.truncate(20);
        res.status = if targets.is_empty() {
            ResolutionStatus::Unresolved
        } else {
            ResolutionStatus::Approximate
        };
        res.via = (!targets.is_empty()).then_some(ResolvedVia::NameOnly);
        res.targets = targets;
        Ok(res)
    }
}

/// Groups found declarations into targets and decides between resolved
/// and ambiguous.
fn finish(ctx: &Ctx<'_>, found: Vec<Found>) -> (ResolutionStatus, Vec<SymbolHit>) {
    // fqn -> pool -> hit
    let mut by_fqn: BTreeMap<String, BTreeMap<String, SymbolHit>> = BTreeMap::new();
    for f in found {
        let hit = by_fqn
            .entry(f.rec.fqn.clone())
            .or_default()
            .entry(f.pool.clone())
            .or_insert_with(|| SymbolHit {
                name: f.rec.name.clone(),
                kind: f.rec.kind,
                fqn: f.rec.fqn.clone(),
                container: f.rec.container.clone(),
                package: f.rec.package.clone(),
                detail: f.rec.detail.clone(),
                lang: f.rec.lang.clone(),
                score: 0,
                locations: Vec::new(),
            });
        for l in f.locs {
            if !hit.locations.contains(&l) {
                hit.locations.push(l);
            }
        }
    }
    let mine = ctx.pool.clone().unwrap_or_default();
    let mut targets = Vec::new();
    for (_, mut pools) in by_fqn {
        // The requester's own repository wins over copies elsewhere.
        if let Some(own) = pools.remove(&mine) {
            targets.push(own);
        } else {
            targets.extend(pools.into_values());
        }
    }
    for t in &mut targets {
        t.locations.sort_by_key(|l| {
            (
                l.root != ctx.root,
                !(l.root == ctx.root && l.path == ctx.rel),
                l.root.clone(),
                l.path.clone(),
                l.line,
            )
        });
        t.score = i32::from(t.locations.first().is_some_and(|l| l.root == ctx.root));
    }
    targets.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.fqn.cmp(&b.fqn)));
    let status = match targets.len() {
        0 => ResolutionStatus::Unresolved,
        1 => ResolutionStatus::Resolved,
        _ => ResolutionStatus::Ambiguous,
    };
    (status, targets)
}
