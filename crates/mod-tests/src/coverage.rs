//! What the tests ran: sources and class files kept beside the execution
//! data, the report read into numbers and lines, and lines followed through
//! later edits (ADR-0066).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use mod_build::{Project, RootKind, Tool};
use serde::{Deserialize, Serialize};

use crate::TestError;
use crate::runner::Selector;

/// Largest report read (a build of many thousand classes).
const MAX_REPORT_BYTES: u64 = 512 * 1024 * 1024;

fn io(p: &Path) -> impl FnOnce(std::io::Error) -> TestError {
    let path = p.to_path_buf();
    move |source| TestError::Io { path, source }
}

/// Files of one coverage run below its folder.
#[derive(Debug, Clone)]
pub struct Store(pub PathBuf);

impl Store {
    #[must_use]
    pub fn exec(&self) -> PathBuf {
        self.0.join("tests.exec")
    }
    #[must_use]
    pub fn xml(&self) -> PathBuf {
        self.0.join("report.xml")
    }
    #[must_use]
    pub fn classes(&self) -> PathBuf {
        self.0.join("classes")
    }
    #[must_use]
    pub fn sources(&self) -> PathBuf {
        self.0.join("sources")
    }
    fn meta(&self) -> PathBuf {
        self.0.join("run.json")
    }
}

/// A production source file as it was when the tests started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// Relative to the worktree, with `/`.
    pub path: String,
    /// `a/b`, empty for the default package.
    pub package: String,
    pub module: String,
}

/// What is known about a coverage run besides its numbers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Meta {
    pub tests: Vec<Selector>,
    pub at_ms: u64,
    /// The application it is of, in place of tests.
    #[serde(default)]
    pub app: Option<String>,
    pub sources: Vec<Source>,
    /// Things the numbers do not say.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// The package a Java or Kotlin source declares, as `a/b`.
fn package_of(text: &str) -> String {
    let mut comment = false;
    for line in text.lines() {
        let mut l = line.trim_start_matches('\u{feff}').trim();
        if comment {
            let Some((_, rest)) = l.split_once("*/") else {
                continue;
            };
            comment = false;
            l = rest.trim();
        }
        while let Some(rest) = l.strip_prefix("/*") {
            match rest.split_once("*/") {
                Some((_, after)) => l = after.trim(),
                None => {
                    comment = true;
                    l = "";
                }
            }
        }
        if let Some(p) = l.strip_prefix("package ") {
            let p = p.split([';', '/']).next().unwrap_or_default();
            return p
                .split('.')
                .map(|s| s.trim().trim_matches('`'))
                .collect::<Vec<_>>()
                .join("/");
        }
        // Nothing but comments and annotations may come before it.
        if l.starts_with("import ") || l.contains("class ") {
            break;
        }
    }
    String::new()
}

fn walk(dir: &Path, visit: &mut dyn FnMut(&Path)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut all: Vec<_> = entries.flatten().collect();
    all.sort_by_key(std::fs::DirEntry::file_name);
    for e in all {
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&e.path(), visit),
            Ok(t) if t.is_file() => visit(&e.path()),
            _ => {}
        }
    }
}

/// The modules a selection can reach: its own and what they are built on.
fn reached<'p>(project: &'p Project, tests: &[Selector]) -> Vec<&'p mod_build::model::BuildModule> {
    if tests.is_empty() || tests.iter().any(|t| t.module.is_none()) {
        return project.modules.iter().collect();
    }
    let mut want: Vec<&str> = tests.iter().filter_map(|t| t.module.as_deref()).collect();
    let mut seen = BTreeSet::new();
    while let Some(m) = want.pop() {
        if seen.insert(m)
            && let Some(b) = project.modules.iter().find(|b| b.name == m)
        {
            want.extend(b.depends_on.iter().map(String::as_str));
            // A folder of modules is asked for as itself: its children run too.
            if b.packaging.as_deref() == Some("pom") {
                let below = if b.dir.is_empty() || b.dir == "." {
                    String::new()
                } else {
                    format!("{}/", b.dir)
                };
                want.extend(
                    project
                        .modules
                        .iter()
                        .filter(|c| c.dir.starts_with(&below))
                        .map(|c| c.name.as_str()),
                );
            }
        }
    }
    project
        .modules
        .iter()
        .filter(|b| seen.contains(b.name.as_str()))
        .collect()
}

