//! Gradle's files as they are being edited: `build.gradle(.kts)`, `settings.gradle(.kts)`
//! and `gradle/libs.versions.toml`. What can be typed at a place, what is wrong for
//! sure, and where a name leads. Gradle is not run (ADR-0064); a script is code, so only
//! the usual forms are looked at and nothing is said about the rest.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::local::Local;
use crate::pom::{Choice, Problem, Target};

const MOST: usize = 200;
const CONFIGURATIONS: &[&str] = &[
    "implementation",
    "api",
    "compileOnly",
    "runtimeOnly",
    "annotationProcessor",
    "developmentOnly",
    "kapt",
    "ksp",
    "testImplementation",
    "testCompileOnly",
    "testRuntimeOnly",
    "testAnnotationProcessor",
    "testFixturesImplementation",
];
const BLOCKS: &[&str] = &[
    "plugins",
    "dependencies",
    "repositories",
    "java",
    "kotlin",
    "configurations",
    "sourceSets",
    "allprojects",
    "subprojects",
    "tasks",
    "dependencyManagement",
];
/// What a catalog accessor may end with that is no alias.
const PARTS: &[&str] = &["versions", "plugins", "bundles"];

/// Whether this module reads a file.
#[must_use]
pub fn is_gradle(file: &Path) -> bool {
    let n = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    n.ends_with(".gradle") || n.ends_with(".gradle.kts") || n.ends_with(".versions.toml")
}

fn is_catalog(file: &Path) -> bool {
    file.extension().is_some_and(|e| e == "toml")
}

/// An alias of the catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Alias {
    /// `libraries`, `plugins`, `bundles` or `versions`.
    table: String,
    /// As written.
    name: String,
    /// What it stands for.
    value: String,
    /// Byte of its name.
    at: usize,
}

/// The catalog line by line, so one that is half written is read too.
fn aliases(text: &str) -> Vec<Alias> {
    let mut out = Vec::new();
    let mut table = String::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        let start = at;
        at += l.len();
        let body = l.trim();
        if let Some(t) = body.strip_prefix('[').and_then(|t| t.split(']').next()) {
            if !t.is_empty() && !t.contains(['"', ',']) {
                table = t.trim().to_owned();
            }
            continue;
        }
        if body.starts_with('#') || table.is_empty() {
            continue;
        }
        let Some((name, value)) = body.split_once('=') else {
            continue;
        };
        let name = name.trim().trim_matches(['"', '\'']);
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || "-_.".contains(c))
        {
            continue;
        }
        out.push(Alias {
            table: table.clone(),
            name: name.to_owned(),
            value: value.trim().to_owned(),
            at: start + l.find(name).unwrap_or(0),
        });
    }
    out
}

fn accessor(a: &str) -> String {
    a.replace(['-', '_'], ".")
}

/// The accessor of an alias after `libs.`.
fn call_of(a: &Alias) -> String {
    match a.table.as_str() {
        "libraries" => accessor(&a.name),
        t => format!("{t}.{}", accessor(&a.name)),
    }
}

/// The folder with the settings above a file.
fn root_of(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .take(12)
        .find(|d| d.join("settings.gradle").is_file() || d.join("settings.gradle.kts").is_file())
        .map(Path::to_path_buf)
}

fn catalog_file(file: &Path) -> Option<PathBuf> {
    let f = root_of(file)?.join("gradle/libs.versions.toml");
    f.is_file().then_some(f)
}

/// The text between two quotes around a place: where it starts and ends.
fn quoted(text: &str, at: usize) -> Option<(usize, usize)> {
    let start = text.get(..at)?.rfind('\n').map_or(0, |i| i + 1);
    let mut open: Option<(char, usize)> = None;
    for (i, c) in text.get(start..at)?.char_indices() {
        match open {
            None if matches!(c, '"' | '\'') => open = Some((c, start + i + 1)),
            Some((q, _)) if q == c => open = None,
            _ => {}
        }
    }
    let (q, from) = open?;
    let rest = text.get(at..)?;
    let end = rest.find([q, '\n']).unwrap_or(rest.len());
    Some((from, at + end))
}

