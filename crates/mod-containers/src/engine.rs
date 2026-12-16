//! Finding, connecting to, starting and stopping a container engine.
//!
//! Any engine that serves the Docker Engine API works. The order tried is:
//! the `containers.engine` setting, `CONTAINER_HOST` / `DOCKER_HOST`, then
//! the usual sockets and pipes for this platform (Podman before Docker).
//! Docker Desktop's socket is only one candidate among many and never
//! assumed. When nothing answers, the engine (or its VM) is started on
//! demand as `containers.vm` says, and stopped again once no containers
//! have run for `containers.idle_stop_seconds`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bollard::Docker;
use plugin_sdk::{JobSpec, ModuleContext, ServiceSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Setting: the engine to use (a host string or `{host, tls}`).
pub const ENGINE: &str = "containers.engine";
/// Setting: how to start an engine when none answers.
pub const VM: &str = "containers.vm";
/// Setting: start the engine on demand (default true).
pub const AUTO_START: &str = "containers.auto_start_engine";
/// Setting: stop an engine we started after this many idle seconds
/// (default 300, 0 keeps it running).
pub const IDLE_STOP: &str = "containers.idle_stop_seconds";

/// Seconds a request may take before it is given up.
const REQUEST_TIMEOUT: u64 = 120;

/// Client certificates for a remote engine over TLS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// The CA that signed the engine's certificate (a corporate CA works).
    pub ca: PathBuf,
    pub cert: PathBuf,
    pub key: PathBuf,
}

/// Where an engine may be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// `unix:///…`, `npipe:////./pipe/…`, `tcp://host:port`.
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    /// Why it is a candidate: `setting`, `env`, `podman`, `docker`, …
    pub source: String,
}

/// An engine that answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub host: String,
    pub source: String,
    /// `podman`, `docker` or `unknown`.
    pub kind: String,
    pub version: String,
    pub api: String,
    pub os: String,
    pub arch: String,
    /// It runs on this machine (a socket or pipe, or a loopback address).
    pub local: bool,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn unix(p: &Path) -> String {
    format!("unix://{}", p.display())
}

/// The setting's engine, if one is set.
///
/// # Errors
/// A malformed setting.
pub fn configured(setting: Option<&Value>) -> Result<Option<Candidate>, String> {
    match setting {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(Candidate {
            host: s.trim().to_owned(),
            tls: None,
            source: "setting".to_owned(),
        })),
        Some(v @ Value::Object(_)) => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct S {
                host: String,
                #[serde(default)]
                tls: Option<Tls>,
            }
            let s: S = serde_json::from_value(v.clone())
                .map_err(|e| format!("{ENGINE} is not valid: {e}"))?;
            Ok(Some(Candidate {
                host: s.host,
                tls: s.tls,
                source: "setting".to_owned(),
            }))
        }
        Some(_) => Err(format!("{ENGINE} must be a host or {{host, tls}}")),
    }
}

/// Every place to look, in order, without duplicates.
#[must_use]
pub fn candidates(setting: Option<&Value>, extra: &[Candidate]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    if let Ok(Some(c)) = configured(setting) {
        out.push(c);
    }
    let mut push = |host: String, source: &str| {
        if !out.iter().any(|c| c.host == host) {
            out.push(Candidate {
                host,
                tls: None,
                source: source.to_owned(),
            });
        }
    };
    for c in extra {
        push(c.host.clone(), &c.source);
    }
    for var in ["CONTAINER_HOST", "DOCKER_HOST"] {
        if let Ok(h) = std::env::var(var)
            && !h.trim().is_empty()
        {
            push(h.trim().to_owned(), "env");
        }
    }
    let home = home();
    if cfg!(windows) {
        push(
            "npipe:////./pipe/podman-machine-default".to_owned(),
            "podman",
        );
        push("npipe:////./pipe/docker_engine".to_owned(), "docker");
    } else {
        if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            push(unix(&run.join("podman/podman.sock")), "podman");
        }
        if cfg!(target_os = "macos")
            && let Some(h) = &home
        {
            push(unix(&h.join(".colima/default/docker.sock")), "colima");
            push(
                unix(&h.join(".local/share/containers/podman/machine/podman.sock")),
                "podman",
            );
            push(unix(&h.join(".orbstack/run/docker.sock")), "orbstack");
            push(unix(&h.join(".rd/docker.sock")), "rancher-desktop");
        }
        push("unix:///run/podman/podman.sock".to_owned(), "podman");
        push("unix:///var/run/docker.sock".to_owned(), "docker");
        if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            push(unix(&run.join("docker.sock")), "docker");
        }
    }
    out
}

