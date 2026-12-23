//! Kotlin for the Java server (ADR-0063). JDT LS reads Java sources and class
//! files only. The Kotlin of a repository that also has Java is compiled in
//! the background, module by module, with the compiler the repository's own
//! build uses, into our cache; the generated Java project names those folders
//! as libraries. Nothing of the build runs and nothing is written in the
//! repository. What does not compile keeps its last good classes.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use mod_build::{BuildModule, Classpath, Project, RootKind};

use crate::kotlin::{Plugin, libraries, reaches};

/// The folder in the generated Java project that holds the classes.
pub const FOLDER: &str = "kotlin";

/// What is compiled in one go: the main or the test sources of a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Its folder below [`FOLDER`].
    pub name: String,
    /// For tests only.
    pub test: bool,
    /// Folders with Kotlin in them.
    pub kotlin: Vec<PathBuf>,
    /// Java the Kotlin may use: its own and that of the modules it sees.
    pub java: Vec<PathBuf>,
    /// Jars and class folders.
    pub libraries: Vec<PathBuf>,
    /// Units it needs, compiled before it.
    pub needs: Vec<String>,
    /// The unit whose `internal` names it sees: main, for tests.
    pub friend: Option<String>,
}

/// Every file below `dir` with this extension, without links and hidden or
/// output folders.
fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    for e in list.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        if kind.is_dir() {
            if !e.file_name().to_string_lossy().starts_with('.') {
                files(&path, ext, out);
            }
        } else if kind.is_file() && path.extension().is_some_and(|x| x == ext) {
            out.push(path);
        }
    }
}

fn has(dir: &Path, ext: &str) -> bool {
    let mut below = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        if kind.is_file() && path.extension().is_some_and(|x| x == ext) {
            return true;
        }
        if kind.is_dir() && !e.file_name().to_string_lossy().starts_with('.') {
            below.push(path);
        }
    }
    below.iter().any(|d| has(d, ext))
}

/// The Kotlin files below `dir` with this name.
#[must_use]
pub fn named(dir: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    files(dir, "kt", &mut found);
    found.retain(|p| p.file_name().is_some_and(|n| n == name));
    found
}

fn roots(root: &Path, m: &BuildModule, test: bool) -> Vec<PathBuf> {
    m.sources
        .iter()
        .filter(|s| match s.kind {
            RootKind::Main | RootKind::Generated => !test,
            RootKind::Test | RootKind::TestGenerated => test,
            RootKind::Resources | RootKind::TestResources => false,
        })
        .map(|s| root.join(&s.path))
        .filter(|p| p.is_dir())
        .collect()
}

/// Whether a build has Kotlin in its source folders.
#[must_use]
pub fn has_kotlin(project: &Project) -> bool {
    project.modules.iter().any(|m| {
        [false, true]
            .iter()
            .any(|t| roots(&project.root, m, *t).iter().any(|d| has(d, "kt")))
    })
}

/// What to compile, in order. Nothing for a repository in one language.
#[must_use]
pub fn units(project: &Project, cp: &Classpath) -> Vec<Unit> {
    let root = project
        .root
        .canonicalize()
        .unwrap_or_else(|_| project.root.clone());
    let all: std::collections::BTreeMap<&str, &BuildModule> = project
        .modules
        .iter()
        .map(|m| (m.name.as_str(), m))
        .collect();
    let any = |ext: &str| {
        project.modules.iter().any(|m| {
            [false, true]
                .iter()
                .any(|t| roots(&root, m, *t).iter().any(|d| has(d, ext)))
        })
    };
    if !any("kt") || !any("java") {
        return Vec::new();
    }
    // Fewest needs first: a module needs more than each module it sees.
    let mut modules: Vec<(&BuildModule, BTreeSet<&str>)> =
        all.values().map(|m| (*m, reaches(m, &all))).collect();
    modules.sort_by_key(|(m, sees)| (sees.len(), m.name.clone()));
    let mut out: Vec<Unit> = Vec::new();
    for (m, sees) in modules {
        let (main_libs, test_libs) = libraries(&m.name, cp, &root);
        let own = crate::java::link_name(&m.dir);
        for test in [false, true] {
            let kotlin: Vec<PathBuf> = roots(&root, m, test)
                .into_iter()
                .filter(|d| has(d, "kt"))
                .collect();
            if kotlin.is_empty() {
                continue;
            }
            let mut java = roots(&root, m, false);
            if test {
                java.extend(roots(&root, m, true));
            }
            let mut needs = Vec::new();
            for s in &sees {
                if let Some(other) = all.get(s) {
                    java.extend(roots(&root, other, false));
                    needs.push(crate::java::link_name(&other.dir));
                }
            }
            if test {
                needs.push(own.clone());
            }
            needs.retain(|n| out.iter().any(|u| &u.name == n));
            java.retain(|d| has(d, "java"));
            let mut libs: Vec<PathBuf> = main_libs.iter().cloned().collect();
            if test {
                libs.extend(test_libs.iter().cloned());
            }
            out.push(Unit {
                name: if test {
                    format!("{own}-test")
                } else {
                    own.clone()
                },
                test,
                kotlin,
                java,
                libraries: libs,
                friend: (test && needs.contains(&own)).then(|| own.clone()),
                needs,
            });
        }
    }
    out
}

