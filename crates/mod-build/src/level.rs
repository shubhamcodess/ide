//! The Java language level of a module: where its build says it, and saying another one there.

use std::path::Path;

use regex::Regex;
use serde::Serialize;

use crate::local::Local;
use crate::xml::{Tree, tree};
use crate::{BuildModule, Project, Tool};

/// Where a build states the level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Level {
    /// The number (`17`, `8`); none when it is an expression that is not read here.
    pub release: Option<u32>,
    /// The file that says it, from the project's folder.
    pub file: String,
    /// Its line, from 1.
    pub line: usize,
    /// What says it: `java.version`, `toolchain`, …
    pub by: String,
    /// The module takes it from another one.
    pub inherited: bool,
    /// It picks the JDK that compiles, too.
    pub toolchain: bool,
    /// It comes from a parent that is a library (Spring Boot's): `file` names it.
    pub outside: bool,
    #[serde(skip)]
    span: (usize, usize),
}

/// `17`, `1.8` and `1_8` as a number.
fn number(s: &str) -> Option<u32> {
    let s = s.trim().replace('_', ".");
    s.strip_prefix("1.").unwrap_or(&s).parse().ok()
}

fn line_at(text: &str, at: usize) -> usize {
    text.get(..at).unwrap_or_default().matches('\n').count() + 1
}

fn join(dir: &str, file: &str) -> String {
    if dir.is_empty() {
        file.to_owned()
    } else {
        format!("{dir}/{file}")
    }
}

/// `a/b/../c` without the step back; none when it leaves the project.
fn tidy(path: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for p in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if p == ".." {
            out.pop()?;
        } else {
            out.push(p);
        }
    }
    Some(out.join("/"))
}

/// The pom of a module and those it inherits from, inside the project; and whether the
/// last has a parent from elsewhere.
fn poms(root: &Path, dir: &str) -> (Vec<(String, String)>, bool) {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut next = join(dir, "pom.xml");
    loop {
        let Ok(text) = std::fs::read_to_string(root.join(&next)) else {
            return (out, true);
        };
        let up = {
            let t = tree(&text);
            t.root().and_then(|r| t.child(r, "parent")).map(|p| {
                let rel = t.text_of(p, "relativePath");
                let empty = t.child(p, "relativePath").is_some() && rel.is_none_or(str::is_empty);
                let want = t.text_of(p, "artifactId").map(str::to_owned);
                (
                    (!empty).then(|| rel.unwrap_or("../pom.xml").to_owned()),
                    want,
                )
            })
        };
        let here = next.clone();
        out.push((next, text));
        let Some((rel, want)) = up else {
            return (out, false);
        };
        let Some(rel) = rel else { return (out, true) };
        let folder = here.rsplit_once('/').map_or("", |(d, _)| d);
        let mut at = tidy(&format!("{folder}/{rel}"));
        if at.as_ref().is_some_and(|a| root.join(a).is_dir()) {
            at = at.map(|a| join(&a, "pom.xml"));
        }
        let found = at.filter(|a| {
            out.len() < 12
                && !out.iter().any(|(f, _)| f == a)
                && std::fs::read_to_string(root.join(a)).is_ok_and(|text| {
                    let t = tree(&text);
                    t.root().and_then(|r| t.text_of(r, "artifactId")) == want.as_deref()
                })
        });
        let Some(found) = found else {
            return (out, true);
        };
        next = found;
    }
}

/// The value of the compiler plugin's `<release>` or `<source>` in a pom.
fn of_plugin<'t>(t: &Tree<'t>, root: usize, name: &str) -> Option<(&'t str, usize, usize)> {
    [
        &["build", "plugins"][..],
        &["build", "pluginManagement", "plugins"],
    ]
    .iter()
    .filter_map(|p| t.path(root, p))
    .flat_map(|l| t.children(l).collect::<Vec<_>>())
    .filter(|p| t.text_of(*p, "artifactId") == Some("maven-compiler-plugin"))
    .find_map(|p| t.path(p, &["configuration", name]))
    .map(|v| t.value(v))
}

fn property<'t>(t: &Tree<'t>, root: usize, name: &str) -> Option<(&'t str, usize, usize)> {
    let v = t.child(t.child(root, "properties")?, name)?;
    Some(t.value(v))
}

