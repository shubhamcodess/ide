//! A local single-node Kafka broker in KRaft mode (no ZooKeeper), run
//! under the host's supervisor (northstar §13).
//!
//! The broker comes from an Apache Kafka distribution the user already has
//! (`kafka.broker.home`) or one downloaded from a URL and checksum they
//! configure (`kafka.broker.download`); no version is pinned here. It runs
//! with a small heap and the serial collector, binds to 127.0.0.1 only,
//! keeps its data between starts, and is registered as the cluster
//! `local`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use plugin_sdk::{JobSpec, ModuleContext, ServiceSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::{R, fail};

pub const HOME_SETTING: &str = "kafka.broker.home";
pub const DOWNLOAD_SETTING: &str = "kafka.broker.download";
pub const JAVA_SETTING: &str = "kafka.broker.java";
pub const HEAP_SETTING: &str = "kafka.broker.heap_mb";
const SERVICE: &str = "kafka-broker";
const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;
const LOG_LINES: usize = 2_000;

/// A distribution to download.
#[derive(Debug, Clone, Deserialize)]
pub struct Download {
    pub version: String,
    pub url: String,
    /// SHA-256, or the SHA-512 that Apache publishes beside its archives
    /// (`sha512` is read as well).
    #[serde(alias = "sha512")]
    pub sha256: String,
}

/// Reads and checks `kafka.broker.download`.
///
/// # Errors
/// A malformed setting.
pub fn download(v: &Value) -> Result<Download, String> {
    let d: Download =
        serde_json::from_value(v.clone()).map_err(|e| format!("{DOWNLOAD_SETTING}: {e}"))?;
    let ok_version = !d.version.is_empty()
        && d.version.len() <= 40
        && d.version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !ok_version {
        return Err(format!("{DOWNLOAD_SETTING}: version should be like 3.9.1"));
    }
    if !d.url.starts_with("https://") {
        return Err(format!("{DOWNLOAD_SETTING}: url should be https://"));
    }
    if core_fetch::Format::of(d.url.split(['?', '#']).next().unwrap_or("")).is_none() {
        return Err(format!(
            "{DOWNLOAD_SETTING}: url should end in .tgz, .tar.gz or .zip"
        ));
    }
    // Published ones stand in groups of digits, after the name of the file.
    let sum: String = d
        .sha256
        .rsplit(':')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect::<String>()
        .to_lowercase();
    if !core_fetch::is_sha256(&sum) && !core_fetch::is_sha512(&sum) {
        return Err(format!(
            "{DOWNLOAD_SETTING}: the checksum should be 64 (SHA-256) or 128 (SHA-512) hex digits"
        ));
    }
    Ok(Download { sha256: sum, ..d })
}

/// Whether a directory is a Kafka distribution.
#[must_use]
pub fn usable(home: &Path) -> bool {
    std::fs::read_dir(home.join("libs")).is_ok_and(|rd| {
        rd.flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".jar"))
    })
}

#[derive(Debug, Clone)]
struct Running {
    port: u16,
    dir: PathBuf,
    home: PathBuf,
    started_ms: u64,
}

/// The broker's state.
#[derive(Debug, Default)]
pub struct Broker {
    running: Mutex<Option<Running>>,
    out: Arc<Mutex<VecDeque<String>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn free_port() -> R<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| fail(format!("no free port: {e}")))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| fail(e.to_string()))
}

fn cluster_id() -> String {
    // Kafka's Uuid text: 16 random bytes in URL-safe base64, no padding.
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        b.copy_from_slice(&u128::from(crate::now_ms()).to_le_bytes());
    }
    crate::base64::encode(&b)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn props(port: u16, controller: u16, data: &Path) -> String {
    let data = data.to_string_lossy().replace('\\', "/");
    format!(
        "process.roles=broker,controller
node.id=1
controller.quorum.voters=1@127.0.0.1:{controller}
listeners=PLAINTEXT://127.0.0.1:{port},CONTROLLER://127.0.0.1:{controller}
advertised.listeners=PLAINTEXT://127.0.0.1:{port}
controller.listener.names=CONTROLLER
listener.security.protocol.map=CONTROLLER:PLAINTEXT,PLAINTEXT:PLAINTEXT
inter.broker.listener.name=PLAINTEXT
log.dirs={data}
num.partitions=1
default.replication.factor=1
offsets.topic.replication.factor=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
share.coordinator.state.topic.replication.factor=1
share.coordinator.state.topic.min.isr=1
min.insync.replicas=1
auto.create.topics.enable=true
group.initial.rebalance.delay.ms=0
log.retention.hours=168
log.segment.bytes=67108864
num.network.threads=2
num.io.threads=2
background.threads=2
"
    )
}