/// The compiler of a build: its jars, main one first, and its plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiler {
    /// Its version.
    pub version: String,
    /// What it runs with.
    pub jars: Vec<PathBuf>,
    /// The folder of `org.jetbrains.kotlin` in the local repository.
    store: PathBuf,
}

fn version_key(v: &str) -> Vec<u32> {
    v.split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

/// The jar of an artifact below `store`: Maven keeps it in the version's
/// folder, Gradle one folder further down.
fn jar(store: &Path, artifact: &str, version: &str) -> Option<PathBuf> {
    let dir = store.join(artifact).join(version);
    let name = format!("{artifact}-{version}.jar");
    let flat = dir.join(&name);
    if flat.is_file() {
        return Some(flat);
    }
    std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path().join(&name))
        .find(|p| p.is_file())
}

/// The jar of this version, else of the newest version there is.
fn newest(store: &Path, artifact: &str, want: &str) -> Option<PathBuf> {
    if let Some(j) = jar(store, artifact, want) {
        return Some(j);
    }
    let mut versions: Vec<String> = std::fs::read_dir(store.join(artifact))
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    versions.sort_by_key(|v| version_key(v));
    versions.iter().rev().find_map(|v| jar(store, artifact, v))
}

/// The compiler the repository's build has left on this disk: the one of the
/// version of its Kotlin library, found in the same local repository.
#[must_use]
pub fn compiler(cp: &Classpath) -> Option<Compiler> {
    let stdlib = cp
        .modules
        .values()
        .flat_map(|sets| sets.values())
        .flat_map(|p| p.compile.iter())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("kotlin-stdlib-"))
                .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        })?;
    // <store>/kotlin-stdlib/<version>/[<hash>/]kotlin-stdlib-<version>.jar
    let artifact = stdlib
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "kotlin-stdlib"))?;
    let store = artifact.parent()?.to_path_buf();
    let want = stdlib
        .strip_prefix(artifact)
        .ok()?
        .iter()
        .next()?
        .to_str()?;
    let main = newest(&store, "kotlin-compiler-embeddable", want)?;
    let version = main
        .file_stem()?
        .to_str()?
        .strip_prefix("kotlin-compiler-embeddable-")?
        .to_owned();
    // An older compiler cannot read what a newer library says.
    if version_key(&version) < version_key(want) {
        return None;
    }
    // Maven keeps groups as folders in each other, Gradle one beside the other.
    let (coroutines, annotations) = if store.file_name().is_some_and(|n| n == "kotlin") {
        (
            store.with_file_name("kotlinx"),
            store.parent()?.to_path_buf(),
        )
    } else {
        (
            store.with_file_name("org.jetbrains.kotlinx"),
            store.with_file_name("org.jetbrains"),
        )
    };
    let mut jars = vec![main, newest(&store, "kotlin-stdlib", &version)?];
    jars.extend(newest(&store, "kotlin-reflect", &version));
    jars.extend(newest(&store, "kotlin-script-runtime", &version));
    jars.extend(newest(&coroutines, "kotlinx-coroutines-core-jvm", ""));
    jars.extend(newest(&annotations, "annotations", ""));
    Some(Compiler {
        version,
        jars,
        store,
    })
}

impl Compiler {
    /// The Java version to compile for: the repository's, or the newest this
    /// compiler knows.
    #[must_use]
    pub fn target(&self, major: Option<u32>) -> String {
        let v = version_key(&self.version);
        let newest = match (v.first(), v.get(1)) {
            (Some(2), Some(3..)) | (Some(3..), _) => 25,
            (Some(2), Some(2)) => 24,
            (Some(2), Some(1)) => 23,
            (Some(2), _) => 22,
            (_, Some(9..)) => 21,
            _ => 17,
        };
        crate::java::compliance(major.unwrap_or(17).min(newest))
    }