/// The blocks a place is in, the innermost last.
fn around(text: &str, at: usize) -> Vec<String> {
    let mut stack: Vec<String> = Vec::new();
    let mut quote: Option<char> = None;
    let mut line_from = 0;
    let mut iter = text.get(..at).unwrap_or_default().char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if let Some(q) = quote {
            if c == q || c == '\n' {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '/' if iter.peek().is_some_and(|(_, n)| *n == '/') => {
                while iter.peek().is_some_and(|(_, n)| *n != '\n') {
                    iter.next();
                }
            }
            '\n' => line_from = i + 1,
            '{' => {
                let head = text.get(line_from..i).unwrap_or_default().trim();
                let name = head
                    .split(|c: char| !c.is_alphanumeric())
                    .find(|w| !w.is_empty())
                    .unwrap_or_default();
                stack.push(name.to_owned());
                line_from = i + 1;
            }
            '}' => {
                stack.pop();
                line_from = i + 1;
            }
            _ => {}
        }
    }
    stack
}

/// The projects the settings name.
fn projects(file: &Path) -> Vec<(String, String)> {
    let Some(p) = root_of(file).and_then(|r| crate::read(&r).ok().flatten()) else {
        return Vec::new();
    };
    p.modules.into_iter().map(|m| (m.name, m.dir)).collect()
}

/// Every `name(` or word path starting with `libs.` outside comments and texts.
fn accessors(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text.get(from..).and_then(|t| t.find("libs.")) {
        let start = from + i;
        let rest = text.get(start + 5..).unwrap_or_default();
        let len = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '.' || c == '_'))
            .unwrap_or(rest.len());
        let name = rest.get(..len).unwrap_or_default().trim_end_matches('.');
        from = start + 5 + len;
        let line = text
            .get(..start)
            .and_then(|t| t.rsplit('\n').next())
            .unwrap_or_default();
        let clean = !line.contains("//")
            && line.matches('"').count() % 2 == 0
            && line.matches('\'').count() % 2 == 0
            && !line.ends_with(|c: char| c.is_alphanumeric() || c == '.' || c == '_');
        if clean && !name.is_empty() {
            out.push((start, name.to_owned()));
        }
    }
    out
}

/// What is wrong for sure.
#[must_use]
pub fn check(file: &Path, text: &str) -> Vec<Problem> {
    let mut out = Vec::new();
    if is_catalog(file) {
        check_catalog(text, &mut out);
        return out;
    }
    if let Some(c) = catalog_file(file).and_then(|f| std::fs::read_to_string(f).ok()) {
        let known: Vec<String> = aliases(&c).iter().map(call_of).collect();
        for (at, name) in accessors(text) {
            // `get()` and the like come after an alias.
            let plain = name
                .trim_end_matches(".get")
                .trim_end_matches(".asProvider")
                .to_owned();
            let is = known
                .iter()
                .any(|k| *k == plain || k.starts_with(&format!("{plain}.")));
            if !is && !PARTS.contains(&plain.as_str()) {
                out.push(Problem {
                    from: at,
                    to: at + 5 + name.len(),
                    message: format!("The catalog has no `{plain}`"),
                    warning: false,
                });
            }
        }
    }
    let mut known: Option<Vec<String>> = None;
    let mut from = 0;
    while let Some(i) = text.get(from..).and_then(|t| t.find("project(")) {
        let start = from + i + 8;
        from = start;
        let rest = text.get(start..).unwrap_or_default();
        let Some(q) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            continue;
        };
        let Some(len) = rest.get(1..).and_then(|r| r.find(q)) else {
            continue;
        };
        let name = rest.get(1..=len).unwrap_or_default();
        let all = known.get_or_insert_with(|| projects(file).into_iter().map(|p| p.0).collect());
        if name.starts_with(':')
            && !name.contains('$')
            && !all.is_empty()
            && !all.iter().any(|p| p == name)
        {
            out.push(Problem {
                from: start + 1,
                to: start + 1 + len,
                message: format!("The settings include no project `{name}`"),
                warning: false,
            });
        }
    }
    twice(text, &mut out);
    out.sort_by_key(|p| p.from);
    out
}

/// The same library in the same configuration again.
fn twice(text: &str, out: &mut Vec<Problem>) {
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        let start = at;
        at += l.len();
        let body = l.trim_start();
        let Some(conf) = CONFIGURATIONS.iter().find(|c| {
            body.strip_prefix(**c)
                .is_some_and(|r| r.starts_with(['(', ' ']))
        }) else {
            continue;
        };
        let what = body.get(conf.len()..).unwrap_or_default();
        let what = what.trim_start().trim_start_matches('(').trim_start();
        let Some(q) = what.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            continue;
        };
        let lib = what
            .get(1..)
            .and_then(|w| w.split(q).next())
            .unwrap_or_default();
        let parts: Vec<&str> = lib.split(':').collect();
        if parts.len() < 2 || parts.len() > 3 || lib.contains('$') {
            continue;
        }
        let from = start + l.find(lib).unwrap_or(0);
        if !around(text, start)
            .last()
            .is_some_and(|b| b == "dependencies")
        {
            continue;
        }
        let key = (
            (*conf).to_owned(),
            parts.get(..2).unwrap_or_default().join(":"),
        );
        if seen.insert(key, from).is_some() {
            out.push(Problem {
                from,
                to: from + lib.len(),
                message: format!("{conf} has this library already"),
                warning: true,
            });
        }
    }
}

