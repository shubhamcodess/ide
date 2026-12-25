//! The Spring side of a repository: its beans, what asks for them, endpoints
//! and configuration, put together from the facts of its files.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use mod_build::model::{Project, RootKind};
use serde::Serialize;

use crate::config::{self, Config, canon, kebab};
use crate::facts::{Ann, Class, Facts, Kind, Member, Piece, Span, Ty, find};
use crate::meta::{Jars, Origin, Property};

/// Annotations that make a class a bean.
const STEREOTYPES: &[&str] = &[
    "Component",
    "Service",
    "Repository",
    "Controller",
    "RestController",
    "Configuration",
    "SpringBootApplication",
    "ControllerAdvice",
    "RestControllerAdvice",
    "AutoConfiguration",
    "Named",
    "Endpoint",
    "RestControllerEndpoint",
    "WebEndpoint",
    "GrpcService",
    "JobScope",
    "StepScope",
];
/// Library interfaces whose sub-interfaces become beans.
const REPOSITORIES: &[&str] = &[
    "Repository",
    "CrudRepository",
    "ListCrudRepository",
    "PagingAndSortingRepository",
    "ListPagingAndSortingRepository",
    "JpaRepository",
    "JpaSpecificationExecutor",
    "MongoRepository",
    "ReactiveMongoRepository",
    "ReactiveCrudRepository",
    "ReactiveSortingRepository",
    "CoroutineCrudRepository",
    "CoroutineSortingRepository",
    "R2dbcRepository",
    "ElasticsearchRepository",
    "CassandraRepository",
    "Neo4jRepository",
    "KeyValueRepository",
];
/// Types that hold a bean, or all of them.
const HOLDERS: &[&str] = &[
    "Optional",
    "ObjectProvider",
    "Provider",
    "ObjectFactory",
    "Lazy",
];
const MANY: &[&str] = &[
    "List",
    "Set",
    "Collection",
    "Map",
    "Stream",
    "Iterable",
    "MutableList",
];
const WEB: &[&str] = &["Controller", "RestController"];
const CLIENTS: &[&str] = &["FeignClient", "HttpExchange", "RegisterRestClient"];
/// Larger files are no source anyone wrote.
const LARGEST: u64 = 1024 * 1024;
/// Most files read for one repository.
const MOST_FILES: usize = 30_000;

/// A module of the build.
#[derive(Debug, Clone, Default)]
pub struct Part {
    /// Its name.
    pub name: String,
    /// It and the modules it uses, by place in the list.
    pub reach: BTreeSet<usize>,
    /// Libraries it runs with.
    pub jars: Vec<PathBuf>,
}

/// A read source file.
#[derive(Debug, Clone)]
pub struct Source {
    /// Below the repository.
    pub path: String,
    /// Its module.
    pub part: usize,
    /// In the tests.
    pub test: bool,
    /// What it says.
    pub facts: Arc<Facts>,
}

/// A read configuration file.
#[derive(Debug, Clone)]
pub struct Conf {
    /// Below the repository.
    pub path: String,
    /// Its module.
    pub part: usize,
    /// In the tests.
    pub test: bool,
    /// What it says.
    pub config: Arc<Config>,
}

/// A class by its file and place in it.
pub type ClassId = (usize, usize);

/// A bean.
#[derive(Debug, Clone)]
pub struct Bean {
    /// Its name.
    pub name: String,
    /// The simple name of its type.
    pub ty: String,
    /// Every type it can stand for: full names of ours, simple ones of libraries.
    pub types: BTreeSet<String>,
    /// What it extends is not known to the end.
    pub open: bool,
    /// `component`, `method`, `repository`, `client`, `properties`, `application`, `mapper`.
    pub kind: &'static str,
    /// File.
    pub source: usize,
    /// Place of its name.
    pub at: Span,
    /// Its class.
    pub class: ClassId,
    /// `@Primary`.
    pub primary: bool,
    /// Qualifiers besides its name.
    pub qualifiers: Vec<String>,
    /// Only in these profiles.
    pub profiles: Vec<String>,
    /// Only under a condition.
    pub conditional: bool,
}

/// A place that asks for a bean.
#[derive(Debug, Clone)]
pub struct Need {
    /// The type asked for.
    pub ty: Ty,
    /// Its key: full name of ours, simple one of a library.
    pub key: String,
    /// Declared in this repository.
    pub own: bool,
    /// The name it has.
    pub name: String,
    /// `@Qualifier` or `@Named`.
    pub qualifier: Option<String>,
    /// It may be missing.
    pub optional: bool,
    /// It takes all there are.
    pub many: bool,
    /// Injected into a field.
    pub field: bool,
    /// File.
    pub source: usize,
    /// Place of its name.
    pub at: Span,
    /// The class that asks.
    pub class: ClassId,
}

/// An endpoint, a call to one, or something else that starts code.
#[derive(Debug, Clone, Serialize)]
pub struct Endpoint {
    /// `GET`; `ANY` when none is named; for others what they listen to.
    pub method: String,
    /// `/orders/{id}`, a topic or a schedule.
    pub path: String,
    /// `server`, `client`, `call`, `listener`, `schedule`, `event`.
    pub kind: &'static str,
    /// `OrderApi.get`.
    pub handler: String,
    /// The service a client is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// Told apart from others by more than its path (headers, parameters).
    #[serde(skip)]
    pub narrow: bool,
    /// File.
    #[serde(skip)]
    pub source: usize,
    /// Place.
    #[serde(skip)]
    pub at: Span,
}

/// All of it.
#[derive(Debug, Clone, Default)]
pub struct Model {
    /// The repository.
    pub root: PathBuf,
    /// Uses Spring.
    pub spring: bool,
    /// The libraries are those of the build files as they are now.
    pub fresh: bool,
    /// Version of Spring Boot.
    pub boot: Option<String>,
    /// Modules.
    pub parts: Vec<Part>,
    /// Sources.
    pub sources: Vec<Source>,
    /// Configuration files.
    pub configs: Vec<Conf>,
    /// Beans.
    pub beans: Vec<Bean>,
    /// Places that ask for beans.
    pub needs: Vec<Need>,
    /// Endpoints.
    pub endpoints: Vec<Endpoint>,
    /// Keys by [`canon`].
    pub keys: BTreeMap<String, Property>,
    by_name: HashMap<String, Vec<ClassId>>,
    by_type: HashMap<String, Vec<usize>>,
    /// Which components ask for which in their constructors, once wanted.
    pub(crate) asks: std::sync::OnceLock<HashMap<ClassId, Vec<ClassId>>>,
    constants: HashMap<String, Vec<Piece>>,
}

