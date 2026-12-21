//! Resolved classpaths: the build tool run once as a supervised job, its
//! answer cached until the build files or the JDK change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use plugin_sdk::JobSpec;
use serde::{Deserialize, Serialize};

use crate::BuildError;
use crate::model::{Project, Tool};

/// Maven plugin used to list resolved files (pinned for stable output).
pub const MAVEN_DEPENDENCY_PLUGIN: &str = "org.apache.maven.plugins:maven-dependency-plugin:3.8.1";
/// File Maven writes in each module's `target`.
pub const MAVEN_OUTPUT: &str = "target/classpath-deps.txt";
/// Gradle task the init script adds.
pub const GRADLE_TASK: &str = "exportClasspath";

const GRADLE_INIT: &str = r#"// Written for one classpath run: writes each project's source sets and
// resolved classpaths as JSON. Resolving files does not build anything.
allprojects { p ->
    p.tasks.register("exportClasspath") {
        def outDir = new File(System.getProperty("classpath.out"))
        def name = p.path == ":" ? "_root" : p.path.substring(1).replace(':', '.')
        doLast {
            def out = [:]
            def ss = p.extensions.findByName("sourceSets")
            if (ss != null) {
                ss.each { s ->
                    out[s.name] = [
                        compile: s.compileClasspath.files.collect { it.absolutePath },
                        runtime: s.runtimeClasspath.files.collect { it.absolutePath },
                    ]
                }
            }
            outDir.mkdirs()
            new File(outDir, name + ".json").text = groovy.json.JsonOutput.toJson([path: p.path, sourceSets: out])
        }
    }
}
"#;

/// One source set's classpaths.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetClasspath {
    /// What compiling it sees.
    pub compile: Vec<PathBuf>,
    /// What running it sees (its own output first).
    pub runtime: Vec<PathBuf>,
}

/// A worktree's resolved classpaths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Classpath {
    /// Build tool.
    pub tool: Tool,
    /// Build fingerprint it was resolved for.
    pub fingerprint: String,
    /// JDK it was resolved with.
    pub java_home: Option<PathBuf>,
    /// Unix time in milliseconds.
    pub resolved_at_ms: u64,
    /// How long the build tool ran.
    pub elapsed_ms: u64,
    /// Module name → source set (`main`, `test`, ...) → classpaths.
    pub modules: BTreeMap<String, BTreeMap<String, SetClasspath>>,
}

/// What to read after the job.
#[derive(Debug, Clone)]
pub enum Collect {
    /// Each module's `target/classpath-deps.txt`.
    Maven(Vec<(String, PathBuf)>),
    /// One JSON file per project in this directory.
    Gradle(PathBuf),
}

/// Finds a program on `PATH`.
#[must_use]
pub fn on_path(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|d| names.iter().map(|n| d.join(n)).find(|p| p.is_file()))
}

fn launcher(
    root: &Path,
    wrapper: &str,
    wrapper_win: &str,
    tool: &[&str],
) -> Result<(PathBuf, Vec<String>), BuildError> {
    if cfg!(windows) {
        if root.join(wrapper_win).is_file() {
            return Ok((root.join(wrapper_win), Vec::new()));
        }
    } else if root.join(wrapper).is_file() {
        // Through sh: the executable bit is often lost in checkouts. By its
        // full path: the wrapper finds `.mvn/wrapper` from how it was called,
        // and a bare name gives it none.
        let path = root.join(wrapper);
        return Ok((
            PathBuf::from("sh"),
            vec![path.to_string_lossy().into_owned()],
        ));
    }
    on_path(tool).map(|p| (p, Vec::new())).ok_or_else(|| {
        BuildError::Tool(format!(
            "{} is not installed and the repository has no wrapper",
            tool.first().copied().unwrap_or_default()
        ))
    })
}

/// How to start the build tool of `project`: the repository's wrapper when
/// it has one, else the tool on `PATH`. Returns the program and the leading
/// arguments.
///
/// # Errors
/// No wrapper and no build tool on `PATH`.
pub fn tool_launcher(project: &Project) -> Result<(PathBuf, Vec<String>), BuildError> {
    match project.tool {
        Tool::Maven => launcher(
            &project.root,
            "mvnw",
            "mvnw.cmd",
            if cfg!(windows) {
                &["mvn.cmd", "mvn.bat"]
            } else {
                &["mvn"]
            },
        ),
        Tool::Gradle => launcher(
            &project.root,
            "gradlew",
            "gradlew.bat",
            if cfg!(windows) {
                &["gradle.bat", "gradle.cmd"]
            } else {
                &["gradle"]
            },
        ),
    }
}

