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

/// What a compiler plugin does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Members that Lombok makes in Java.
    Lombok,
    /// Classes with certain annotations are open (`spring` is a set of them).
    AllOpen,
    /// Classes with certain annotations have an empty constructor (`jpa`).
    NoArg,
    /// `serializer()` of `@Serializable` classes.
    Serialization,
}

/// A compiler plugin the build turns on, with its options.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Plugin {
    /// Which one.
    pub kind: Kind,
    /// `plugin:<id>:<key>=<value>`.
    pub options: Vec<String>,
}

impl Plugin {
    /// Its artifacts in a local repository: Gradle's, then Maven's.
    #[must_use]
    pub fn artifacts(&self) -> [&'static str; 2] {
        match self.kind {
            Kind::Lombok => [
                "kotlin-lombok-compiler-plugin-embeddable",
                "kotlin-maven-lombok",
            ],
            Kind::AllOpen => [
                "kotlin-allopen-compiler-plugin-embeddable",
                "kotlin-maven-allopen",
            ],
            Kind::NoArg => [
                "kotlin-noarg-compiler-plugin-embeddable",
                "kotlin-maven-noarg",
            ],
            Kind::Serialization => [
                "kotlin-serialization-compiler-plugin-embeddable",
                "kotlin-maven-serialization",
            ],
        }
    }

    /// The same plugin inside the Kotlin server's folder.
    fn bundled(&self, server: &Path) -> Option<PathBuf> {
        let name = match self.kind {
            Kind::Lombok => "lombok",
            Kind::AllOpen => "allopen",
            Kind::NoArg => "noarg",
            Kind::Serialization => "kotlinx.serialization",
        };
        let jar = server.join("plugins/kotlin/lib/modules").join(format!(
            "intellij.libraries.kotlinc.{name}.compiler.plugin.jar"
        ));
        jar.is_file().then_some(jar)
    }
}

/// `text` without XML comments and `//` line comments.
fn code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .fold(String::new(), |mut s, l| {
            s.push_str(l);
            s.push('\n');
            s
        })
}

/// The annotation names in a Gradle block such as `allOpen { annotation("a.B") }`.
fn in_block(text: &str, block: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices(block) {
        let Some(body) = text[at + block.len()..].trim_start().strip_prefix('{') else {
            continue;
        };
        let body = body.split('}').next().unwrap_or(body);
        out.extend(
            body.split(['"', '\''])
                .skip(1)
                .step_by(2)
                .filter(|n| n.contains('.'))
                .map(str::to_owned),
        );
    }
    out
}

/// The compiler plugins a build turns on, read from its files: Lombok,
/// all-open (and `spring`), no-arg (and `jpa`), serialization. Without them
/// the server would show errors the build does not have.
#[must_use]
pub fn plugins(project: &Project) -> BTreeSet<Plugin> {
    let text = project
        .build_files
        .iter()
        .filter_map(|f| std::fs::read_to_string(project.root.join(f)).ok())
        .fold(String::new(), |mut all, t| {
            all.push_str(&code(&t));
            all.push('\n');
            all
        });
    let maven = |n: &str| text.contains(&format!("<plugin>{n}</plugin>"));
    let gradle = |n: &str, old: &str| {
        text.contains(&format!("plugin.{n}"))
            || text.contains(&format!("\"{old}\""))
            || text.contains(&format!("'{old}'"))
    };
    let option = |prefix: &str| {
        text.split(prefix)
            .skip(1)
            .filter_map(|r| r.split(['<', '\n']).next())
            .map(|n| n.trim().to_owned())
            .collect::<Vec<_>>()
    };
    let mut out = BTreeSet::new();
    let mut add = |on: bool, kind: Kind, id: &str, preset: Option<&str>, names: Vec<String>| {
        if !on {
            return;
        }
        let names: BTreeSet<String> = names.into_iter().collect();
        out.insert(Plugin {
            kind,
            options: preset
                .map(|p| format!("plugin:{id}:preset={p}"))
                .into_iter()
                .chain(names.iter().map(|n| format!("plugin:{id}:annotation={n}")))
                .collect(),
        });
    };
    add(
        maven("lombok") || gradle("lombok", "kotlin-lombok"),
        Kind::Lombok,
        "",
        None,
        Vec::new(),
    );
    let spring = maven("spring") || gradle("spring", "kotlin-spring");
    add(
        spring || maven("all-open") || gradle("allopen", "kotlin-allopen"),
        Kind::AllOpen,
        "org.jetbrains.kotlin.allopen",
        spring.then_some("spring"),
        [option("all-open:annotation="), in_block(&text, "allOpen")].concat(),
    );
    let jpa = maven("jpa") || gradle("jpa", "kotlin-jpa");
    add(
        jpa || maven("no-arg") || gradle("noarg", "kotlin-noarg"),
        Kind::NoArg,
        "org.jetbrains.kotlin.noarg",
        jpa.then_some("jpa"),
        [option("no-arg:annotation="), in_block(&text, "noArg")].concat(),
    );
    add(
        maven("kotlinx-serialization") || gradle("serialization", "kotlinx-serialization"),
        Kind::Serialization,
        "",
        None,
        Vec::new(),
    );
    out
}