#[derive(Debug, Clone)]
enum Read {
    Source(Arc<Facts>),
    Config(Arc<Config>),
}

/// Read files, kept while they stay as they are.
#[derive(Debug, Default)]
pub struct Cache {
    files: HashMap<PathBuf, (SystemTime, u64, Read)>,
}

fn walk(dir: &Path, out: &mut Vec<(PathBuf, SystemTime, u64)>) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    for e in list.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            walk(&e.path(), out);
        } else if kind.is_file()
            && let Ok(m) = e.metadata()
            && m.len() <= LARGEST
            && out.len() < MOST_FILES
        {
            out.push((
                e.path(),
                m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                m.len(),
            ));
        }
    }
}

/// The files of a repository as they are now.
#[derive(Debug, Default)]
pub struct Scan {
    files: Vec<(usize, bool, (PathBuf, SystemTime, u64))>,
    /// Changes when one of them does.
    pub stamp: u64,
}

/// Looks which files there are; reads none.
#[must_use]
pub fn scan(project: &Project) -> Scan {
    use std::hash::{Hash, Hasher};
    let mut found = Vec::new();
    for (i, p) in project.modules.iter().enumerate() {
        for s in &p.sources {
            let test = matches!(
                s.kind,
                RootKind::Test | RootKind::TestResources | RootKind::TestGenerated
            );
            let mut list = Vec::new();
            walk(&project.root.join(&s.path), &mut list);
            found.extend(list.into_iter().map(|f| (i, test, f)));
        }
        // Beside the program Spring looks here too.
        let dir = project.root.join(&p.dir);
        for d in [dir.clone(), dir.join("config")] {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let named = e
                    .file_name()
                    .to_str()
                    .is_some_and(|n| config::is_config(n).is_some());
                if named
                    && let Ok(meta) = e.metadata()
                    && meta.is_file()
                {
                    let t = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    found.push((i, false, (e.path(), t, meta.len())));
                }
            }
        }
    }
    found.retain(|(_, _, (p, ..))| {
        p.extension().is_some_and(|e| e == "java" || e == "kt")
            || p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| config::is_config(n).is_some())
    });
    found.sort_by(|a, b| a.2.0.cmp(&b.2.0));
    found.dedup_by(|a, b| a.2.0 == b.2.0);
    let mut h = std::hash::DefaultHasher::new();
    project.fingerprint.hash(&mut h);
    found.hash(&mut h);
    Scan {
        files: found,
        stamp: h.finish(),
    }
}

/// Whether a build uses Spring at all; asked before any source is read.
#[must_use]
pub fn uses_spring(project: &Project, jars: &[PathBuf]) -> bool {
    project.modules.iter().any(|m| {
        m.dependencies
            .iter()
            .any(|d| d.coords.group.starts_with("org.springframework"))
    }) || jars.iter().any(|j| {
        j.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("spring-context-") || n.starts_with("spring-boot-"))
    })
}

/// Reads one file as what its name says it is.
fn read_file(path: &Path) -> Option<Read> {
    let name = path.file_name()?.to_str()?;
    if let Some(profile) = config::is_config(name) {
        let text = std::fs::read_to_string(path).ok()?;
        return Some(Read::Config(Arc::new(config::read(
            &text,
            !Path::new(name)
                .extension()
                .is_some_and(|e| e == "properties"),
            profile,
        ))));
    }
    let kotlin = match path.extension()?.to_str()? {
        "java" => false,
        "kt" => true,
        _ => return None,
    };
    let text = std::fs::read_to_string(path).ok()?;
    crate::facts::read(&text, kotlin).map(|f| Read::Source(Arc::new(f)))
}

/// Puts the model of a repository together. Only files that changed are read.
pub fn build(
    project: &Project,
    scan: Scan,
    jars_of: &dyn Fn(&str) -> Vec<PathBuf>,
    fresh: bool,
    cache: &mut Cache,
    jars: &Jars,
) -> Model {
    let root = project.root.clone();
    let mut m = Model {
        root: root.clone(),
        fresh,
        ..Model::default()
    };
    let at: HashMap<&str, usize> = project
        .modules
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i))
        .collect();
    for (i, p) in project.modules.iter().enumerate() {
        let mut reach = BTreeSet::from([i]);
        let mut next = vec![i];
        while let Some(n) = next.pop() {
            for d in project
                .modules
                .get(n)
                .into_iter()
                .flat_map(|x| &x.depends_on)
            {
                if let Some(d) = at.get(d.as_str())
                    && reach.insert(*d)
                {
                    next.push(*d);
                }
            }
        }
        m.parts.push(Part {
            name: p.name.clone(),
            reach,
            jars: jars_of(&p.name),
        });
    }
    let all: BTreeSet<PathBuf> = m.parts.iter().flat_map(|p| p.jars.clone()).collect();
    let all: Vec<PathBuf> = all.into_iter().collect();
    m.spring = uses_spring(project, &all);
    if !m.spring {
        return m;
    }
    m.boot = all.iter().find_map(|j| {
        let n = j.file_name()?.to_str()?;
        let v = n.strip_prefix("spring-boot-")?.strip_suffix(".jar")?;
        v.starts_with(|c: char| c.is_ascii_digit())
            .then(|| v.to_owned())
    });
    m.files(scan, cache);
    for j in &all {
        for p in jars.of(j).iter() {
            m.keys.entry(canon(&p.name)).or_insert_with(|| p.clone());
        }
    }
    m.put_together();
    m
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

