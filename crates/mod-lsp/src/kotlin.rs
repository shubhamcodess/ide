//! The project the Kotlin server sees: one `workspace.json` generated in our
//! cache (never in the repository) from the build model and the cached
//! classpath. The server reads it in place of running Maven or Gradle itself,
//! so opening a file runs none of the repository's code (ADR-0062).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mod_build::{BuildModule, Classpath, Project, RootKind};
use serde_json::{Value, json};

use crate::java::{Shadow, write_if_changed};

/// The file the server reads its project from.
pub const MODEL: &str = "workspace.json";

const SDK: &str = "Java SDK";

/// The JDK a project is written against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    /// Its home.
    pub home: PathBuf,
    /// The Java version the code is compiled for.
    pub major: u32,
}

/// Every module `of` sees: what it depends on, and what those depend on.
fn reaches<'a>(of: &'a BuildModule, all: &BTreeMap<&str, &'a BuildModule>) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![of];
    while let Some(m) = todo.pop() {
        for d in &m.depends_on {
            if d != &of.name
                && let Some(next) = all.get(d.as_str())
                && seen.insert(next.name.as_str())
            {
                todo.push(next);
            }
        }
    }
    seen
}

/// The jars (and class folders outside the worktree) of a module: those the
/// code compiles against, and those only its tests do. A module the classpath
/// does not name gets everything known.
fn libraries(module: &str, cp: &Classpath, root: &Path) -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>) {
    let (mut main, mut test) = (BTreeSet::new(), BTreeSet::new());
    let own = cp.modules.get(module);
    let sets = own
        .into_iter()
        .chain(cp.modules.values().filter(|_| own.is_none()));
    for (set, paths) in sets.flatten() {
        let into = if set.to_ascii_lowercase().contains("test") {
            &mut test
        } else {
            &mut main
        };
        // Classes built in the worktree: their sources are a module's.
        into.extend(
            paths
                .compile
                .iter()
                .filter(|p| p.exists() && !(p.is_dir() && p.starts_with(root)))
                .cloned(),
        );
    }
    let test = test.difference(&main).cloned().collect();
    (main, test)
}

fn library(jar: &Path) -> Value {
    let mut roots = vec![json!({ "path": jar })];
    let sources = jar
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".jar"))
        .map(|stem| jar.with_file_name(format!("{stem}-sources.jar")))
        .filter(|s| s.is_file());
    if let Some(s) = sources {
        roots.push(json!({ "path": s, "type": "SOURCES" }));
    }
    json!({ "name": jar, "type": "java-imported", "roots": roots })
}