/// Copies the sources the tests are about to be compiled against.
///
/// # Errors
/// The folder cannot be written.
pub fn keep_sources(
    project: &Project,
    tests: &[Selector],
    only: &[String],
    store: &Store,
) -> Result<Vec<Source>, TestError> {
    if store.0.exists() {
        std::fs::remove_dir_all(&store.0).map_err(io(&store.0))?;
    }
    let kept = store.sources();
    std::fs::create_dir_all(&kept).map_err(io(&kept))?;
    let mut out: Vec<Source> = Vec::new();
    let mut had = BTreeSet::new();
    let mut failed = None;
    for m in reached(project, tests) {
        for r in m.sources.iter().filter(|r| r.kind == RootKind::Main) {
            walk(&project.root.join(&r.path), &mut |f| {
                let ext = f.extension().and_then(|e| e.to_str()).unwrap_or_default();
                if !matches!(ext, "java" | "kt" | "groovy" | "scala") {
                    return;
                }
                let Ok(bytes) = std::fs::read(f) else { return };
                let path = crate::module::rel_of(&project.root, f);
                if !had.insert(path.clone()) {
                    return;
                }
                let package = package_of(&String::from_utf8_lossy(&bytes));
                let name = f.file_stem().unwrap_or_default().to_string_lossy();
                if !wanted(only, &package, &name) {
                    return;
                }
                let to = kept.join(out.len().to_string());
                if let Err(e) = std::fs::write(&to, &bytes) {
                    failed.get_or_insert(io(&to)(e));
                }
                out.push(Source {
                    path,
                    package,
                    module: m.name.clone(),
                });
            });
        }
    }
    match failed {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

/// Whether a class is among `only`: a class by its name, or all below `com.shop.*`.
fn wanted(only: &[String], package: &str, class: &str) -> bool {
    let name = format!("{package}/{class}").replace('/', ".");
    let name = name.trim_start_matches('.');
    only.is_empty()
        || only.iter().any(|o| {
            o.strip_suffix('*')
                .map_or(name == o, |start| name.starts_with(start))
        })
}

/// What the agent looks at: the project's packages, no libraries. Empty for
/// everything.
#[must_use]
pub fn includes(sources: &[Source]) -> Vec<String> {
    let packages: BTreeSet<&str> = sources.iter().map(|s| s.package.as_str()).collect();
    let mut out: Vec<&str> = Vec::new();
    for p in packages {
        if p.is_empty() {
            return Vec::new();
        }
        if !out
            .iter()
            .any(|o| p.strip_prefix(o).is_some_and(|r| r.starts_with('/')))
        {
            out.push(p);
        }
    }
    out.iter()
        .map(|p| format!("{}.*", p.replace('/', ".")))
        .collect()
}

/// `**` crosses folders, `*` and `?` do not.
fn path_glob(p: &[u8], s: &[u8]) -> bool {
    match p {
        [] => s.is_empty(),
        [b'*', b'*', b'/', rest @ ..] => {
            path_glob(rest, s)
                || s.iter()
                    .enumerate()
                    .any(|(i, c)| *c == b'/' && path_glob(rest, s.get(i + 1..).unwrap_or(&[])))
        }
        [b'*', b'*', rest @ ..] => {
            (0..=s.len()).any(|i| path_glob(rest, s.get(i..).unwrap_or(&[])))
        }
        [b'*', rest @ ..] => {
            let end = s.iter().position(|c| *c == b'/').unwrap_or(s.len());
            (0..=end).any(|i| path_glob(rest, s.get(i..).unwrap_or(&[])))
        }
        [b'?', rest @ ..] => {
            matches!(s, [c, ..] if *c != b'/') && path_glob(rest, s.get(1..).unwrap_or(&[]))
        }
        [c, rest @ ..] => {
            matches!(s, [d, ..] if d == c) && path_glob(rest, s.get(1..).unwrap_or(&[]))
        }
    }
}

/// Whether a class (`a/b/C$D`) is one the project's own coverage leaves out.
fn left_out(patterns: &[String], class: &str) -> bool {
    patterns.iter().any(|p| {
        if p.contains('/') {
            path_glob(p.as_bytes(), format!("{class}.class").as_bytes())
        } else {
            plugin_sdk::glob_match(p.trim_end_matches(".class"), &class.replace('/', "."))
        }
    })
}

/// The `<exclude>`s of the JaCoCo plugin in the project's Maven files.
fn own_excludes(project: &Project) -> Vec<String> {
    if project.tool != Tool::Maven {
        return Vec::new();
    }
    let mut out = BTreeSet::new();
    for m in &project.modules {
        let Ok(text) = std::fs::read_to_string(project.root.join(&m.dir).join("pom.xml")) else {
            continue;
        };
        let Ok(doc) = roxmltree::Document::parse(&text) else {
            continue;
        };
        for a in doc.descendants().filter(|n| {
            n.tag_name().name() == "artifactId"
                && n.text().map(str::trim) == Some("jacoco-maven-plugin")
        }) {
            let Some(plugin) = a.parent() else { continue };
            out.extend(
                plugin
                    .descendants()
                    .filter(|n| n.tag_name().name() == "exclude")
                    .filter_map(|n| n.text())
                    .map(|t| t.trim().to_owned())
                    // A property cannot be read here, and one for everything
                    // is a build that switches coverage off.
                    .filter(|t| !t.is_empty() && !t.contains("${") && t != "*" && t != "**"),
            );
        }
    }
    out.into_iter().collect()
}

fn class_dirs(project: &Project, dir: &str) -> Vec<PathBuf> {
    let base = project.root.join(dir);
    match project.tool {
        Tool::Maven => vec![base.join("target/classes")],
        Tool::Gradle => ["java", "kotlin", "groovy", "scala"]
            .iter()
            .map(|l| base.join("build/classes").join(l).join("main"))
            .collect(),
    }
}

/// Copies the class files that ran, so that a later build changes nothing.
/// Gives notes about what is not counted.
///
/// # Errors
/// The folder cannot be written.
pub fn keep_classes(
    project: &Project,
    tests: &[Selector],
    store: &Store,
) -> Result<Vec<String>, TestError> {
    let to = store.classes();
    std::fs::create_dir_all(&to).map_err(io(&to))?;
    let patterns = own_excludes(project);
    let mut notes = Vec::new();
    let mut out = 0_usize;
    let mut twice = BTreeSet::new();
    let mut failed = None;
    for m in reached(project, tests) {
        for dir in class_dirs(project, &m.dir) {
            walk(&dir, &mut |f| {
                if f.extension().is_none_or(|e| e != "class") {
                    return;
                }
                let rel = crate::module::rel_of(&dir, f);
                let class = rel.trim_end_matches(".class");
                if matches!(
                    class.rsplit('/').next(),
                    Some("module-info" | "package-info")
                ) || class.starts_with("META-INF/")
                {
                    return;
                }
                if left_out(&patterns, class) {
                    out += 1;
                    return;
                }
                let dest = to.join(&rel);
                if dest.exists() {
                    twice.insert(class.replace('/', "."));
                    return;
                }
                let made = dest
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::copy(f, &dest));
                if let Err(e) = made {
                    failed.get_or_insert(io(&dest)(e));
                }
            });
        }
    }
    if let Some(e) = failed {
        return Err(e);
    }
    if out > 0 {
        notes.push(format!(
            "{out} classes are left out, as the project's own coverage settings say"
        ));
    }
    if let Some(first) = twice.iter().next() {
        notes.push(format!(
            "{} classes exist in two modules under the same name ({first}); the first is counted",
            twice.len()
        ));
    }
    Ok(notes)
}

/// Covered and all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Count(pub u32, pub u32);

impl Count {
    fn add(&mut self, o: Self) {
        self.0 += o.0;
        self.1 += o.1;
    }
}

/// A method or constructor.
#[derive(Debug, Clone, Serialize)]
pub struct Method {
    /// With the short names of what it takes: `find(String, int)`.
    pub name: String,
    pub line: u32,
    pub lines: Count,
    pub branches: Count,
}

/// A class as the report has it.
#[derive(Debug, Clone)]
pub struct Class {
    /// Binary name with dots (`a.b.C$D`).
    pub name: String,
    /// Index into the sources.
    pub source: usize,
    pub line: u32,
    pub lines: Count,
    pub branches: Count,
    pub methods: Vec<Method>,
}

/// One line with code on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Line {
    pub line: u32,
    /// Instructions that did not run, and that ran.
    pub missed: u32,
    pub ran: u32,
    /// Branches that were not taken, and all of them.
    pub branches_missed: u32,
    pub branches: u32,
}

