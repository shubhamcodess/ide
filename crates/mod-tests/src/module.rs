//! The `dev.core.tests` module: commands for discovery and runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mod_toolchains::{Jdk, Probe};
use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::report::{self, Counts, TestResult};
use crate::runner::{self, Selector};
use crate::{Discovery, Finder};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "test.discover",
    "test.run",
    "test.status",
    "test.stop",
    "test.lenses",
    "test.coverage",
    "test.coverage.changed",
    "test.coverage.clear",
    "test.coverage.export",
    "test.coverage.file",
    "test.coverage.install",
    "test.coverage.tests",
    "test.coverage.tool",
];

const DEFAULT_TIMEOUT_MS: u64 = 30 * 60 * 1000;
const MAX_WAIT_MS: u64 = 60_000;
const KEEP_FINISHED: usize = 20;
/// Lines of a run's output that are kept, and read at once while it runs.
const KEPT_LINES: usize = 5_000;
const LIVE_LINES: usize = 2_000;
/// Lines given to one who asks without saying what was read already.
const SHORT_LIVE_LINES: usize = 40;
const SHORT_LINES: usize = 200;

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

pub(crate) fn params<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, PluginError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

pub(crate) fn dir(p: &Path) -> Result<PathBuf, PluginError> {
    if p.is_dir() {
        Ok(p.to_path_buf())
    } else {
        Err(fail(format!("{} is not a directory", p.display())))
    }
}

/// A test held by a debugger may wait for hours.
const DEBUG_TIMEOUT_MS: u64 = 8 * 60 * 60 * 1000;

fn free_port() -> Option<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .ok()
}

