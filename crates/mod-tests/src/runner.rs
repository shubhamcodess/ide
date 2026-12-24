//! The build-tool command that runs a selection of tests, and where its
//! reports land.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mod_build::{Project, Tool};
use plugin_sdk::JobSpec;
use serde::{Deserialize, Serialize};

use crate::TestError;

/// What to run: a module, a class or one method. Empty fields widen it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selector {
    /// Build module (Maven artifactId or Gradle project path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// Class binary name (`a.b.FooTest`, `a.b.FooTest$Inner`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Method name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

/// A planned run.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The job to start.
    pub spec: JobSpec,
    /// Where reports land.
    pub report_dirs: Vec<PathBuf>,
    /// `report_dirs` may hold reports of earlier runs (Maven writes into
    /// the build's own folder), so only files the run changes count.
    pub shared_dirs: bool,
    /// Why the run is wider than asked, if it is.
    pub notes: Vec<String>,
}

/// Gradle init script: never skip tests as up to date, never fail a task
/// whose filter matched nothing (other modules of the same run) and write
/// XML reports to a folder of this run.
const GRADLE_INIT: &str = r#"
allprojects {
    tasks.withType(Test).configureEach { t ->
        if (System.getProperty('tests.coverage') == 'true') {
            // The project's own coverage would look at the same classes.
            t.doFirst { t.extensions.findByName('jacoco')?.enabled = false }
        }
        // Not by `..`: the folder of the reports need not be there yet.
        def jvm = new File(new File(System.getProperty('tests.out')).parentFile, 'jvmargs.txt')
        if (jvm.exists()) { t.jvmArgs(jvm.readLines('UTF-8').findAll { it }); t.maxParallelForks = 1 }
        t.outputs.upToDateWhen { false }
        t.filter.failOnNoMatchingTests = false
        t.reports.junitXml.required = true
        def dir = (t.project.path == ':' ? 'root' : t.project.path.substring(1).replace(':', '.')) + '-' + t.name
        t.reports.junitXml.outputLocation.set(new File(System.getProperty('tests.out'), dir))
    }
}
"#;

fn valid_class(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|part| {
            let mut c = part.chars();
            c.next()
                .is_some_and(|f| f.is_alphabetic() || f == '_' || f == '$')
                && c.all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
        })
}

/// Method names reach a shell script on Windows, so only characters no
/// shell or filter syntax gives a meaning to are allowed.
fn valid_method(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with([' ', '-'])
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | ' ' | '-'))
}

