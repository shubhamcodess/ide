//! The helper: one small JVM for all databases, started when the first is
//! opened and ended when none was used for a while. Its source is part of
//! this program and is compiled once with a JDK that is there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use plugin_sdk::{JobSpec, ModuleContext, ServiceReader, ServiceSpec, ServiceWriter};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;

use crate::{R, fail};

const SOURCE: &str = include_str!("../helper/Helper.java");
pub(crate) const SERVICE: &str = "databases";
/// Its heap is 96 MB; the rest of a JVM needs less than that again.
const MEMORY: u64 = 320 << 20;
const FLAGS: &[&str] = &[
    "-Xmx96m",
    "-XX:+UseSerialGC",
    "-XX:TieredStopAtLevel=1",
    "-Xss512k",
    "-XX:ReservedCodeCacheSize=24m",
    "-XX:-UsePerfData",
    // The first start writes it, later ones begin faster.
    "-Xshare:auto",
    "-Djava.awt.headless=true",
    "-Dfile.encoding=UTF-8",
];
/// No answer is bigger; more means the stream is broken.
const FRAME: usize = 64 << 20;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

type Waiting = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Value>>>>>;

/// The running helper.
pub(crate) struct Helper {
    stdin: tokio::sync::Mutex<ServiceWriter>,
    waiting: Waiting,
    next: AtomicU64,
    busy: AtomicUsize,
    used: Mutex<Instant>,
    pub(crate) pid: Option<u32>,
}

/// What the helper said about a request it could not do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) text: String,
    pub(crate) state: Option<String>,
    pub(crate) stopped: bool,
}

struct Busy<'a>(&'a Helper);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::Relaxed);
        *lock(&self.0.used) = Instant::now();
    }
}

impl Helper {
    pub(crate) async fn start(ctx: &ModuleContext, java_home: &Path) -> R<Self> {
        let classes = compiled(ctx, java_home).await?;
        let mut args: Vec<String> = FLAGS.iter().map(|f| (*f).to_owned()).collect();
        args.extend([
            "-cp".to_owned(),
            classes.to_string_lossy().into_owned(),
            "Helper".to_owned(),
        ]);
        let io = ctx
            .spawn_service(ServiceSpec {
                name: SERVICE.to_owned(),
                program: tool(java_home, "java"),
                args,
                // Whatever a driver leaves behind never lands in a project.
                cwd: Some(classes.clone()),
                env: std::collections::BTreeMap::new(),
                memory_bytes: Some(MEMORY),
                log_lines: 200,
            })
            .await?;
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        tokio::spawn(listen(io.stdout, Arc::clone(&waiting)));
        Ok(Self {
            stdin: tokio::sync::Mutex::new(io.stdin),
            waiting,
            next: AtomicU64::new(1),
            busy: AtomicUsize::new(0),
            used: Mutex::new(Instant::now()),
            pid: io.pid,
        })
    }

    pub(crate) fn alive(&self) -> bool {
        lock(&self.waiting).is_some()
    }

    pub(crate) fn idle(&self) -> Duration {
        if self.busy.load(Ordering::Relaxed) > 0 {
            Duration::ZERO
        } else {
            lock(&self.used).elapsed()
        }
    }

    /// One request and its answer.
    pub(crate) async fn ask(&self, parts: &[&str]) -> Result<Value, Failure> {
        let gone = || Failure {
            text: "the database helper ended; try again".to_owned(),
            state: Some("08003".to_owned()),
            stopped: false,
        };
        self.busy.fetch_add(1, Ordering::Relaxed);
        let _busy = Busy(self);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        match lock(&self.waiting).as_mut() {
            Some(w) => {
                w.insert(id, tx);
            }
            None => return Err(gone()),
        }
        let id = id.to_string();
        let mut frame = Vec::new();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_be_bytes();
        frame.extend(count(parts.len() + 1));
        for p in std::iter::once(id.as_str()).chain(parts.iter().copied()) {
            frame.extend(count(p.len()));
            frame.extend(p.as_bytes());
        }
        {
            let mut w = self.stdin.lock().await;
            if w.write_all(&frame).await.is_err() || w.flush().await.is_err() {
                return Err(gone());
            }
        }
        let said = rx.await.map_err(|_| gone())?;
        match said.get("error").and_then(Value::as_str) {
            Some(e) => Err(Failure {
                text: e.to_owned(),
                state: said.get("state").and_then(Value::as_str).map(str::to_owned),
                stopped: said.get("stopped") == Some(&Value::Bool(true)),
            }),
            None => Ok(said),
        }
    }
}

async fn listen(mut out: ServiceReader, waiting: Waiting) {
    while let Ok(n) = out.read_u32().await {
        let n = n as usize;
        if n > FRAME {
            break;
        }
        let mut b = vec![0; n];
        if out.read_exact(&mut b).await.is_err() {
            break;
        }
        let Ok(mut v) = serde_json::from_slice::<Value>(&b) else {
            break;
        };
        let to = v
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|id| lock(&waiting).as_mut().and_then(|w| w.remove(&id)));
        if let Some(to) = to {
            let _ = to.send(v["answer"].take());
        }
    }
    // Everybody who still waits hears that it is over.
    lock(&waiting).take();
}