impl Broker {
    fn home(ctx: &ModuleContext) -> R<PathBuf> {
        if let Some(h) = ctx
            .setting(HOME_SETTING)
            .and_then(|v| v.as_str().map(PathBuf::from))
        {
            if !usable(&h) {
                return Err(fail(format!(
                    "{} is not a Kafka distribution (no libs/*.jar)",
                    h.display()
                )));
            }
            return Ok(h);
        }
        if let (Some(v), Some(tc)) = (ctx.setting(DOWNLOAD_SETTING), ctx.data_dir("toolchains")) {
            let d = download(&v).map_err(fail)?;
            let dest = tc.join("kafka").join(&d.version);
            if usable(&dest) {
                return Ok(dest);
            }
            return Err(fail(format!(
                "Kafka {} is not installed yet: run kafka.broker.install",
                d.version
            )));
        }
        Err(fail(format!(
            "set {HOME_SETTING} to a Kafka distribution, or {DOWNLOAD_SETTING} to {{version, url, sha256}} of one to download"
        )))
    }

    /// Downloads and unpacks the configured distribution.
    pub async fn install(&self, ctx: &ModuleContext) -> R<Value> {
        let v = ctx.setting(DOWNLOAD_SETTING).ok_or_else(|| {
            fail(format!(
                "set {DOWNLOAD_SETTING} to {{version, url, sha256}} first"
            ))
        })?;
        let d = download(&v).map_err(fail)?;
        mod_toolchains::downloads_allowed(ctx)?;
        let tc = ctx
            .data_dir("toolchains")
            .ok_or_else(|| fail("no toolchains directory"))?;
        let dest = tc.join("kafka").join(&d.version);
        if usable(&dest) {
            return Ok(json!({"installed": false, "home": dest, "version": d.version}));
        }
        let name = d
            .url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("kafka.tgz")
            .to_owned();
        let format = core_fetch::Format::of(&name).ok_or_else(|| fail("unknown archive type"))?;
        let archive = tc.join(".downloads").join(&name);
        let allow = mod_toolchains::network_allow(ctx, &d.url);
        let fetcher = core_fetch::Fetcher::new(&mod_toolchains::user_agent());
        let (url, sha, d2) = (d.url.clone(), d.sha256.clone(), dest.clone());
        mod_toolchains::blocking(move || {
            let r = fetcher
                .download(&url, &archive, &sha, MAX_ARCHIVE, &allow)
                .and_then(|_| {
                    core_fetch::install(&archive, format, &d2, core_fetch::Limits::default())
                });
            let _ = std::fs::remove_file(&archive);
            r
        })
        .await?;
        if !usable(&dest) {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(fail(format!(
                "{name} is not a Kafka distribution; nothing was installed"
            )));
        }
        ctx.emit(
            "kafka.broker.installed",
            json!({"version": d.version, "home": dest, "sha256": d.sha256}),
        )?;
        Ok(json!({"installed": true, "home": dest, "version": d.version}))
    }

    fn java(ctx: &ModuleContext) -> R<PathBuf> {
        if let Some(j) = ctx
            .setting(JAVA_SETTING)
            .and_then(|v| v.as_str().map(PathBuf::from))
        {
            return Ok(j);
        }
        let probe = mod_toolchains::Probe::from_env();
        let probe = match ctx.data_dir("toolchains") {
            Some(t) => probe.with_managed(&t),
            None => probe,
        };
        let jdks = mod_toolchains::detect(&probe);
        let best = jdks
            .iter()
            .filter(|j| j.major >= 17)
            .max_by_key(|j| j.major)
            .ok_or_else(|| fail("the broker needs Java 17 or newer; none was found"))?;
        Ok(best
            .home
            .join("bin")
            .join(if cfg!(windows) { "java.exe" } else { "java" }))
    }