/// A client for `c`. Nothing is contacted yet.
///
/// # Errors
/// An address that cannot be used.
pub fn client(c: &Candidate) -> Result<Docker, String> {
    let v = bollard::API_DEFAULT_VERSION;
    let h = c.host.as_str();
    let r = if let Some(path) = h.strip_prefix("unix://") {
        if cfg!(windows) {
            return Err(format!("{h}: Unix sockets are not used on Windows"));
        }
        Docker::connect_with_unix(path, REQUEST_TIMEOUT, v)
    } else if h.starts_with("npipe://") {
        #[cfg(windows)]
        {
            Docker::connect_with_named_pipe(h, REQUEST_TIMEOUT, v)
        }
        #[cfg(not(windows))]
        {
            return Err(format!("{h}: named pipes exist only on Windows"));
        }
    } else if h.starts_with("tcp://") || h.starts_with("http://") || h.starts_with("https://") {
        match &c.tls {
            Some(t) => {
                for p in [&t.ca, &t.cert, &t.key] {
                    if !p.is_file() {
                        return Err(format!("{h}: TLS file {} not found", p.display()));
                    }
                }
                Docker::connect_with_ssl(h, &t.key, &t.cert, &t.ca, REQUEST_TIMEOUT, v)
            }
            None if h.starts_with("https://") => {
                return Err(format!(
                    "{h}: an https engine needs tls {{ca, cert, key}} in {ENGINE}"
                ));
            }
            None => Docker::connect_with_http(h, REQUEST_TIMEOUT, v),
        }
    } else if h.starts_with("ssh://") {
        return Err(format!(
            "{h}: SSH engines are not supported yet; use TLS, or forward the socket"
        ));
    } else {
        return Err(format!("{h}: unknown engine address"));
    };
    r.map_err(|e| format!("{h}: {}", chain(&e)))
}

/// Whether the address is on this machine.
#[must_use]
pub fn is_local(host: &str) -> bool {
    if host.starts_with("unix://") || host.starts_with("npipe://") {
        return true;
    }
    let rest = host.split("://").nth(1).unwrap_or(host);
    let name = rest.rsplit_once(':').map_or(rest, |(n, _)| n);
    matches!(
        name.trim_matches(['[', ']']),
        "localhost" | "127.0.0.1" | "::1"
    )
}

/// An error with its causes, which carry the useful part (a TLS failure
/// sits several levels below "client error").
#[must_use]
pub fn chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(c) = cur {
        let t = c.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        cur = c.source();
    }
    out
}

/// Connects, agrees on an API version and reads what the engine is.
///
/// # Errors
/// It does not answer within `timeout`.
pub async fn probe(c: &Candidate, timeout: Duration) -> Result<(Docker, Found), String> {
    let d = client(c)?.with_timeout(timeout);
    let d = tokio::time::timeout(timeout, d.negotiate_version())
        .await
        .map_err(|_| format!("{}: no answer within {} ms", c.host, timeout.as_millis()))?
        .map_err(|e| format!("{}: {}", c.host, chain(&e)))?;
    let v = d
        .version()
        .await
        .map_err(|e| format!("{}: {}", c.host, chain(&e)))?;
    let podman = v
        .components
        .as_ref()
        .is_some_and(|cs| cs.iter().any(|x| x.name.to_lowercase().contains("podman")));
    let kind = if podman {
        "podman"
    } else if v.version.is_some() {
        "docker"
    } else {
        "unknown"
    };
    let found = Found {
        host: c.host.clone(),
        source: c.source.clone(),
        kind: kind.to_owned(),
        version: v.version.unwrap_or_default(),
        api: v.api_version.unwrap_or_default(),
        os: v.os.unwrap_or_default(),
        arch: v.arch.unwrap_or_default(),
        local: is_local(&c.host),
    };
    Ok((d.with_timeout(Duration::from_secs(REQUEST_TIMEOUT)), found))
}

// ------------------------------------------------------------------- VM

