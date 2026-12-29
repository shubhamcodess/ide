//! The `test.coverage*` commands, and coverage around a test run.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use plugin_sdk::{JobSpec, ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::coverage::{self, Count, Loaded, Meta, Ran, Store};
use crate::coverage_tool::{self, Kit};
use crate::module::{TestsModule, dir, fail, params, rel_of};
use crate::runner::Selector;

type Shared = Arc<Loaded>;

/// The coverage read last, and which tests ran its files.
#[derive(Debug, Default)]
pub(crate) struct Covered {
    now: Mutex<Option<Shared>>,
    ran: Mutex<HashMap<usize, Arc<Ran>>>,
    /// Applications that run with coverage, by the key of their run.
    apps: Mutex<HashMap<String, Prepared>>,
    /// The helper is built, and the report tool run, by one at a time.
    one: tokio::sync::Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Covered {
    fn set(&self, l: Option<Shared>) {
        lock(&self.ran).clear();
        *lock(&self.now) = l;
    }
}

fn kit(ctx: &ModuleContext) -> Result<(Kit, coverage_tool::Release), PluginError> {
    let r = coverage_tool::release(ctx.setting(coverage_tool::SETTING)).map_err(fail)?;
    let tc = ctx
        .data_dir("toolchains")
        .ok_or_else(|| fail("the host has no toolchains directory"))?;
    Ok((Kit::new(&tc, &r.version), r))
}

fn store_of(ctx: &ModuleContext, root: &Path) -> Result<Store, PluginError> {
    let cache = ctx
        .data_dir("cache")
        .ok_or_else(|| fail("the host has no cache directory"))?;
    Ok(Store(
        cache
            .join("tests")
            .join(mod_build::cache_key(root))
            .join("coverage"),
    ))
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, crate::TestError> + Send + 'static,
) -> Result<T, PluginError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(|e| fail(e.to_string()))
}

/// Coverage of a run that is about to start.
#[derive(Debug)]
pub(crate) struct Prepared {
    pub(crate) vm_args: Vec<String>,
    project: mod_build::Project,
    /// Where it is gathered, and where it goes once it is read.
    store: Store,
    dest: Store,
    meta: Meta,
    kit: Kit,
    jdk: PathBuf,
}

pub(crate) async fn prepare(
    ctx: &ModuleContext,
    covered: &Covered,
    project: &mod_build::Project,
    (tests, cover): (&[Selector], &[String]),
    work: &Path,
    jdk: PathBuf,
) -> Result<Prepared, PluginError> {
    let (kit, _) = kit(ctx)?;
    if !kit.ready() {
        return Err(fail(
            "coverage needs the JaCoCo tool, which is not here yet (`test.coverage.install`)",
        ));
    }
    let mut notes = Vec::new();
    let helped = {
        let _one = covered.one.lock().await;
        match kit.help(ctx, &jdk).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, "tests are not told apart in coverage");
                notes.push("Which test ran a line is not known: the helper could not be built with this JDK".to_owned());
                false
            }
        }
    };
    let store = Store(work.join("coverage"));
    let (p, t, s) = (project.clone(), tests.to_vec(), store.clone());
    let only = cover.to_vec();
    let sources = sources(blocking(move || coverage::keep_sources(&p, &t, &only, &s)).await?)?;
    let vm_args = kit.vm_args(&store.exec(), &coverage::includes(&sources), helped);
    Ok(Prepared {
        vm_args,
        project: project.clone(),
        dest: store_of(ctx, &project.root)?,
        store,
        meta: Meta {
            tests: tests.to_vec(),
            at_ms: crate::module::now_ms(),
            app: None,
            sources,
            notes,
        },
        kit,
        jdk,
    })
}

fn sources(l: Vec<coverage::Source>) -> Result<Vec<coverage::Source>, PluginError> {
    if l.is_empty() {
        return Err(fail("no sources were found to look at coverage for"));
    }
    Ok(l)
}