    /// Starts the broker (or says where it already runs).
    pub async fn start(&self, ctx: &ModuleContext, port: Option<u16>, fresh: bool) -> R<Value> {
        if let Some(r) = lock(&self.running).clone()
            && ctx.service_alive(SERVICE)
        {
            return Ok(
                json!({"started": false, "bootstrap": format!("127.0.0.1:{}", r.port), "home": r.home}),
            );
        }
        ctx.check_process()?;
        let home = Self::home(ctx)?;
        let java = Self::java(ctx)?;
        let cache = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("no cache directory"))?;
        let dir = cache.join("kafka").join("broker");
        let data = dir.join("data");
        if fresh {
            let _ = std::fs::remove_dir_all(&data);
        }
        for d in [&data, &dir.join("logs")] {
            std::fs::create_dir_all(d).map_err(|e| fail(format!("{}: {e}", d.display())))?;
        }
        let port = match port {
            Some(p) => p,
            None => free_port()?,
        };
        let controller = free_port()?;
        let conf = dir.join("server.properties");
        std::fs::write(&conf, props(port, controller, &data)).map_err(|e| fail(e.to_string()))?;
        let cp = format!(
            "{}{}*",
            home.join("libs").display(),
            std::path::MAIN_SEPARATOR
        );
        let heap = ctx
            .setting(HEAP_SETTING)
            .and_then(|v| v.as_u64())
            .unwrap_or(512)
            .clamp(128, 8192);
        if !data.join("meta.properties").exists() {
            let r = ctx
                .run_job(JobSpec {
                    name: "kafka-format".to_owned(),
                    program: java.clone(),
                    args: vec![
                        "-Xmx256m".to_owned(),
                        "-cp".to_owned(),
                        cp.clone(),
                        "kafka.tools.StorageTool".to_owned(),
                        "format".to_owned(),
                        "-t".to_owned(),
                        cluster_id(),
                        "-c".to_owned(),
                        conf.to_string_lossy().into_owned(),
                        "--ignore-formatted".to_owned(),
                    ],
                    cwd: Some(dir.clone()),
                    timeout_ms: 120_000,
                    // An address-space cap stops a JVM from starting (it
                    // reserves far more than it uses); -Xmx bounds the heap.
                    memory_bytes: None,
                    tail_lines: 30,
                    ..JobSpec::default()
                })
                .await?;
            if !r.success() {
                return Err(fail(format!(
                    "formatting the broker's storage failed:\n{}",
                    r.output.join("\n")
                )));
            }
        }
        let mut args = vec![
            format!("-Xms{}m", heap.min(256)),
            format!("-Xmx{heap}m"),
            "-XX:+UseSerialGC".to_owned(),
            "-XX:TieredStopAtLevel=1".to_owned(),
            "-Djava.awt.headless=true".to_owned(),
            format!("-Dkafka.logs.dir={}", dir.join("logs").display()),
        ];
        let l4j = home.join("config").join("log4j.properties");
        if l4j.exists() {
            args.push(format!("-Dlog4j.configuration=file:{}", l4j.display()));
        }
        let l4j2 = home.join("config").join("log4j2.yaml");
        if l4j2.exists() {
            args.push(format!("-Dlog4j2.configurationFile={}", l4j2.display()));
        }
        args.extend([
            "-cp".to_owned(),
            cp,
            "kafka.Kafka".to_owned(),
            conf.to_string_lossy().into_owned(),
        ]);
        let io = ctx
            .spawn_service(ServiceSpec {
                name: SERVICE.to_owned(),
                program: java,
                args,
                cwd: Some(dir.clone()),
                memory_bytes: None,
                log_lines: LOG_LINES,
                ..ServiceSpec::default()
            })
            .await?;
        let out = Arc::clone(&self.out);
        lock(&out).clear();
        let mut lines = BufReader::new(io.stdout).lines();
        tokio::spawn(async move {
            while let Ok(Some(l)) = lines.next_line().await {
                let mut o = lock(&out);
                if o.len() >= LOG_LINES {
                    o.pop_front();
                }
                o.push_back(l);
            }
        });
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_secs(90);
        loop {
            if !ctx.service_alive(SERVICE) {
                return Err(fail(format!(
                    "the broker stopped while starting:\n{}",
                    self.tail(ctx, 30).join("\n")
                )));
            }
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                break;
            }
            if Instant::now() >= deadline {
                let _ = ctx.stop_service(SERVICE, 0).await;
                return Err(fail(format!(
                    "the broker did not open port {port} in 90 s:\n{}",
                    self.tail(ctx, 30).join("\n")
                )));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        *lock(&self.running) = Some(Running {
            port,
            dir: dir.clone(),
            home: home.clone(),
            started_ms: crate::now_ms(),
        });
        Ok(json!({
            "started": true,
            "bootstrap": format!("127.0.0.1:{port}"),
            "home": home,
            "data": data,
            "heap_mb": heap,
            "ready_ms": u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
        }))
    }