/// What parents that are libraries say, read from the local repository.
fn of_parents(last: &str, local: &Local) -> Option<Level> {
    let mut text = last.to_owned();
    for _ in 0..6 {
        let (name, file) = {
            let t = tree(&text);
            let p = t.child(t.root()?, "parent")?;
            let (artifact, version) = (t.text_of(p, "artifactId")?, t.text_of(p, "version")?);
            (
                format!("{artifact} {version}"),
                local.pom(t.text_of(p, "groupId")?, artifact, version)?,
            )
        };
        text = std::fs::read_to_string(file).ok()?;
        let t = tree(&text);
        let root = t.root()?;
        let says = [
            "java.version",
            "maven.compiler.release",
            "maven.compiler.source",
        ]
        .into_iter()
        .find_map(|n| Some((n, number(property(&t, root, n)?.0)?)));
        if let Some((by, release)) = says {
            return Some(Level {
                release: Some(release),
                file: name,
                line: 0,
                by: by.to_owned(),
                inherited: true,
                toolchain: false,
                outside: true,
                span: (0, 0),
            });
        }
    }
    None
}

fn of_maven(root: &Path, dir: &str, local: &Local) -> Option<Level> {
    let (chain, outside) = poms(root, dir);
    let trees: Vec<_> = chain.iter().map(|(_, text)| tree(text)).collect();
    let prop = |name: &str| {
        trees
            .iter()
            .enumerate()
            .find_map(|(i, t)| property(t, t.root()?, name).map(|v| (i, v)))
    };
    let plugin = |name: &str| {
        trees
            .iter()
            .enumerate()
            .find_map(|(i, t)| of_plugin(t, t.root()?, name).map(|v| (i, v)))
    };
    let mut by = "maven-compiler-plugin".to_owned();
    let mut found = plugin("release");
    for (name, own) in [
        ("maven.compiler.release", true),
        ("", true),
        ("maven.compiler.source", true),
        // Only a parent from elsewhere (Spring Boot's) gives this name a meaning by itself.
        ("java.version", outside),
    ] {
        if found.is_none() && own {
            if name.is_empty() {
                found = plugin("source");
            } else {
                found = prop(name);
                name.clone_into(&mut by);
            }
        }
    }
    let Some((mut at, mut value)) = found else {
        return of_parents(&chain.last()?.1, local);
    };
    for _ in 0..5 {
        let Some(name) = value
            .0
            .trim()
            .strip_prefix("${")
            .and_then(|v| v.strip_suffix('}'))
        else {
            break;
        };
        let Some((i, v)) = prop(name) else { break };
        name.clone_into(&mut by);
        (at, value) = (i, v);
    }
    let (file, text) = chain.get(at)?;
    Some(Level {
        release: number(value.0),
        file: file.clone(),
        line: line_at(text, value.1),
        by,
        inherited: at > 0,
        toolchain: false,
        outside: false,
        span: (value.1, value.2),
    })
}