/// Prepares coverage of an application that is compiled and starts next.
async fn begin(m: &TestsModule, ctx: &ModuleContext, p: Value) -> Result<Value, PluginError> {
    let p: App = params(p)?;
    let root = dir(&p.path)?;
    let (kit, _) = kit(ctx)?;
    if !kit.ready() {
        return Err(fail(
            "coverage needs the JaCoCo tool, which is not here yet (`test.coverage.install`)",
        ));
    }
    let jdk = m
        .java_home(ctx, &root)
        .ok_or_else(|| fail("coverage needs a JDK, and none was found"))?;
    let at = root.clone();
    let project = tokio::task::spawn_blocking(move || mod_build::read(&at))
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(|e| fail(e.to_string()))?
        .ok_or_else(|| fail("there is no Maven or Gradle build here"))?;
    let of: Vec<Selector> = p
        .module
        .iter()
        .map(|m| Selector {
            module: Some(m.clone()),
            ..Selector::default()
        })
        .collect();
    let dest = store_of(ctx, &root)?;
    let store = Store(dest.0.with_file_name("coverage-app").join(&p.name));
    let (pr, t, s) = (project.clone(), of.clone(), store.clone());
    // What was compiled for this start: it may be compiled anew while it runs.
    let (sources, notes) = blocking(move || {
        let l = coverage::keep_sources(&pr, &t, &p.cover, &s)?;
        let notes = coverage::keep_classes(&pr, &t, &s)?;
        Ok((l, notes))
    })
    .await
    .and_then(|(l, notes)| Ok((self::sources(l)?, notes)))?;
    let vm_args = kit.vm_args(&store.exec(), &coverage::includes(&sources), false);
    let ready = Prepared {
        vm_args: vm_args.clone(),
        project,
        store,
        dest,
        meta: Meta {
            tests: Vec::new(),
            at_ms: crate::module::now_ms(),
            app: Some(p.name),
            sources,
            notes,
        },
        kit,
        jdk,
    };
    lock(&m.covered.apps).insert(p.run, ready);
    Ok(json!({ "vm_args": vm_args }))
}

/// Reads the coverage of an application that ended.
async fn end(m: &TestsModule, ctx: &ModuleContext, p: Value) -> Result<Value, PluginError> {
    #[derive(Deserialize)]
    struct Of {
        run: String,
    }
    let Of { run } = params(p)?;
    let Some(p) = lock(&m.covered.apps).remove(&run) else {
        return Ok(Value::Null);
    };
    let root = p.project.root.clone();
    let done = p.finish(ctx, &m.covered).await;
    let why = done.as_ref().err().map(ToString::to_string);
    ctx.emit(
        "test.covered",
        json!({ "run": run, "root": root, "reason": why }),
    )?;
    done.map(|()| json!({ "root": root }))
}

#[derive(Debug, Deserialize)]
struct App {
    path: PathBuf,
    /// The key of its run, and its name.
    run: String,
    name: String,
    #[serde(default)]
    module: Option<String>,
    /// Only these packages or classes.
    #[serde(default)]
    cover: Vec<String>,
}

impl Prepared {
    pub(crate) async fn finish(
        self,
        ctx: &ModuleContext,
        covered: &Covered,
    ) -> Result<(), PluginError> {
        let Self {
            project,
            store,
            dest,
            mut meta,
            kit,
            jdk,
            ..
        } = self;
        if !store.exec().is_file() {
            return Err(fail(if meta.app.is_some() {
                "the application wrote no coverage: it was ended before it could"
            } else {
                "the tests wrote no coverage; does the build start them in a JVM of their own?"
            }));
        }
        if meta.app.is_none() {
            let (p, t, s) = (project.clone(), meta.tests.clone(), store.clone());
            meta.notes
                .extend(blocking(move || coverage::keep_classes(&p, &t, &s)).await?);
        }
        let _one = covered.one.lock().await;
        let xml = vec![
            "--quiet".to_owned(),
            "--xml".to_owned(),
            store.xml().to_string_lossy().into_owned(),
        ];
        report(ctx, kit.report(&jdk, &store, "Coverage", xml)).await?;
        let root = project.root.clone();
        let loaded = blocking(move || {
            Loaded::finish(&root, store.clone(), meta)?;
            let io = |source| crate::TestError::Io {
                path: dest.0.clone(),
                source,
            };
            if dest.0.exists() {
                std::fs::remove_dir_all(&dest.0).map_err(io)?;
            }
            std::fs::rename(&store.0, &dest.0).map_err(io)?;
            Loaded::read(&root, dest.clone())
        })
        .await?;
        covered.set(loaded.map(Arc::new));
        Ok(())
    }
}