/// How an engine is started when none answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VmKind {
    /// Pick from what is installed: Podman's service on Linux, a Podman
    /// machine on macOS and Windows (WSL2 on Windows), Colima on macOS.
    #[default]
    Auto,
    /// `podman machine start` / `stop` (WSL2 or Hyper-V on Windows, a
    /// lightweight VM on macOS).
    PodmanMachine,
    /// `colima start` / `stop` (macOS, Linux).
    Colima,
    /// A supervised `podman system service` (Linux, rootless).
    PodmanService,
    /// Docker Engine inside a WSL2 distribution (Windows), without Docker
    /// Desktop.
    Wsl,
    /// The user's own start and stop commands.
    Command,
    /// Never start anything.
    None,
}

/// The `containers.vm` setting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VmConfig {
    #[serde(default)]
    pub kind: VmKind,
    /// The machine, profile or WSL distribution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
    /// For `command`: the start command and arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start: Vec<String>,
    /// For `command`: the stop command and arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    /// Where the started engine answers (defaults per kind).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// How long starting may take (default 180 s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl VmConfig {
    /// Reads the setting.
    ///
    /// # Errors
    /// A malformed setting.
    pub fn from_setting(v: Option<&Value>) -> Result<Self, String> {
        match v {
            None | Some(Value::Null) => Ok(Self::default()),
            Some(Value::String(k)) => serde_json::from_value(json!({ "kind": k }))
                .map_err(|e| format!("{VM} is not valid: {e}")),
            Some(v) => {
                serde_json::from_value(v.clone()).map_err(|e| format!("{VM} is not valid: {e}"))
            }
        }
    }
}