impl Model {
    fn files(&mut self, found: Scan, cache: &mut Cache) {
        let old = std::mem::take(&mut cache.files);
        let found = found.files;
        // Files that changed are read side by side.
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
        let fresh: Vec<&PathBuf> = found
            .iter()
            .filter(|(_, _, (p, t, l))| !old.get(p).is_some_and(|(a, b, _)| a == t && b == l))
            .map(|(_, _, (p, ..))| p)
            .collect();
        let size = fresh.len().div_ceil(threads).max(1);
        let read: HashMap<PathBuf, Read> = std::thread::scope(|s| {
            let jobs: Vec<_> = fresh
                .chunks(size)
                .map(|c| {
                    s.spawn(move || {
                        c.iter()
                            .filter_map(|p| Some(((*p).clone(), read_file(p)?)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            jobs.into_iter()
                .filter_map(|j| j.join().ok())
                .flatten()
                .collect()
        });
        for (part, test, (p, t, len)) in found {
            let Some(what) = read
                .get(&p)
                .cloned()
                .or_else(|| old.get(&p).map(|(_, _, r)| r.clone()))
            else {
                continue;
            };
            let path = rel(&self.root, &p);
            match &what {
                Read::Source(facts) => self.sources.push(Source {
                    path,
                    part,
                    test,
                    facts: Arc::clone(facts),
                }),
                Read::Config(c) => self.configs.push(Conf {
                    path,
                    part,
                    test,
                    config: Arc::clone(c),
                }),
            }
            cache.files.insert(p, (t, len, what));
        }
    }

    /// The same with the text of one file as the editor has it.
    #[must_use]
    pub fn with(&self, path: &str, text: &str) -> Self {
        let mut m = self.clone();
        if let Some(s) = m.sources.iter_mut().find(|s| s.path == path) {
            if let Some(f) = crate::facts::read(text, s.facts.kotlin) {
                s.facts = Arc::new(f);
            }
        } else if let Some(c) = m.configs.iter_mut().find(|c| c.path == path) {
            let name = path.rsplit('/').next().unwrap_or(path);
            c.config = Arc::new(config::read(
                text,
                !name.ends_with("properties"),
                config::is_config(name).flatten(),
            ));
            return m;
        } else {
            return m;
        }
        m.keys.retain(|_, p| matches!(p.origin, Origin::Library(_)));
        m.put_together();
        m
    }

    fn put_together(&mut self) {
        self.by_name.clear();
        self.by_type.clear();
        self.asks = std::sync::OnceLock::new();
        self.constants.clear();
        self.beans.clear();
        self.needs.clear();
        self.endpoints.clear();
        for (i, s) in self.sources.iter().enumerate() {
            for m in &s.facts.loose {
                if !m.value.is_empty() {
                    self.constants.insert(m.name.clone(), m.value.clone());
                }
            }
            for (j, c) in s.facts.classes.iter().enumerate() {
                self.by_name
                    .entry(c.simple().to_owned())
                    .or_default()
                    .push((i, j));
                for m in &c.members {
                    if m.kind == Kind::Field && !m.value.is_empty() {
                        self.constants
                            .insert(format!("{}.{}", c.simple(), m.name), m.value.clone());
                    }
                }
            }
        }
        self.own_keys();
        self.find_beans();
        for (i, b) in self.beans.iter().enumerate() {
            for t in &b.types {
                self.by_type.entry(t.clone()).or_default().push(i);
            }
        }
        self.find_needs();
        self.find_endpoints();
    }

    /// The class of an id.
    #[must_use]
    pub fn class(&self, id: ClassId) -> Option<&Class> {
        self.sources.get(id.0)?.facts.classes.get(id.1)
    }

    /// Full name of a class of this repository.
    #[must_use]
    pub fn full(&self, id: ClassId) -> String {
        let (Some(s), Some(c)) = (self.sources.get(id.0), self.class(id)) else {
            return String::new();
        };
        if s.facts.package.is_empty() {
            c.name.clone()
        } else {
            format!("{}.{}", s.facts.package, c.name)
        }
    }

    /// The class a name in a file means, if it is one of this repository.
    #[must_use]
    pub fn resolve(&self, source: usize, name: &str) -> Option<ClassId> {
        let simple = name.rsplit('.').next()?;
        let list = self.by_name.get(simple)?;
        let facts = &self.sources.get(source)?.facts;
        if name.contains('.')
            && let Some(id) = list.iter().find(|id| self.full(**id) == name)
        {
            return Some(*id);
        }
        // Imported from elsewhere: not ours, however many have the name.
        if let Some(i) = facts
            .imports
            .iter()
            .find(|i| i.rsplit('.').next() == Some(simple))
        {
            return list.iter().find(|id| self.full(**id) == *i).copied();
        }
        let near = |id: &&ClassId| {
            self.sources.get(id.0).is_some_and(|s| {
                s.facts.package == facts.package
                    || facts
                        .imports
                        .iter()
                        .any(|i| i.strip_suffix(".*") == Some(s.facts.package.as_str()))
            })
        };
        list.iter()
            .find(|id| id.0 == source)
            .or_else(|| list.iter().find(near))
            .copied()
    }

    /// The class of a name that only one here has.
    #[must_use]
    pub fn any_named(&self, name: &str) -> Option<ClassId> {
        match self.by_name.get(name)?.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// The key a type goes by, and whether it is ours.
    #[must_use]
    pub fn key_of(&self, source: usize, ty: &Ty) -> (String, bool) {
        self.resolve(source, &ty.full)
            .map_or_else(|| (ty.name.clone(), false), |id| (self.full(id), true))
    }

    /// Every type a class is, and whether some of it is not known.
    #[must_use]
    pub fn types_of(&self, id: ClassId) -> (BTreeSet<String>, bool) {
        let (mut out, mut open) = (BTreeSet::new(), false);
        let mut next = vec![id];
        while let Some(id) = next.pop() {
            if !out.insert(self.full(id)) {
                continue;
            }
            for s in self.class(id).into_iter().flat_map(|c| &c.supers) {
                match self.resolve(id.0, &s.full) {
                    Some(up) => next.push(up),
                    None => {
                        open = true;
                        out.insert(s.name.clone());
                    }
                }
            }
        }
        (out, open)
    }

    /// The text of pieces, with constants put in; `None` when one is not known.
    #[must_use]
    pub fn text(&self, class: Option<ClassId>, pieces: &[Piece]) -> Option<String> {
        self.text_within(class, pieces, 0)
    }

    fn text_within(
        &self,
        class: Option<ClassId>,
        pieces: &[Piece],
        depth: usize,
    ) -> Option<String> {
        if depth > 8 {
            return None;
        }
        let mut out = String::new();
        for p in pieces {
            match p {
                Piece::Text(t, _) => out.push_str(t),
                Piece::Name(n, _) => {
                    let parts: Vec<&str> = n.rsplit('.').take(2).collect();
                    let found = match parts.as_slice() {
                        [name, of] => self.constants.get(&format!("{of}.{name}")),
                        [name] => class
                            .and_then(|c| self.class(c))
                            .and_then(|c| self.constants.get(&format!("{}.{name}", c.simple())))
                            .or_else(|| self.constants.get(*name))
                            .or_else(|| {
                                // `import static x.Paths.ORDERS`
                                let f = &self.sources.get(class?.0)?.facts;
                                let i = f
                                    .imports
                                    .iter()
                                    .find(|i| i.ends_with(&format!(".{name}")))?;
                                let of = i.rsplit('.').nth(1)?;
                                self.constants.get(&format!("{of}.{name}"))
                            }),
                        _ => None,
                    };
                    out.push_str(&self.text_within(class, found?, depth + 1)?);
                }
            }
        }
        Some(out)
    }

    /// All texts of an annotation's argument.
    #[must_use]
    pub fn texts(&self, class: Option<ClassId>, a: &Ann, names: &[&str]) -> Vec<String> {
        a.arg(names)
            .into_iter()
            .flat_map(|a| &a.items)
            .filter_map(|p| self.text(class, p))
            .collect()
    }

    /// Whether an annotation is one of these, or is itself marked with one.
    #[must_use]
    pub fn means(&self, source: usize, a: &Ann, names: &[&str]) -> bool {
        if names.contains(&a.name.as_str()) {
            return true;
        }
        self.resolve(source, &a.name)
            .and_then(|id| Some((id, self.class(id)?)))
            .is_some_and(|(_, c)| c.kind == "annotation" && c.ann(names).is_some())
    }

    // ---- keys of our own ----

    fn own_keys(&mut self) {
        let mut out = Vec::new();
        for (i, s) in self.sources.iter().enumerate() {
            for (j, c) in s.facts.classes.iter().enumerate() {
                if let Some(a) = c.ann(&["ConfigurationProperties"]) {
                    let prefix = self
                        .texts(Some((i, j)), a, &["prefix", "value"])
                        .into_iter()
                        .next()
                        .unwrap_or_default();
                    self.keys_of((i, j), &prefix, 0, &mut out);
                }
                for m in &c.members {
                    if let Some(a) = find(&m.anns, &["ConfigurationProperties"])
                        && m.kind == Kind::Method
                        && let Some(id) = self.resolve(i, &m.ty.full)
                        && let Some(prefix) =
                            self.texts(Some((i, j)), a, &["prefix", "value"]).first()
                    {
                        self.keys_of(id, prefix, 0, &mut out);
                    }
                }
            }
        }
        for p in out {
            self.keys.insert(canon(&p.name), p);
        }
    }

    fn keys_of(&self, id: ClassId, prefix: &str, depth: usize, out: &mut Vec<Property>) {
        let (Some(c), Some(s)) = (self.class(id), self.sources.get(id.0)) else {
            return;
        };
        if depth > 8 {
            return;
        }
        let ctor = c
            .members
            .iter()
            .filter(|m| m.kind == Kind::Constructor)
            .max_by_key(|m| m.params.len());
        let fields: Vec<(&str, &Ty, Span, &str)> = c
            .members
            .iter()
            .filter(|m| m.kind == Kind::Field && !m.mods.fixed)
            .map(|m| (m.name.as_str(), &m.ty, m.at, m.doc.as_str()))
            .chain(
                ctor.into_iter()
                    .flat_map(|m| &m.params)
                    .map(|p| (p.name.as_str(), &p.ty, p.at, "")),
            )
            .collect();
        let mut seen = BTreeSet::new();
        for (name, ty, at, doc) in fields {
            if !seen.insert(name) {
                continue;
            }
            let key = if prefix.is_empty() {
                kebab(name)
            } else {
                format!("{prefix}.{}", kebab(name))
            };
            let below = self.resolve(id.0, &ty.full);
            let mut values = Vec::new();
            if let Some(b) = below.and_then(|b| self.class(b)) {
                if b.kind == "enum" {
                    values = b
                        .constants
                        .iter()
                        .map(|c| (c.to_lowercase().replace('_', "-"), String::new()))
                        .collect();
                } else if let Some(b) = below {
                    self.keys_of(b, &key, depth + 1, out);
                    continue;
                }
            }
            // Elements of a list or map have keys too.
            if let Some(e) = ty.args.last().and_then(|a| self.resolve(id.0, &a.full))
                && self.class(e).is_some_and(|c| c.kind != "enum")
            {
                let below = if ty.name == "Map" || ty.name == "MutableMap" {
                    format!("{key}.*")
                } else {
                    key.clone()
                };
                self.keys_of(e, &below, depth + 1, out);
            }
            out.push(Property {
                name: key,
                ty: shown(ty),
                doc: doc.to_owned(),
                default: None,
                gone: None,
                values,
                origin: Origin::Own(s.path.clone(), at),
            });
        }
    }

    /// The property a key is about: itself, or one that takes anything below it.
    #[must_use]
    pub fn property(&self, key: &str) -> Option<&Property> {
        let c = canon(key);
        if let Some(p) = self.keys.get(&c) {
            return Some(p);
        }
        // `a.<any>.b` for elements of a map.
        let parts: Vec<&str> = c.split('.').collect();
        for i in 1..parts.len() {
            let mut p = parts.clone();
            if let Some(x) = p.get_mut(i) {
                *x = "*";
            }
            if let Some(p) = self.keys.get(&p.join(".")) {
                return Some(p);
            }
        }
        (1..parts.len()).rev().find_map(|n| {
            self.keys
                .get(&parts.get(..n)?.join("."))
                .filter(|p| p.open())
        })
    }

    /// Whether keys below this are known at all.
    #[must_use]
    pub fn known_below(&self, key: &str) -> bool {
        let c = format!("{}.", canon(key));
        self.keys
            .range(c.clone()..)
            .next()
            .is_some_and(|(k, _)| k.starts_with(&c))
    }

    /// Where the configuration sets a key, as seen from a module.
    pub fn set_in<'a>(
        &'a self,
        key: &str,
        part: Option<usize>,
    ) -> impl Iterator<Item = (&'a Conf, &'a config::Entry)> + use<'a> {
        let c = canon(key);
        self.configs
            .iter()
            .filter(move |f| {
                part.is_none_or(|p| {
                    self.parts
                        .iter()
                        .any(|x| x.reach.contains(&p) && x.reach.contains(&f.part))
                })
            })
            .flat_map(move |f| {
                let c = c.clone();
                f.config
                    .entries
                    .iter()
                    .filter(move |e| canon(&e.key) == c)
                    .map(move |e| (f, e))
            })
    }

    /// Every profile that is named anywhere, with how often.
    #[must_use]
    pub fn profiles(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for p in self
            .configs
            .iter()
            .flat_map(|c| &c.config.docs)
            .flatten()
            .chain(self.beans.iter().flat_map(|b| &b.profiles))
        {
            for w in p
                .split(|c: char| "!&|() ".contains(c))
                .filter(|w| !w.is_empty())
            {
                *out.entry(w.to_owned()).or_insert(0) += 1;
            }
        }
        out
    }

    // ---- beans ----

    fn find_beans(&mut self) {
        let mut out: Vec<Bean> = Vec::new();
        let imported = self.named_in("Import");
        for (i, s) in self.sources.iter().enumerate() {
            for (j, c) in s.facts.classes.iter().enumerate() {
                let id = (i, j);
                if self.made_by_mapper(id, c) {
                    continue;
                }
                if let Some(b) = self.class_bean(id, c) {
                    out.push(b);
                } else if imported.contains(&id) && c.kind == "class" {
                    let (types, open) = self.types_of(id);
                    out.push(Bean {
                        name: self.full(id),
                        ty: c.simple().to_owned(),
                        types,
                        open,
                        kind: "component",
                        source: i,
                        at: c.at,
                        class: id,
                        primary: false,
                        qualifiers: Vec::new(),
                        profiles: Vec::new(),
                        conditional: false,
                    });
                }
                for m in &c.members {
                    if m.kind == Kind::Method
                        && let Some(a) = find(&m.anns, &["Bean"])
                    {
                        out.push(self.method_bean(id, c, m, a));
                    }
                }
            }
        }
        self.beans = out;
    }

    /// The classes named in an annotation wherever it stands.
    #[must_use]
    pub fn named_in(&self, ann: &str) -> BTreeSet<ClassId> {
        let mut out = BTreeSet::new();
        for (i, s) in self.sources.iter().enumerate() {
            for a in s.facts.classes.iter().flat_map(|c| &c.anns) {
                if a.name != ann {
                    continue;
                }
                for w in a.args.iter().flat_map(|x| {
                    x.raw
                        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.')
                }) {
                    let w = w.trim_end_matches(".class");
                    if let Some(id) = self.resolve(i, w) {
                        out.insert(id);
                    }
                }
            }
        }
        out
    }

    /// The class a generator wrote for a `@Mapper`: the mapper is the bean.
    fn made_by_mapper(&self, id: ClassId, c: &Class) -> bool {
        c.simple().ends_with("Impl")
            && c.supers.iter().any(|s| {
                format!("{}Impl", s.name) == c.simple()
                    && self
                        .resolve(id.0, &s.full)
                        .and_then(|u| self.class(u))
                        .is_some_and(|u| u.ann(&["Mapper"]).is_some())
            })
    }

    fn class_bean(&self, id: ClassId, c: &Class) -> Option<Bean> {
        if c.kind == "annotation" {
            return None;
        }
        let stereotype = c.anns.iter().find(|a| self.means(id.0, a, STEREOTYPES));
        let (types, open) = self.types_of(id);
        let kind = if let Some(a) = stereotype {
            if c.mods.is_abstract || c.kind == "interface" {
                return None;
            }
            if a.name == "SpringBootApplication" {
                "application"
            } else {
                "component"
            }
        } else if c.ann(CLIENTS).is_some() && c.kind == "interface" {
            "client"
        } else if c.kind == "interface"
            && c.ann(&["NoRepositoryBean"]).is_none()
            && !c.supers.is_empty()
            && REPOSITORIES.iter().any(|r| types.contains(*r))
        {
            "repository"
        } else if c.ann(&["Mapper"]).is_some() && matches!(c.kind, "interface" | "class") {
            "mapper"
        } else if c.ann(&["ConfigurationProperties"]).is_some() {
            "properties"
        } else {
            return None;
        };
        let named = stereotype
            .and_then(|a| self.texts(Some(id), a, &["value"]).into_iter().next())
            .filter(|n| !n.is_empty());
        let mut b = Bean {
            name: named.unwrap_or_else(|| short(c.simple())),
            ty: c.simple().to_owned(),
            types,
            open,
            kind,
            source: id.0,
            at: c.at,
            class: id,
            primary: false,
            qualifiers: Vec::new(),
            profiles: Vec::new(),
            conditional: false,
        };
        self.limits(id, &c.anns, &mut b);
        Some(b)
    }

    fn method_bean(&self, id: ClassId, c: &Class, m: &Member, a: &Ann) -> Bean {
        let names = self.texts(Some(id), a, &["name", "value"]);
        let (types, open) = match self.resolve(id.0, &m.ty.full) {
            Some(t) => {
                let (mut t, open) = self.types_of(t);
                // The object made may be more than what is declared.
                t.insert(m.ty.name.clone());
                (t, open)
            }
            None => (BTreeSet::from([m.ty.name.clone()]), true),
        };
        let mut b = Bean {
            name: names.first().cloned().unwrap_or_else(|| m.name.clone()),
            ty: shown(&m.ty),
            types,
            open,
            kind: "method",
            source: id.0,
            at: m.at,
            class: id,
            primary: false,
            qualifiers: names.into_iter().skip(1).collect(),
            profiles: Vec::new(),
            conditional: false,
        };
        self.limits(id, &m.anns, &mut b);
        let outer = b.profiles.is_empty();
        if outer {
            self.limits(id, &c.anns, &mut b);
        }
        b
    }

    fn limits(&self, id: ClassId, anns: &[Ann], b: &mut Bean) {
        for a in anns {
            match a.name.as_str() {
                "Primary" => b.primary = true,
                "Qualifier" | "Named" => b.qualifiers.extend(self.texts(Some(id), a, &["value"])),
                "Profile" => b.profiles.extend(self.texts(Some(id), a, &["value"])),
                n if n.starts_with("Conditional") => b.conditional = true,
                _ => {}
            }
        }
    }

    // ---- who asks for beans ----

    fn need(&self, id: ClassId, ty: &Ty, name: &str, anns: &[Ann], at: Span, field: bool) -> Need {
        let mut ty = ty.clone();
        let mut optional = ty.nullable;
        let mut many = false;
        while let Some(inner) = ty.args.last().cloned() {
            if HOLDERS.contains(&ty.name.as_str()) {
                optional = true;
            } else if MANY.contains(&ty.name.as_str()) {
                many = true;
            } else {
                break;
            }
            ty = inner;
        }
        for a in anns {
            optional |= matches!(a.name.as_str(), "Nullable" | "Lazy")
                || (a.name == "Autowired" && a.says("required", "false"));
        }
        let (key, own) = self.key_of(id.0, &ty);
        let qualifier = find(anns, &["Qualifier", "Named"])
            .and_then(|a| self.texts(Some(id), a, &["value"]).into_iter().next())
            .or_else(|| {
                find(anns, &["Resource"])
                    .and_then(|a| self.texts(Some(id), a, &["name"]).into_iter().next())
            });
        Need {
            ty,
            key,
            own,
            name: name.to_owned(),
            qualifier,
            optional,
            many,
            field,
            source: id.0,
            at,
            class: id,
        }
    }

    fn find_needs(&mut self) {
        const ASK: &[&str] = &["Autowired", "Inject", "Resource"];
        // Not a bean: a value, or something a test makes up.
        const NOT: &[&str] = &[
            "Value",
            "Mock",
            "MockBean",
            "SpyBean",
            "MockitoBean",
            "MockitoSpyBean",
        ];
        let mut out = Vec::new();
        let components: BTreeSet<ClassId> = self
            .beans
            .iter()
            .filter(|b| matches!(b.kind, "component" | "application"))
            .map(|b| b.class)
            .collect();
        for (i, s) in self.sources.iter().enumerate() {
            for (j, c) in s.facts.classes.iter().enumerate() {
                let id = (i, j);
                let bean = components.contains(&id);
                let ctors: Vec<&Member> = c
                    .members
                    .iter()
                    .filter(|m| m.kind == Kind::Constructor)
                    .collect();
                let asked = ctors.iter().find(|m| find(&m.anns, ASK).is_some());
                let ctor = asked.or(if ctors.len() == 1 {
                    ctors.first()
                } else {
                    None
                });
                if bean && let Some(m) = ctor {
                    for p in &m.params {
                        if find(&p.anns, NOT).is_none() && !(p.optional && s.facts.kotlin) {
                            out.push(self.need(id, &p.ty, &p.name, &p.anns, p.at, false));
                        }
                    }
                }
                let lombok = bean
                    && c.ann(&["RequiredArgsConstructor", "AllArgsConstructor", "Data"])
                        .is_some();
                for m in &c.members {
                    let asks = find(&m.anns, ASK).is_some();
                    match m.kind {
                        Kind::Field
                            if asks
                                || (lombok
                                    && ctors.is_empty()
                                    && m.mods.is_final
                                    && !m.mods.fixed
                                    && !m.body) =>
                        {
                            if find(&m.anns, NOT).is_none() {
                                out.push(self.need(id, &m.ty, &m.name, &m.anns, m.at, asks));
                            }
                        }
                        Kind::Method if asks || find(&m.anns, &["Bean"]).is_some() => {
                            for p in &m.params {
                                if find(&p.anns, NOT).is_none() {
                                    out.push(self.need(id, &p.ty, &p.name, &p.anns, p.at, false));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.needs = out;
    }

    /// Whether code of one module may run together with code of another.
    #[must_use]
    pub fn together(&self, a: usize, b: usize) -> bool {
        self.parts
            .iter()
            .any(|p| p.reach.contains(&a) && p.reach.contains(&b))
    }

    /// The beans that fit a place, best first.
    #[must_use]
    pub fn fits(&self, n: &Need) -> Vec<&Bean> {
        let Some(from) = self.sources.get(n.source) else {
            return Vec::new();
        };
        let mut all: Vec<&Bean> = self
            .by_type
            .get(&n.key)
            .into_iter()
            .flatten()
            .filter_map(|i| self.beans.get(*i))
            .filter(|b| {
                self.sources
                    .get(b.source)
                    .is_some_and(|s| self.together(from.part, s.part) && (from.test || !s.test))
            })
            .collect();
        if n.many {
            return all;
        }
        if let Some(q) = &n.qualifier {
            all.retain(|b| b.name == *q || b.qualifiers.contains(q));
            return all;
        }
        if all.len() > 1 {
            if let Some(p) = all.iter().position(|b| b.primary) {
                return vec![all.swap_remove(p)];
            }
            if let Some(p) = all.iter().position(|b| b.name == n.name) {
                return vec![all.swap_remove(p)];
            }
        }
        all
    }

    /// The places a bean goes to.
    #[must_use]
    pub fn goes_to(&self, bean: &Bean) -> Vec<&Need> {
        self.needs
            .iter()
            .filter(|n| bean.types.contains(&n.key))
            .filter(|n| {
                self.fits(n)
                    .iter()
                    .any(|b| b.source == bean.source && b.at == bean.at)
            })
            .collect()
    }

    // ---- endpoints ----

    fn find_endpoints(&mut self) {
        let mut out = Vec::new();
        for (i, s) in self.sources.iter().enumerate() {
            if s.test {
                continue;
            }
            for (j, c) in s.facts.classes.iter().enumerate() {
                self.class_endpoints((i, j), c, &mut out);
            }
        }
        self.endpoints = out;
    }

    fn class_endpoints(&self, id: ClassId, c: &Class, out: &mut Vec<Endpoint>) {
        let web = c.anns.iter().any(|a| self.means(id.0, a, WEB)) || c.ann(&["Path"]).is_some();
        let client = c.kind == "interface" && c.ann(CLIENTS).is_some();
        let service = c.ann(&["FeignClient"]).and_then(|a| {
            self.texts(Some(id), a, &["name", "value", "serviceId", "contextId"])
                .into_iter()
                .next()
        });
        let mut bases = Vec::new();
        for a in &c.anns {
            if matches!(a.name.as_str(), "RequestMapping" | "Path" | "HttpExchange") {
                bases.extend(self.texts(Some(id), a, &["value", "path", "url"]));
            } else if a.name == "FeignClient" {
                bases.extend(self.texts(Some(id), a, &["path"]));
            }
        }
        if bases.is_empty() {
            bases.push(String::new());
        }
        let add = |out: &mut Vec<Endpoint>, method: &str, path: String, kind, m: &Member| {
            out.push(Endpoint {
                method: method.to_owned(),
                path,
                kind,
                handler: format!("{}.{}", c.simple(), m.name),
                service: service.clone(),
                narrow: c.anns.iter().chain(&m.anns).any(narrows),
                source: id.0,
                at: m.at,
            });
        };
        for m in c.members.iter().filter(|m| m.kind == Kind::Method) {
            if web || client {
                // The mapping may be on the interface that describes it.
                let own = self.mappings(id, &m.anns);
                let own = if own.is_empty() && web {
                    self.inherited(id, m)
                } else {
                    own
                };
                for (verb, paths) in own {
                    for b in &bases {
                        for p in &paths {
                            let kind = if client { "client" } else { "server" };
                            add(out, &verb, join(b, p), kind, m);
                        }
                    }
                }
            }
            for a in &m.anns {
                let texts = |n: &[&str]| self.texts(Some(id), a, n);
                match a.name.as_str() {
                    "KafkaListener" | "RetryableTopic" if a.name == "KafkaListener" => {
                        for t in texts(&["topics", "topicPattern", "value"]) {
                            add(out, "Kafka", t, "listener", m);
                        }
                    }
                    "RabbitListener" => {
                        for t in texts(&["queues", "value"]) {
                            add(out, "Rabbit", t, "listener", m);
                        }
                    }
                    "JmsListener" => {
                        for t in texts(&["destination"]) {
                            add(out, "JMS", t, "listener", m);
                        }
                    }
                    "SqsListener" => {
                        for t in texts(&["value", "queueNames"]) {
                            add(out, "SQS", t, "listener", m);
                        }
                    }
                    "Scheduled" => {
                        let when = a
                            .args
                            .iter()
                            .filter(|x| x.name != "zone" && x.name != "timeUnit")
                            .map(|x| format!("{} {}", x.name, x.raw.trim_matches('"')))
                            .collect::<Vec<_>>()
                            .join(", ");
                        add(out, "Schedule", when, "schedule", m);
                    }
                    "EventListener" | "TransactionalEventListener" => {
                        let of = m.params.first().map_or_else(
                            || {
                                a.arg(&["value", "classes"])
                                    .map_or(String::new(), |x| x.raw.clone())
                            },
                            |p| shown(&p.ty),
                        );
                        add(out, "Event", of, "event", m);
                    }
                    "QueryMapping" | "MutationMapping" | "SubscriptionMapping" => {
                        let verb = a.name.trim_end_matches("Mapping");
                        let name = texts(&["name", "value"]).into_iter().next();
                        add(
                            out,
                            verb,
                            name.unwrap_or_else(|| m.name.clone()),
                            "server",
                            m,
                        );
                    }
                    _ => {}
                }
            }
            self.calls_in(id, c, m, out);
        }
    }

    /// Functional routes, and calls to other services.
    fn calls_in(&self, id: ClassId, c: &Class, m: &Member, out: &mut Vec<Endpoint>) {
        const VERBS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
        let routes = m.ty.name == "RouterFunction" || m.ty.name.is_empty();
        for (i, call) in m.calls.iter().enumerate() {
            let first = || call.pieces.first().and_then(|p| self.text(Some(id), p));
            let (verb, kind) = match call.name.as_str() {
                n if routes && VERBS.contains(&n) => (n, "server"),
                "getForObject" | "getForEntity" => ("GET", "call"),
                "postForObject" | "postForEntity" | "postForLocation" => ("POST", "call"),
                "patchForObject" => ("PATCH", "call"),
                "send" | "convertAndSend" | "sendDefault" => {
                    let on = call.on.to_lowercase();
                    let to = if on.contains("kafka") {
                        "Kafka"
                    } else if on.contains("rabbit") || on.contains("amqp") {
                        "Rabbit"
                    } else if on.contains("jms") {
                        "JMS"
                    } else {
                        continue;
                    };
                    if let Some(topic) = first() {
                        out.push(Endpoint {
                            method: to.to_owned(),
                            path: topic,
                            kind: "producer",
                            handler: format!("{}.{}", c.simple(), m.name),
                            service: None,
                            narrow: true,
                            source: id.0,
                            at: call.at,
                        });
                    }
                    continue;
                }
                "publishEvent" => {
                    if let Some(e) = &call.makes {
                        out.push(Endpoint {
                            method: "Event".to_owned(),
                            path: e.clone(),
                            kind: "producer",
                            handler: format!("{}.{}", c.simple(), m.name),
                            service: None,
                            narrow: true,
                            source: id.0,
                            at: call.at,
                        });
                    }
                    continue;
                }
                "exchange" if !call.pieces.is_empty() => ("ANY", "call"),
                "uri" if !call.pieces.is_empty() => {
                    // `web.post().uri("/x")`: the verb is the call inside it.
                    let near = m.calls.iter().skip(i + 1).take(2).find_map(|c| {
                        VERBS
                            .iter()
                            .find(|v| v.eq_ignore_ascii_case(&c.name) && c.pieces.is_empty())
                    });
                    (near.copied().unwrap_or("ANY"), "call")
                }
                _ => continue,
            };
            let Some(path) = first().filter(|p| p.contains('/')) else {
                continue;
            };
            out.push(Endpoint {
                method: verb.to_owned(),
                path,
                kind,
                handler: format!("{}.{}", c.simple(), m.name),
                service: None,
                narrow: true,
                source: id.0,
                at: call.at,
            });
        }
    }

    /// The verbs and paths a method is mapped to.
    fn mappings(&self, id: ClassId, anns: &[Ann]) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        let jax = find(anns, &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD"]);
        if let Some(a) = jax {
            let p = find(anns, &["Path"])
                .map(|p| self.texts(Some(id), p, &["value"]))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| vec![String::new()]);
            out.push((a.name.clone(), p));
        }
        for a in anns {
            let verb = match a.name.as_str() {
                "RequestMapping" | "HttpExchange" => {
                    let raw = a.arg(&["method"]).map_or("", |m| m.raw.as_str());
                    let found: Vec<&str> = ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD"]
                        .into_iter()
                        .filter(|v| raw.contains(v))
                        .collect();
                    if found.is_empty() {
                        "ANY".to_owned()
                    } else {
                        found.join(", ")
                    }
                }
                n => {
                    let Some(v) = n
                        .strip_suffix("Mapping")
                        .or_else(|| n.strip_suffix("Exchange"))
                        .filter(|v| matches!(*v, "Get" | "Post" | "Put" | "Delete" | "Patch"))
                    else {
                        continue;
                    };
                    v.to_uppercase()
                }
            };
            let named = a.arg(&["value", "path", "url"]).is_some();
            let mut paths = self.texts(Some(id), a, &["value", "path", "url"]);
            if paths.is_empty() {
                // Written, but with a name that is not known.
                paths.push(if named {
                    "…".to_owned()
                } else {
                    String::new()
                });
            }
            out.push((verb, paths));
        }
        out
    }

    fn inherited(&self, id: ClassId, m: &Member) -> Vec<(String, Vec<String>)> {
        for s in self.class(id).into_iter().flat_map(|c| &c.supers) {
            let Some(up) = self.resolve(id.0, &s.full) else {
                continue;
            };
            for o in self.class(up).into_iter().flat_map(|c| &c.members) {
                if o.name == m.name && o.params.len() == m.params.len() {
                    let found = self.mappings(up, &o.anns);
                    if !found.is_empty() {
                        let base = self
                            .class(up)
                            .and_then(|c| c.ann(&["RequestMapping"]))
                            .and_then(|a| {
                                self.texts(Some(up), a, &["value", "path"])
                                    .into_iter()
                                    .next()
                            })
                            .unwrap_or_default();
                        return found
                            .into_iter()
                            .map(|(v, p)| (v, p.iter().map(|p| join(&base, p)).collect()))
                            .collect();
                    }
                }
            }
        }
        Vec::new()
    }

    /// The path every endpoint of a module has before its own.
    #[must_use]
    pub fn base_path(&self, part: usize) -> String {
        [
            "server.servlet.context-path",
            "spring.webflux.base-path",
            "spring.mvc.servlet.path",
        ]
        .iter()
        .filter_map(|k| {
            self.set_in(k, Some(part))
                .find(|(f, e)| {
                    !f.test && f.part == part && f.config.docs.get(e.doc).is_some_and(Vec::is_empty)
                })
                .map(|(_, e)| e.value.clone())
        })
        .filter(|v| v != "/")
        .collect()
    }
}

impl Model {
    /// The port the application of a file answers on, as its own settings say.
    #[must_use]
    pub fn port(&self, path: &str) -> u16 {
        let part = self.sources.iter().find(|s| s.path == path).map(|s| s.part);
        self.set_in("server.port", part)
            .find(|(f, e)| !f.test && f.config.docs.get(e.doc).is_some_and(Vec::is_empty))
            .and_then(|(_, e)| {
                // `${PORT:8081}`: what holds when nothing is said.
                let v = e.value.trim_end_matches('}');
                v.rsplit(':').next()?.trim().parse().ok()
            })
            .filter(|p| *p > 0)
            .unwrap_or(8080)
    }
}

/// Whether an annotation lets a mapping apply only sometimes.
fn narrows(a: &Ann) -> bool {
    a.name.starts_with("Conditional")
        || a.name == "Profile"
        || (a.name.ends_with("Mapping")
            && a.args.iter().any(|x| {
                matches!(
                    x.name.as_str(),
                    "params" | "headers" | "consumes" | "produces" | "version"
                )
            }))
}

/// `List<Order>` as a person writes it.
#[must_use]
pub fn shown(t: &Ty) -> String {
    if t.args.is_empty() {
        return t.name.clone();
    }
    let inner: Vec<String> = t.args.iter().map(shown).collect();
    format!("{}<{}>", t.name, inner.join(", "))
}

/// The name Spring gives a class: `orderService`, but `URLReader` stays.
#[must_use]
pub fn short(name: &str) -> String {
    let mut c = name.chars();
    match (c.next(), c.next()) {
        (Some(a), Some(b)) if a.is_uppercase() && b.is_uppercase() => name.to_owned(),
        (Some(a), _) => a.to_lowercase().chain(name.chars().skip(1)).collect(),
        _ => String::new(),
    }
}

/// `/a` and `b` are `/a/b`.
#[must_use]
pub fn join(a: &str, b: &str) -> String {
    let (a, b) = (a.trim_matches('/'), b.trim_start_matches('/'));
    match (a.is_empty(), b.is_empty()) {
        (true, true) => "/".to_owned(),
        (true, false) => format!("/{b}"),
        (false, true) => format!("/{a}"),
        (false, false) => format!("/{a}/{b}"),
    }
}

/// A path without its host and with every variable the same, to compare two.
#[must_use]
pub fn plain_path(p: &str) -> Vec<String> {
    let p = p.split_once("://").map_or(p, |(_, r)| {
        r.find('/').map_or("", |i| r.get(i..).unwrap_or(""))
    });
    let p = p.split(['?', '#']).next().unwrap_or_default();
    p.split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.contains(['{', '$', '%', '*']) {
                "*".to_owned()
            } else {
                s.to_owned()
            }
        })
        .collect()
}

/// Whether a call may mean an endpoint: the ends are the same, and one may
/// have more before (a gateway, a base path or a host in a variable).
#[must_use]
pub fn same_path(a: &str, b: &str) -> bool {
    let (a, b) = (plain_path(a), plain_path(b));
    let n = a.len().min(b.len());
    if n == 0 || !a.iter().rev().take(n).any(|s| s != "*") {
        return false;
    }
    let ends = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .all(|(x, y)| x == y || x == "*" || y == "*");
    // What one has more is at the front, and short.
    ends && a.len().abs_diff(b.len()) <= 2
        && a.iter()
            .rev()
            .zip(b.iter().rev())
            .any(|(x, y)| x == y && x != "*")
}