async fn report(ctx: &ModuleContext, spec: JobSpec) -> Result<Vec<String>, PluginError> {
    let r = ctx.run_job(spec).await?;
    if r.success() {
        return Ok(r.output);
    }
    let why = r
        .output
        .iter()
        .find(|l| l.contains("Exception") || l.contains("Error"))
        .or_else(|| r.output.last())
        .cloned()
        .unwrap_or_else(|| "the coverage tool gave no reason".to_owned());
    Err(fail(why))
}

async fn load(
    m: &TestsModule,
    ctx: &ModuleContext,
    root: &Path,
) -> Result<Option<Shared>, PluginError> {
    if let Some(l) = lock(&m.covered.now).as_ref()
        && l.root == root
    {
        return Ok(Some(Arc::clone(l)));
    }
    let store = store_of(ctx, root)?;
    let r = root.to_path_buf();
    let l = blocking(move || Loaded::read(&r, store))
        .await?
        .map(Arc::new);
    if l.is_some() {
        m.covered.set(l.clone());
    }
    Ok(l)
}

#[derive(Debug, Deserialize)]
struct At {
    path: PathBuf,
    /// Relative to `path` or absolute.
    #[serde(default)]
    file: Option<PathBuf>,
    #[serde(default)]
    line: Option<u32>,
    /// `uncommitted` or `branch`.
    #[serde(default)]
    since: Option<String>,
    /// `html` or `xml`, and where to.
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    to: Option<PathBuf>,
}

pub(crate) async fn invoke(
    m: &TestsModule,
    ctx: &ModuleContext,
    command: &str,
    p: Value,
) -> Result<Value, PluginError> {
    match command {
        "test.coverage.tool" => {
            let (kit, r) = kit(ctx)?;
            let from = r.agent.url.split('/').nth(2).unwrap_or_default().to_owned();
            return Ok(json!({
                "ready": kit.ready(), "version": r.version, "bytes": coverage_tool::BYTES, "from": from,
            }));
        }
        "test.coverage.install" => {
            let (kit, r) = kit(ctx)?;
            let _one = m.covered.one.lock().await;
            let new = coverage_tool::install(ctx, &kit, r).await?;
            return Ok(json!({ "installed": new }));
        }
        "test.coverage.begin" => return begin(m, ctx, p).await,
        "test.coverage.end" => return end(m, ctx, p).await,
        _ => {}
    }
    let p: At = params(p)?;
    let root = dir(&p.path)?;
    if command == "test.coverage.clear" {
        let store = store_of(ctx, &root)?;
        m.covered.set(None);
        blocking(move || {
            if store.0.exists() {
                std::fs::remove_dir_all(&store.0).map_err(|source| crate::TestError::Io {
                    path: store.0.clone(),
                    source,
                })?;
            }
            Ok(())
        })
        .await?;
        return Ok(json!({}));
    }
    let Some(l) = load(m, ctx, &root).await? else {
        return if command == "test.coverage.export" {
            Err(fail("nothing ran with coverage yet"))
        } else {
            Ok(Value::Null)
        };
    };
    let source = p.file.as_ref().and_then(|f| l.source(&rel_of(&root, f)));
    match command {
        "test.coverage" => Ok(l.summary()),
        "test.coverage.file" => {
            let Some(source) = source else {
                return Ok(Value::Null);
            };
            blocking(move || Ok(file_view(&l, source))).await
        }
        "test.coverage.tests" => {
            let (Some(source), Some(line)) = (source, p.line) else {
                return Ok(Value::Null);
            };
            let ran = ran(m, ctx, &root, &l, source).await?;
            blocking(move || Ok(tests_view(&l, source, line, &ran))).await
        }
        "test.coverage.changed" => {
            changed(ctx, &root, l, p.since.as_deref().unwrap_or("uncommitted")).await
        }
        "test.coverage.export" => {
            let to = p.to.ok_or_else(|| fail("`to` is required"))?;
            let format = p.format.unwrap_or_default();
            export(m, ctx, &root, &l, &format, to).await
        }
        other => Err(PluginError::UnknownCommand(other.to_owned())),
    }
}