/// A coverage run, read.
#[derive(Debug, Default)]
pub struct Report {
    pub classes: Vec<Class>,
    /// By source index.
    pub lines: HashMap<usize, Vec<Line>>,
    /// Classes whose source the project does not have (generated ones).
    pub without_source: Vec<String>,
}

/// `(Ljava/lang/String;[I)V` as `String, int[]`.
fn takes(desc: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let inside = desc
        .strip_prefix('(')
        .and_then(|d| d.split(')').next())
        .unwrap_or_default();
    let mut rest = inside;
    while !rest.is_empty() {
        let base = rest.trim_start_matches('[');
        let dims = rest.len() - base.len();
        let (name, after) = if let Some(obj) = base.strip_prefix('L') {
            let (n, after) = obj.split_once(';').unwrap_or((obj, ""));
            (n.rsplit(['/', '$']).next().unwrap_or(n), after)
        } else {
            let name = match base.as_bytes().first() {
                Some(b'Z') => "boolean",
                Some(b'B') => "byte",
                Some(b'C') => "char",
                Some(b'S') => "short",
                Some(b'I') => "int",
                Some(b'J') => "long",
                Some(b'F') => "float",
                Some(b'D') => "double",
                _ => break,
            };
            (name, base.get(1..).unwrap_or_default())
        };
        out.push(format!("{name}{}", "[]".repeat(dims)));
        rest = after;
    }
    out.join(", ")
}