    /// The arguments for the plugins of the build that are on this disk.
    fn plugins(&self, plugins: &BTreeSet<Plugin>) -> Vec<String> {
        let mut out = Vec::new();
        for p in plugins {
            let Some(j) = p
                .artifacts()
                .iter()
                .find_map(|a| jar(&self.store, a, &self.version))
            else {
                continue;
            };
            out.push(format!("-Xplugin={}", j.display()));
            for o in &p.options {
                out.push("-P".to_owned());
                out.push(o.clone());
            }
        }
        out
    }

    /// The compiler's arguments for one unit, for an argument file.
    #[must_use]
    pub fn arguments(
        &self,
        unit: &Unit,
        classes: &Path,
        out: &Path,
        jdk: Option<&Path>,
        target: &str,
        plugins: &BTreeSet<Plugin>,
    ) -> Vec<String> {
        let list = |paths: &mut dyn Iterator<Item = PathBuf>| {
            paths
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let sep = if cfg!(windows) { ";" } else { ":" };
        let needs = unit.needs.iter().map(|n| classes.join(n));
        let mut args = vec![
            "-no-stdlib".to_owned(),
            "-no-reflect".to_owned(),
            "-nowarn".to_owned(),
            "-jvm-target".to_owned(),
            target.to_owned(),
            "-d".to_owned(),
            out.to_string_lossy().into_owned(),
            "-classpath".to_owned(),
            list(&mut needs.chain(unit.libraries.iter().cloned())).join(sep),
        ];
        if let Some(j) = jdk {
            args.push("-jdk-home".to_owned());
            args.push(j.to_string_lossy().into_owned());
        }
        if let Some(f) = &unit.friend {
            args.push(format!("-Xfriend-paths={}", classes.join(f).display()));
        }
        args.extend(self.plugins(plugins));
        args.extend(list(&mut unit.kotlin.iter().cloned()));
        // As sources: the compiler reads their declarations, not their code.
        let known: BTreeSet<&PathBuf> = unit.kotlin.iter().collect();
        args.extend(list(
            &mut unit.java.iter().filter(|d| !known.contains(d)).cloned(),
        ));
        args
    }
}

/// An argument file: one quoted argument a line.
#[must_use]
pub fn argument_file(args: &[String]) -> String {
    args.iter().fold(String::new(), |mut out, a| {
        out.push('"');
        out.push_str(&a.replace('\\', "\\\\").replace('"', "\\\""));
        out.push_str("\"\n");
        out
    })
}

/// A mark that changes when the files or the arguments do. `java`: the Java it
/// uses too, for what did not compile and may now.
#[must_use]
pub fn mark(unit: &Unit, args: &[String], needs: &[String], java: bool) -> String {
    let mut list = Vec::new();
    for d in &unit.kotlin {
        files(d, "kt", &mut list);
    }
    if java {
        for d in &unit.java {
            files(d, "java", &mut list);
        }
    }
    list.sort();
    let mut h = std::hash::DefaultHasher::new();
    args.hash(&mut h);
    needs.hash(&mut h);
    for f in list {
        f.hash(&mut h);
        if let Ok(m) = f.metadata() {
            m.len().hash(&mut h);
            m.modified().ok().hash(&mut h);
        }
    }
    format!("{:016x}", h.finish())
}

/// The source file a class was made from, as its class file names it.
#[must_use]
pub fn source_file(class: &[u8]) -> Option<String> {
    let u16_at = |i: usize| {
        Some(usize::from(u16::from_be_bytes([
            *class.get(i)?,
            *class.get(i + 1)?,
        ])))
    };
    let u32_at = |i: usize| Some((u16_at(i)? << 16) | u16_at(i + 2)?);
    if class.get(..4)? != [0xCA, 0xFE, 0xBA, 0xBE] {
        return None;
    }
    let count = u16_at(8)?;
    let mut text: Vec<Option<(usize, usize)>> = vec![None; count];
    let (mut at, mut i) = (10, 1);
    while i < count {
        let size = match *class.get(at)? {
            1 => {
                let n = u16_at(at + 1)?;
                *text.get_mut(i)? = Some((at + 3, n));
                3 + n
            }
            3 | 4 | 9..=12 | 17 | 18 => 5,
            5 | 6 => {
                i += 1;
                9
            }
            7 | 8 | 16 | 19 | 20 => 3,
            15 => 4,
            _ => return None,
        };
        at += size;
        i += 1;
    }
    let word = |i: usize| {
        let (from, n) = (*text.get(i)?)?;
        std::str::from_utf8(class.get(from..from + n)?).ok()
    };
    let skip_attributes = |mut at: usize| {
        let n = u16_at(at)?;
        at += 2;
        for _ in 0..n {
            at += 6 + u32_at(at + 2)?;
        }
        Some(at)
    };
    // Access, this, super; interfaces; fields and methods; attributes.
    at += 6;
    at += 2 + 2 * u16_at(at)?;
    for _ in 0..2 {
        let n = u16_at(at)?;
        at += 2;
        for _ in 0..n {
            at = skip_attributes(at + 6)?;
        }
    }
    let n = u16_at(at)?;
    at += 2;
    for _ in 0..n {
        if word(u16_at(at)?) == Some("SourceFile") {
            return word(u16_at(at + 6)?).map(str::to_owned);
        }
        at += 6 + u32_at(at + 2)?;
    }
    None
}

/// The Kotlin property behind a Java accessor (`getName`, `setName`,
/// `isActive`); `None` for any other name.
#[must_use]
pub fn property(accessor: &str) -> Option<String> {
    let rest = accessor
        .strip_prefix("get")
        .or_else(|| accessor.strip_prefix("set"))?;
    let mut c = rest.chars();
    let first = c.next().filter(|c| c.is_uppercase())?;
    // `getURL` is `url` in Kotlin, `getUrl` is `url`, `getURLName` is `urlName`.
    let upper = rest.chars().take_while(|c| c.is_uppercase()).count();
    if upper > 1 {
        let keep = if upper == rest.chars().count() {
            upper
        } else {
            upper - 1
        };
        return Some(
            rest.chars()
                .enumerate()
                .map(|(i, c)| if i < keep { c.to_ascii_lowercase() } else { c })
                .collect(),
        );
    }
    Some(first.to_lowercase().chain(c).collect())
}

/// A Java accessor for a property's other name: `getName` with `title` is
/// `getTitle`, `isActive` with `isOpen` is `isOpen`.
#[must_use]
pub fn accessor(old: &str, new_property: &str) -> String {
    let is = |n: &str| {
        n.strip_prefix("is")
            .is_some_and(|r| r.starts_with(char::is_uppercase))
    };
    let bare = if is(new_property) {
        &new_property[2..]
    } else {
        new_property
    };
    let mut c = bare.chars();
    let tail: String = c
        .next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default();
    if old.starts_with("set") {
        format!("set{tail}")
    } else if is(new_property) {
        new_property.to_owned()
    } else {
        format!("get{tail}")
    }
}

/// Where Kotlin text declares `name`, looked for from the class `within` on:
/// line and UTF-16 columns. An accessor finds its property; what Kotlin makes
/// by itself (constructors, `copy`, `INSTANCE`) finds the class.
#[must_use]
pub fn declaration(text: &str, within: &str, name: &str) -> Option<(usize, usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let find = |from: usize, name: &str, words: &[&str]| {
        lines.iter().enumerate().skip(from).find_map(|(n, l)| {
            let code = l.split("//").next().unwrap_or(l);
            if code.trim_start().starts_with('*') || code.trim_start().starts_with("/*") {
                return None;
            }
            declared(code, name, words).map(|at| {
                let col = l[..at].encode_utf16().count();
                (n, col, col + name.encode_utf16().count())
            })
        })
    };
    const TYPES: &[&str] = &["class", "object", "interface", "typealias"];
    let class = find(0, within, TYPES);
    let from = class.map_or(0, |c| c.0);
    let property = property(name);
    [Some(name), property.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|n| {
            find(from, n, &["fun", "val", "var"])
                .or_else(|| find(from, n, TYPES))
                .or_else(|| find(from, n, &[]))
        })
        .or(class)
}

/// The byte offset of `name` in a line that declares it with one of `words`,
/// or as an enum entry when there are none.
fn declared(line: &str, name: &str, words: &[&str]) -> Option<usize> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let whole =
        |at: usize| !line[..at].ends_with(ident) && !line[at + name.len()..].starts_with(ident);
    if words.is_empty() {
        let at = line.len() - line.trim_start().len();
        let after = line[at..].strip_prefix(name)?.trim_start();
        return (whole(at) && (after.is_empty() || after.starts_with([',', ';', '(', '{'])))
            .then_some(at);
    }
    line.match_indices(name).map(|(at, _)| at).find(|&at| {
        // `fun Order.owner()` declares `owner`.
        if !whole(at) || line[at + name.len()..].starts_with(['.', '?']) {
            return false;
        }
        // Between the word and the name: type parameters and a receiver only.
        let before = &line[..at];
        words.iter().any(|w| {
            before.rmatch_indices(w).any(|(i, _)| {
                let between = &before[i + w.len()..];
                !before[..i].ends_with(ident)
                    && between.starts_with(char::is_whitespace)
                    && !between.contains(['=', '(', ')', '{', '"'])
                    && (between.trim().is_empty() || between.trim_end().ends_with(['.', '>', '`']))
            })
        })
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::kotlin::Kind;

    const TEXT: &str = "package a\n\n/** class Order */\ndata class Order(val id: String, var cents: Long = 5) {\n    companion object {\n        const val MAX = 3\n        fun <T> of(p: T) = Order(\"x\")\n    }\n}\nenum class State {\n    OPEN,\n    CLOSED;\n}\nfun String.shout(times: Int = 1) = uppercase()\nval Order.isBig get() = cents > 5\n";

    #[test]
    fn declarations_are_found_by_what_java_calls_them() {
        let at = |w: &str, n: &str| declaration(TEXT, w, n).map(|(l, c, _)| (l + 1, c));
        assert_eq!(at("Order", "getCents"), Some((4, 37)));
        assert_eq!(at("Order", "Order"), Some((4, 11)));
        assert_eq!(at("Order", "copy"), Some((4, 11)), "made by Kotlin");
        assert_eq!(at("Order", "MAX"), Some((6, 18)));
        assert_eq!(at("Order", "of"), Some((7, 16)));
        assert_eq!(at("State", "CLOSED"), Some((12, 4)));
        assert_eq!(at("OrderKt", "shout"), Some((14, 11)));
        assert_eq!(at("OrderKt", "isBig"), Some((15, 10)));
        assert_eq!(at("OrderKt", "nothing"), None);
        let own = "class A\nfun B.x() = 1\nclass B\n";
        assert_eq!(declaration(own, "B", "B"), Some((2, 6, 7)));
    }

    #[test]
    fn accessors_and_properties() {
        assert_eq!(property("getName").as_deref(), Some("name"));
        assert_eq!(property("setURL").as_deref(), Some("url"));
        assert_eq!(property("getURLName").as_deref(), Some("urlName"));
        assert_eq!(property("getter"), None);
        assert_eq!(accessor("getName", "title"), "getTitle");
        assert_eq!(accessor("setName", "isOpen"), "setOpen");
        assert_eq!(accessor("isActive", "isOpen"), "isOpen");
    }

    #[test]
    fn a_class_file_names_its_source() {
        // Constants: 1 "SourceFile", 2 "A.kt"; no members; one attribute.
        let mut c = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61, 0, 3];
        for t in ["SourceFile", "A.kt"] {
            c.extend([1, 0, u8::try_from(t.len()).unwrap()]);
            c.extend(t.bytes());
        }
        c.extend([0; 6]);
        c.extend([0; 2]);
        c.extend([0; 4]);
        c.extend([0, 1, 0, 1, 0, 0, 0, 2, 0, 2]);
        assert_eq!(source_file(&c).as_deref(), Some("A.kt"));
        assert_eq!(source_file(&c[..20]), None);
    }

    #[test]
    fn the_compiler_is_the_one_the_build_left() {
        let t = tempfile::tempdir().unwrap();
        let store = t.path().join("org/jetbrains/kotlin");
        for (a, v) in [
            ("kotlin-stdlib", "2.0.1"),
            ("kotlin-stdlib", "2.2.0"),
            ("kotlin-compiler-embeddable", "2.2.0"),
            ("kotlin-maven-lombok", "2.2.0"),
        ] {
            let d = store.join(a).join(v);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(format!("{a}-{v}.jar")), "").unwrap();
        }
        let with = |v: &str| {
            let jar = store.join(format!("kotlin-stdlib/{v}/kotlin-stdlib-{v}.jar"));
            let cp: Classpath = serde_json::from_value(serde_json::json!({
                "tool": "maven", "fingerprint": "f", "java_home": null, "resolved_at_ms": 0, "elapsed_ms": 0,
                "modules": { "a": { "main": { "compile": [jar], "runtime": [] } } },
            }))
            .unwrap();
            compiler(&cp)
        };
        let c = with("2.0.1").unwrap();
        assert_eq!((c.version.as_str(), c.jars.len()), ("2.2.0", 2));
        let args = c.plugins(
            &[Kind::Lombok, Kind::AllOpen]
                .map(|kind| Plugin {
                    kind,
                    options: Vec::new(),
                })
                .into(),
        );
        assert_eq!(args.len(), 1, "only what is on the disk: {args:?}");
        std::fs::rename(
            store.join("kotlin-stdlib/2.2.0"),
            store.join("kotlin-stdlib/2.3.0"),
        )
        .unwrap();
        assert!(with("2.3.0").is_none(), "older than its library");
    }
}