fn file_view(l: &Loaded, source: usize) -> Value {
    let now = l.now(source);
    let at = |line: u32| {
        usize::try_from(line)
            .ok()
            .and_then(|n| now.get(n.checked_sub(1)?).copied().flatten())
    };
    let classes: Vec<Value> = l
        .report
        .classes
        .iter()
        .filter(|c| c.source == source)
        .map(|c| {
            let methods: Vec<Value> = c
                .methods
                .iter()
                .map(|x| {
                    json!({
                        "name": x.name, "line": at(x.line).unwrap_or(x.line),
                        "lines": x.lines, "branches": x.branches,
                    })
                })
                .collect();
            json!({ "name": c.name, "methods": methods })
        })
        .collect();
    let lines = l.lines(source);
    json!({
        "changed": now.iter().enumerate().any(|(i, n)| *n != u32::try_from(i + 1).ok()),
        "lines": lines, "classes": classes,
    })
}

async fn ran(
    m: &TestsModule,
    ctx: &ModuleContext,
    root: &Path,
    l: &Loaded,
    source: usize,
) -> Result<Arc<Ran>, PluginError> {
    let _one = m.covered.one.lock().await;
    if let Some(r) = lock(&m.covered.ran).get(&source) {
        return Ok(Arc::clone(r));
    }
    let jdk = m
        .java_home(ctx, root)
        .ok_or_else(|| fail("no JDK was found"))?;
    let (kit, _) = kit(ctx)?;
    kit.help(ctx, &jdk).await?;
    let s = l
        .meta
        .sources
        .get(source)
        .ok_or_else(|| fail("the file is not part of this coverage"))?;
    let name = s.path.rsplit('/').next().unwrap_or(&s.path);
    let spec = kit.lines(&jdk, &l.store, &s.package, name, &l.class_files(source));
    let r = Arc::new(Ran::parse(&report(ctx, spec).await?));
    lock(&m.covered.ran).insert(source, Arc::clone(&r));
    Ok(r)
}

fn tests_view(l: &Loaded, source: usize, line: u32, ran: &Ran) -> Value {
    let was = l
        .now(source)
        .iter()
        .position(|n| *n == Some(line))
        .and_then(|i| u32::try_from(i + 1).ok());
    let mut tests: BTreeMap<(&str, &str), u32> = BTreeMap::new();
    let (mut outside, mut together) = (false, false);
    for (name, lines) in &ran.tests {
        if !was.is_some_and(|w| lines.contains(&w)) {
            continue;
        }
        match name.as_str() {
            "-" => outside = true,
            "~" => together = true,
            n => {
                let (class, method) = n.split_once('#').unwrap_or((n, ""));
                *tests.entry((class, method)).or_default() += 1;
            }
        }
    }
    json!({
        "tests": tests.keys().map(|(c, m)| json!({ "class": c, "method": m })).collect::<Vec<_>>(),
        // Setup ran it; or tests that ran at the same time did.
        "outside": outside, "together": together,
        "known": ran.tests.iter().any(|(n, _)| n != "-" && n != "~"),
    })
}

async fn git(ctx: &ModuleContext, root: &Path, args: &[&str]) -> Option<Vec<String>> {
    let r = ctx
        .run_job(JobSpec {
            name: "coverage-git".to_owned(),
            program: PathBuf::from("git"),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            cwd: Some(root.to_path_buf()),
            env: BTreeMap::new(),
            timeout_ms: 30_000,
            memory_bytes: None,
            tail_lines: 20_000,
        })
        .await
        .ok()?;
    r.success().then_some(r.output)
}

/// How much of what one changed the tests ran.
async fn changed(
    ctx: &ModuleContext,
    root: &Path,
    l: Shared,
    since: &str,
) -> Result<Value, PluginError> {
    let base = if since == "branch" {
        let mut base = None;
        for main in [
            "origin/HEAD",
            "origin/main",
            "origin/master",
            "main",
            "master",
        ] {
            if let Some(b) = git(ctx, root, &["merge-base", "HEAD", main])
                .await
                .and_then(|o| o.first().map(|s| s.trim().to_owned()))
                .filter(|s| !s.is_empty())
            {
                base = Some(b);
                break;
            }
        }
        base.ok_or_else(|| fail("no main branch was found to compare with"))?
    } else {
        "HEAD".to_owned()
    };
    let prefix = git(ctx, root, &["rev-parse", "--show-prefix"])
        .await
        .and_then(|o| o.first().map(|s| s.trim().to_owned()))
        .unwrap_or_default();
    let new_files = git(
        ctx,
        root,
        &[
            "-c",
            "core.quotepath=off",
            "ls-files",
            "-o",
            "--exclude-standard",
        ],
    )
    .await
    .unwrap_or_default();
    let diff = ctx
        .invoke(
            "git.diff",
            json!({ "root": root, "from": base, "context": 0 }),
        )
        .await?;
    // `None`: the whole file is new.
    let mut touched: BTreeMap<String, Option<BTreeSet<u32>>> = BTreeMap::new();
    for f in diff["files"].as_array().into_iter().flatten() {
        let Some(path) = f["path"].as_str().and_then(|p| p.strip_prefix(&prefix)) else {
            continue;
        };
        let lines = f["hunks"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|h| h["lines"].as_array().into_iter().flatten())
            .filter(|x| x["kind"] == "+")
            .filter_map(|x| x["new"].as_u64().and_then(|n| u32::try_from(n).ok()))
            .collect();
        touched.insert(path.to_owned(), Some(lines));
    }
    for f in new_files {
        touched.insert(f, None);
    }
    blocking(move || Ok(changed_view(&l, &touched))).await
}