/// The job that resolves `project`, and where its answer lands.
///
/// # Errors
/// No build tool to run, or the work directory cannot be written.
pub fn plan(
    project: &Project,
    java_home: Option<&Path>,
    work: &Path,
    name: &str,
    timeout_ms: u64,
) -> Result<(JobSpec, Collect), BuildError> {
    let root = &project.root;
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |e| BuildError::Io { path: p, source: e }
    };
    let (program, args, collect) = match project.tool {
        Tool::Maven => {
            let (program, mut args) = tool_launcher(project)?;
            // The compile phase with compilers skipped lets Maven resolve
            // sibling modules to their output folders without building them.
            args.extend(
                [
                    "-B",
                    "-q",
                    "-Dmaven.main.skip=true",
                    "-Dmaven.test.skip=true",
                    "-Dmaven.javadoc.skip=true",
                    "compile",
                    &format!("{MAVEN_DEPENDENCY_PLUGIN}:list"),
                    &format!("-DoutputFile={MAVEN_OUTPUT}"),
                    "-DoutputAbsoluteArtifactFilename=true",
                    "-DappendOutput=false",
                ]
                .map(str::to_owned),
            );
            let dirs = project
                .modules
                .iter()
                .map(|m| (m.name.clone(), root.join(&m.dir)))
                .collect::<Vec<_>>();
            for (_, d) in &dirs {
                let _ = std::fs::remove_file(d.join(MAVEN_OUTPUT));
            }
            (program, args, Collect::Maven(dirs))
        }
        Tool::Gradle => {
            let (program, mut args) = tool_launcher(project)?;
            std::fs::create_dir_all(work).map_err(io(work))?;
            let init = work.join("export-classpath.gradle");
            std::fs::write(&init, GRADLE_INIT).map_err(io(&init))?;
            let out = work.join("gradle-out");
            if out.exists() {
                std::fs::remove_dir_all(&out).map_err(io(&out))?;
            }
            args.extend([
                "--no-daemon".to_owned(),
                "-q".to_owned(),
                "--console=plain".to_owned(),
                "--no-configuration-cache".to_owned(),
                "--init-script".to_owned(),
                init.to_string_lossy().into_owned(),
                format!("-Dclasspath.out={}", out.display()),
                GRADLE_TASK.to_owned(),
            ]);
            (program, args, Collect::Gradle(out))
        }
    };
    let mut env = BTreeMap::new();
    if let Some(h) = java_home {
        env.insert("JAVA_HOME".to_owned(), h.to_string_lossy().into_owned());
    }
    Ok((
        JobSpec {
            name: name.to_owned(),
            program,
            args,
            cwd: Some(root.clone()),
            env,
            timeout_ms,
            memory_bytes: None,
            tail_lines: 80,
        },
        collect,
    ))
}

const SCOPES: &[&str] = &["compile", "provided", "runtime", "test", "system", "import"];

/// Parses `dependency:list` output with absolute file names.
#[must_use]
pub fn parse_maven_list(text: &str) -> Vec<(String, PathBuf)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let l = l.split(" -- ").next().unwrap_or(l);
            let tokens: Vec<&str> = l.split(':').collect();
            let i = tokens
                .iter()
                .enumerate()
                .skip(3)
                .find(|(_, t)| SCOPES.contains(t))
                .map(|(i, _)| i)?;
            let path = tokens.get(i + 1..)?.join(":");
            let scope = (*tokens.get(i)?).to_owned();
            // Optional dependencies (Lombok in most services) are marked after
            // the path: `.../lombok-1.18.38.jar (optional)`.
            let path = path.trim();
            let path = path.strip_suffix("(optional)").unwrap_or(path).trim_end();
            (!path.is_empty()).then(|| (scope, PathBuf::from(path)))
        })
        .collect()
}

fn maven_sets(dir: &Path, deps: &[(String, PathBuf)]) -> BTreeMap<String, SetClasspath> {
    let of = |scopes: &[&str]| {
        deps.iter()
            .filter(|(s, _)| scopes.contains(&s.as_str()))
            .map(|(_, p)| p.clone())
            .collect::<Vec<_>>()
    };
    let (classes, test_classes) = (dir.join("target/classes"), dir.join("target/test-classes"));
    let main_compile = of(&["compile", "provided", "system"]);
    let mut main_runtime = vec![classes.clone()];
    main_runtime.extend(of(&["compile", "runtime", "system"]));
    let mut test_compile = vec![classes.clone()];
    test_compile.extend(of(&["compile", "provided", "system", "test"]));
    let mut test_runtime = vec![test_classes, classes];
    test_runtime.extend(of(&["compile", "provided", "system", "test", "runtime"]));
    BTreeMap::from([
        (
            "main".to_owned(),
            SetClasspath {
                compile: main_compile,
                runtime: main_runtime,
            },
        ),
        (
            "test".to_owned(),
            SetClasspath {
                compile: test_compile,
                runtime: test_runtime,
            },
        ),
    ])
}