/// Results of the classes that are done while a run goes on. A report still
/// being written is left for the next look.
fn so_far(live: &(Vec<PathBuf>, report::Snapshot)) -> Vec<TestResult> {
    let mut out: Vec<TestResult> = report::changed_since(&live.0, &live.1)
        .iter()
        .filter_map(|f| report::read_file(f).ok())
        .flatten()
        .collect();
    out.sort_by(|a, b| (&a.class, &a.name).cmp(&(&b.class, &b.name)));
    out.dedup_by(|a, b| a.class == b.class && a.name == b.name);
    out
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[derive(Debug, Deserialize)]
struct DiscoverParams {
    path: PathBuf,
    /// Only the classes of this file (relative to `path` or absolute).
    #[serde(default)]
    file: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct RunParams {
    path: PathBuf,
    #[serde(default)]
    tests: Vec<Selector>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    /// Hold the tests until a debugger is attached to `debug_port`.
    #[serde(default)]
    debug: bool,
    /// Options for the JVM of the tests.
    #[serde(default)]
    vm_args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// See which lines the tests run.
    #[serde(default)]
    coverage: bool,
    /// Look only at these packages or classes (`com.shop.*`); all when empty.
    #[serde(default)]
    cover: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct StatusParams {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    wait_ms: Option<u64>,
    /// Lines of output that were read before: only what came after is given,
    /// with `output_from` saying where it belongs.
    #[serde(default)]
    after: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct StopParams {
    id: u64,
}

/// Where a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Running,
    /// Every test that ran passed.
    Passed,
    /// A test failed or erred.
    Failed,
    /// The build failed before or around the tests (compile errors).
    BuildFailed,
    Stopped,
    TimedOut,
    /// The run could not start or its job broke.
    Error,
}

#[derive(Debug, Clone, Serialize)]
struct Run {
    id: u64,
    root: PathBuf,
    tests: Vec<Selector>,
    state: State,
    started_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u64>,
    command: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_code: Option<i32>,
    counts: Counts,
    results: Vec<TestResult>,
    /// Last output lines (live while running).
    output: Vec<String>,
    /// Lines that came before the first of `output`.
    output_from: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    debug_port: Option<u16>,
    /// The run looks at coverage: `running`, `ready` or `missing`.
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<&'static str>,
    /// Where reports appear, and what was there before the run.
    #[serde(skip)]
    live: Option<Arc<(Vec<PathBuf>, report::Snapshot)>>,
    #[serde(skip)]
    job: String,
    #[serde(skip)]
    stop_requested: bool,
}

impl Run {
    /// Adds what is new in `last`, the last lines the job wrote so far.
    fn take_output(&mut self, last: &[String]) {
        let had = &self.output;
        // Where `last` begins in what is kept: the longest overlap wins.
        let same = (0..=had.len().min(last.len()))
            .rev()
            .find(|n| had.get(had.len() - n..) == last.get(..*n))
            .unwrap_or(0);
        self.output.extend(last.iter().skip(same).cloned());
        let over = self.output.len().saturating_sub(KEPT_LINES);
        self.output.drain(..over);
        self.output_from += over;
    }
}

#[derive(Debug, Default)]
struct Runs {
    next: u64,
    map: BTreeMap<u64, Run>,
}

/// The tests module.
#[derive(Debug)]
pub struct TestsModule {
    finder: Arc<Finder>,
    probe: Probe,
    jdks: OnceLock<Vec<Jdk>>,
    runs: Arc<Mutex<Runs>>,
    finished: Arc<Notify>,
    pub(crate) covered: Arc<crate::coverage_commands::Covered>,
}

impl TestsModule {
    /// A module that finds JDKs where `probe` says.
    #[must_use]
    pub fn with_probe(probe: Probe) -> Self {
        Self {
            finder: Arc::new(Finder::new()),
            probe,
            jdks: OnceLock::new(),
            runs: Arc::new(Mutex::new(Runs::default())),
            finished: Arc::new(Notify::new()),
            covered: Arc::default(),
        }
    }

    /// The module for this machine, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::with_probe(Probe::from_env()))
    }

    pub(crate) fn java_home(&self, ctx: &ModuleContext, root: &Path) -> Option<PathBuf> {
        let jdks = self.jdks.get_or_init(|| {
            let probe = ctx.data_dir("toolchains").map_or_else(
                || self.probe.clone(),
                |d| self.probe.clone().with_managed(&d),
            );
            mod_toolchains::detect(&probe)
        });
        mod_toolchains::for_repo(ctx, jdks, root)
            .jdk
            .map(|j| j.home)
    }

    async fn discover(&self, root: PathBuf) -> Result<Discovery, PluginError> {
        let finder = Arc::clone(&self.finder);
        tokio::task::spawn_blocking(move || finder.discover(&root))
            .await
            .map_err(|e| fail(e.to_string()))?
            .map_err(|e| fail(e.to_string()))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Runs> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn run(&self, ctx: &ModuleContext, p: RunParams) -> Result<Value, PluginError> {
        let root = dir(&p.path)?;
        let mut project = mod_build::read(&root)
            .map_err(|e| fail(e.to_string()))?
            .ok_or_else(|| fail(format!("{} has no Maven or Gradle build", root.display())))?;
        project.options = mod_build::Options::of(ctx, &root, project.tool);
        let mut tests = p.tests;
        // A class without its module: find the module, so only it builds.
        if tests
            .iter()
            .any(|s| s.module.is_none() && s.class.is_some())
        {
            let found = self.discover(root.clone()).await?;
            for s in &mut tests {
                if s.module.is_none()
                    && let Some(c) = &s.class
                {
                    let outer = c.split('$').next().unwrap_or(c);
                    s.module = found
                        .module_of(c)
                        .or_else(|| found.module_of(outer))
                        .map(str::to_owned);
                }
            }
        }
        runner::check(&project, &tests).map_err(|e| fail(e.to_string()))?;
        let id = {
            let mut runs = self.lock();
            if let Some(r) = runs
                .map
                .values()
                .find(|r| r.state == State::Running && r.root == root)
            {
                return Err(fail(format!(
                    "run {} is still going in this worktree; stop it or wait for it",
                    r.id
                )));
            }
            runs.next += 1;
            runs.next
        };
        let java_home = self.java_home(ctx, &root);
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?;
        let work = cache
            .join("tests")
            .join(mod_build::cache_key(&root))
            .join(format!("run-{id}"));
        let job = format!("run-{id}");
        let timeout_ms = p.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
        let debug_port = if p.debug {
            Some(free_port().ok_or_else(|| fail("no free port for the debugger"))?)
        } else {
            None
        };
        let mut vm_args = p.vm_args;
        let coverage = if p.coverage {
            let jdk = java_home
                .clone()
                .ok_or_else(|| fail("coverage needs a JDK, and none was found"))?;
            let c = crate::coverage_commands::prepare(
                ctx,
                &self.covered,
                &project,
                (&tests, &p.cover),
                &work,
                jdk,
            )
            .await?;
            // First, so that options of one's own win.
            vm_args.splice(0..0, c.vm_args.iter().cloned());
            Some(c)
        } else {
            None
        };
        let fork = runner::Fork {
            vm_args,
            env: p.env,
            debug_port,
            coverage: coverage.is_some(),
        };
        let plan = runner::plan(
            &project,
            &tests,
            java_home.as_deref(),
            &work,
            &job,
            if p.debug {
                DEBUG_TIMEOUT_MS
            } else {
                timeout_ms
            },
            &fork,
        )
        .map_err(|e| fail(e.to_string()))?;
        let mut command = vec![plan.spec.program.to_string_lossy().into_owned()];
        command.extend(plan.spec.args.iter().cloned());
        let run = Run {
            id,
            root: root.clone(),
            tests,
            state: State::Running,
            started_ms: now_ms(),
            elapsed_ms: None,
            command,
            notes: plan.notes.clone(),
            exit_code: None,
            counts: Counts::default(),
            results: Vec::new(),
            output: Vec::new(),
            output_from: 0,
            problems: Vec::new(),
            debug_port,
            coverage: coverage.as_ref().map(|_| "running"),
            live: None,
            job,
            stop_requested: false,
        };
        let reply = json!(run);
        {
            let mut runs = self.lock();
            runs.map.insert(id, run);
            prune(&mut runs);
        }
        if let Err(e) = ctx.emit(
            "test.started",
            json!({ "run": id, "root": root, "tests": reply.get("tests") }),
        ) {
            tracing::warn!(error = %e, "test.started was not recorded");
        }
        tracing::info!(run = id, root = %root.display(), "starting tests");
        let ctx = ctx.clone();
        let runs = Arc::clone(&self.runs);
        let finished = Arc::clone(&self.finished);
        let kept = Arc::clone(&self.covered);
        tokio::spawn(async move {
            let dirs = plan.report_dirs.clone();
            let before = if plan.shared_dirs {
                let d = dirs.clone();
                tokio::task::spawn_blocking(move || report::snapshot(&d))
                    .await
                    .unwrap_or_default()
            } else {
                report::Snapshot::new()
            };
            let live = Arc::new((dirs, before));
            if let Some(run) = runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .map
                .get_mut(&id)
            {
                run.live = Some(Arc::clone(&live));
            }
            let result = ctx.run_job(plan.spec.clone()).await;
            let read = tokio::task::spawn_blocking(move || {
                let files = report::changed_since(&live.0, &live.1);
                let mut results = Vec::new();
                let mut problems = Vec::new();
                for f in files {
                    match report::read_file(&f) {
                        Ok(r) => results.extend(r),
                        Err(e) => problems.push(e.to_string()),
                    }
                }
                results.sort_by(|a, b| (&a.class, &a.name).cmp(&(&b.class, &b.name)));
                // Some reporters write a case into two files (nested classes).
                results.dedup_by(|a, b| a.class == b.class && a.name == b.name);
                (results, problems)
            })
            .await;
            let (results, mut problems) =
                read.unwrap_or_else(|e| (Vec::new(), vec![e.to_string()]));
            let stopped = runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .map
                .get(&id)
                .is_some_and(|r| r.stop_requested);
            // An earlier coverage stays when this run gave none.
            let covered = match coverage {
                Some(c) if !stopped && result.is_ok() && !results.is_empty() => {
                    match c.finish(&ctx, &kept).await {
                        Ok(()) => Some("ready"),
                        Err(e) => {
                            problems.push(format!("The coverage could not be read: {e}"));
                            Some("missing")
                        }
                    }
                }
                Some(_) => Some("missing"),
                None => None,
            };
            let mut summary = json!({ "run": id });
            {
                let mut guard = runs.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(run) = guard.map.get_mut(&id) {
                    let counts = Counts::of(&results);
                    run.state = match &result {
                        Err(e) => {
                            problems.push(e.to_string());
                            State::Error
                        }
                        Ok(_) if run.stop_requested => State::Stopped,
                        Ok(r) if r.timed_out => State::TimedOut,
                        Ok(_) if counts.failed + counts.errors > 0 => State::Failed,
                        Ok(r) if r.success() => State::Passed,
                        Ok(_) => State::BuildFailed,
                    };
                    if let Ok(r) = &result {
                        run.exit_code = r.exit_code;
                        run.elapsed_ms = Some(r.elapsed_ms);
                        run.take_output(&r.output);
                    }
                    run.live = None;
                    run.coverage = covered;
                    run.counts = counts;
                    run.results = results;
                    run.problems = problems;
                    summary = json!({
                        "run": id,
                        "root": run.root,
                        "state": run.state,
                        "counts": run.counts,
                        "elapsed_ms": run.elapsed_ms,
                        "coverage": run.coverage,
                    });
                }
            }
            if let Err(e) = ctx.emit("test.finished", summary) {
                tracing::warn!(error = %e, "test.finished was not recorded");
            }
            finished.notify_waiters();
        });
        Ok(reply)
    }

    async fn status(&self, ctx: &ModuleContext, p: StatusParams) -> Result<Value, PluginError> {
        let Some(id) = p.id else {
            let runs = self.lock();
            let list: Vec<Value> = runs
                .map
                .values()
                .rev()
                .map(|r| {
                    json!({
                        "id": r.id, "root": r.root, "state": r.state, "tests": r.tests,
                        "started_ms": r.started_ms, "elapsed_ms": r.elapsed_ms, "counts": r.counts,
                    })
                })
                .collect();
            return Ok(json!({ "runs": list }));
        };
        let wait = Duration::from_millis(p.wait_ms.unwrap_or(0).min(MAX_WAIT_MS));
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let notified = self.finished.notified();
            let current = {
                let runs = self.lock();
                let run = runs
                    .map
                    .get(&id)
                    .ok_or_else(|| fail(format!("no test run {id}")))?;
                (run.state != State::Running || tokio::time::Instant::now() >= deadline)
                    .then(|| run.clone())
            };
            if let Some(mut run) = current {
                if run.state == State::Running {
                    let last = ctx.job_output(&run.job, LIVE_LINES);
                    run.take_output(&last);
                    if let Some(kept) = self.lock().map.get_mut(&id)
                        && kept.state == State::Running
                    {
                        kept.take_output(&last);
                    }
                    run.elapsed_ms = Some(now_ms().saturating_sub(run.started_ms));
                    if let Some(live) = run.live.clone() {
                        run.results = tokio::task::spawn_blocking(move || so_far(&live))
                            .await
                            .unwrap_or_default();
                        run.counts = Counts::of(&run.results);
                    }
                }
                let end = run.output_from + run.output.len();
                let from = match p.after {
                    // A reader that is ahead of what is kept begins again.
                    Some(after) if after <= end => after.max(run.output_from),
                    Some(_) => run.output_from,
                    None if run.state == State::Running => end.saturating_sub(SHORT_LIVE_LINES),
                    None => end.saturating_sub(SHORT_LINES),
                }
                .max(run.output_from);
                run.output.drain(..from - run.output_from);
                run.output_from = from;
                return Ok(json!(run));
            }
            let _ = tokio::time::timeout_at(deadline, notified).await;
        }
    }

    async fn stop(&self, ctx: &ModuleContext, p: StopParams) -> Result<Value, PluginError> {
        let job = {
            let mut runs = self.lock();
            let run = runs
                .map
                .get_mut(&p.id)
                .ok_or_else(|| fail(format!("no test run {}", p.id)))?;
            if run.state != State::Running {
                return Ok(json!({ "stopped": false, "state": run.state }));
            }
            run.stop_requested = true;
            run.job.clone()
        };
        let stopped = ctx.stop_job(&job).await?;
        Ok(json!({ "stopped": stopped }))
    }
}

fn prune(runs: &mut Runs) {
    let done: Vec<u64> = runs
        .map
        .values()
        .filter(|r| r.state != State::Running)
        .map(|r| r.id)
        .collect();
    let extra = done.len().saturating_sub(KEEP_FINISHED);
    for id in done.into_iter().take(extra) {
        runs.map.remove(&id);
    }
}

#[derive(Debug, Deserialize)]
struct LensParams {
    path: PathBuf,
    /// Relative to `path` or absolute.
    file: PathBuf,
}

pub(crate) fn rel_of(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The file's path relative to `root`, its launchable mains and the build
/// module that holds it.
type FileMains = (String, Vec<(u32, String, &'static str)>, Option<String>);

fn file_mains(root: &Path, file: &Path) -> Result<FileMains, PluginError> {
    let rel = rel_of(root, file);
    let lang = crate::parse::Lang::of(file)
        .ok_or_else(|| fail(format!("{rel} is not a Java or Kotlin file")))?;
    let meta = std::fs::metadata(file).map_err(|e| fail(format!("cannot read {rel}: {e}")))?;
    if meta.len() > crate::MAX_FILE_BYTES {
        return Ok((rel, Vec::new(), None));
    }
    let text =
        std::fs::read_to_string(file).map_err(|e| fail(format!("cannot read {rel}: {e}")))?;
    let mut parser = tree_sitter::Parser::new();
    let unit = crate::parse::parse(&mut parser, lang, &text).map_err(|e| fail(e.to_string()))?;
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mains = crate::lenses::mains(lang, &unit, stem);
    // The module whose directory holds the file, deepest first.
    let module = mod_build::read(root)
        .ok()
        .flatten()
        .and_then(|p| {
            p.modules
                .into_iter()
                .filter(|m| {
                    m.dir.is_empty() || m.dir == "." || rel.starts_with(&format!("{}/", m.dir))
                })
                .max_by_key(|m| if m.dir == "." { 0 } else { m.dir.len() })
        })
        .map(|m| m.name);
    Ok((rel, mains, module))
}

/// Keeps only the classes declared in `file`.
fn only_file(mut d: Discovery, root: &Path, file: &Path) -> Discovery {
    let rel = file.strip_prefix(root).unwrap_or(file);
    let rel = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    for m in &mut d.modules {
        m.classes.retain(|c| c.file == rel);
    }
    d.modules.retain(|m| !m.classes.is_empty());
    d.tests = d
        .modules
        .iter()
        .flat_map(|m| &m.classes)
        .map(|c| c.methods.len())
        .sum();
    d
}

#[async_trait]
impl Module for TestsModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.tests".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(4),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:test.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: strings(crate::coverage_tool::HOSTS),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read", "toolchains:write", "cache:write"]),
                process: true,
                commands: strings(&["git.diff"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["test.started", "test.finished"]),
            },
        }
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "test.discover" => {
                let dp: DiscoverParams = params(p)?;
                let root = dir(&dp.path)?;
                let found = self.discover(root.clone()).await?;
                let found = match &dp.file {
                    Some(f) => only_file(found, &root, f),
                    None => found,
                };
                Ok(json!(found))
            }
            "test.lenses" => {
                let LensParams { path, file } = params(p)?;
                let root = dir(&path)?;
                let abs = if file.is_absolute() {
                    file.clone()
                } else {
                    root.join(&file)
                };
                let found = only_file(self.discover(root.clone()).await?, &root, &abs);
                let r2 = root.clone();
                let a2 = abs.clone();
                let (rel, mains, module) =
                    tokio::task::spawn_blocking(move || file_mains(&r2, &a2))
                        .await
                        .map_err(|e| fail(e.to_string()))??;
                let lenses = crate::lenses::lenses(&root, &rel, &found, &mains, module.as_deref());
                Ok(json!({ "file": rel, "lenses": lenses }))
            }
            "test.run" => self.run(ctx, params(p)?).await,
            "test.status" => self.status(ctx, params(p)?).await,
            "test.stop" => self.stop(ctx, params(p)?).await,
            c if c.starts_with("test.coverage") => {
                crate::coverage_commands::invoke(self, ctx, c, p).await
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = TestsModule::with_probe(Probe::default()).manifest();
        assert!(m.validate().is_ok());
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
    }
}

#[cfg(test)]
mod output_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn lines(r: std::ops::Range<usize>) -> Vec<String> {
        r.map(|n| format!("line {n}")).collect()
    }
    fn run() -> Run {
        Run {
            id: 1,
            root: PathBuf::new(),
            tests: Vec::new(),
            state: State::Running,
            started_ms: 0,
            elapsed_ms: None,
            command: Vec::new(),
            notes: Vec::new(),
            exit_code: None,
            counts: Counts::default(),
            results: Vec::new(),
            output: Vec::new(),
            output_from: 0,
            problems: Vec::new(),
            debug_port: None,
            coverage: None,
            live: None,
            job: String::new(),
            stop_requested: false,
        }
    }

    #[test]
    fn output_grows_without_gaps_or_doubles() {
        let mut r = run();
        r.take_output(&lines(0..10));
        r.take_output(&lines(4..15));
        r.take_output(&lines(4..15));
        assert_eq!(r.output, lines(0..15));
        r.take_output(&lines(0..KEPT_LINES + 20));
        assert_eq!(r.output.len(), KEPT_LINES);
        assert_eq!(
            r.output.last().unwrap(),
            &format!("line {}", KEPT_LINES + 19)
        );
    }
}