fn changed_view(l: &Loaded, touched: &BTreeMap<String, Option<BTreeSet<u32>>>) -> Value {
    let (mut all, mut branches) = (Count::default(), Count::default());
    let mut files = Vec::new();
    let mut not_seen = Vec::new();
    for (path, which) in touched {
        let Some(source) = l.source(path) else {
            continue;
        };
        let lines = l.lines(source);
        let (mut some, mut taken, mut missed) = (Count::default(), Count::default(), Vec::new());
        for x in &lines {
            if which.as_ref().is_some_and(|w| !w.contains(&x.line)) {
                continue;
            }
            some.1 += 1;
            taken.0 += x.branches - x.branches_missed;
            taken.1 += x.branches;
            if x.ran > 0 {
                some.0 += 1;
            } else {
                missed.push(x.line);
            }
        }
        // Lines written after the tests ran are in no report.
        let known: BTreeSet<u32> = l.now(source).into_iter().flatten().collect();
        if which
            .as_ref()
            .is_some_and(|w| w.iter().any(|n| !known.contains(n)))
        {
            not_seen.push(path);
        }
        if some.1 == 0 {
            continue;
        }
        all.0 += some.0;
        all.1 += some.1;
        branches.0 += taken.0;
        branches.1 += taken.1;
        files.push(json!({ "file": path, "lines": some, "branches": taken, "missed": missed }));
    }
    json!({ "lines": all, "branches": branches, "files": files, "newer": not_seen })
}

async fn export(
    m: &TestsModule,
    ctx: &ModuleContext,
    root: &Path,
    l: &Loaded,
    format: &str,
    to: PathBuf,
) -> Result<Value, PluginError> {
    if !to.is_absolute() {
        return Err(fail("`to` must be a full path"));
    }
    let jdk = m
        .java_home(ctx, root)
        .ok_or_else(|| fail("no JDK was found"))?;
    let (kit, _) = kit(ctx)?;
    let name = root
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut args = vec!["--quiet".to_owned()];
    let open = match format {
        "html" => {
            // Never into a folder that holds something else.
            let used = std::fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some());
            if used && !to.join("jacoco-sessions.html").is_file() {
                return Err(fail(format!(
                    "{} is not empty; choose a new folder",
                    to.display()
                )));
            }
            args.extend(["--html".to_owned(), to.to_string_lossy().into_owned()]);
            for s in source_roots(root, l) {
                args.extend(["--sourcefiles".to_owned(), s]);
            }
            to.join("index.html")
        }
        "xml" => {
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| fail(format!("{}: {e}", d.display())))?;
            }
            args.extend(["--xml".to_owned(), to.to_string_lossy().into_owned()]);
            to
        }
        f => return Err(fail(format!("`{f}` is not a kind of report"))),
    };
    let _one = m.covered.one.lock().await;
    report(ctx, kit.report(&jdk, &l.store, &name, args)).await?;
    Ok(json!({ "file": open }))
}

/// The folders whose packages the sources are in.
fn source_roots(root: &Path, l: &Loaded) -> BTreeSet<String> {
    l.meta
        .sources
        .iter()
        .filter_map(|s| {
            let dir = s.path.rsplit_once('/').map_or("", |(d, _)| d);
            let base = dir.strip_suffix(&s.package)?;
            Some(root.join(base).to_string_lossy().into_owned())
        })
        .collect()
}