fn check_catalog(text: &str, out: &mut Vec<Problem>) {
    let all = aliases(text);
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    for a in &all {
        if !matches!(
            a.table.as_str(),
            "versions" | "libraries" | "plugins" | "bundles"
        ) {
            continue;
        }
        if seen
            .insert((a.table.clone(), a.name.clone()), a.at)
            .is_some()
        {
            out.push(Problem {
                from: a.at,
                to: a.at + a.name.len(),
                message: format!("`{}` is in [{}] already", a.name, a.table),
                warning: false,
            });
        }
        let line_end = text
            .get(a.at..)
            .and_then(|t| t.find('\n'))
            .map_or(text.len(), |i| a.at + i);
        let line = text.get(a.at..line_end).unwrap_or_default();
        if let Some((from, name)) = version_ref(line)
            && !all.iter().any(|v| v.table == "versions" && v.name == name)
        {
            out.push(Problem {
                from: a.at + from,
                to: a.at + from + name.len(),
                message: format!("[versions] has no `{name}`"),
                warning: false,
            });
        }
        if a.table == "bundles" {
            for (from, name) in texts(line) {
                if !all
                    .iter()
                    .any(|v| v.table == "libraries" && accessor(&v.name) == accessor(&name))
                {
                    out.push(Problem {
                        from: a.at + from,
                        to: a.at + from + name.len(),
                        message: format!("[libraries] has no `{name}`"),
                        warning: false,
                    });
                }
            }
        }
    }
}

/// `version.ref = "x"` on a line: where `x` is.
fn version_ref(line: &str) -> Option<(usize, String)> {
    let i = line
        .find("version.ref")
        .map(|i| i + 11)
        .or_else(|| line.find("ref").map(|i| i + 3))?;
    let rest = line.get(i..)?;
    let q = rest.find('"')?;
    if !rest.get(..q)?.trim().starts_with('=') {
        return None;
    }
    let name = rest.get(q + 1..)?.split('"').next()?;
    Some((i + q + 1, name.to_owned()))
}

fn texts(line: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = line.get(from..).and_then(|l| l.find('"')) {
        let start = from + i + 1;
        let Some(len) = line.get(start..).and_then(|l| l.find('"')) else {
            break;
        };
        out.push((
            start,
            line.get(start..start + len).unwrap_or_default().to_owned(),
        ));
        from = start + len + 1;
    }
    out
}

fn choice(label: &str, detail: &str, kind: &'static str, insert: String) -> Choice {
    Choice {
        label: label.to_owned(),
        detail: detail.to_owned(),
        kind,
        insert,
    }
}

/// `group:artifact` and then its versions, from what this computer has.
fn library(typed: &str, local: &Local) -> Vec<Choice> {
    let parts: Vec<&str> = typed.split(':').collect();
    if let [g, a, _] = parts.as_slice() {
        return local
            .versions(g, a)
            .iter()
            .map(|v| choice(v, "on this computer", "version", format!("{g}:{a}:{v}|")))
            .collect();
    }
    let low = typed.to_lowercase();
    let mut out: Vec<Choice> = local
        .libraries()
        .iter()
        .filter_map(|l| {
            let name = format!("{}:{}", l.group, l.artifact);
            name.to_lowercase().contains(&low).then(|| {
                let v = l.versions.first().map(String::as_str).unwrap_or_default();
                choice(&name, v, "library", format!("{name}|"))
            })
        })
        .collect();
    out.sort_by_key(|c| {
        let artifact = c.label.split(':').nth(1).unwrap_or_default();
        (
            !artifact.starts_with(&low) && !c.label.starts_with(&low),
            c.label.len(),
        )
    });
    out
}

/// What can be typed at a place, from the first byte replaced to the last.
#[must_use]
pub fn complete(file: &Path, text: &str, at: usize, local: &Local) -> (usize, usize, Vec<Choice>) {
    let (from, to, mut list) = choices(file, text, at, local);
    list.truncate(MOST);
    (from, to, list)
}