fn number(n: roxmltree::Node<'_, '_>, key: &str) -> u32 {
    n.attribute(key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn counter(n: roxmltree::Node<'_, '_>, kind: &str) -> Count {
    n.children()
        .find(|c| c.has_tag_name("counter") && c.attribute("type") == Some(kind))
        .map_or_else(Count::default, |c| {
            let covered = number(c, "covered");
            Count(covered, covered + number(c, "missed"))
        })
}

/// Reads the XML report against the sources that were kept.
///
/// # Errors
/// It is not a report.
pub fn parse(xml: &str, sources: &[Source]) -> Result<Report, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(xml, options).map_err(|e| e.to_string())?;
    if !doc.root_element().has_tag_name("report") {
        return Err("this is not a coverage report".to_owned());
    }
    let by: HashMap<(&str, &str), usize> = sources
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let name = s.path.rsplit('/').next().unwrap_or(&s.path);
            ((s.package.as_str(), name), i)
        })
        .collect();
    let mut out = Report::default();
    for p in doc.descendants().filter(|n| n.has_tag_name("package")) {
        let package = p.attribute("name").unwrap_or_default();
        for c in p.children().filter(|n| n.has_tag_name("class")) {
            let raw = c.attribute("name").unwrap_or_default();
            let at = c
                .attribute("sourcefilename")
                .and_then(|f| by.get(&(package, f)));
            let Some(&source) = at else {
                out.without_source.push(raw.to_owned());
                continue;
            };
            let short = raw.rsplit(['/', '$']).next().unwrap_or(raw);
            let methods: Vec<Method> = c
                .children()
                .filter(|n| n.has_tag_name("method"))
                .map(|m| {
                    let name = match m.attribute("name").unwrap_or_default() {
                        "<init>" => short,
                        "<clinit>" => "static",
                        n => n,
                    };
                    Method {
                        name: format!("{name}({})", takes(m.attribute("desc").unwrap_or_default())),
                        line: number(m, "line"),
                        lines: counter(m, "LINE"),
                        branches: counter(m, "BRANCH"),
                    }
                })
                .collect();
            out.classes.push(Class {
                name: raw.replace('/', "."),
                source,
                line: methods
                    .iter()
                    .map(|m| m.line)
                    .filter(|l| *l > 0)
                    .min()
                    .unwrap_or(1),
                lines: counter(c, "LINE"),
                branches: counter(c, "BRANCH"),
                methods,
            });
        }
        for f in p.children().filter(|n| n.has_tag_name("sourcefile")) {
            let Some(&source) = f.attribute("name").and_then(|n| by.get(&(package, n))) else {
                continue;
            };
            let lines = f
                .children()
                .filter(|n| n.has_tag_name("line"))
                .map(|l| {
                    let missed = number(l, "mb");
                    Line {
                        line: number(l, "nr"),
                        missed: number(l, "mi"),
                        ran: number(l, "ci"),
                        branches_missed: missed,
                        branches: missed + number(l, "cb"),
                    }
                })
                .collect();
            out.lines.insert(source, lines);
        }
    }
    Ok(out)
}