/// Checks a selection against the project.
///
/// # Errors
/// An unknown module, or a class or method name that cannot be passed on.
pub fn check(project: &Project, sel: &[Selector]) -> Result<(), TestError> {
    for s in sel {
        if let Some(m) = &s.module
            && !project.modules.iter().any(|b| &b.name == m)
        {
            return Err(TestError::Select(format!("the build has no module `{m}`")));
        }
        if let Some(c) = &s.class
            && !valid_class(c)
        {
            return Err(TestError::Select(format!("`{c}` is not a class name")));
        }
        match (&s.class, &s.method) {
            (None, Some(_)) => {
                return Err(TestError::Select("a method needs its class".to_owned()));
            }
            (_, Some(m)) if !valid_method(m) => {
                return Err(TestError::Select(format!(
                    "the method name `{m}` cannot be passed to the build tool; run its class instead"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

/// What the JVM of the tests gets besides the build's own settings.
#[derive(Debug, Clone, Default)]
pub struct Fork {
    pub vm_args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Waits for a debugger on this local port.
    pub debug_port: Option<u16>,
    /// Our coverage agent is among `vm_args`: the build's own stays out.
    pub coverage: bool,
}

impl Fork {
    fn options(&self) -> Vec<String> {
        let mut all = self.vm_args.clone();
        if let Some(p) = self.debug_port {
            all.push(format!(
                "-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:{p}"
            ));
        }
        all
    }
}

/// The job that runs `sel` in `project` (everything when `sel` is empty).
/// `work` is a fresh folder of this run.
///
/// # Errors
/// Invalid selection, no build tool, or `work` cannot be written.
pub fn plan(
    project: &Project,
    sel: &[Selector],
    java_home: Option<&Path>,
    work: &Path,
    job: &str,
    timeout_ms: u64,
    fork: &Fork,
) -> Result<Plan, TestError> {
    check(project, sel)?;
    let (program, mut args) = mod_build::classpath::tool_launcher(project)
        .map_err(|e| TestError::Build(e.to_string()))?;
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |e| TestError::Io { path: p, source: e }
    };
    std::fs::create_dir_all(work).map_err(io(work))?;
    let mut notes = Vec::new();
    let whole_modules = sel.iter().any(|s| s.class.is_none());
    if whole_modules && sel.iter().any(|s| s.class.is_some()) {
        notes.push(
            "some selections name only a module, so every test in the selected modules runs"
                .to_owned(),
        );
    }
    let modules: BTreeSet<&str> = if sel.iter().any(|s| s.module.is_none()) {
        BTreeSet::new()
    } else {
        sel.iter().filter_map(|s| s.module.as_deref()).collect()
    };
    // Methods per class, `None` for the whole class.
    let mut classes: BTreeMap<&str, Option<BTreeSet<&str>>> = BTreeMap::new();
    if !whole_modules {
        for s in sel {
            let Some(c) = s.class.as_deref() else {
                continue;
            };
            match (
                classes.entry(c).or_insert_with(|| Some(BTreeSet::new())),
                &s.method,
            ) {
                (Some(set), Some(m)) => {
                    set.insert(m.as_str());
                }
                (slot, None) => *slot = None,
                (None, Some(_)) => {}
            }
        }
    }
    let dir_of = |name: &str| {
        project
            .modules
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.dir.clone())
            .unwrap_or_default()
    };
    let (report_dirs, shared_dirs) = match project.tool {
        Tool::Maven => {
            args.extend(["-B".to_owned(), "test".to_owned()]);
            if !modules.is_empty() {
                let list: Vec<String> = modules
                    .iter()
                    .map(|m| {
                        let d = dir_of(m);
                        if d.is_empty() { ".".to_owned() } else { d }
                    })
                    .collect();
                args.extend(["-pl".to_owned(), list.join(","), "-am".to_owned()]);
            }
            if !classes.is_empty() {
                let filter: Vec<String> = classes
                    .iter()
                    .map(|(c, ms)| match ms {
                        Some(ms) if !ms.is_empty() => {
                            format!("{c}#{}", ms.iter().copied().collect::<Vec<_>>().join("+"))
                        }
                        _ => (*c).to_owned(),
                    })
                    .collect();
                args.push(format!("-Dtest={}", filter.join(",")));
                args.push("-Dsurefire.failIfNoSpecifiedTests=false".to_owned());
                args.push("-DfailIfNoTests=false".to_owned());
            }
            if fork.coverage {
                args.push("-Djacoco.skip=true".to_owned());
            }
            let options = fork.options();
            if !options.is_empty() {
                // Surefire adds this to its fork whatever the build says in
                // `argLine`; it also means one fork and no time limit.
                let quoted: Vec<String> = options
                    .iter()
                    .map(|o| {
                        if o.contains(char::is_whitespace) {
                            format!("\"{o}\"")
                        } else {
                            o.clone()
                        }
                    })
                    .collect();
                args.push(format!("-Dmaven.surefire.debug={}", quoted.join(" ")));
            }
            let dirs = project
                .modules
                .iter()
                .filter(|b| modules.is_empty() || modules.contains(b.name.as_str()))
                .map(|b| {
                    project
                        .root
                        .join(&b.dir)
                        .join("target")
                        .join("surefire-reports")
                })
                .collect();
            (dirs, true)
        }
        Tool::Gradle => {
            let init = work.join("tests.gradle");
            std::fs::write(&init, GRADLE_INIT).map_err(io(&init))?;
            let jvm = work.join("jvmargs.txt");
            std::fs::write(&jvm, fork.options().join("\n")).map_err(io(&jvm))?;
            let out = work.join("reports");
            if out.exists() {
                std::fs::remove_dir_all(&out).map_err(io(&out))?;
            }
            args.extend([
                "--no-daemon".to_owned(),
                "--console=plain".to_owned(),
                "--no-configuration-cache".to_owned(),
                "--continue".to_owned(),
                "--init-script".to_owned(),
                init.to_string_lossy().into_owned(),
                format!("-Dtests.out={}", out.display()),
            ]);
            if fork.coverage {
                args.push("-Dtests.coverage=true".to_owned());
            }
            if modules.is_empty() {
                args.push("test".to_owned());
            } else {
                for m in &modules {
                    args.push(if *m == ":" {
                        ":test".to_owned()
                    } else {
                        format!("{m}:test")
                    });
                }
            }
            for (c, ms) in &classes {
                match ms {
                    Some(ms) if !ms.is_empty() => {
                        for m in ms {
                            args.extend(["--tests".to_owned(), format!("{c}.{m}")]);
                        }
                    }
                    _ => args.extend(["--tests".to_owned(), (*c).to_owned()]),
                }
            }
            (vec![out], false)
        }
    };
    let mut env = fork.env.clone();
    if let Some(h) = java_home {
        env.insert("JAVA_HOME".to_owned(), h.to_string_lossy().into_owned());
    }
    Ok(Plan {
        spec: JobSpec {
            name: job.to_owned(),
            program,
            args,
            cwd: Some(project.root.clone()),
            env,
            timeout_ms,
            memory_bytes: None,
            tail_lines: 4000,
        },
        report_dirs,
        shared_dirs,
        notes,
    })
}