#[derive(Debug, Deserialize)]
struct GradleOut {
    path: String,
    #[serde(rename = "sourceSets")]
    source_sets: BTreeMap<String, SetClasspath>,
}

/// Reads what the job wrote.
///
/// # Errors
/// An expected output file is missing or unreadable.
pub fn collect(
    collect: &Collect,
) -> Result<BTreeMap<String, BTreeMap<String, SetClasspath>>, BuildError> {
    let read = |p: &Path| {
        std::fs::read_to_string(p).map_err(|e| BuildError::Io {
            path: p.to_path_buf(),
            source: e,
        })
    };
    let mut out = BTreeMap::new();
    match collect {
        Collect::Maven(dirs) => {
            for (name, dir) in dirs {
                let file = dir.join(MAVEN_OUTPUT);
                // `pom` modules have no output.
                let Ok(text) = read(&file) else { continue };
                let _ = std::fs::remove_file(&file);
                out.insert(name.clone(), maven_sets(dir, &parse_maven_list(&text)));
            }
        }
        Collect::Gradle(dir) => {
            let entries = std::fs::read_dir(dir).map_err(|e| BuildError::Io {
                path: dir.clone(),
                source: e,
            })?;
            for e in entries.filter_map(Result::ok) {
                let text = read(&e.path())?;
                let g: GradleOut =
                    serde_json::from_str(&text).map_err(|err| BuildError::Parse {
                        path: e.path(),
                        message: err.to_string(),
                    })?;
                out.insert(g.path, g.source_sets);
            }
        }
    }
    if out.is_empty() {
        return Err(BuildError::Tool(
            "the build tool finished but wrote no classpath".to_owned(),
        ));
    }
    Ok(out)
}

/// Reads a cached classpath.
#[must_use]
pub fn load(file: &Path) -> Option<Classpath> {
    let cp: Classpath = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    // Caches from before optional dependencies were read right name files that
    // do not exist; resolve again.
    let broken = cp
        .modules
        .values()
        .flat_map(|sets| sets.values())
        .flat_map(|s| s.compile.iter())
        .any(|p| p.to_string_lossy().ends_with("(optional)"));
    (!broken).then_some(cp)
}

/// Writes a cached classpath atomically.
///
/// # Errors
/// The cache directory cannot be written.
pub fn save(file: &Path, cp: &Classpath) -> Result<(), BuildError> {
    let io = |e| BuildError::Io {
        path: file.to_path_buf(),
        source: e,
    };
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(io)?;
    }
    let tmp = file.with_extension("tmp");
    let bytes = serde_json::to_vec(cp).map_err(|e| BuildError::Tool(e.to_string()))?;
    std::fs::write(&tmp, bytes).map_err(io)?;
    std::fs::rename(&tmp, file).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven_list_lines() {
        let text = "\nThe following files have been resolved:\n   com.acme:lib:jar:1.0:compile:/w/lib/target/classes\n   org.slf4j:slf4j-api:jar:2.0.9:compile:/m2/slf4j-api-2.0.9.jar -- module org.slf4j\n   io.netty:netty:jar:linux-x86_64:4.1:runtime:C:\\m2\\netty.jar\n   junit:junit:jar:4.13.2:test:/m2/junit.jar -- module junit [auto]\n   org.projectlombok:lombok:jar:1.18.38:compile:/m2/lombok-1.18.38.jar (optional) -- module lombok\n";
        let got = parse_maven_list(text);
        assert_eq!(got.len(), 5);
        assert_eq!(got[4].1, PathBuf::from("/m2/lombok-1.18.38.jar"));
        assert_eq!(
            got[1],
            (
                "compile".to_owned(),
                PathBuf::from("/m2/slf4j-api-2.0.9.jar")
            )
        );
        assert_eq!(
            got[2],
            ("runtime".to_owned(), PathBuf::from("C:\\m2\\netty.jar"))
        );
        let sets = maven_sets(Path::new("/w/app"), &got);
        assert_eq!(sets["main"].compile.len(), 3);
        assert_eq!(sets["test"].runtime.len(), 7);
        assert_eq!(
            sets["main"].runtime[0],
            PathBuf::from("/w/app/target/classes")
        );
    }
}