/// Where each line of `old` is in `new`: `None` for one that changed.
#[must_use]
pub fn followed(old: &str, new: &str) -> Vec<Option<u32>> {
    let n = |i: usize| u32::try_from(i + 1).ok();
    if old == new {
        return (0..old.lines().count()).map(n).collect();
    }
    let diff = similar::TextDiff::configure()
        .deadline(std::time::Instant::now() + std::time::Duration::from_millis(500))
        .diff_lines(old, new);
    let mut out = vec![None; old.lines().count()];
    for c in diff.iter_all_changes() {
        if c.tag() == similar::ChangeTag::Equal
            && let (Some(a), Some(b)) = (c.old_index(), c.new_index())
            && let Some(slot) = out.get_mut(a)
        {
            *slot = n(b);
        }
    }
    out
}

/// A finished coverage run of a worktree.
#[derive(Debug)]
pub struct Loaded {
    pub root: PathBuf,
    pub store: Store,
    pub meta: Meta,
    pub report: Report,
}

impl Loaded {
    /// Reads the run kept in `store`, if there is one.
    ///
    /// # Errors
    /// What is kept cannot be read.
    pub fn read(root: &Path, store: Store) -> Result<Option<Self>, TestError> {
        if !store.meta().is_file() {
            return Ok(None);
        }
        let bad = |path: PathBuf| {
            move |message: String| TestError::Report {
                path: path.clone(),
                message,
            }
        };
        let text = std::fs::read_to_string(store.meta()).map_err(io(&store.meta()))?;
        let meta: Meta =
            serde_json::from_str(&text).map_err(|e| bad(store.meta())(e.to_string()))?;
        let xml = store.xml();
        if std::fs::metadata(&xml).map_err(io(&xml))?.len() > MAX_REPORT_BYTES {
            return Err(bad(xml)("the coverage report is too large".to_owned()));
        }
        let text = std::fs::read_to_string(&xml).map_err(io(&xml))?;
        let report = parse(&text, &meta.sources).map_err(bad(xml))?;
        Ok(Some(Self {
            root: root.to_path_buf(),
            store,
            meta,
            report,
        }))
    }

    /// Writes what is known about the run, reads its numbers, and drops the
    /// class files that have no source in the project.
    ///
    /// # Errors
    /// The report cannot be read, or the folder not be written.
    pub fn finish(root: &Path, store: Store, mut meta: Meta) -> Result<Self, TestError> {
        let file = store.meta();
        let write = |m: &Meta| -> Result<(), TestError> {
            let text = serde_json::to_string(m).map_err(|e| TestError::Report {
                path: file.clone(),
                message: e.to_string(),
            })?;
            std::fs::write(&file, text).map_err(io(&file))
        };
        write(&meta)?;
        let mut done = Self::read(root, store)?.ok_or_else(|| TestError::Report {
            path: file.clone(),
            message: "the run was not kept".to_owned(),
        })?;
        let gone = done.report.without_source.len();
        if gone > 0 {
            for c in &done.report.without_source {
                let _ = std::fs::remove_file(done.store.classes().join(format!("{c}.class")));
            }
            meta.notes.push(format!(
                "{gone} classes without a source in the project (made by a tool) are left out"
            ));
            write(&meta)?;
            done.meta = meta;
        }
        Ok(done)
    }

    #[must_use]
    pub fn source(&self, path: &str) -> Option<usize> {
        self.meta.sources.iter().position(|s| s.path == path)
    }

