//! A repository as one picture: its modules with their folders, language level, output
//! and libraries, and what is wrong with it. Read from files; no build tool runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use regex::Regex;
use serde_json::{Value, json};

use crate::classpath::Classpath;
use crate::{BuildModule, Project, RootKind, Tool, level};

/// The folders a module usually has, for those that are not there.
const USUAL: &[(&str, RootKind)] = &[
    ("src/main/java", RootKind::Main),
    ("src/main/kotlin", RootKind::Main),
    ("src/main/resources", RootKind::Resources),
    ("src/test/java", RootKind::Test),
    ("src/test/kotlin", RootKind::Test),
    ("src/test/resources", RootKind::TestResources),
];

fn join(dir: &str, file: &str) -> String {
    if dir.is_empty() {
        file.to_owned()
    } else {
        format!("{dir}/{file}")
    }
}

/// Whether the build of a module compiles Kotlin.
pub(crate) fn kotlin(project: &Project, m: &BuildModule) -> bool {
    let own = std::fs::read_to_string(project.root.join(crate::asked::build_file(project, &m.dir)))
        .unwrap_or_default();
    let says = match project.tool {
        Tool::Maven => own.contains("kotlin-maven-plugin"),
        Tool::Gradle => Regex::new(r#"kotlin\(["']jvm|kotlin\.jvm|plugins\.kotlin|\bkotlin\s*\{"#)
            .is_ok_and(|r| r.is_match(&own)),
    };
    says || m.sources.iter().any(|s| s.path.ends_with("/kotlin"))
}

/// Where compiled classes go.
fn output(project: &Project, m: &BuildModule) -> (String, String) {
    match project.tool {
        Tool::Gradle => (
            join(&m.dir, "build/classes/java/main"),
            join(&m.dir, "build/classes/java/test"),
        ),
        Tool::Maven => {
            let text = std::fs::read_to_string(project.root.join(join(&m.dir, "pom.xml")))
                .unwrap_or_default();
            let t = crate::xml::tree(&text);
            let of = |name: &str, usual: &str| {
                t.root()
                    .and_then(|r| t.child(r, "build"))
                    .and_then(|b| t.text_of(b, name))
                    .map_or_else(|| join(&m.dir, usual), |v| join(&m.dir, v))
            };
            (
                of("outputDirectory", "target/classes"),
                of("testOutputDirectory", "target/test-classes"),
            )
        }
    }
}

/// The jars of a class path, each with who uses it.
fn libraries(root: &Path, cp: &Classpath) -> Vec<Value> {
    // What a module of the project was packed into is no library.
    let packed = |p: &Path| {
        p.strip_prefix(root)
            .is_ok_and(|r| r.iter().any(|c| c == "build" || c == "target"))
    };
    let mut by: BTreeMap<&Path, (BTreeSet<&str>, bool)> = BTreeMap::new();
    for (module, sets) in &cp.modules {
        for (set, paths) in sets {
            for p in paths.compile.iter().chain(&paths.runtime) {
                if p.extension().is_some_and(|e| e == "jar") && !packed(p) {
                    let e = by.entry(p).or_insert_with(|| (BTreeSet::new(), true));
                    e.0.insert(module);
                    e.1 &= set.contains("test") || set.contains("Test");
                }
            }
        }
    }
    let mut out: Vec<(String, Value)> = by
        .into_iter()
        .map(|(jar, (modules, tests))| {
            let used = crate::holes::of_jar(jar);
            let file = jar
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = used
                .as_ref()
                .map_or_else(|| file.clone(), |u| u.name.clone());
            (
                name.clone(),
                json!({
                    "name": name,
                    "version": used.map(|u| u.version),
                    "jar": jar,
                    "there": jar.is_file(),
                    "sources": crate::local::sources_of(jar).is_some(),
                    "modules": modules,
                    "tests": tests,
                }),
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().map(|(_, v)| v).collect()
}

/// The whole picture; `cp` is the class path that was resolved last.
#[must_use]
pub fn of(project: &Project, cp: Option<&Classpath>, local: &crate::local::Local) -> Value {
    let modules: Vec<Value> = project
        .modules
        .iter()
        .map(|m| {
            let kotlin = kotlin(project, m);
            // A parent that only holds others has no code.
            let holds = m.packaging.as_deref() == Some("pom")
                || (project.tool == Tool::Gradle
                    && m.dir.is_empty()
                    && project.modules.len() > 1
                    && m.sources.is_empty());
            let missing: Vec<Value> = USUAL
                .iter()
                .filter(|(p, _)| !holds && (kotlin || !p.ends_with("kotlin")))
                .map(|(p, kind)| (join(&m.dir, p), kind))
                .filter(|(p, _)| {
                    !project.root.join(p).exists() && !m.sources.iter().any(|s| s.path == *p)
                })
                .map(|(path, kind)| json!({ "path": path, "kind": kind }))
                .collect();
            let sources: Vec<Value> = m
                .sources
                .iter()
                .map(|s| json!({ "path": s.path, "kind": s.kind, "there": project.root.join(&s.path).is_dir() }))
                .collect();
            let (main, test) = output(project, m);
            json!({
                "name": m.name,
                "dir": m.dir,
                "coords": m.coords,
                "packaging": m.packaging,
                "file": crate::asked::build_file(project, &m.dir),
                "holds": holds,
                "kotlin": kotlin,
                "level": level::of(project, m, local),
                "sources": sources,
                "missing": missing,
                "output": main,
                "test_output": test,
                "depends_on": m.depends_on,
                "dependencies": m.dependencies,
            })
        })
        .collect();
    json!({
        "root": project.root,
        "tool": project.tool,
        "wrapper": project.wrapper,
        "modules": modules,
        "libraries": cp.map(|c| libraries(&project.root, c)),
        "resolved_at_ms": cp.map(|c| c.resolved_at_ms),
        "notes": project.notes,
    })
}