/// Writes `dir/workspace.json` for the build at `project.root`.
///
/// # Errors
/// File-system failures.
pub fn write_model(
    dir: &Path,
    project: &Project,
    classpath: Option<&Classpath>,
    platform: Option<&Platform>,
) -> std::io::Result<Shadow> {
    let root = project
        .root
        .canonicalize()
        .unwrap_or_else(|_| project.root.clone());
    let by_name: BTreeMap<&str, &BuildModule> = project
        .modules
        .iter()
        .map(|m| (m.name.as_str(), m))
        .collect();
    let (mut modules, mut kotlin, mut java) = (Vec::new(), Vec::new(), Vec::new());
    let mut jars = BTreeSet::new();
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut named = BTreeSet::new();
    for m in &project.modules {
        // Two modules of one name: the first is the one others mean.
        let name = if named.insert(m.name.as_str()) {
            m.name.clone()
        } else {
            format!("{} ({})", m.name, m.dir)
        };
        let mut sources = Vec::new();
        for s in &m.sources {
            let (kind, code) = match s.kind {
                RootKind::Main | RootKind::Generated => ("java-source", true),
                RootKind::Test | RootKind::TestGenerated => ("java-test", true),
                RootKind::Resources => ("java-resource", false),
                RootKind::TestResources => ("java-test-resource", false),
            };
            let path = root.join(&s.path);
            if !path.is_dir() || folders.contains(&path) {
                continue;
            }
            let generated = matches!(s.kind, RootKind::Generated | RootKind::TestGenerated);
            sources.push(json!({ "path": path, "type": kind, "generated": generated }));
            if code {
                folders.push(path);
            }
        }
        let mut deps = Vec::new();
        if platform.is_some() {
            deps.push(json!({ "type": "sdk", "name": SDK, "kind": "JavaSDK" }));
        }
        deps.push(json!({ "type": "moduleSource" }));
        for d in reaches(m, &by_name) {
            deps.push(json!({ "type": "module", "name": d, "scope": "compile" }));
        }
        if let Some(cp) = classpath {
            let (main, test) = libraries(&m.name, cp, &root);
            for (set, scope) in [(&main, "compile"), (&test, "test")] {
                for jar in set {
                    deps.push(json!({ "type": "library", "name": jar, "scope": scope }));
                }
            }
            jars.extend(main);
            jars.extend(test);
        }
        if let Some(p) = platform {
            // What the bytecode is made for: an inline function of a library
            // built for a newer Java is an error only below that version.
            let target = crate::java::compliance(p.major);
            kotlin.push(json!({
                "name": "Kotlin",
                "sourceRoots": sources
                    .iter()
                    .filter(|s| matches!(s["type"].as_str(), Some("java-source" | "java-test")))
                    .map(|s| s["path"].clone())
                    .collect::<Vec<_>>(),
                "configFileItems": [],
                "module": name,
                "useProjectSettings": false,
                "implementedModuleNames": [],
                "dependsOnModuleNames": [],
                "additionalVisibleModuleNames": [],
                "productionOutputPath": null,
                "testOutputPath": null,
                "sourceSetNames": [],
                "isTestModule": false,
                "externalProjectId": "",
                "isHmppEnabled": true,
                "pureKotlinSourceFolders": [],
                "kind": "default",
                "compilerArguments": format!("J{}", json!({ "jvmTarget": target })),
                "additionalArguments": null,
                "scriptTemplates": null,
                "scriptTemplatesClasspath": null,
                "outputDirectoryForJsLibraryFiles": null,
                "targetPlatform": null,
                "externalSystemRunTasks": [],
                "version": 5,
                "flushNeeded": false,
            }));
            java.push(json!({
                "module": name,
                "inheritedCompilerOutput": false,
                "excludeOutput": false,
                "compilerOutputs": [],
                "compilerOutputsForTests": [],
                "languageLevelId": format!("JDK_{}", target.replace('.', "_")),
                "manifestAttributes": {},
            }));
        }
        modules.push(json!({
            "name": name,
            "dependencies": deps,
            "contentRoots": [{ "path": root.join(&m.dir), "sourceRoots": sources }],
        }));
    }
    let model = json!({
        "modules": modules,
        "libraries": jars.iter().map(|j| library(j)).collect::<Vec<_>>(),
        "sdks": platform.iter().map(|p| json!({
            "name": SDK,
            "type": "JavaSDK",
            "version": p.major.to_string(),
            "homePath": p.home,
            "additionalData": "",
        })).collect::<Vec<_>>(),
        "kotlinSettings": kotlin,
        "javaSettings": java,
    });
    std::fs::create_dir_all(dir)?;
    let changed = write_if_changed(&dir.join(MODEL), &format!("{model:#}\n"))?;
    Ok(Shadow {
        dir: dir.to_path_buf(),
        sources: folders.len(),
        folders,
        libraries: jars.len(),
        changed,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use mod_build::{SourceRoot, Tool};

    fn module(name: &str, on: &[&str]) -> BuildModule {
        BuildModule {
            name: name.to_owned(),
            dir: name.to_owned(),
            coords: None,
            packaging: None,
            sources: [
                ("src/main/kotlin", RootKind::Main),
                ("src/test/kotlin", RootKind::Test),
                ("src/main/java", RootKind::Main),
            ]
            .map(|(p, kind)| SourceRoot {
                path: format!("{name}/{p}"),
                kind,
            })
            .into(),
            depends_on: on.iter().map(|&s| s.to_owned()).collect(),
            dependencies: Vec::new(),
        }
    }

    #[test]
    fn modules_see_what_they_depend_on_and_tests_their_own_libraries() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().canonicalize().unwrap();
        for m in ["api", "core", "app"] {
            std::fs::create_dir_all(root.join(m).join("src/main/kotlin")).unwrap();
            std::fs::create_dir_all(root.join(m).join("target/classes")).unwrap();
        }
        std::fs::create_dir_all(root.join("app/src/test/kotlin")).unwrap();
        let jars = tempfile::tempdir().unwrap();
        let jar = |n: &str| {
            let p = jars.path().join(n);
            std::fs::write(&p, "").unwrap();
            p
        };
        let (std, junit) = (jar("std.jar"), jar("junit.jar"));
        jar("std-sources.jar");
        let set = |compile: Vec<PathBuf>| mod_build::classpath::SetClasspath {
            compile,
            runtime: Vec::new(),
        };
        let gone = jars.path().join("gone.jar");
        let cp = Classpath {
            tool: Tool::Maven,
            fingerprint: String::new(),
            java_home: None,
            resolved_at_ms: 0,
            elapsed_ms: 0,
            modules: [(
                "app".to_owned(),
                [
                    (
                        "main".to_owned(),
                        set(vec![std.clone(), root.join("core/target/classes"), gone]),
                    ),
                    ("test".to_owned(), set(vec![std.clone(), junit.clone()])),
                ]
                .into(),
            )]
            .into(),
        };
        let project = Project {
            root: root.clone(),
            tool: Tool::Maven,
            wrapper: false,
            // A circle in the build must not hang us.
            modules: vec![
                module("api", &["app"]),
                module("core", &["api"]),
                module("app", &["core"]),
            ],
            build_files: Vec::new(),
            fingerprint: String::new(),
            notes: Vec::new(),
        };
        let dir = t.path().join("cache");
        let p = Platform {
            home: PathBuf::from("/jdk"),
            major: 8,
        };
        let made = write_model(&dir, &project, Some(&cp), Some(&p)).unwrap();
        assert!(made.changed);
        assert_eq!((made.sources, made.libraries), (4, 2));
        assert!(
            !write_model(&dir, &project, Some(&cp), Some(&p))
                .unwrap()
                .changed
        );

        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MODEL)).unwrap()).unwrap();
        let app = &v["modules"][2];
        let deps: Vec<(&str, &str, &str)> = app["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                (
                    d["type"].as_str().unwrap(),
                    d["name"].as_str().unwrap_or(""),
                    d["scope"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            deps,
            [
                ("sdk", SDK, ""),
                ("moduleSource", "", ""),
                ("module", "api", "compile"),
                ("module", "core", "compile"),
                ("library", std.to_str().unwrap(), "compile"),
                ("library", junit.to_str().unwrap(), "test"),
            ]
        );
        let kinds: Vec<&str> = app["contentRoots"][0]["sourceRoots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["java-source", "java-test"],
            "missing folders are left out"
        );
        assert_eq!(v["libraries"].as_array().unwrap().len(), 2);
        assert!(v.to_string().contains("std-sources.jar"));
        assert_eq!(v["javaSettings"][0]["languageLevelId"], "JDK_1_8");
        assert_eq!(
            v["kotlinSettings"][0]["compilerArguments"],
            "J{\"jvmTarget\":\"1.8\"}"
        );
    }
}