    fn tail(&self, ctx: &ModuleContext, n: usize) -> Vec<String> {
        let o = lock(&self.out);
        let mut v: Vec<String> = o.iter().rev().take(n).rev().cloned().collect();
        v.extend(ctx.service_logs(SERVICE, n));
        v
    }

    /// Stops the broker.
    pub async fn stop(&self, ctx: &ModuleContext) -> R<Value> {
        let was = lock(&self.running).take();
        let alive = ctx.service_alive(SERVICE);
        if alive {
            // It ends when it is told to, not by itself: no wait before that.
            ctx.stop_service(SERVICE, 0).await?;
        }
        Ok(json!({"stopped": alive, "port": was.map(|r| r.port)}))
    }

    /// Whether it runs, and its recent output.
    pub fn status(&self, ctx: &ModuleContext, lines: usize) -> Value {
        let r = lock(&self.running).clone();
        let alive = ctx.service_alive(SERVICE);
        let ready = Self::home(ctx);
        json!({
            "usable": ready.is_ok(),
            "missing": ready.as_ref().err().map(ToString::to_string),
            "found": ready.ok(),
            "chosen_home": ctx.setting(HOME_SETTING),
            "download": ctx.setting(DOWNLOAD_SETTING),
            "running": alive && r.is_some(),
            "bootstrap": r.as_ref().map(|r| format!("127.0.0.1:{}", r.port)),
            "home": r.as_ref().map(|r| r.home.clone()),
            "dir": r.as_ref().map(|r| r.dir.clone()),
            "started_ms": r.as_ref().map(|r| r.started_ms),
            "output": self.tail(ctx, lines.min(LOG_LINES)),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn settings_and_config() {
        let ok = json!({"version": "3.9.1", "url": "https://mirror.example/kafka_2.13-3.9.1.tgz", "sha256": "A".repeat(64)});
        assert_eq!(download(&ok).unwrap().sha256, "a".repeat(64));
        // As it stands in a `.sha512` file beside the archive.
        let apache = json!({"version": "3.9.1", "url": "https://m/kafka.tgz",
            "sha512": format!("kafka.tgz: {}\n  {}", "0A1B ".repeat(16), "FFEE ".repeat(16))});
        assert_eq!(download(&apache).unwrap().sha256.len(), 128);
        for bad in [
            json!({"version": "../x", "url": "https://m/k.tgz", "sha256": "a".repeat(64)}),
            json!({"version": "1", "url": "http://m/k.tgz", "sha256": "a".repeat(64)}),
            json!({"version": "1", "url": "https://m/k.rpm", "sha256": "a".repeat(64)}),
            json!({"version": "1", "url": "https://m/k.tgz", "sha256": "abc"}),
        ] {
            assert!(download(&bad).is_err(), "{bad}");
        }
        let p = props(9092, 9093, Path::new("/tmp/d"));
        assert!(p.contains("listeners=PLAINTEXT://127.0.0.1:9092,CONTROLLER://127.0.0.1:9093"));
        assert!(p.contains("log.dirs=/tmp/d"));
        let id = cluster_id();
        assert_eq!(id.len(), 22);
        assert!(
            id.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