    /// Where the lines of a source are now. All as they were when the file
    /// cannot be read.
    #[must_use]
    pub fn now(&self, source: usize) -> Vec<Option<u32>> {
        let old = std::fs::read(self.store.sources().join(source.to_string())).unwrap_or_default();
        let old = String::from_utf8_lossy(&old);
        let new = self
            .meta
            .sources
            .get(source)
            .and_then(|s| std::fs::read(self.root.join(&s.path)).ok());
        match new {
            Some(new) => followed(&old, &String::from_utf8_lossy(&new)),
            None => followed(&old, &old),
        }
    }

    /// The lines of a source where they are now.
    #[must_use]
    pub fn lines(&self, source: usize) -> Vec<Line> {
        let Some(all) = self.report.lines.get(&source) else {
            return Vec::new();
        };
        let now = self.now(source);
        let mut out: Vec<Line> = all
            .iter()
            .filter_map(|l| {
                let at = usize::try_from(l.line).ok()?.checked_sub(1)?;
                Some(Line {
                    line: now.get(at).copied().flatten()?,
                    ..*l
                })
            })
            .collect();
        out.sort_by_key(|l| l.line);
        out
    }

    /// Class files made from a source.
    #[must_use]
    pub fn class_files(&self, source: usize) -> Vec<PathBuf> {
        self.report
            .classes
            .iter()
            .filter(|c| c.source == source)
            .map(|c| {
                self.store
                    .classes()
                    .join(format!("{}.class", c.name.replace('.', "/")))
            })
            .collect()
    }

    /// Totals of everything, of each package and of each class.
    #[must_use]
    pub fn summary(&self) -> serde_json::Value {
        let mut all = (Count::default(), Count::default());
        // A package of two modules is two rows.
        let mut packages: BTreeMap<(String, &str), (Count, Count, Vec<serde_json::Value>)> =
            BTreeMap::new();
        for c in &self.report.classes {
            let Some(s) = self.meta.sources.get(c.source) else {
                continue;
            };
            if c.lines.1 == 0 {
                continue;
            }
            all.0.add(c.lines);
            all.1.add(c.branches);
            let p = packages
                .entry((s.package.replace('/', "."), &s.module))
                .or_default();
            p.0.add(c.lines);
            p.1.add(c.branches);
            p.2.push(serde_json::json!({
                "name": c.name, "file": s.path, "line": c.line,
                "lines": c.lines, "branches": c.branches,
            }));
        }
        let modules: BTreeSet<&str> = packages.keys().map(|(_, m)| *m).collect();
        let many = modules.len() > 1;
        let list: Vec<serde_json::Value> = packages
            .into_iter()
            .map(|((name, module), (lines, branches, classes))| {
                serde_json::json!({
                    "name": name, "module": many.then_some(module),
                    "lines": lines, "branches": branches, "classes": classes,
                })
            })
            .collect();
        serde_json::json!({
            "root": self.root, "at_ms": self.meta.at_ms, "tests": self.meta.tests, "app": self.meta.app,
            "lines": all.0, "branches": all.1, "packages": list, "notes": self.meta.notes,
        })
    }
}

/// Which tests ran which lines of one source, as the helper printed it.
#[derive(Debug, Default)]
pub struct Ran {
    /// `Class#method` and its lines, in the source as it was.
    pub tests: Vec<(String, BTreeSet<u32>)>,
}

/// `3-9,12` as numbers.
fn ranges(s: &str) -> BTreeSet<u32> {
    s.split(',')
        .filter_map(|r| {
            let (a, b) = r.trim().split_once('-').unwrap_or((r.trim(), r.trim()));
            Some(a.parse::<u32>().ok()?..=b.parse::<u32>().ok()?)
        })
        .flatten()
        .collect()
}