/// Finds an executable on `PATH`.
#[must_use]
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_owned())
            .split(';')
            .map(str::to_lowercase)
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path) {
        for e in &exts {
            let p = dir.join(format!("{name}{e}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// The concrete way an engine will be started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub kind: VmKind,
    /// A one-off command that brings the engine up and returns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_job: Option<Vec<String>>,
    /// A process that is the engine while it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_job: Option<Vec<String>>,
    /// Where it answers once up; `None` asks the machine afterwards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

/// Turns the setting into a plan. `socket_dir` is where a supervised
/// engine puts its socket.
///
/// # Errors
/// Nothing usable is installed, or the setting is incomplete.
pub fn plan(cfg: &VmConfig, socket_dir: &Path) -> Result<Plan, String> {
    let kind = match cfg.kind {
        VmKind::Auto => {
            if cfg!(target_os = "linux") && which("podman").is_some() {
                VmKind::PodmanService
            } else if !cfg!(target_os = "linux") && which("podman").is_some() {
                VmKind::PodmanMachine
            } else if cfg!(target_os = "macos") && which("colima").is_some() {
                VmKind::Colima
            } else {
                return Err(
                    "no container engine answers and none is installed to start; \
                     run containers.engine.setup for the steps on this machine"
                        .to_owned(),
                );
            }
        }
        ref k => k.clone(),
    };
    let name = cfg.name.clone();
    let mut p = Plan {
        kind: kind.clone(),
        start_job: None,
        service: None,
        stop_job: None,
        host: cfg.host.clone(),
    };
    match kind {
        VmKind::PodmanService => {
            let sock = socket_dir.join("podman.sock");
            let h = unix(&sock);
            p.service = Some(vec![
                "podman".to_owned(),
                "system".to_owned(),
                "service".to_owned(),
                "--time=0".to_owned(),
                h.clone(),
            ]);
            p.host.get_or_insert(h);
        }
        VmKind::PodmanMachine => {
            let mut start = s(&["podman", "machine", "start"]);
            let mut stop = s(&["podman", "machine", "stop"]);
            if let Some(n) = &name {
                start.push(n.clone());
                stop.push(n.clone());
            }
            p.start_job = Some(start);
            p.stop_job = Some(stop);
        }
        VmKind::Colima => {
            let mut start = s(&["colima", "start"]);
            let mut stop = s(&["colima", "stop"]);
            if let Some(n) = &name {
                start.extend(["--profile".to_owned(), n.clone()]);
                stop.extend(["--profile".to_owned(), n.clone()]);
            }
            if let Some(c) = cfg.cpus {
                start.extend(["--cpu".to_owned(), c.to_string()]);
            }
            if let Some(m) = cfg.memory_mb {
                // Colima takes GiB.
                start.extend(["--memory".to_owned(), m.div_ceil(1024).max(1).to_string()]);
            }
            p.start_job = Some(start);
            p.stop_job = Some(stop);
            if p.host.is_none()
                && let Some(h) = home()
            {
                p.host = Some(unix(
                    &h.join(".colima")
                        .join(name.as_deref().unwrap_or("default"))
                        .join("docker.sock"),
                ));
            }
        }
        VmKind::Wsl => {
            let distro = name.ok_or("containers.vm kind wsl needs the distribution's name")?;
            // dockerd runs as long as this process does; WSL2 forwards the
            // loopback port to Windows.
            p.service = Some(vec![
                "wsl.exe".to_owned(),
                "-d".to_owned(),
                distro,
                "-u".to_owned(),
                "root".to_owned(),
                "--".to_owned(),
                "dockerd".to_owned(),
                "-H".to_owned(),
                "unix:///var/run/docker.sock".to_owned(),
                "-H".to_owned(),
                "tcp://127.0.0.1:2375".to_owned(),
            ]);
            p.host
                .get_or_insert_with(|| "tcp://127.0.0.1:2375".to_owned());
        }
        VmKind::Command => {
            if cfg.start.is_empty() {
                return Err("containers.vm kind command needs a start command".to_owned());
            }
            if p.host.is_none() {
                return Err("containers.vm kind command needs the host it answers on".to_owned());
            }
            p.start_job = Some(cfg.start.clone());
            if !cfg.stop.is_empty() {
                p.stop_job = Some(cfg.stop.clone());
            }
        }
        VmKind::None => {
            return Err(
                "no container engine answers, and containers.vm says not to start one".to_owned(),
            );
        }
        VmKind::Auto => return Err("unreachable".to_owned()),
    }
    Ok(p)
}

/// Service name used for a supervised engine.
pub const SERVICE: &str = "container-engine";

fn job(name: &str, argv: &[String], timeout_ms: u64) -> Result<JobSpec, String> {
    let (prog, args) = argv.split_first().ok_or("an empty command")?;
    let program = if Path::new(prog).is_absolute() {
        PathBuf::from(prog)
    } else {
        which(prog).ok_or_else(|| format!("`{prog}` is not installed (not on PATH)"))?
    };
    Ok(JobSpec {
        name: name.to_owned(),
        program,
        args: args.to_vec(),
        timeout_ms,
        // A VM's own memory is set by its tool, not by a cap on the tool.
        memory_bytes: None,
        tail_lines: 30,
        ..JobSpec::default()
    })
}

/// Asks Podman where a machine's socket is.
async fn podman_machine_host(ctx: &ModuleContext, name: Option<&str>) -> Option<String> {
    let mut argv = s(&[
        "podman",
        "machine",
        "inspect",
        "--format",
        "{{.ConnectionInfo.PodmanSocket.Path}}",
    ]);
    if cfg!(windows) {
        argv = s(&[
            "podman",
            "machine",
            "inspect",
            "--format",
            "{{.ConnectionInfo.PodmanPipe.Path}}",
        ]);
    }
    if let Some(n) = name {
        argv.push(n.to_owned());
    }
    let r = ctx
        .run_job(job("podman-machine-inspect", &argv, 30_000).ok()?)
        .await
        .ok()?;
    let line = r
        .output
        .iter()
        .rev()
        .find(|l| !l.trim().is_empty())?
        .trim()
        .to_owned();
    if line.is_empty() || line.contains("<no value>") {
        return None;
    }
    Some(if cfg!(windows) {
        format!("npipe://{}", line.replace('\\', "/"))
    } else {
        format!("unix://{line}")
    })
}

/// Starts an engine per `p` and waits until it answers.
///
/// # Errors
/// The start command fails, or the engine does not answer in time.
pub async fn start(
    ctx: &ModuleContext,
    p: &Plan,
    cfg: &VmConfig,
) -> Result<(Docker, Found), String> {
    let timeout = Duration::from_millis(cfg.timeout_ms.unwrap_or(180_000));
    if let Some(argv) = &p.start_job {
        let r = ctx
            .run_job(job(
                "container-engine-start",
                argv,
                u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
            )?)
            .await
            .map_err(|e| e.to_string())?;
        if !r.success() {
            let tail = r
                .output
                .iter()
                .rev()
                .take(5)
                .rev()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let already = tail.to_lowercase().contains("already running");
            if !already {
                return Err(format!(
                    "starting the engine failed ({}):\n{tail}",
                    argv.join(" ")
                ));
            }
        }
    }
    if let Some(argv) = &p.service {
        let (prog, args) = argv.split_first().ok_or("an empty command")?;
        let program =
            which(prog).ok_or_else(|| format!("`{prog}` is not installed (not on PATH)"))?;
        if let Some(h) = &p.host
            && let Some(path) = h.strip_prefix("unix://")
        {
            if let Some(dir) = Path::new(path).parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            // A socket left by an earlier run would answer nothing.
            let _ = std::fs::remove_file(path);
        }
        if !ctx.service_alive(SERVICE) {
            ctx.spawn_service(ServiceSpec {
                name: SERVICE.to_owned(),
                program,
                args: args.to_vec(),
                memory_bytes: None,
                log_lines: 200,
                ..ServiceSpec::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    let host = match &p.host {
        Some(h) => h.clone(),
        None if p.kind == VmKind::PodmanMachine => podman_machine_host(ctx, cfg.name.as_deref())
            .await
            .ok_or("the Podman machine started but did not say where its socket is")?,
        None => return Err("the engine's address is unknown; set containers.vm.host".to_owned()),
    };
    let c = Candidate {
        host,
        tls: None,
        source: format!("started ({})", kind_name(&p.kind)),
    };
    let began = Instant::now();
    let mut last = String::new();
    while began.elapsed() < timeout {
        match probe(&c, Duration::from_secs(5)).await {
            Ok(x) => return Ok(x),
            Err(e) => last = e,
        }
        if p.service.is_some() && !ctx.service_alive(SERVICE) {
            let logs = ctx.service_logs(SERVICE, 10).join("\n");
            return Err(format!("the engine exited while starting:\n{logs}"));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err(format!(
        "the engine did not answer within {} s: {last}",
        timeout.as_secs()
    ))
}

/// Stops an engine we started.
///
/// # Errors
/// The stop command fails.
pub async fn stop(ctx: &ModuleContext, p: &Plan) -> Result<(), String> {
    if p.service.is_some() && ctx.service_alive(SERVICE) {
        ctx.stop_service(SERVICE, 10_000)
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Some(argv) = &p.stop_job {
        let r = ctx
            .run_job(job("container-engine-stop", argv, 120_000)?)
            .await
            .map_err(|e| e.to_string())?;
        if !r.success() {
            return Err(format!(
                "stopping the engine failed ({}): {}",
                argv.join(" "),
                r.output.join("\n")
            ));
        }
    }
    Ok(())
}

/// A short name for a kind.
#[must_use]
pub fn kind_name(k: &VmKind) -> &'static str {
    match k {
        VmKind::Auto => "auto",
        VmKind::PodmanMachine => "podman-machine",
        VmKind::Colima => "colima",
        VmKind::PodmanService => "podman-service",
        VmKind::Wsl => "wsl",
        VmKind::Command => "command",
        VmKind::None => "none",
    }
}

// --------------------------------------------------------------- setup

/// What is installed here and how to get an engine without Docker Desktop.
#[must_use]
pub fn setup() -> Value {
    let tools: serde_json::Map<String, Value> = ["podman", "colima", "docker", "wsl", "limactl"]
        .iter()
        .map(|t| {
            (
                (*t).to_owned(),
                which(t).map_or(Value::Null, |p| json!(p.display().to_string())),
            )
        })
        .collect();
    let has = |t: &str| tools.get(t).is_some_and(|v| !v.is_null());
    let (platform, steps, setting): (&str, Vec<&str>, Value) = if cfg!(windows) {
        (
            "windows",
            if has("podman") {
                vec![
                    "Podman is installed. Run `podman machine init` once (it uses WSL2).",
                    "The IDE then starts the machine when a container is needed and stops it when none run.",
                ]
            } else {
                vec![
                    "Turn on WSL2: run `wsl --install` in an administrator terminal and restart.",
                    "Install Podman for Windows (winget install RedHat.Podman), then run `podman machine init`.",
                    "Or install Docker Engine inside a WSL2 distribution and set containers.vm to {kind: wsl, name: <distribution>}.",
                    "Docker Desktop is not needed.",
                ]
            },
            if has("podman") {
                json!({"kind": "podman-machine"})
            } else {
                json!({"kind": "wsl", "name": "Ubuntu"})
            },
        )
    } else if cfg!(target_os = "macos") {
        (
            "macos",
            if has("podman") || has("colima") {
                vec!["An engine tool is installed; the IDE starts its VM on demand."]
            } else {
                vec![
                    "Install Colima (brew install colima docker) or Podman (brew install podman, then podman machine init).",
                    "The IDE starts the VM when a container is needed and stops it when none run.",
                ]
            },
            if has("colima") {
                json!({"kind": "colima", "cpus": 2, "memory_mb": 2048})
            } else {
                json!({"kind": "podman-machine"})
            },
        )
    } else {
        (
            "linux",
            if has("podman") {
                vec![
                    "Podman is installed; the IDE runs its rootless service on demand. No VM is needed.",
                ]
            } else {
                vec![
                    "Install Podman from your distribution (apt install podman, dnf install podman).",
                    "Or use Docker Engine; the IDE finds /var/run/docker.sock if your user may use it.",
                ]
            },
            json!({"kind": "podman-service"}),
        )
    };
    json!({
        "platform": platform,
        "installed": tools,
        "steps": steps,
        "suggested": {VM: setting},
        "remote": {
            "when": "No local virtualization (a VDI or locked-down machine).",
            "how": "Point containers.engine at a team engine: {host: \"tcp://engine.example:2376\", tls: {ca, cert, key}}. Ports then publish on that engine's host, not on loopback.",
        },
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn candidate_order_and_setting() {
        let c = candidates(
            Some(
                &json!({"host": "tcp://engine:2376", "tls": {"ca": "/a", "cert": "/b", "key": "/c"}}),
            ),
            &[],
        );
        assert_eq!(c[0].host, "tcp://engine:2376");
        assert_eq!(c[0].source, "setting");
        assert!(c[0].tls.is_some());
        if !cfg!(windows) {
            assert!(c.iter().any(|x| x.host == "unix:///var/run/docker.sock"));
            let podman = c.iter().position(|x| x.host.contains("podman")).unwrap();
            let docker = c
                .iter()
                .position(|x| x.host == "unix:///var/run/docker.sock")
                .unwrap();
            assert!(podman < docker, "Podman is tried before Docker");
        }
        assert!(configured(Some(&json!(5))).is_err());
        assert_eq!(configured(Some(&json!(""))).unwrap(), None);
    }

    #[test]
    fn locality() {
        assert!(is_local("unix:///run/x.sock"));
        assert!(is_local("tcp://127.0.0.1:2375"));
        assert!(is_local("tcp://localhost:2375"));
        assert!(!is_local("tcp://engine.corp:2376"));
    }

    #[test]
    fn plans() {
        let dir = Path::new("/tmp/sock");
        let p = plan(
            &VmConfig {
                kind: VmKind::PodmanService,
                ..VmConfig::default()
            },
            dir,
        )
        .unwrap();
        assert_eq!(p.host.as_deref(), Some("unix:///tmp/sock/podman.sock"));
        assert_eq!(p.service.as_ref().unwrap()[0], "podman");
        let p = plan(
            &VmConfig {
                kind: VmKind::Colima,
                name: Some("dev".into()),
                cpus: Some(2),
                memory_mb: Some(1500),
                ..VmConfig::default()
            },
            dir,
        )
        .unwrap();
        let start = p.start_job.unwrap();
        assert!(start.windows(2).any(|w| w == ["--memory", "2"]));
        assert!(start.windows(2).any(|w| w == ["--profile", "dev"]));
        assert!(
            plan(
                &VmConfig {
                    kind: VmKind::Command,
                    ..VmConfig::default()
                },
                dir
            )
            .is_err()
        );
        assert!(
            plan(
                &VmConfig {
                    kind: VmKind::Wsl,
                    ..VmConfig::default()
                },
                dir
            )
            .is_err()
        );
        let p = plan(
            &VmConfig {
                kind: VmKind::Wsl,
                name: Some("Ubuntu".into()),
                ..VmConfig::default()
            },
            dir,
        )
        .unwrap();
        assert_eq!(p.host.as_deref(), Some("tcp://127.0.0.1:2375"));
        assert!(
            plan(
                &VmConfig {
                    kind: VmKind::None,
                    ..VmConfig::default()
                },
                dir
            )
            .is_err()
        );
        assert_eq!(
            VmConfig::from_setting(Some(&json!("colima"))).unwrap().kind,
            VmKind::Colima
        );
    }

    #[test]
    fn setup_lists_tools() {
        let v = setup();
        assert!(v["installed"].get("podman").is_some());
        assert!(v["steps"].as_array().is_some_and(|s| !s.is_empty()));
    }
}
