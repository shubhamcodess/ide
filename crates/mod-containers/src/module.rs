//! Command handlers, the engine connection and the idle watcher.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bollard::Docker;
use bollard::auth::DockerCredentials;
use bollard::exec::{StartExecOptions, StartExecResults};
use bollard::query_parameters as q;
use futures_util::StreamExt;
use plugin_sdk::{ModuleContext, PluginError, Secret};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine::{self, Candidate, Found, Plan, VmConfig};
use crate::spec::{self, Defaults, LABEL, Spec};
use crate::{R, compose, fail, now_ms, params};

/// Setting: default memory cap per container in MB (0 = none).
const DEFAULT_MEMORY: &str = "containers.default_memory_mb";
/// Setting: default CPU cap per container.
const DEFAULT_CPUS: &str = "containers.default_cpus";
/// Setting: address published ports bind to.
const BIND: &str = "containers.bind_address";

struct Conn {
    docker: Docker,
    found: Found,
    /// Set when the IDE started this engine (it may then stop it).
    started: Option<Plan>,
}

#[derive(Default)]
pub(crate) struct Inner {
    conn: tokio::sync::Mutex<Option<Conn>>,
    ctx: Mutex<Option<ModuleContext>>,
    watcher: Mutex<Option<tokio::task::JoinHandle<()>>>,
    idle_since: Mutex<Option<Instant>>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn err(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> PluginError {
    let e: Box<dyn std::error::Error + Send + Sync> = e.into();
    fail(explain(&engine::chain(&*e)))
}

/// Turns engine errors into something to act on.
fn explain(e: &str) -> String {
    let l = e.to_lowercase();
    let hint = if l.contains("x509") || l.contains("certificate") {
        " (the engine does not trust the registry's certificate: behind a corporate proxy, add \
         the company CA to the engine, e.g. inside the Podman machine or Colima VM)"
    } else if l.contains("proxyconnect") || l.contains("proxy") {
        " (the engine's own proxy settings are used for pulls; containers.engine.info shows them)"
    } else if l.contains("i/o timeout") || l.contains("no such host") || l.contains("dial tcp") {
        " (the engine cannot reach the registry: check its proxy settings or network)"
    } else if l.contains("unauthorized") || l.contains("denied") {
        " (sign in with containers.registry.login)"
    } else if l.contains("port is already allocated") || l.contains("address already in use") {
        " (another process uses that host port; leave the host port out to get a free one)"
    } else if l.contains("permission denied") && l.contains("sock") {
        " (this user may not use that socket; rootless Podman avoids this)"
    } else {
        ""
    };
    format!("{e}{hint}")
}

pub(crate) fn activate(inner: &Arc<Inner>, ctx: &ModuleContext) {
    *lock(&inner.ctx) = Some(ctx.clone());
    let mut w = lock(&inner.watcher);
    if w.is_none()
        && let Ok(rt) = tokio::runtime::Handle::try_current()
    {
        let weak = Arc::downgrade(inner);
        *w = Some(rt.spawn(async move {
            loop {
                let Some(inner) = weak.upgrade() else { return };
                let pause = idle_tick(&inner).await;
                drop(inner);
                tokio::time::sleep(pause).await;
            }
        }));
    }
}

pub(crate) async fn deactivate(inner: &Arc<Inner>) {
    if let Some(h) = lock(&inner.watcher).take() {
        h.abort();
    }
    let ctx = lock(&inner.ctx).take();
    let mut g = inner.conn.lock().await;
    if let Some(c) = g.take()
        && let (Some(plan), Some(ctx)) = (c.started, ctx)
    {
        // An engine the IDE started goes down with it, unless containers
        // still run (they belong to the user now).
        if running_count(&c.docker).await.unwrap_or(1) == 0 {
            let _ = engine::stop(&ctx, &plan).await;
        }
    }
}

fn idle_seconds(ctx: &ModuleContext) -> u64 {
    ctx.setting(engine::IDLE_STOP)
        .and_then(|v| v.as_u64())
        .unwrap_or(300)
}

async fn running_count(d: &Docker) -> Result<usize, String> {
    let list = d
        .list_containers(Some(q::ListContainersOptions {
            all: false,
            ..Default::default()
        }))
        .await
        .map_err(|e| e.to_string())?;
    Ok(list.len())
}

/// One pass of the idle watcher; returns how long to wait.
async fn idle_tick(inner: &Arc<Inner>) -> Duration {
    let Some(ctx) = lock(&inner.ctx).clone() else {
        return Duration::from_secs(10);
    };
    let idle = idle_seconds(&ctx);
    let pause = Duration::from_millis((idle * 1000 / 4).clamp(200, 10_000));
    if idle == 0 {
        return Duration::from_secs(10);
    }
    let mut g = inner.conn.lock().await;
    let Some(c) = g.as_ref() else {
        return pause;
    };
    if c.started.is_none() {
        return pause;
    }
    match running_count(&c.docker).await {
        Ok(0) => {}
        Ok(_) => {
            *lock(&inner.idle_since) = None;
            return pause;
        }
        // The engine went away by itself.
        Err(_) => {
            *g = None;
            *lock(&inner.idle_since) = None;
            return pause;
        }
    }
    let since = *lock(&inner.idle_since).get_or_insert_with(Instant::now);
    if since.elapsed() < Duration::from_secs(idle) {
        return pause;
    }
    if let Some(c) = g.take()
        && let Some(plan) = &c.started
    {
        let r = engine::stop(&ctx, plan).await;
        let _ = ctx
            .record(
                "containers.engine.stopped",
                None,
                json!({
                    "host": c.found.host,
                    "reason": "idle",
                    "idle_seconds": idle,
                    "error": r.err(),
                    "at": now_ms(),
                }),
            )
            .await;
    }
    *lock(&inner.idle_since) = None;
    pause
}

/// The engine, found or (when allowed) started.
pub(crate) async fn connect(
    inner: &Inner,
    ctx: &ModuleContext,
    may_start: bool,
) -> R<(Docker, Found)> {
    let mut g = inner.conn.lock().await;
    if let Some(c) = g.as_ref() {
        if c.docker.ping().await.is_ok() {
            return Ok((c.docker.clone(), c.found.clone()));
        }
        *g = None;
    }
    let setting = ctx.setting(engine::ENGINE);
    let configured = engine::configured(setting.as_ref()).map_err(fail)?;
    let vm = VmConfig::from_setting(ctx.setting(engine::VM).as_ref()).map_err(fail)?;
    // An engine started earlier by the IDE answers where its plan says.
    let mut extra = Vec::new();
    if let Ok(p) = engine::plan(&vm, &socket_dir(ctx))
        && let Some(h) = p.host
    {
        extra.push(Candidate {
            host: h,
            tls: None,
            source: format!("vm ({})", engine::kind_name(&p.kind)),
        });
    }
    let explicit_vm = !matches!(vm.kind, engine::VmKind::Auto | engine::VmKind::None);
    let list = if configured.is_some() {
        // A configured engine is the only one used.
        engine::candidates(setting.as_ref(), &[])
            .into_iter()
            .take(1)
            .collect()
    } else if explicit_vm && !extra.is_empty() {
        // A chosen VM is the engine; another one lying around is not used.
        extra
    } else {
        engine::candidates(None, &extra)
    };
    let mut tried = Vec::new();
    for c in &list {
        if !engine::is_local(&c.host) {
            let target = c.host.split("://").nth(1).unwrap_or(&c.host);
            ctx.check_network(target)?;
        }
        if c.host.starts_with("unix://")
            && !std::path::Path::new(c.host.trim_start_matches("unix://")).exists()
        {
            continue;
        }
        match engine::probe(c, Duration::from_millis(2_500)).await {
            Ok((docker, found)) => {
                *g = Some(Conn {
                    docker: docker.clone(),
                    found: found.clone(),
                    started: None,
                });
                return Ok((docker, found));
            }
            Err(e) => tried.push(e),
        }
    }
    let auto = ctx
        .setting(engine::AUTO_START)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if configured.is_some() || !(may_start && auto) {
        let why = if tried.is_empty() {
            "no engine socket found".to_owned()
        } else {
            tried.join("; ")
        };
        return Err(fail(format!(
            "no container engine answers ({why}); containers.engine.start starts one, \
             containers.engine.setup shows how to get one"
        )));
    }
    ctx.check_process()?;
    let plan = engine::plan(&vm, &socket_dir(ctx)).map_err(fail)?;
    let began = Instant::now();
    let (docker, found) = engine::start(ctx, &plan, &vm).await.map_err(fail)?;
    ctx.record(
        "containers.engine.started",
        None,
        json!({
            "host": found.host,
            "kind": engine::kind_name(&plan.kind),
            "engine": found.kind,
            "version": found.version,
            "ms": u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
            "at": now_ms(),
        }),
    )
    .await?;
    *lock(&inner.idle_since) = None;
    *g = Some(Conn {
        docker: docker.clone(),
        found: found.clone(),
        started: Some(plan),
    });
    Ok((docker, found))
}

fn socket_dir(ctx: &ModuleContext) -> PathBuf {
    ctx.data_dir("cache")
        .unwrap_or_else(std::env::temp_dir)
        .join("containers")
}

fn defaults(ctx: &ModuleContext) -> Defaults {
    let d = Defaults::default();
    Defaults {
        memory_mb: ctx
            .setting(DEFAULT_MEMORY)
            .and_then(|v| v.as_u64())
            .unwrap_or(d.memory_mb),
        cpus: ctx
            .setting(DEFAULT_CPUS)
            .and_then(|v| v.as_f64())
            .unwrap_or(d.cpus),
        bind_address: ctx
            .setting(BIND)
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or(d.bind_address),
    }
}

pub(crate) async fn invoke(
    inner: &Arc<Inner>,
    ctx: &ModuleContext,
    command: &str,
    p: Value,
) -> R<Value> {
    match command {
        "containers.engines" => engines(inner, ctx).await,
        "containers.engine.info" => engine_info(inner, ctx, p).await,
        "containers.engine.setup" => Ok(engine::setup()),
        "containers.engine.start" => {
            let (_, found) = connect(inner, ctx, true).await?;
            let started = inner
                .conn
                .lock()
                .await
                .as_ref()
                .is_some_and(|c| c.started.is_some());
            Ok(json!({"engine": found, "started_by_ide": started}))
        }
        "containers.engine.stop" => engine_stop(inner, ctx, p).await,
        "containers.profile.save" => profile_save(ctx, p).await,
        "containers.profile.remove" => profile_remove(ctx, p).await,
        "containers.profile.list" => profile_list(ctx, p).await,
        "containers.profile.get" => {
            let w: Which = params(p)?;
            let name = w.name.ok_or_else(|| fail("name is required"))?;
            Ok(serde_json::to_value(load_profile(ctx, &w.ws, &name).await?).unwrap_or_default())
        }
        "containers.start" => start_cmd(inner, ctx, p).await,
        "containers.stop" => stop_cmd(inner, ctx, p, false).await,
        "containers.restart" => restart_cmd(inner, ctx, p).await,
        "containers.remove" => stop_cmd(inner, ctx, p, true).await,
        "containers.list" => list_cmd(inner, ctx, p).await,
        "containers.inspect" => inspect_cmd(inner, ctx, p).await,
        "containers.logs" => crate::look::logs(inner, ctx, p).await,
        "containers.exec" => exec_cmd(inner, ctx, p).await,
        "containers.stats" => crate::look::stats(inner, ctx, p).await,
        "containers.pause" => crate::look::pause(inner, ctx, p).await,
        "containers.kill" => crate::look::kill(inner, ctx, p).await,
        "containers.image.inspect" => crate::look::image(inner, ctx, p).await,
        "containers.images" => images_cmd(inner, ctx).await,
        "containers.pull" => pull_cmd(inner, ctx, p).await,
        "containers.stock"
        | "containers.image.tag"
        | "containers.image.remove"
        | "containers.volume.remove"
        | "containers.network.remove"
        | "containers.cache.clear" => crate::stock::invoke(inner, ctx, command, p).await,
        "containers.registry.login" => login_cmd(ctx, p),
        "containers.secret.set" => secret_cmd(ctx, p),
        "containers.compose.up" => compose_up(inner, ctx, p).await,
        "containers.compose.services" => compose_services(p),
        "containers.compose.stop" => compose_stop(inner, ctx, p).await,
        "containers.compose.down" => compose_down(inner, ctx, p).await,
        "containers.compose.ps" => compose_ps(inner, ctx, p).await,
        "containers.compose.import" => compose_import(ctx, p).await,
        "containers.group.start" => group_start(inner, ctx, p).await,
        "containers.group.stop" => group_stop(inner, ctx, p).await,
        other => Err(PluginError::UnknownCommand(other.to_owned())),
    }
}

// ------------------------------------------------------------- engines

async fn engines(inner: &Inner, ctx: &ModuleContext) -> R<Value> {
    let setting = ctx.setting(engine::ENGINE);
    let current = inner
        .conn
        .lock()
        .await
        .as_ref()
        .map(|c| c.found.host.clone());
    let mut out = Vec::new();
    for c in engine::candidates(setting.as_ref(), &[]) {
        let exists = !c.host.starts_with("unix://")
            || std::path::Path::new(c.host.trim_start_matches("unix://")).exists();
        let status = if !exists {
            json!({"answers": false, "error": "no socket"})
        } else if !engine::is_local(&c.host)
            && ctx
                .check_network(c.host.split("://").nth(1).unwrap_or(&c.host))
                .is_err()
        {
            json!({"answers": false, "error": "not allowed by network policy"})
        } else {
            match engine::probe(&c, Duration::from_millis(1_500)).await {
                Ok((_, f)) => json!({"answers": true, "engine": f}),
                Err(e) => json!({"answers": false, "error": e}),
            }
        };
        out.push(json!({
            "host": c.host,
            "source": c.source,
            "current": current.as_deref() == Some(c.host.as_str()),
            "status": status,
        }));
    }
    Ok(json!({"candidates": out, "installed": engine::setup()["installed"]}))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct InfoP {
    #[serde(default)]
    start: bool,
}

async fn engine_info(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: InfoP = params(p)?;
    let (d, found) = connect(inner, ctx, p.start).await?;
    let info = serde_json::to_value(d.info().await.map_err(err)?).unwrap_or_default();
    let g = inner.conn.lock().await;
    let started = g
        .as_ref()
        .and_then(|c| c.started.as_ref())
        .map(|p| engine::kind_name(&p.kind));
    let idle = idle_seconds(ctx);
    Ok(json!({
        "engine": found,
        "started_by_ide": started,
        "idle_stop_seconds": idle,
        "containers": {
            "running": info["ContainersRunning"],
            "stopped": info["ContainersStopped"],
            "total": info["Containers"],
        },
        "images": info["Images"],
        "cpus": info["NCPU"],
        "memory_bytes": info["MemTotal"],
        "storage_driver": info["Driver"],
        "cgroup": info["CgroupVersion"],
        "proxy": {
            "http": info["HttpProxy"],
            "https": info["HttpsProxy"],
            "no_proxy": info["NoProxy"],
        },
        "registries": info["RegistryConfig"]["IndexConfigs"],
        "warnings": info["Warnings"],
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct StopEngineP {
    #[serde(default)]
    force: bool,
}

async fn engine_stop(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: StopEngineP = params(p)?;
    let mut g = inner.conn.lock().await;
    let Some(c) = g.as_ref() else {
        return Ok(json!({"stopped": false, "reason": "no engine connected"}));
    };
    let Some(plan) = c.started.clone() else {
        return Err(fail(format!(
            "the engine at {} was not started by the IDE, so it is left running",
            c.found.host
        )));
    };
    let running = running_count(&c.docker).await.unwrap_or(0);
    if running > 0 && !p.force {
        return Err(fail(format!(
            "{running} container(s) still run; stop them first or pass force"
        )));
    }
    let host = c.found.host.clone();
    engine::stop(ctx, &plan).await.map_err(fail)?;
    *g = None;
    ctx.record(
        "containers.engine.stopped",
        None,
        json!({"host": host, "reason": "asked", "at": now_ms()}),
    )
    .await?;
    Ok(json!({"stopped": true, "host": host}))
}

// ------------------------------------------------------------ profiles

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Which {
    #[serde(default)]
    pub(crate) ws: String,
    #[serde(default)]
    pub(crate) name: Option<String>,
    /// An engine container name or id instead of a profile.
    #[serde(default)]
    pub(crate) container: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveP {
    #[serde(default)]
    ws: String,
    profile: Spec,
}

async fn profile_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: SaveP = params(p)?;
    p.profile.validate().map_err(fail)?;
    let ws = if p.ws.is_empty() {
        None
    } else {
        Some(p.ws.clone())
    };
    let seq = ctx
        .record(
            "containers.profile.saved",
            ws,
            json!({"ws": p.ws, "profile": p.profile}),
        )
        .await?;
    Ok(json!({"saved": p.profile.name, "seq": seq}))
}

async fn profile_remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let name = w.name.ok_or_else(|| fail("name is required"))?;
    load_profile(ctx, &w.ws, &name).await?;
    let ws = if w.ws.is_empty() {
        None
    } else {
        Some(w.ws.clone())
    };
    ctx.record(
        "containers.profile.removed",
        ws,
        json!({"ws": w.ws, "name": name}),
    )
    .await?;
    Ok(json!({"removed": name}))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListP {
    #[serde(default)]
    ws: String,
    #[serde(default)]
    group: Option<String>,
}

async fn profiles(ctx: &ModuleContext, ws: &str) -> R<Vec<Spec>> {
    let rows = ctx
        .query(
            "SELECT body FROM containers_profiles WHERE ws = ?1 ORDER BY name",
            vec![json!(ws)],
        )
        .await?;
    rows.iter()
        .filter_map(|r| r.get("body").and_then(Value::as_str))
        .map(|b| serde_json::from_str::<Spec>(b).map_err(|e| fail(format!("stored profile: {e}"))))
        .collect()
}

async fn profile_list(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ListP = params(p)?;
    let list: Vec<Spec> = profiles(ctx, &p.ws)
        .await?
        .into_iter()
        .filter(|s| p.group.is_none() || s.group == p.group)
        .collect();
    Ok(json!({"profiles": list}))
}

async fn load_profile(ctx: &ModuleContext, ws: &str, name: &str) -> R<Spec> {
    profiles(ctx, ws)
        .await?
        .into_iter()
        .find(|s| s.name == name)
        .ok_or_else(|| fail(format!("no container profile named `{name}`")))
}

// ------------------------------------------------------------- running

fn filters(pairs: &[(&str, String)]) -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    for (k, v) in pairs {
        m.entry((*k).to_owned()).or_default().push(v.clone());
    }
    m
}

/// The registry an image comes from.
fn registry_of(image: &str) -> String {
    let first = image.split('/').next().unwrap_or("");
    if image.contains('/') && (first.contains('.') || first.contains(':') || first == "localhost") {
        first.to_owned()
    } else {
        "docker.io".to_owned()
    }
}

fn credentials(ctx: &ModuleContext, image: &str) -> R<Option<DockerCredentials>> {
    let reg = registry_of(image);
    let Some(s) = ctx.secret(&format!("containers/registry/{reg}"))? else {
        return Ok(None);
    };
    let v: Value =
        serde_json::from_str(s.expose()).map_err(|e| fail(format!("stored login: {e}")))?;
    Ok(Some(DockerCredentials {
        username: v["username"].as_str().map(str::to_owned),
        password: v["password"].as_str().map(str::to_owned),
        serveraddress: Some(reg),
        ..DockerCredentials::default()
    }))
}

pub(crate) fn split_image(image: &str) -> (String, String) {
    if let Some((repo, digest)) = image.split_once('@') {
        return (repo.to_owned(), digest.to_owned());
    }
    let slash = image.rfind('/').map_or(0, |i| i + 1);
    match image[slash..].rfind(':') {
        Some(c) => (
            image[..slash + c].to_owned(),
            image[slash + c + 1..].to_owned(),
        ),
        None => (image.to_owned(), "latest".to_owned()),
    }
}

async fn pull(d: &Docker, ctx: &ModuleContext, image: &str, platform: Option<&str>) -> R<Value> {
    let (repo, tag) = split_image(image);
    let creds = credentials(ctx, image)?;
    let began = Instant::now();
    let mut stream = d.create_image(
        Some(q::CreateImageOptions {
            from_image: Some(repo),
            tag: Some(tag),
            platform: platform.unwrap_or_default().to_owned(),
            ..Default::default()
        }),
        None,
        creds,
    );
    let mut layers = std::collections::BTreeSet::new();
    let mut last = String::new();
    while let Some(item) = stream.next().await {
        let info = item.map_err(|e| err(format!("pulling {image}: {e}")))?;
        let v = serde_json::to_value(&info).unwrap_or_default();
        if let Some(e) = v["error"]
            .as_str()
            .or_else(|| v["errorDetail"]["message"].as_str())
        {
            return Err(err(format!("pulling {image}: {e}")));
        }
        if let Some(id) = v["id"].as_str() {
            layers.insert(id.to_owned());
        }
        if let Some(s) = v["status"].as_str() {
            last = s.to_owned();
        }
    }
    // Some engines end a failed pull without an error line.
    if platform.is_none()
        && d.inspect_image(image, None::<q::InspectImageOptions>)
            .await
            .is_err()
    {
        return Err(err(format!(
            "pulling {image} ended without the image (last status: {})",
            if last.is_empty() { "none" } else { &last }
        )));
    }
    Ok(json!({
        "image": image,
        "layers": layers.len(),
        "status": last,
        "ms": u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
    }))
}

async fn ensure_image(
    d: &Docker,
    ctx: &ModuleContext,
    image: &str,
    policy: &str,
) -> R<Option<Value>> {
    let have = d
        .inspect_image(image, None::<q::InspectImageOptions>)
        .await
        .is_ok();
    match policy {
        "never" if !have => Err(fail(format!("image {image} is not here and pull is never"))),
        "always" => pull(d, ctx, image, None).await.map(Some),
        _ if have => Ok(None),
        _ => pull(d, ctx, image, None).await.map(Some),
    }
}

async fn ensure_network(d: &Docker, name: &str, project: Option<&str>) -> R<()> {
    let found = d
        .list_networks(Some(q::ListNetworksOptions {
            filters: Some(filters(&[("name", name.to_owned())])),
        }))
        .await
        .map_err(err)?;
    if found.iter().any(|n| n.name.as_deref() == Some(name)) {
        return Ok(());
    }
    let mut labels = json!({format!("{LABEL}.managed"): "true"});
    if let Some(p) = project {
        labels[format!("{LABEL}.project")] = json!(p);
    }
    let req: bollard::models::NetworkCreateRequest =
        serde_json::from_value(json!({"Name": name, "Driver": "bridge", "Labels": labels}))
            .map_err(|e| fail(e.to_string()))?;
    d.create_network(req).await.map_err(err)?;
    Ok(())
}

async fn ensure_volumes(d: &Docker, s: &Spec) -> R<()> {
    for v in &s.volumes {
        if let Some(src) = &v.source
            && !src.contains(['/', '\\'])
        {
            let req: bollard::models::VolumeCreateRequest = serde_json::from_value(json!({
                "Name": src,
                "Labels": {format!("{LABEL}.managed"): "true"},
            }))
            .map_err(|e| fail(e.to_string()))?;
            // Creating an existing volume is a no-op.
            d.create_volume(req).await.map_err(err)?;
        }
    }
    Ok(())
}

fn secrets_for(ctx: &ModuleContext, s: &Spec) -> R<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (var, key) in &s.secret_env {
        let full = if key.starts_with("containers/") {
            key.clone()
        } else {
            format!("containers/{key}")
        };
        let v = ctx.secret(&full)?.ok_or_else(|| {
            fail(format!(
                "`{}` needs secret {full}, which is not set",
                s.name
            ))
        })?;
        out.insert(var.clone(), v.expose().to_owned());
    }
    Ok(out)
}

/// Published ports from an inspect body.
fn ports_of(inspect: &Value, engine_host: &str) -> Vec<Value> {
    let host_name = if engine::is_local(engine_host) {
        "127.0.0.1".to_owned()
    } else {
        let rest = engine_host.split("://").nth(1).unwrap_or(engine_host);
        rest.rsplit_once(':').map_or(rest, |(h, _)| h).to_owned()
    };
    let mut out = Vec::new();
    if let Some(m) = inspect["NetworkSettings"]["Ports"].as_object() {
        for (k, v) in m {
            for b in v.as_array().into_iter().flatten() {
                let ip = b["HostIp"].as_str().unwrap_or("");
                // A port bound to every address shows up once, as IPv4.
                if ip == "::" {
                    continue;
                }
                let connect = if ip.is_empty() || ip == "0.0.0.0" || ip == "127.0.0.1" {
                    host_name.clone()
                } else {
                    ip.to_owned()
                };
                out.push(json!({
                    "container": k,
                    "host_ip": ip,
                    "host_port": b["HostPort"].as_str().and_then(|p| p.parse::<u16>().ok()),
                    "connect": connect,
                }));
            }
        }
    }
    out
}

pub(crate) fn short(id: &str) -> &str {
    &id[..id.len().min(12)]
}

async fn inspect(d: &Docker, name: &str) -> R<Value> {
    let i = d
        .inspect_container(name, None::<q::InspectContainerOptions>)
        .await
        .map_err(err)?;
    Ok(serde_json::to_value(i).unwrap_or_default())
}

async fn log_tail(d: &Docker, name: &str, tail: usize) -> Vec<String> {
    let mut s = d.logs(
        name,
        Some(q::LogsOptions {
            stdout: true,
            stderr: true,
            tail: tail.to_string(),
            ..Default::default()
        }),
    );
    let mut text = String::new();
    while let Some(Ok(chunk)) = s.next().await {
        text.push_str(&chunk.to_string());
    }
    text.lines().map(str::to_owned).collect()
}

/// Waits until the container is ready, by its health check, a port or a
/// log line. Returns how it decided.
async fn wait_ready(d: &Docker, s: &Spec, name: &str, engine_host: &str) -> R<String> {
    let ready = s.ready.clone().unwrap_or_default();
    let timeout = Duration::from_millis(ready.timeout_ms.unwrap_or(120_000));
    let began = Instant::now();
    loop {
        let i = inspect(d, name).await?;
        let state = &i["State"];
        if state["Running"].as_bool() == Some(false) {
            let tail = log_tail(d, name, 20).await.join("\n");
            return Err(fail(format!(
                "`{}` exited with code {} while starting:\n{tail}",
                s.name, state["ExitCode"]
            )));
        }
        let health = state["Health"]["Status"].as_str();
        let mut done = match health {
            Some("healthy") => Some("healthy".to_owned()),
            Some("unhealthy") => {
                let tail = log_tail(d, name, 20).await.join("\n");
                return Err(fail(format!("`{}` is unhealthy:\n{tail}", s.name)));
            }
            Some(_) => None,
            None if ready.port.is_none() && ready.log.is_none() => Some("running".to_owned()),
            None => Some(String::new()),
        };
        if done.as_deref() == Some("") || (health.is_none() && done.is_none()) {
            done = None;
            let mut port_ok = true;
            if let Some(port) = ready.port {
                port_ok = false;
                let key = format!("{port}/tcp");
                if let Some(p) = ports_of(&i, engine_host)
                    .iter()
                    .find(|p| p["container"] == key)
                    && let (Some(h), Some(hp)) = (p["connect"].as_str(), p["host_port"].as_u64())
                {
                    port_ok = tokio::time::timeout(
                        Duration::from_millis(500),
                        tokio::net::TcpStream::connect(format!("{h}:{hp}")),
                    )
                    .await
                    .is_ok_and(|r| r.is_ok());
                }
            }
            let mut log_ok = true;
            if let Some(needle) = &ready.log {
                log_ok = log_tail(d, name, 500)
                    .await
                    .iter()
                    .any(|l| l.contains(needle.as_str()));
            }
            if port_ok && log_ok {
                done = Some(match (&ready.port, &ready.log) {
                    (Some(p), None) => format!("port {p}"),
                    (None, Some(l)) => format!("log `{l}`"),
                    _ => "port and log".to_owned(),
                });
            }
        }
        if let Some(how) = done {
            return Ok(how);
        }
        if began.elapsed() > timeout {
            return Err(fail(format!(
                "`{}` was not ready within {} s",
                s.name,
                timeout.as_secs()
            )));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartP {
    #[serde(default)]
    ws: String,
    #[serde(default)]
    name: Option<String>,
    /// A one-off container, not saved.
    #[serde(default)]
    spec: Option<Spec>,
    /// Wait until ready (default true).
    #[serde(default = "yes")]
    wait: bool,
    /// `missing` (default), `always` or `never`.
    #[serde(default = "missing")]
    pull: String,
    /// Start what it depends on first (default true).
    #[serde(default = "yes")]
    deps: bool,
}

fn yes() -> bool {
    true
}
fn missing() -> String {
    "missing".to_owned()
}

/// Starts (or reuses) one container. Returns what happened.
async fn run_one(
    d: &Docker,
    found: &Found,
    ctx: &ModuleContext,
    ws: &str,
    s: &Spec,
    pull_policy: &str,
    wait: bool,
) -> R<Value> {
    s.validate().map_err(fail)?;
    let began = Instant::now();
    let name = s.engine_name(ws);
    // Missing secrets fail before anything is pulled or created.
    let secrets = secrets_for(ctx, s)?;
    let pulled = ensure_image(d, ctx, &s.image, pull_policy).await?;
    if let Some(n) = &s.network {
        ensure_network(d, n, s.project.as_deref()).await?;
    }
    ensure_volumes(d, s).await?;
    let body = s.create_body(ws, &defaults(ctx), &secrets, &BTreeMap::new());
    let hash = body["Labels"][format!("{LABEL}.hash")].clone();
    let mut action = "created";
    if let Ok(existing) = d
        .inspect_container(&name, None::<q::InspectContainerOptions>)
        .await
    {
        let ex = serde_json::to_value(existing).unwrap_or_default();
        let same = ex["Config"]["Labels"][format!("{LABEL}.hash")] == hash;
        let ours = ex["Config"]["Labels"][format!("{LABEL}.managed")] == "true";
        if !ours {
            return Err(fail(format!(
                "a container named {name} exists that the IDE did not create; rename the profile \
                 or remove that container"
            )));
        }
        let owner = &ex["Config"]["Labels"];
        if owner[format!("{LABEL}.name")] != s.name.as_str() || owner[format!("{LABEL}.ws")] != ws {
            return Err(fail(format!(
                "the container {name} belongs to `{}`{}; give this one another name",
                owner[format!("{LABEL}.name")].as_str().unwrap_or("?"),
                owner[format!("{LABEL}.ws")]
                    .as_str()
                    .filter(|w| !w.is_empty())
                    .map(|w| format!(" in workspace {w}"))
                    .unwrap_or_default(),
            )));
        }
        if same && ex["State"]["Running"].as_bool() == Some(true) {
            action = "already running";
        } else if same {
            action = "started";
        } else {
            d.remove_container(
                &name,
                Some(q::RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(err)?;
            action = "recreated";
        }
    }
    if action == "created" || action == "recreated" {
        let model: bollard::models::ContainerCreateBody =
            serde_json::from_value(body).map_err(|e| fail(format!("container body: {e}")))?;
        d.create_container(
            Some(q::CreateContainerOptions {
                name: Some(name.clone()),
                ..Default::default()
            }),
            model,
        )
        .await
        .map_err(err)?;
    }
    if action != "already running" {
        d.start_container(&name, None::<q::StartContainerOptions>)
            .await
            .map_err(err)?;
    }
    let ready = if wait {
        Some(wait_ready(d, s, &name, &found.host).await?)
    } else {
        None
    };
    let i = inspect(d, &name).await?;
    let id = i["Id"].as_str().unwrap_or_default().to_owned();
    let ports = ports_of(&i, &found.host);
    if action != "already running" {
        let wsr = if ws.is_empty() {
            None
        } else {
            Some(ws.to_owned())
        };
        ctx.record(
            "containers.container.started",
            wsr,
            json!({
                "ws": ws, "name": s.name, "container": name, "id": short(&id),
                "image": s.image, "group": s.group, "project": s.project,
                "ports": ports, "action": action, "at": now_ms(),
            }),
        )
        .await?;
    }
    Ok(json!({
        "name": s.name,
        "container": name,
        "id": short(&id),
        "action": action,
        "pulled": pulled,
        "ready": ready,
        "ports": ports,
        "ms": u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
    }))
}

/// Starts specs in dependency order, skipping ones already handled.
async fn run_many(
    inner: &Inner,
    ctx: &ModuleContext,
    ws: &str,
    specs: &[Spec],
    pull_policy: &str,
    wait: bool,
) -> R<Vec<Value>> {
    let (d, found) = connect(inner, ctx, true).await?;
    let mut out = Vec::new();
    for s in spec::start_order(specs).map_err(fail)? {
        out.push(run_one(&d, &found, ctx, ws, &s, pull_policy, wait).await?);
    }
    *lock(&inner.idle_since) = None;
    Ok(out)
}

async fn start_cmd(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: StartP = params(p)?;
    let (target, mut all) = match (&p.spec, &p.name) {
        (Some(s), _) => (s.clone(), Vec::new()),
        (None, Some(n)) => (load_profile(ctx, &p.ws, n).await?, Vec::new()),
        (None, None) => return Err(fail("name or spec is required")),
    };
    if p.deps && !target.depends_on.is_empty() {
        all = profiles(ctx, &p.ws).await?;
        all.retain(|x| x.name != target.name);
    }
    // Only the target and what it (transitively) needs.
    let mut need = vec![target.clone()];
    let mut i = 0;
    while i < need.len() {
        for dep in need[i].depends_on.clone() {
            if need.iter().any(|x| x.name == dep) {
                continue;
            }
            match all.iter().find(|x| x.name == dep) {
                Some(s) => need.push(s.clone()),
                None if !p.deps => {}
                None => {
                    return Err(fail(format!(
                        "`{}` depends on `{dep}`, which is not a saved profile",
                        need[i].name
                    )));
                }
            }
        }
        i += 1;
    }
    if !p.deps {
        need.truncate(1);
        need[0].depends_on.clear();
    }
    let started = run_many(inner, ctx, &p.ws, &need, &p.pull, p.wait).await?;
    Ok(json!({"started": started}))
}

/// The engine container name for a request.
pub(crate) async fn resolve(ctx: &ModuleContext, w: &Which) -> R<String> {
    if let Some(c) = &w.container {
        return Ok(c.clone());
    }
    let name = w
        .name
        .as_deref()
        .ok_or_else(|| fail("name or container is required"))?;
    Ok(match load_profile(ctx, &w.ws, name).await {
        Ok(s) => s.engine_name(&w.ws),
        Err(_) => Spec {
            name: name.to_owned(),
            ..Spec::default()
        }
        .engine_name(&w.ws),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct StopP {
    #[serde(default)]
    ws: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    container: Option<String>,
    #[serde(default)]
    timeout_s: Option<i32>,
    /// With remove: also its anonymous volumes.
    #[serde(default)]
    volumes: bool,
}

async fn stop_one(
    d: &Docker,
    ctx: &ModuleContext,
    ws: &str,
    name: &str,
    t: Option<i32>,
    remove: bool,
    volumes: bool,
) -> R<Value> {
    let i = inspect(d, name).await?;
    let running = i["State"]["Running"].as_bool() == Some(true);
    if running {
        d.stop_container(
            name,
            Some(q::StopContainerOptions {
                t: Some(t.unwrap_or(10)),
                ..Default::default()
            }),
        )
        .await
        .map_err(err)?;
    }
    if remove {
        d.remove_container(
            name,
            Some(q::RemoveContainerOptions {
                force: true,
                v: volumes,
                ..Default::default()
            }),
        )
        .await
        .map_err(err)?;
    }
    if running || remove {
        let wsr = if ws.is_empty() {
            None
        } else {
            Some(ws.to_owned())
        };
        ctx.record(
            "containers.container.stopped",
            wsr,
            json!({
                "ws": ws, "container": name,
                "name": i["Config"]["Labels"][format!("{LABEL}.name")],
                "removed": remove, "at": now_ms(),
            }),
        )
        .await?;
    }
    Ok(json!({"container": name, "was_running": running, "removed": remove}))
}

async fn stop_cmd(inner: &Inner, ctx: &ModuleContext, p: Value, remove: bool) -> R<Value> {
    let p: StopP = params(p)?;
    let w = Which {
        ws: p.ws.clone(),
        name: p.name.clone(),
        container: p.container.clone(),
    };
    let name = resolve(ctx, &w).await?;
    let (d, _) = connect(inner, ctx, false).await?;
    stop_one(&d, ctx, &p.ws, &name, p.timeout_s, remove, p.volumes).await
}

async fn restart_cmd(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: StopP = params(p)?;
    let w = Which {
        ws: p.ws.clone(),
        name: p.name.clone(),
        container: p.container.clone(),
    };
    let name = resolve(ctx, &w).await?;
    let (d, _) = connect(inner, ctx, true).await?;
    d.restart_container(
        &name,
        Some(q::RestartContainerOptions {
            t: Some(p.timeout_s.unwrap_or(10)),
            ..Default::default()
        }),
    )
    .await
    .map_err(err)?;
    Ok(json!({"restarted": name}))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListContainersP {
    #[serde(default)]
    ws: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    project: Option<String>,
    /// Include containers the IDE did not create.
    #[serde(default)]
    everything: bool,
    /// Include stopped ones (default true).
    #[serde(default = "yes")]
    all: bool,
}

/// The label Docker Compose itself puts on what it creates.
const COMPOSE: &str = "com.docker.compose";

/// The first of two labels that says something.
fn either<'a>(l: &'a Value, ours: &str, theirs: &str) -> &'a Value {
    let own = &l[format!("{LABEL}.{ours}")];
    if own.as_str().is_some_and(|s| !s.is_empty()) {
        own
    } else {
        &l[format!("{COMPOSE}.{theirs}")]
    }
}

fn summary(c: &Value) -> Value {
    let l = &c["Labels"];
    let status = c["Status"].as_str().unwrap_or_default();
    // The list says it only in words: `Up 2 minutes (healthy)`.
    let health = [
        ("unhealthy", "unhealthy"),
        ("healthy", "healthy"),
        ("health: starting", "starting"),
    ]
    .iter()
    .find(|(w, _)| status.contains(&format!("({w})")))
    .map(|(_, h)| *h);
    let ports: Vec<Value> = c["Ports"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["IP"] != "::")
        .map(|p| {
            json!({
                "container": format!("{}/{}", p["PrivatePort"], p["Type"].as_str().unwrap_or("tcp")),
                "host_ip": p["IP"],
                "host_port": p["PublicPort"],
            })
        })
        .collect();
    json!({
        "id": short(c["Id"].as_str().unwrap_or("")),
        "container": c["Names"][0].as_str().unwrap_or("").trim_start_matches('/'),
        "name": l[format!("{LABEL}.name")],
        "ws": l[format!("{LABEL}.ws")],
        "group": l[format!("{LABEL}.group")],
        "project": either(l, "project", "project"),
        "service": either(l, "name", "service"),
        "file": l[format!("{COMPOSE}.project.config_files")]
            .as_str()
            .and_then(|f| f.split(',').next()),
        "health": health,
        "created": c["Created"],
        "managed": l[format!("{LABEL}.managed")] == "true",
        "image": c["Image"],
        "state": c["State"],
        "status": c["Status"],
        "ports": ports,
    })
}

async fn list_where(d: &Docker, all: bool, labels: &[(&str, String)]) -> R<Vec<Value>> {
    let f: Vec<(&str, String)> = labels
        .iter()
        .map(|(k, v)| ("label", format!("{LABEL}.{k}={v}")))
        .collect();
    let list = d
        .list_containers(Some(q::ListContainersOptions {
            all,
            filters: if f.is_empty() {
                None
            } else {
                Some(filters(&f))
            },
            ..Default::default()
        }))
        .await
        .map_err(err)?;
    Ok(list
        .into_iter()
        .map(|c| summary(&serde_json::to_value(c).unwrap_or_default()))
        .collect())
}

async fn list_cmd(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ListContainersP = params(p)?;
    let (d, found) = connect(inner, ctx, false).await?;
    let mut labels = Vec::new();
    if !p.everything {
        labels.push(("managed", "true".to_owned()));
    }
    if let Some(ws) = p.ws {
        labels.push(("ws", ws));
    }
    if let Some(g) = p.group {
        labels.push(("group", g));
    }
    if let Some(pr) = p.project {
        labels.push(("project", pr));
    }
    let list = list_where(&d, p.all, &labels).await?;
    Ok(json!({"engine": found.host, "containers": list}))
}

async fn inspect_cmd(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let name = resolve(ctx, &w).await?;
    let (d, found) = connect(inner, ctx, false).await?;
    let i = inspect(&d, &name).await?;
    Ok(json!({
        "id": short(i["Id"].as_str().unwrap_or("")),
        "container": i["Name"].as_str().unwrap_or("").trim_start_matches('/'),
        "image": i["Config"]["Image"],
        "state": i["State"]["Status"],
        "health": i["State"]["Health"]["Status"],
        "exit_code": i["State"]["ExitCode"],
        "started_at": i["State"]["StartedAt"],
        "restart_count": i["RestartCount"],
        "ports": ports_of(&i, &found.host),
        "mounts": i["Mounts"],
        "env": crate::look::env_of(&i["Config"]["Env"]),
        "command": crate::look::command_of(&i["Path"], &i["Args"]),
        "finished_at": i["State"]["FinishedAt"],
        "error": i["State"]["Error"],
        "out_of_memory": i["State"]["OOMKilled"],
        "restart_policy": i["HostConfig"]["RestartPolicy"]["Name"],
        "labels": i["Config"]["Labels"],
        "memory_bytes": i["HostConfig"]["Memory"],
        "nano_cpus": i["HostConfig"]["NanoCpus"],
        "networks": i["NetworkSettings"]["Networks"].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()),
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecP {
    #[serde(default)]
    ws: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    container: Option<String>,
    cmd: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    workdir: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

async fn exec_cmd(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ExecP = params(p)?;
    if p.cmd.is_empty() {
        return Err(fail("cmd is required"));
    }
    let w = Which {
        ws: p.ws.clone(),
        name: p.name.clone(),
        container: p.container.clone(),
    };
    let name = resolve(ctx, &w).await?;
    let (d, _) = connect(inner, ctx, false).await?;
    let mut cfg = json!({
        "AttachStdout": true,
        "AttachStderr": true,
        "Cmd": p.cmd,
        "Env": p.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>(),
    });
    if let Some(w) = &p.workdir {
        cfg["WorkingDir"] = json!(w);
    }
    if let Some(u) = &p.user {
        cfg["User"] = json!(u);
    }
    let cfg: bollard::models::ExecConfig =
        serde_json::from_value(cfg).map_err(|e| fail(e.to_string()))?;
    let created = d.create_exec(&name, cfg).await.map_err(err)?;
    let began = Instant::now();
    let timeout = Duration::from_millis(p.timeout_ms.unwrap_or(60_000).clamp(100, 600_000));
    let started = d
        .start_exec(
            &created.id,
            Some(StartExecOptions {
                detach: false,
                tty: false,
                output_capacity: None,
            }),
        )
        .await
        .map_err(err)?;
    let mut stdout = String::new();
    let mut stderr = String::new();
    let mut timed_out = false;
    if let StartExecResults::Attached { mut output, .. } = started {
        loop {
            match tokio::time::timeout(timeout.saturating_sub(began.elapsed()), output.next()).await
            {
                Err(_) => {
                    timed_out = true;
                    break;
                }
                Ok(None) => break,
                Ok(Some(item)) => match item.map_err(err)? {
                    bollard::container::LogOutput::StdErr { message } => {
                        stderr.push_str(&String::from_utf8_lossy(&message));
                    }
                    other => stdout.push_str(&other.to_string()),
                },
            }
            if stdout.len() + stderr.len() > 4 * 1024 * 1024 {
                break;
            }
        }
    }
    let ins = d.inspect_exec(&created.id).await.map_err(err)?;
    Ok(json!({
        "container": name,
        "exit_code": ins.exit_code,
        "stdout": stdout,
        "stderr": stderr,
        "timed_out": timed_out,
        "ms": u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
    }))
}

async fn images_cmd(inner: &Inner, ctx: &ModuleContext) -> R<Value> {
    let (d, _) = connect(inner, ctx, false).await?;
    let list = d
        .list_images(None::<q::ListImagesOptions>)
        .await
        .map_err(err)?;
    let out: Vec<Value> = list
        .into_iter()
        .map(|i| {
            let v = serde_json::to_value(i).unwrap_or_default();
            json!({
                "id": short(v["Id"].as_str().unwrap_or("").trim_start_matches("sha256:")),
                "tags": v["RepoTags"],
                "size_bytes": v["Size"],
                "created": v["Created"],
            })
        })
        .collect();
    Ok(json!({"images": out}))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PullP {
    image: String,
    #[serde(default)]
    platform: Option<String>,
}

async fn pull_cmd(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: PullP = params(p)?;
    let (d, _) = connect(inner, ctx, true).await?;
    pull(&d, ctx, &p.image, p.platform.as_deref()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginP {
    registry: String,
    username: String,
    password: String,
}

impl std::fmt::Debug for LoginP {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginP")
            .field("registry", &self.registry)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

fn login_cmd(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: LoginP = params(p)?;
    let reg = p
        .registry
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_owned();
    let reg = if reg.is_empty() || reg == "index.docker.io" || reg == "registry-1.docker.io" {
        "docker.io".to_owned()
    } else {
        reg
    };
    if reg.contains('/') || reg.contains(char::is_whitespace) {
        return Err(fail("registry is a host name, like ghcr.io"));
    }
    ctx.set_secret(
        &format!("containers/registry/{reg}"),
        Secret::new(json!({"username": p.username, "password": p.password}).to_string()),
    )?;
    Ok(json!({"registry": reg, "saved": true}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretP {
    key: String,
    value: String,
}

/// Stores a value a profile's `secret_env` refers to.
fn secret_cmd(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: SecretP = params(p)?;
    let key = p.key.trim().trim_start_matches("containers/").to_owned();
    if key.is_empty()
        || key.starts_with("registry/")
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/_.-".contains(c))
    {
        return Err(fail(
            "key is a name like pg/password (registry logins use containers.registry.login)",
        ));
    }
    ctx.set_secret(&format!("containers/{key}"), Secret::new(p.value))?;
    Ok(json!({"key": format!("containers/{key}"), "saved": true}))
}

// -------------------------------------------------------------- compose

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComposeP {
    #[serde(default)]
    file: Option<PathBuf>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    ws: String,
    /// Only these services (and what they depend on).
    #[serde(default)]
    services: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default = "yes")]
    wait: bool,
    #[serde(default = "missing")]
    pull: String,
    /// down: also the project's named volumes.
    #[serde(default)]
    volumes: bool,
    /// up: what already runs stays as it is, and what the engine's own tool
    /// made from this file is started, not made again.
    #[serde(default)]
    reuse: bool,
    /// stop: the named services alone, not what they need.
    #[serde(default)]
    only: bool,
}

fn built_here(service: &str) -> PluginError {
    fail(format!(
        "{service}: services that build an image are not run here; run it from source as a run \
         profile, or give it an image"
    ))
}

fn read_compose(p: &ComposeP) -> R<compose::Project> {
    let mut proj = parse_compose(p)?;
    if p.services.is_empty() {
        if let Some(b) = proj.builds.first() {
            return Err(built_here(b));
        }
    } else {
        let mut keep: Vec<String> = p.services.iter().map(|s| spec::sanitize(s)).collect();
        let mut i = 0;
        while i < keep.len() {
            let deps = proj
                .services
                .iter()
                .find(|s| s.name == keep[i])
                .ok_or_else(|| {
                    if proj.builds.contains(&keep[i]) {
                        built_here(&keep[i])
                    } else {
                        fail(format!("no service `{}` in the compose file", keep[i]))
                    }
                })?
                .depends_on
                .clone();
            for d in deps {
                if !keep.contains(&d) {
                    keep.push(d);
                }
            }
            i += 1;
        }
        proj.services.retain(|s| keep.contains(&s.name));
    }
    Ok(proj)
}

fn parse_compose(p: &ComposeP) -> R<compose::Project> {
    let file = p.file.as_ref().ok_or_else(|| fail("file is required"))?;
    let file = if file.is_dir() {
        [
            "compose.yaml",
            "compose.yml",
            "docker-compose.yml",
            "docker-compose.yaml",
        ]
        .iter()
        .map(|n| file.join(n))
        .find(|f| f.is_file())
        .ok_or_else(|| fail(format!("no compose file in {}", file.display())))?
    } else {
        file.clone()
    };
    let text =
        std::fs::read_to_string(&file).map_err(|e| fail(format!("{}: {e}", file.display())))?;
    let dir = file
        .parent()
        .map_or_else(|| PathBuf::from("."), std::path::Path::to_path_buf);
    compose::parse(&text, &dir, p.project.as_deref(), &p.env).map_err(fail)
}

async fn compose_up(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ComposeP = params(p)?;
    let mut proj = read_compose(&p)?;
    let mut started = if p.reuse {
        reuse(inner, ctx, &p, &mut proj).await?
    } else {
        Vec::new()
    };
    if !proj.services.is_empty() {
        started.extend(run_many(inner, ctx, &p.ws, &proj.services, &p.pull, p.wait).await?);
    }
    Ok(json!({
        "project": proj.name,
        "network": proj.network,
        "started": started,
        "ignored": proj.ignored,
    }))
}

/// The containers of a project, ours and those `docker compose` made from the
/// same file: another file may have given its project the same name.
async fn project_containers(
    d: &Docker,
    name: &str,
    file: Option<&std::path::Path>,
) -> R<Vec<Value>> {
    let mut list = list_where(
        d,
        true,
        &[("managed", "true".to_owned()), ("project", name.to_owned())],
    )
    .await?;
    let theirs = d
        .list_containers(Some(q::ListContainersOptions {
            all: true,
            filters: Some(filters(&[("label", format!("{COMPOSE}.project={name}"))])),
            ..Default::default()
        }))
        .await
        .map_err(err)?;
    for c in theirs {
        let c = summary(&serde_json::to_value(c).unwrap_or_default());
        let same = match (file, c["file"].as_str()) {
            (Some(f), Some(of)) => std::path::Path::new(of).starts_with(f),
            (Some(_), None) => false,
            (None, _) => true,
        };
        if same && !list.iter().any(|x| x["id"] == c["id"]) {
            list.push(c);
        }
    }
    Ok(list)
}

fn project_name(p: &ComposeP) -> R<String> {
    match (&p.project, &p.file) {
        (Some(n), _) => Ok(spec::sanitize(n)),
        (None, Some(_)) => Ok(read_compose(p)?.name),
        (None, None) => Err(fail("project or file is required")),
    }
}

/// The containers a project already has: left alone when they run, started
/// when another tool made them. What is left in `proj` is to be made.
async fn reuse(
    inner: &Inner,
    ctx: &ModuleContext,
    p: &ComposeP,
    proj: &mut compose::Project,
) -> R<Vec<Value>> {
    let (d, _) = connect(inner, ctx, true).await?;
    let there = project_containers(&d, &proj.name, p.file.as_deref()).await?;
    let mut out = Vec::new();
    let mut had = Vec::new();
    for s in spec::start_order(&proj.services).map_err(fail)? {
        let Some(c) = there
            .iter()
            .find(|c| c["service"].as_str().map(spec::sanitize).as_deref() == Some(&s.name))
        else {
            continue;
        };
        let runs = c["state"] == "running";
        if !runs && c["managed"] == true {
            // Its file may have changed: the usual start compares.
            continue;
        }
        let container = c["container"].as_str().unwrap_or_default();
        if !runs {
            d.restart_container(container, None::<q::RestartContainerOptions>)
                .await
                .map_err(err)?;
        }
        out.push(json!({
            "name": s.name, "container": container, "id": c["id"], "ports": c["ports"],
            "action": if runs { "already running" } else { "started" },
        }));
        had.push(s.name);
    }
    proj.services.retain(|s| !had.contains(&s.name));
    for s in &mut proj.services {
        s.depends_on.retain(|x| !had.contains(x));
    }
    Ok(out)
}

/// What a compose file holds, without asking the engine.
fn compose_services(p: Value) -> R<Value> {
    let p: ComposeP = params(p)?;
    let proj = parse_compose(&p)?;
    let services: Vec<Value> = proj
        .services
        .iter()
        .map(|s| {
            json!({
                "name": s.name, "image": s.image, "depends_on": s.depends_on,
                "memory_mb": s.memory_mb,
                "ports": s.ports.iter().map(|p| p.host.unwrap_or(p.container)).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "project": proj.name, "services": services, "builds": proj.builds }))
}

/// Stops services of a project and keeps their containers, whoever made them.
async fn compose_stop(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ComposeP = params(p)?;
    let proj = read_compose(&p)?;
    // Nothing to stop when no engine runs; never start one for this.
    let Ok((d, _)) = connect(inner, ctx, false).await else {
        return Ok(json!({ "project": proj.name, "stopped": [] }));
    };
    let there = project_containers(&d, &proj.name, p.file.as_deref()).await?;
    let mut stopped = Vec::new();
    // What needs others goes first.
    for s in spec::start_order(&proj.services)
        .map_err(fail)?
        .iter()
        .rev()
        .filter(|s| !p.only || p.services.iter().any(|n| spec::sanitize(n) == s.name))
    {
        for c in there.iter().filter(|c| {
            c["state"] == "running"
                && c["service"].as_str().map(spec::sanitize).as_deref() == Some(&s.name)
        }) {
            let name = c["container"].as_str().unwrap_or_default().to_owned();
            stop_one(
                &d,
                ctx,
                c["ws"].as_str().unwrap_or_default(),
                &name,
                Some(10),
                false,
                false,
            )
            .await?;
            stopped.push(name);
        }
    }
    Ok(json!({ "project": proj.name, "stopped": stopped }))
}

async fn compose_down(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ComposeP = params(p)?;
    let name = project_name(&p)?;
    let (d, _) = connect(inner, ctx, false).await?;
    let list = project_containers(&d, &name, p.file.as_deref()).await?;
    let mut removed = Vec::new();
    // Reverse start order is not known here; stop everything first, then
    // remove, so nothing restarts a peer in between.
    for c in &list {
        let cname = c["container"].as_str().unwrap_or_default().to_owned();
        let ws = c["ws"].as_str().unwrap_or_default().to_owned();
        stop_one(&d, ctx, &ws, &cname, Some(10), true, false).await?;
        removed.push(cname);
    }
    let net = format!("{name}_default");
    let mut network_removed = false;
    let nets = d
        .list_networks(Some(q::ListNetworksOptions {
            filters: Some(filters(&[("name", net.clone())])),
        }))
        .await
        .map_err(err)?;
    if nets.iter().any(|n| n.name.as_deref() == Some(net.as_str())) {
        d.remove_network(&net).await.map_err(err)?;
        network_removed = true;
    }
    let mut volumes = Vec::new();
    if p.volumes && p.file.is_some() {
        for v in read_compose(&p)?.volumes {
            if d.remove_volume(&v, None::<q::RemoveVolumeOptions>)
                .await
                .is_ok()
            {
                volumes.push(v);
            }
        }
    }
    Ok(json!({
        "project": name,
        "removed": removed,
        "network_removed": network_removed,
        "volumes_removed": volumes,
    }))
}

async fn compose_ps(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ComposeP = params(p)?;
    let name = project_name(&p)?;
    let (d, _) = connect(inner, ctx, false).await?;
    let list = project_containers(&d, &name, p.file.as_deref()).await?;
    Ok(json!({"project": name, "containers": list}))
}

async fn compose_import(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ComposeP = params(p)?;
    let proj = read_compose(&p)?;
    let group = p.group.clone().unwrap_or_else(|| proj.name.clone());
    let mut saved = Vec::new();
    for mut s in proj.services {
        s.group = Some(group.clone());
        // Saved profiles are named per workspace, not per compose project.
        s.container_name = None;
        let ws = if p.ws.is_empty() {
            None
        } else {
            Some(p.ws.clone())
        };
        ctx.record(
            "containers.profile.saved",
            ws,
            json!({"ws": p.ws, "profile": s}),
        )
        .await?;
        saved.push(s.name);
    }
    Ok(json!({"group": group, "saved": saved, "ignored": proj.ignored}))
}

// --------------------------------------------------------------- groups

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupP {
    #[serde(default)]
    ws: String,
    group: String,
    #[serde(default = "yes")]
    wait: bool,
    #[serde(default = "missing")]
    pull: String,
}

async fn group_start(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupP = params(p)?;
    let all = profiles(ctx, &p.ws).await?;
    let mut need: Vec<Spec> = all
        .iter()
        .filter(|s| s.group.as_deref() == Some(p.group.as_str()))
        .cloned()
        .collect();
    if need.is_empty() {
        return Ok(json!({"group": p.group, "started": [], "count": 0}));
    }
    let mut i = 0;
    while i < need.len() {
        for dep in need[i].depends_on.clone() {
            if need.iter().any(|x| x.name == dep) {
                continue;
            }
            let s = all.iter().find(|x| x.name == dep).ok_or_else(|| {
                fail(format!(
                    "`{}` depends on `{dep}`, which is not a saved profile",
                    need[i].name
                ))
            })?;
            need.push(s.clone());
        }
        i += 1;
    }
    let started = run_many(inner, ctx, &p.ws, &need, &p.pull, p.wait).await?;
    let n = started.len();
    Ok(json!({"group": p.group, "started": started, "count": n}))
}

async fn group_stop(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: GroupP = params(p)?;
    // Nothing to stop when no engine runs; never start one for this.
    let Ok((d, _)) = connect(inner, ctx, false).await else {
        return Ok(json!({"group": p.group, "stopped": [], "count": 0}));
    };
    let list = list_where(
        &d,
        false,
        &[
            ("managed", "true".to_owned()),
            ("ws", p.ws.clone()),
            ("group", p.group.clone()),
        ],
    )
    .await?;
    let mut stopped = Vec::new();
    for c in list.iter().rev() {
        let name = c["container"].as_str().unwrap_or_default().to_owned();
        stop_one(&d, ctx, &p.ws, &name, Some(10), false, false).await?;
        stopped.push(name);
    }
    let n = stopped.len();
    Ok(json!({"group": p.group, "stopped": stopped, "count": n}))
}