fn tool(java_home: &Path, name: &str) -> PathBuf {
    let ext = if cfg!(windows) { ".exe" } else { "" };
    java_home.join("bin").join(format!("{name}{ext}"))
}

/// The folder with the compiled helper; compiles it when this version was not.
async fn compiled(ctx: &ModuleContext, java_home: &Path) -> R<PathBuf> {
    let mut h = sha1_smol::Sha1::new();
    h.update(SOURCE.as_bytes());
    let key = h.digest().to_string();
    let dir = ctx
        .data_dir("cache")
        .ok_or_else(|| fail("the host has no cache directory"))?
        .join("db");
    let done = dir.join(&key);
    if done.join("Helper.class").is_file() {
        return Ok(done);
    }
    // Compiled beside it and moved, so that a half one is never used.
    let work = dir.join(format!("{key}.{}", std::process::id()));
    let src = work.join("Helper.java");
    std::fs::create_dir_all(&work).map_err(|e| fail(format!("{}: {e}", work.display())))?;
    std::fs::write(&src, SOURCE).map_err(|e| fail(format!("{}: {e}", src.display())))?;
    let done_by = ctx
        .run_job(JobSpec {
            name: "databases-compile".to_owned(),
            program: tool(java_home, "javac"),
            args: vec![
                "-J-Xmx128m".to_owned(),
                "--release".to_owned(),
                "11".to_owned(),
                "-encoding".to_owned(),
                "UTF-8".to_owned(),
                "-d".to_owned(),
                work.to_string_lossy().into_owned(),
                src.to_string_lossy().into_owned(),
            ],
            cwd: None,
            env: std::collections::BTreeMap::new(),
            timeout_ms: 60_000,
            memory_bytes: Some(512 << 20),
            tail_lines: 10,
        })
        .await?;
    if !done_by.success() {
        let _ = std::fs::remove_dir_all(&work);
        return Err(fail(format!(
            "the database helper could not be compiled with {}: {}",
            java_home.display(),
            done_by.output.join("\n")
        )));
    }
    let _ = std::fs::remove_file(&src);
    if std::fs::rename(&work, &done).is_err() {
        let _ = std::fs::remove_dir_all(&work);
    }
    if !done.join("Helper.class").is_file() {
        return Err(fail(format!("{} could not be written", done.display())));
    }
    // Those of older versions of the IDE.
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if e.path() != done {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    Ok(done)
}

/// Files of a class path that a driver needs: its own and what it logs with.
/// An address nobody knows gets all of them.
pub(crate) fn driver_jars(classpath: &[PathBuf], jar: Option<&str>) -> Vec<PathBuf> {
    let is = |p: &Path, start: &str| {
        p.extension().is_some_and(|e| e == "jar")
            && p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(start))
    };
    let Some(jar) = jar else {
        return classpath.iter().filter(|p| is(p, "")).cloned().collect();
    };
    let mut own: Vec<PathBuf> = classpath.iter().filter(|p| is(p, jar)).cloned().collect();
    if !own.is_empty() {
        own.extend(classpath.iter().filter(|p| is(p, "slf4j-api-")).cloned());
    }
    own
}

/// The newest jar of a library in the folders where Maven and Gradle keep
/// what they downloaded.
pub(crate) fn downloaded(home: &Path, (group, artifact): (&str, &str)) -> Option<PathBuf> {
    let mut all: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    let maven = home
        .join(".m2/repository")
        .join(group.replace('.', "/"))
        .join(artifact);
    let gradle = home
        .join(".gradle/caches/modules-2/files-2.1")
        .join(group)
        .join(artifact);
    let list = |d: &Path| {
        std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect::<Vec<_>>()
    };
    for (base, deep) in [(maven, false), (gradle, true)] {
        for v in list(&base) {
            let version = v
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let want = format!("{artifact}-{version}.jar");
            let places = if deep { list(&v) } else { vec![v.clone()] };
            if let Some(f) = places.iter().map(|p| p.join(&want)).find(|p| p.is_file()) {
                all.push((mod_toolchains::jdk::version_parts(&version), f));
            }
        }
    }
    all.sort();
    all.pop().map(|(_, f)| f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_driver_is_found_on_the_class_path_and_among_downloads() {
        let cp: Vec<PathBuf> = [
            "/a/classes",
            "/r/h2-2.3.232.jar",
            "/r/slf4j-api-2.0.jar",
            "/r/x.jar",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(driver_jars(&cp, Some("h2-")).len(), 2);
        assert!(driver_jars(&cp, Some("ojdbc")).is_empty());
        assert_eq!(driver_jars(&cp, None).len(), 3);

        let d = tempfile::tempdir().unwrap();
        for f in [
            ".m2/repository/com/h2database/h2/2.2.224/h2-2.2.224.jar",
            ".gradle/caches/modules-2/files-2.1/com.h2database/h2/2.10.1/abc/h2-2.10.1.jar",
        ] {
            let f = d.path().join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        let best = downloaded(d.path(), ("com.h2database", "h2")).unwrap();
        assert!(best.ends_with("h2-2.10.1.jar"));
        assert!(downloaded(d.path(), ("org.postgresql", "postgresql")).is_none());
    }
}