fn choices(file: &Path, text: &str, at: usize, local: &Local) -> (usize, usize, Vec<Choice>) {
    let none = (at, at, Vec::new());
    let before = text.get(..at).unwrap_or_default();
    let line = before.rsplit('\n').next().unwrap_or_default();
    if line.trim_start().starts_with(['#', '/', '*']) {
        return none;
    }
    if is_catalog(file) {
        return in_catalog(text, at, line, local);
    }
    let blocks = around(text, at);
    let inner = blocks.last().map_or("", String::as_str);
    if let Some((from, to)) = quoted(text, at) {
        let typed = text.get(from..at).unwrap_or_default();
        let head = text
            .get(..from - 1)
            .and_then(|t| t.rsplit('\n').next())
            .unwrap_or_default();
        if head.trim_end().ends_with("project(") {
            let list = projects(file)
                .into_iter()
                .filter(|(n, _)| n.contains(typed) && n != ":")
                .map(|(n, d)| choice(&n, &d, "module", format!("{n}|")))
                .collect();
            return (from, to, list);
        }
        if inner == "dependencies" && !typed.contains(['/', '$']) {
            return (from, to, library(typed, local));
        }
        if inner == "plugins" {
            return (from, to, plugins(head, typed, local));
        }
        return none;
    }
    let word = line
        .rfind(|c: char| !(c.is_alphanumeric() || c == '.' || c == '_'))
        .map_or(0, |i| i + 1);
    let typed = line.get(word..).unwrap_or_default();
    let from = at - typed.len();
    if let Some(rest) = typed.strip_prefix("libs.") {
        let text = catalog_file(file)
            .and_then(|f| std::fs::read_to_string(f).ok())
            .unwrap_or_default();
        let low = rest.to_lowercase();
        let list = aliases(&text)
            .iter()
            .filter(|a| (a.table == "plugins") == (inner == "plugins"))
            .map(|a| (call_of(a), a))
            .filter(|(c, _)| c.to_lowercase().contains(&low))
            .map(|(c, a)| {
                // `{ module = "g:a", … }` says its library; a plain text is one.
                let value = a.value.split('"').nth(1).unwrap_or_default();
                choice(&format!("libs.{c}"), value, "library", format!("libs.{c}|"))
            })
            .collect();
        return (from, at, list);
    }
    let first = line.trim_start().len() == typed.len();
    if first && !typed.is_empty() {
        let kts = file.extension().is_some_and(|e| e == "kts");
        let has = |l: &[&str], put: &dyn Fn(&str) -> String| {
            l.iter()
                .filter(|c| c.to_lowercase().contains(&typed.to_lowercase()))
                .map(|c| choice(c, "", "element", put(c)))
                .collect::<Vec<_>>()
        };
        return match inner {
            "dependencies" => (
                from,
                at,
                has(CONFIGURATIONS, &|c| {
                    if kts {
                        format!("{c}(\"|\")")
                    } else {
                        format!("{c} '|'")
                    }
                }),
            ),
            "" => (from, at, has(BLOCKS, &|c| format!("{c} {{\n    |\n}}"))),
            "repositories" => (
                from,
                at,
                has(
                    &["mavenCentral", "mavenLocal", "google", "gradlePluginPortal"],
                    &|c| format!("{c}()|"),
                ),
            ),
            _ => none,
        };
    }
    none
}

/// Plugin ids from the marker artifacts here, and their versions.
fn plugins(head: &str, typed: &str, local: &Local) -> Vec<Choice> {
    if head.trim_end().ends_with("version") {
        let id = head.split(['"', '\'']).nth(1).unwrap_or_default();
        return local
            .versions(id, &format!("{id}.gradle.plugin"))
            .iter()
            .map(|v| choice(v, "on this computer", "version", format!("{v}|")))
            .collect();
    }
    let mut out: Vec<Choice> = local
        .libraries()
        .iter()
        .filter_map(|l| {
            let id = l.artifact.strip_suffix(".gradle.plugin")?;
            id.contains(typed).then(|| {
                let v = l.versions.first().map(String::as_str).unwrap_or_default();
                choice(id, v, "library", format!("{id}|"))
            })
        })
        .collect();
    for id in [
        "java",
        "java-library",
        "application",
        "org.springframework.boot",
        "io.spring.dependency-management",
        "org.jetbrains.kotlin.jvm",
        "org.jetbrains.kotlin.plugin.spring",
        "org.jetbrains.kotlin.plugin.jpa",
    ] {
        if id.contains(typed) && !out.iter().any(|c| c.label == id) {
            out.push(choice(id, "", "library", format!("{id}|")));
        }
    }
    out
}