impl Ran {
    #[must_use]
    pub fn parse(out: &[String]) -> Self {
        Self {
            tests: out
                .iter()
                .filter_map(|l| l.split_once('\t'))
                .map(|(n, l)| (n.to_owned(), ranges(l)))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn src(path: &str, package: &str) -> Source {
        Source {
            path: path.into(),
            package: package.into(),
            module: "m".into(),
        }
    }

    #[test]
    fn packages_are_read_past_comments_and_annotations() {
        assert_eq!(package_of("package a.b;\nclass X {}"), "a/b");
        assert_eq!(
            package_of(
                "/* package no\n * package x.y;\n */\n@file:JvmName(\"Z\")\n\npackage com.`in`.k\n"
            ),
            "com/in/k"
        );
        assert_eq!(package_of("/* one */ package q // why\n"), "q");
        assert_eq!(package_of("class X { String s = \"\npackage a;\"; }"), "");
    }

    #[test]
    fn the_agent_looks_at_the_projects_packages_only() {
        let s = [
            src("A.java", "com/corp/shop/web"),
            src("B.java", "com/corp/shop"),
            src("C.kt", "com/corp/shopping"),
        ];
        assert_eq!(includes(&s), ["com.corp.shop.*", "com.corp.shopping.*"]);
        assert!(includes(&[src("A.java", "")]).is_empty());
    }

    #[test]
    fn only_the_wanted_classes_are_looked_at() {
        let only = ["com.shop.*".to_owned(), "org.x.One".to_owned()];
        assert!(wanted(&only, "com/shop/pay", "Card"));
        assert!(wanted(&only, "org/x", "One"));
        assert!(!wanted(&only, "org/x", "Two"));
        assert!(!wanted(&only, "com/shopping", "Bag"));
        assert!(wanted(&[], "", "Main"));
    }

    #[test]
    fn the_projects_own_excludes_are_kept() {
        let p = |s: &str| vec![s.to_owned()];
        assert!(left_out(&p("com/corp/gen/**/*"), "com/corp/gen/a/B"));
        assert!(left_out(&p("**/*Dto.class"), "com/corp/OrderDto"));
        assert!(left_out(&p("**/config/**"), "a/config/b/C"));
        assert!(!left_out(&p("com/corp/*"), "com/corp/a/B"));
        assert!(left_out(&p("com.corp.gen.*"), "com/corp/gen/a/B$C"));
        assert!(!left_out(&p("**/*Dto.class"), "com/corp/Order"));
    }

    const XML: &str = r#"<?xml version="1.0"?><!DOCTYPE report PUBLIC "-//JACOCO//DTD Report 1.1//EN" "report.dtd">
<report name="x"><package name="a/b">
<class name="a/b/C" sourcefilename="C.java">
<method name="&lt;init&gt;" desc="()V" line="3"><counter type="LINE" missed="0" covered="1"/></method>
<method name="find" desc="(Ljava/lang/String;[IJ)V" line="5"><counter type="BRANCH" missed="1" covered="1"/><counter type="LINE" missed="1" covered="2"/></method>
<counter type="BRANCH" missed="1" covered="1"/><counter type="LINE" missed="1" covered="3"/></class>
<class name="a/b/Made" sourcefilename="Made.java"><counter type="LINE" missed="9" covered="0"/></class>
<sourcefile name="C.java"><line nr="3" mi="0" ci="3" mb="0" cb="0"/><line nr="5" mi="0" ci="4" mb="1" cb="1"/><line nr="6" mi="2" ci="0" mb="0" cb="0"/></sourcefile>
</package></report>"#;

    #[test]
    fn a_report_is_read_and_generated_classes_stay_out() {
        let r = parse(XML, &[src("src/a/b/C.java", "a/b")]).unwrap();
        assert_eq!(r.classes.len(), 1);
        let c = &r.classes[0];
        assert_eq!((c.lines, c.branches, c.line), (Count(3, 4), Count(1, 2), 3));
        assert_eq!(c.methods[0].name, "C()");
        assert_eq!(c.methods[1].name, "find(String, int[], long)");
        assert_eq!(r.without_source, ["a/b/Made"]);
        assert_eq!(r.lines[&0][1].branches_missed, 1);
        assert!(parse("<project/>", &[]).is_err());
    }

    #[test]
    fn tests_and_their_lines_are_read() {
        let r = Ran::parse(&["a.B#does it\t3-5,9".into(), "a warning".into()]);
        assert_eq!(r.tests, [("a.B#does it".to_owned(), [3, 4, 5, 9].into())]);
    }

    #[test]
    fn lines_follow_edits() {
        let old = "a\nb\nc\nd\n";
        assert_eq!(followed(old, old), [Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(
            followed(old, "new\na\nB\nc\nd\n"),
            [Some(2), None, Some(4), Some(5)]
        );
    }
}