/// Every module `of` sees: what it depends on, and what those depend on.
pub(crate) fn reaches<'a>(
    of: &'a BuildModule,
    all: &BTreeMap<&str, &'a BuildModule>,
) -> BTreeSet<&'a str> {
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
pub(crate) fn libraries(
    module: &str,
    cp: &Classpath,
    root: &Path,
) -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>) {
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
    server: Option<&Path>,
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
    let (mut plugin_jars, mut plugin_options) = (Vec::new(), Vec::new());
    for p in server.iter().flat_map(|_| plugins(project)) {
        if let Some(jar) = server.and_then(|s| p.bundled(s)) {
            plugin_jars.push(jar);
            plugin_options.extend(p.options);
        }
    }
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
            let mut arguments = json!({ "jvmTarget": target });
            if !plugin_jars.is_empty() {
                arguments["pluginClasspaths"] = json!(plugin_jars);
                arguments["pluginOptions"] = json!(plugin_options);
            }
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
                "compilerArguments": format!("J{arguments}"),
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
        let made = write_model(&dir, &project, Some(&cp), Some(&p), None).unwrap();
        assert!(made.changed);
        assert_eq!((made.sources, made.libraries), (4, 2));
        assert!(
            !write_model(&dir, &project, Some(&cp), Some(&p), None)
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

    #[test]
    fn plugins_are_those_the_build_turns_on() {
        let t = tempfile::tempdir().unwrap();
        let of = |file: &str, text: &str| {
            std::fs::write(t.path().join(file), text).unwrap();
            plugins(&Project {
                root: t.path().to_path_buf(),
                tool: Tool::Maven,
                wrapper: false,
                modules: Vec::new(),
                build_files: vec![file.to_owned()],
                fingerprint: String::new(),
                notes: Vec::new(),
            })
            .into_iter()
            .map(|p| (p.kind, p.options.join(" ")))
            .collect::<Vec<_>>()
        };
        let m = of(
            "pom.xml",
            "<compilerPlugins><plugin>spring</plugin><!-- <plugin>jpa</plugin> --><plugin>lombok</plugin></compilerPlugins><option>all-open:annotation=a.Open</option>",
        );
        assert_eq!(
            m,
            [
                (Kind::Lombok, String::new()),
                (Kind::AllOpen, "plugin:org.jetbrains.kotlin.allopen:preset=spring plugin:org.jetbrains.kotlin.allopen:annotation=a.Open".to_owned()),
            ]
        );
        let g = of(
            "build.gradle.kts",
            "plugins {\n kotlin(\"plugin.jpa\")\n // kotlin(\"plugin.lombok\")\n id(\"org.jetbrains.kotlin.plugin.serialization\")\n}\nnoArg {\n annotation(\"a.Empty\")\n}\n",
        );
        assert_eq!(g[0].0, Kind::NoArg);
        assert!(
            g[0].1
                .ends_with("preset=jpa plugin:org.jetbrains.kotlin.noarg:annotation=a.Empty")
        );
        assert_eq!((g.len(), g[1].0), (2, Kind::Serialization));
    }
}