fn in_catalog(text: &str, at: usize, line: &str, local: &Local) -> (usize, usize, Vec<Choice>) {
    let none = (at, at, Vec::new());
    let Some((from, to)) = quoted(text, at) else {
        return none;
    };
    let typed = text.get(from..at).unwrap_or_default();
    let head = line
        .get(..line.len().saturating_sub(typed.len() + 1))
        .unwrap_or_default()
        .trim_end();
    let all = aliases(text);
    let before = text.get(..at).unwrap_or_default();
    let table = before
        .rmatch_indices("\n[")
        .next()
        .and_then(|(i, _)| before.get(i + 2..)?.split(']').next())
        .or_else(|| before.strip_prefix('[')?.split(']').next())
        .unwrap_or_default();
    if head.trim_end_matches('=').trim_end().ends_with("ref") {
        let list = all
            .iter()
            .filter(|a| a.table == "versions" && a.name.contains(typed))
            .map(|a| {
                choice(
                    &a.name,
                    a.value.trim_matches('"'),
                    "version",
                    format!("{}|", a.name),
                )
            })
            .collect();
        return (from, to, list);
    }
    let key = head
        .trim_end_matches('=')
        .trim_end()
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '.' || c == '-' || c == '_'))
        .next()
        .unwrap_or_default();
    match table {
        "bundles" => (
            from,
            to,
            all.iter()
                .filter(|a| a.table == "libraries" && a.name.contains(typed))
                .map(|a| choice(&a.name, "", "library", format!("{}|", a.name)))
                .collect(),
        ),
        "libraries" if key == "module" => {
            let list = library(typed, local);
            (from, to, list)
        }
        "libraries" if key == "version" => {
            let module = line
                .split("module")
                .nth(1)
                .and_then(|m| m.split('"').nth(1))
                .and_then(|m| m.split_once(':'));
            let list = module.map_or_else(Vec::new, |(g, a)| {
                local
                    .versions(g, a)
                    .iter()
                    .map(|v| choice(v, "on this computer", "version", format!("{v}|")))
                    .collect()
            });
            (from, to, list)
        }
        "libraries" if !line.contains('{') => (from, to, library(typed, local)),
        _ => none,
    }
}

/// Where the name at a place leads.
#[must_use]
pub fn target(file: &Path, text: &str, at: usize, local: &Local) -> Option<Target> {
    if is_catalog(file) {
        let start = text.get(..at)?.rfind('\n').map_or(0, |i| i + 1);
        let end = text.get(at..)?.find('\n').map_or(text.len(), |i| at + i);
        let line = text.get(start..end)?;
        if let Some((from, name)) = version_ref(line)
            && (start + from..=start + from + name.len()).contains(&at)
        {
            let v = aliases(text)
                .into_iter()
                .find(|a| a.table == "versions" && a.name == name)?;
            return Some(Target {
                file: file.to_path_buf(),
                at: v.at,
            });
        }
        let (from, to) = quoted(text, at)?;
        let what = text.get(from..to)?;
        let all = aliases(text);
        if let Some(a) = all
            .iter()
            .find(|a| a.table == "libraries" && a.name == what)
        {
            return Some(Target {
                file: file.to_path_buf(),
                at: a.at,
            });
        }
        return published(what, line, &all, local);
    }
    if let Some((_, name)) = accessors(text)
        .into_iter()
        .find(|(from, n)| (*from..=from + 5 + n.len()).contains(&at))
    {
        let f = catalog_file(file)?;
        let c = std::fs::read_to_string(&f).ok()?;
        let a = aliases(&c).into_iter().find(|a| call_of(a) == name)?;
        return Some(Target { file: f, at: a.at });
    }
    let (from, to) = quoted(text, at)?;
    let what = text.get(from..to)?;
    if what.starts_with(':') {
        let (_, dir) = projects(file).into_iter().find(|(n, _)| n == what)?;
        let dir = root_of(file)?.join(dir);
        let f = ["build.gradle.kts", "build.gradle"]
            .iter()
            .map(|n| dir.join(n))
            .find(|f| f.is_file())?;
        return Some(Target { file: f, at: 0 });
    }
    published(what, "", &[], local)
}