/// A script with its comments blank, at the same places.
fn bare(text: &str) -> String {
    let mut out = text.as_bytes().to_vec();
    let (mut i, mut quote) = (0, 0_u8);
    while let Some(&c) = out.get(i) {
        let next = out.get(i + 1).copied().unwrap_or(0);
        if quote != 0 {
            if c == b'\\' {
                i += 1;
            } else if c == quote || c == b'\n' {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'/' && (next == b'/' || next == b'*') {
            let rest = text.as_bytes().get(i..).unwrap_or_default();
            let len = if next == b'/' {
                rest.iter().position(|b| *b == b'\n')
            } else {
                rest.windows(2)
                    .skip(2)
                    .position(|w| w == b"*/")
                    .map(|p| p + 4)
            }
            .unwrap_or(rest.len());
            for b in out.iter_mut().skip(i).take(len) {
                if *b != b'\n' {
                    *b = b' ';
                }
            }
            i += len;
            continue;
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// The ways a Gradle script says it, the strongest first.
const GRADLE: &[(&str, bool, &str)] = &[
    (
        "toolchain",
        true,
        r"JavaLanguageVersion\.of\(\s*([^)]*?)\s*\)",
    ),
    ("jvmToolchain", true, r"\bjvmToolchain\(\s*([^)]*?)\s*\)"),
    (
        "options.release",
        false,
        r"\brelease(?:\.set\(\s*|\s*=\s*)(\d+)",
    ),
    (
        "sourceCompatibility",
        false,
        r#"\bsourceCompatibility\s*=?\s*(?:JavaVersion\.(?:VERSION_|toVersion\(\s*))?['"]?([A-Za-z0-9._]+)"#,
    ),
];
const TARGET: &str = r#"\btargetCompatibility\s*=?\s*(?:JavaVersion\.(?:VERSION_|toVersion\(\s*))?['"]?([A-Za-z0-9._]+)"#;

fn in_script(text: &str, file: &str, inherited: bool) -> Option<Level> {
    let code = bare(text);
    GRADLE.iter().find_map(|(by, toolchain, how)| {
        let c = Regex::new(how).ok()?;
        let m = c.captures(&code)?.get(1)?;
        Some(Level {
            release: number(m.as_str().trim_matches(['"', '\''])),
            file: file.to_owned(),
            line: line_at(text, m.start()),
            by: (*by).to_owned(),
            inherited,
            toolchain: *toolchain,
            outside: false,
            span: (m.start(), m.end()),
        })
    })
}

fn script_of(root: &Path, dir: &str) -> Option<(String, String)> {
    ["build.gradle.kts", "build.gradle"].iter().find_map(|n| {
        let f = join(dir, n);
        Some((f.clone(), std::fs::read_to_string(root.join(&f)).ok()?))
    })
}

/// Scripts that modules share (`buildSrc`, `build-logic`).
fn shared(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for base in ["buildSrc", "build-logic"] {
        let mut open = vec![base.to_owned()];
        while let Some(d) = open.pop() {
            let Ok(list) = std::fs::read_dir(root.join(&d)) else {
                continue;
            };
            let mut names: Vec<_> = list
                .flatten()
                .map(|e| {
                    (
                        e.file_name().to_string_lossy().into_owned(),
                        e.path().is_dir(),
                    )
                })
                .collect();
            names.sort();
            for (n, is_dir) in names {
                let path = format!("{d}/{n}");
                if is_dir {
                    if !n.starts_with('.') && n != "build" && path.matches('/').count() < 7 {
                        open.push(path);
                    }
                } else if (n.ends_with(".gradle.kts") || n.ends_with(".gradle"))
                    && path.contains("/src/")
                    && out.len() < 50
                    && let Ok(t) = std::fs::read_to_string(root.join(&path))
                {
                    out.push((path, t));
                }
            }
        }
    }
    out
}

fn of_gradle(root: &Path, dir: &str) -> Option<Level> {
    if let Some((f, t)) = script_of(root, dir)
        && let Some(l) = in_script(&t, &f, false)
    {
        return Some(l);
    }
    if !dir.is_empty()
        && let Some((f, t)) = script_of(root, "")
        && ["allprojects", "subprojects"]
            .iter()
            .any(|w| bare(&t).contains(w))
        && let Some(l) = in_script(&t, &f, true)
    {
        return Some(l);
    }
    shared(root).iter().find_map(|(f, t)| in_script(t, f, true))
}

/// What the build says about the level of a module.
#[must_use]
pub fn of(project: &Project, module: &BuildModule, local: &Local) -> Option<Level> {
    match project.tool {
        Tool::Maven => of_maven(&project.root, &module.dir, local),
        Tool::Gradle => of_gradle(&project.root, &module.dir),
    }
}

/// A build file before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rewrite {
    /// From the project's folder.
    pub file: String,
    /// As it is.
    pub before: String,
    /// As it is to be.
    pub after: String,
}

/// Written as its place wants it: `VERSION_1_8`, `'1.8'`, `8`.
fn as_there(before: &str, old: &str, release: u32) -> String {
    let old_style = release <= 10 && (before.ends_with("VERSION_") || old.starts_with("1."));
    match (old_style, before.ends_with("VERSION_")) {
        (true, true) => format!("1_{release}"),
        (true, false) if release <= 8 => format!("1.{release}"),
        _ => release.to_string(),
    }
}

/// Says another level where the build says it; adds it where it says none.
///
/// # Errors
/// In words: the place holds an expression, or the file cannot be read.
pub fn set(
    project: &Project,
    module: &BuildModule,
    release: u32,
    local: &Local,
) -> Result<Rewrite, String> {
    let read =
        |f: &str| std::fs::read_to_string(project.root.join(f)).map_err(|e| format!("{f}: {e}"));
    let now = of(project, module, local);
    if let Some(l) = now.as_ref().filter(|l| !l.outside).cloned() {
        if l.release.is_none() {
            return Err(format!(
                "{} line {} says it by an expression; change it there",
                l.file, l.line
            ));
        }
        let before = read(&l.file)?;
        let mut spans = vec![l.span];
        if l.by == "sourceCompatibility"
            && let Some(m) = Regex::new(TARGET).ok().and_then(|r| {
                r.captures(&bare(&before))?
                    .get(1)
                    .map(|m| (m.start(), m.end()))
            })
        {
            spans.push(m);
        }
        if project.tool == Tool::Maven {
            spans.extend(beside(&before, &l));
        }
        spans.sort_unstable();
        let mut after = before.clone();
        for (a, b) in spans.into_iter().rev() {
            let old = before.get(a..b).unwrap_or_default();
            let new = as_there(before.get(..a).unwrap_or_default(), old, release);
            after.replace_range(a..b, &new);
        }
        return Ok(Rewrite {
            file: l.file,
            before,
            after,
        });
    }
    match project.tool {
        Tool::Maven => {
            let (chain, _) = poms(&project.root, &module.dir);
            let (file, before) = chain.last().cloned().ok_or("there is no pom.xml")?;
            let after = {
                // The name the parent reads, so that it reaches Kotlin and the tests, too.
                let name = now.map_or_else(|| "maven.compiler.release".to_owned(), |l| l.by);
                with_property(&before, &name, release)
            }
            .ok_or("this pom.xml has no <project>")?;
            Ok(Rewrite {
                file,
                before,
                after,
            })
        }
        Tool::Gradle => {
            if module.dir.is_empty() && project.modules.len() > 1 && module.sources.is_empty() {
                return Err(
                    "this script only holds other modules; choose it for each of them".to_owned(),
                );
            }
            let (file, before) = script_of(&project.root, &module.dir)
                .ok_or("this module has no build script of its own")?;
            let after = format!(
                "{}\n\njava {{\n    toolchain {{\n        languageVersion.set(JavaLanguageVersion.of({release}))\n    }}\n}}\n",
                before.trim_end()
            );
            Ok(Rewrite {
                file,
                before,
                after,
            })
        }
    }
}

/// What in the same pom says the same number for the same purpose: the target beside the
/// source, and Kotlin's.
fn beside(text: &str, l: &Level) -> Vec<(usize, usize)> {
    let t = tree(text);
    let Some(root) = t.root() else {
        return Vec::new();
    };
    [
        property(&t, root, "maven.compiler.source"),
        property(&t, root, "maven.compiler.target"),
        property(&t, root, "kotlin.compiler.jvmTarget"),
        of_plugin(&t, root, "target"),
    ]
    .into_iter()
    .flatten()
    .filter(|(v, a, b)| (*a, *b) != l.span && number(v) == l.release)
    .map(|(_, a, b)| (a, b))
    .collect()
}

fn with_property(text: &str, name: &str, release: u32) -> Option<String> {
    let t = tree(text);
    let root = t.root()?;
    let line = format!("<{name}>{release}</{name}>");
    let mut out = text.to_owned();
    if let Some(p) = t.child(root, "properties") {
        let (_, a, _) = t.value(p);
        // The place right after `<properties>`.
        let open = text.get(..a)?.rfind('>')? + 1;
        out.insert_str(open, &format!("\n    {line}"));
    } else {
        let end = text.rfind("</project>")?;
        out.insert_str(
            end,
            &format!("  <properties>\n    {line}\n  </properties>\n"),
        );
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn of(p: &Project, m: &BuildModule) -> Option<Level> {
        super::of(p, m, &Local::new(None, None))
    }
    fn set(p: &Project, m: &BuildModule, release: u32) -> Result<Rewrite, String> {
        super::set(p, m, release, &Local::new(None, None))
    }

    fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Project) {
        let t = tempfile::tempdir().unwrap();
        for (f, text) in files {
            let p = t.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let p = crate::read(t.path()).unwrap().unwrap();
        (t, p)
    }
    fn named<'p>(p: &'p Project, dir: &str) -> &'p BuildModule {
        p.modules.iter().find(|m| m.dir == dir).unwrap()
    }

    #[test]
    fn a_pom_says_it_by_a_property_of_its_parent() {
        let parent = "<project><parent><groupId>b</groupId><artifactId>boot</artifactId><version>4</version><relativePath/></parent>\n<groupId>s</groupId><artifactId>shop</artifactId><version>1</version><packaging>pom</packaging>\n<modules><module>core</module><module>app</module></modules>\n<properties>\n<java.version>17</java.version>\n<kotlin.compiler.jvmTarget>17</kotlin.compiler.jvmTarget></properties></project>";
        let child = |n: &str, more: &str| {
            format!(
                "<project><parent><groupId>s</groupId><artifactId>shop</artifactId><version>1</version></parent><artifactId>{n}</artifactId>{more}</project>"
            )
        };
        let own = "<properties><maven.compiler.source>1.8</maven.compiler.source><maven.compiler.target>1.8</maven.compiler.target></properties>";
        let (_t, p) = project(&[
            ("pom.xml", parent),
            ("core/pom.xml", &child("core", "")),
            ("app/pom.xml", &child("app", own)),
        ]);
        let l = of(&p, named(&p, "core")).unwrap();
        assert_eq!(
            (
                l.release,
                l.file.as_str(),
                l.line,
                l.by.as_str(),
                l.inherited
            ),
            (Some(17), "pom.xml", 5, "java.version", true)
        );
        let r = set(&p, named(&p, "core"), 21).unwrap();
        assert_eq!(r.file, "pom.xml");
        assert!(r.after.contains("<java.version>21<") && r.after.contains("jvmTarget>21<"));
        assert_eq!(of(&p, named(&p, "app")).unwrap().release, Some(8));
        let r = set(&p, named(&p, "app"), 11).unwrap();
        assert!(
            r.after.contains("source>11<") && r.after.contains("target>11<"),
            "{}",
            r.after
        );
    }

    #[test]
    fn a_pom_without_one_gets_it() {
        let plain = "<project><groupId>s</groupId><artifactId>a</artifactId><version>1</version>\n<properties>\n    <x>1</x>\n</properties></project>";
        let (_t, p) = project(&[("pom.xml", plain)]);
        assert_eq!(of(&p, &p.modules[0]), None);
        let r = set(&p, &p.modules[0], 21).unwrap();
        assert!(
            r.after
                .contains("<properties>\n    <maven.compiler.release>21</maven.compiler.release>"),
            "{}",
            r.after
        );
        let (_t, p) = project(&[(
            "pom.xml",
            "<project><artifactId>a</artifactId>\n</project>\n",
        )]);
        let r = set(&p, &p.modules[0], 21).unwrap();
        assert!(
            r.after
                .contains("<properties>\n    <maven.compiler.release>21"),
            "{}",
            r.after
        );
    }

    #[test]
    fn a_script_says_it_in_many_ways() {
        let (_t, p) = project(&[
            ("settings.gradle.kts", "include(\":a\", \":b\", \":c\")\n"),
            (
                "build.gradle.kts",
                "subprojects {\n  // jvmToolchain(8)\n  java { toolchain { languageVersion = JavaLanguageVersion.of(17) } }\n}\n",
            ),
            ("a/build.gradle.kts", "kotlin { jvmToolchain(21) }\n"),
            (
                "b/build.gradle",
                "sourceCompatibility = JavaVersion.VERSION_1_8\ntargetCompatibility = JavaVersion.VERSION_1_8\n",
            ),
            ("c/build.gradle", "plugins { id 'java' }\n"),
        ]);
        let a = of(&p, named(&p, "a")).unwrap();
        assert_eq!(
            (a.release, a.toolchain, a.inherited),
            (Some(21), true, false)
        );
        let c = of(&p, named(&p, "c")).unwrap();
        assert_eq!((c.release, c.line, c.inherited), (Some(17), 3, true));
        let r = set(&p, named(&p, "b"), 17).unwrap();
        assert_eq!(
            r.after,
            "sourceCompatibility = JavaVersion.VERSION_17\ntargetCompatibility = JavaVersion.VERSION_17\n"
        );
        assert_eq!(set(&p, named(&p, "b"), 8).unwrap().after, r.before);
    }

    #[test]
    fn an_expression_is_left_alone_and_nothing_is_added_to() {
        let (_t, p) = project(&[
            ("settings.gradle", ""),
            (
                "build.gradle",
                "java { toolchain { languageVersion = JavaLanguageVersion.of(libs.versions.java.get()) } }\n",
            ),
        ]);
        assert_eq!(of(&p, &p.modules[0]).unwrap().release, None);
        assert!(set(&p, &p.modules[0], 21).unwrap_err().contains("line 1"));
        let (_t, p) = project(&[("build.gradle", "plugins { id 'java' }\n")]);
        let r = set(&p, &p.modules[0], 21).unwrap();
        assert!(r.after.ends_with("JavaLanguageVersion.of(21))\n    }\n}\n"));
    }

    #[test]
    fn a_parent_from_a_library_says_it_until_the_project_does() {
        let (_t, p) = project(&[(
            "pom.xml",
            "<project><parent><groupId>b</groupId><artifactId>boot</artifactId><version>4</version></parent><artifactId>a</artifactId>\n</project>",
        )]);
        let repo = tempfile::tempdir().unwrap();
        let dir = repo.path().join("b/boot/4");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("boot-4.pom"),
            "<project><properties><java.version>17</java.version></properties></project>",
        )
        .unwrap();
        let local = Local::new(Some(repo.path().to_owned()), None);
        let l = super::of(&p, &p.modules[0], &local).unwrap();
        assert_eq!(
            (l.release, l.file.as_str(), l.outside),
            (Some(17), "boot 4", true)
        );
        let r = super::set(&p, &p.modules[0], 21, &local).unwrap();
        assert!(
            r.after.contains("<java.version>21</java.version>"),
            "{}",
            r.after
        );
    }
}