/// The pom of `group:artifact:version`, or of the only version here.
fn published(what: &str, line: &str, all: &[Alias], local: &Local) -> Option<Target> {
    let mut p = what.split(':');
    let (g, a) = (p.next()?, p.next()?);
    let v = p
        .next()
        .map(str::to_owned)
        .or_else(|| {
            let (_, name) = version_ref(line)?;
            let v = all
                .iter()
                .find(|x| x.table == "versions" && x.name == name)?;
            Some(v.value.trim_matches('"').to_owned())
        })
        .or_else(|| local.versions(g, a).first().cloned())?;
    let file = local.pom(g, a, &v)?;
    Some(Target { file, at: 0 })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const CATALOG: &str = "[versions]\nboot = \"3.5.11\"\n\n[libraries]\nboot-web = { module = \"org.acme:web\", version.ref = \"boot\" }\nbad = { module = \"org.acme:x\", version.ref = \"nope\" }\n\n[bundles]\nall = [\"boot-web\", \"none\"]\n\n[plugins]\nspring = { id = \"org.acme.boot\", version.ref = \"boot\" }\n";
    const BUILD: &str = "plugins {\n    alias(libs.plugins.spring)\n}\ndependencies {\n    implementation(libs.boot.web)\n    implementation(libs.boot.wep)\n    api(project(\":core\"))\n    api(project(\":cor\"))\n    api(\"org.acme:web:1\")\n    api(\"org.acme:web:2\")\n    \n}\n";

    fn set() -> (tempfile::TempDir, PathBuf, Local) {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().canonicalize().unwrap();
        let w = |p: &str, x: &str| {
            std::fs::create_dir_all(d.join(p).parent().unwrap()).unwrap();
            std::fs::write(d.join(p), x).unwrap();
        };
        w("r/settings.gradle.kts", "include(\":core\")\n");
        w("r/core/build.gradle.kts", "plugins { }\n");
        w("r/gradle/libs.versions.toml", CATALOG);
        w("r/build.gradle.kts", BUILD);
        for v in ["1", "2"] {
            w(&format!("m2/org/acme/web/{v}/web-{v}.pom"), "<project/>");
            w(&format!("m2/org/acme/web/{v}/web-{v}.jar"), "");
        }
        let local = Local::new(Some(d.join("m2")), None);
        (t, d, local)
    }

    #[test]
    fn what_is_wrong_is_found() {
        let (_t, d, _) = set();
        let p = check(&d.join("r/build.gradle.kts"), BUILD);
        let m: Vec<&str> = p.iter().map(|p| p.message.as_str()).collect();
        assert_eq!(
            m,
            [
                "The catalog has no `boot.wep`",
                "The settings include no project `:cor`",
                "api has this library already"
            ]
        );
        let p = check(&d.join("r/gradle/libs.versions.toml"), CATALOG);
        let m: Vec<&str> = p.iter().map(|p| p.message.as_str()).collect();
        assert_eq!(m, ["[versions] has no `nope`", "[libraries] has no `none`"]);
    }

    #[test]
    fn names_are_offered_and_lead_somewhere() {
        let (_t, d, local) = set();
        let f = d.join("r/build.gradle.kts");
        let ask = |line: &str| {
            let text = BUILD.replace("    \n", &format!("    {line}\n"));
            let at = text.find(line).unwrap() + line.len();
            let at = at - usize::from(line.ends_with('"') && line.matches('"').count() == 2);
            complete(&f, &text, at, &local)
                .2
                .into_iter()
                .map(|c| c.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(ask("api(libs.we"), ["libs.boot.web"]);
        assert_eq!(ask("api(project(\":co"), [":core"]);
        assert_eq!(ask("api(\"org.acme:we"), ["org.acme:web"]);
        assert_eq!(ask("api(\"org.acme:web:"), ["2", "1"]);
        assert_eq!(ask("testImpl"), ["testImplementation"]);
        let go = |what: &str| {
            target(&f, BUILD, BUILD.find(what).unwrap() + 3, &local).map(|t| {
                t.file
                    .strip_prefix(&d)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
        };
        assert_eq!(
            go("libs.boot.web").as_deref(),
            Some("r/gradle/libs.versions.toml")
        );
        assert_eq!(go(":core").as_deref(), Some("r/core/build.gradle.kts"));
        assert_eq!(
            go("org.acme:web:1").as_deref(),
            Some("m2/org/acme/web/1/web-1.pom")
        );
    }
}
