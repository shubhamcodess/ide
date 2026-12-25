//! Command handlers.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use plugin_sdk::{ModuleContext, PluginError, Secret};
use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::client::{self, Ask, Conn, From, Out, Raw, To};
use crate::cluster::{Cluster, Creds, RegistryAuth, secret_key};
use crate::codec::{self, Format};
use crate::{R, broker, fail, links, now_ms, params, registry, template, topology};

/// Setting: allow writes on clusters not on this machine (an organization
/// can lock it off).
const REMOTE_WRITES: &str = "kafka.remote_writes";
/// Setting: client timeout in milliseconds.
const TIMEOUT: &str = "kafka.timeout_ms";
const MAX_LIMIT: usize = 5_000;
const MAX_PRODUCE: u64 = 10_000;
/// Keys and values one answer may hold.
const MAX_ANSWER: usize = 48 * 1024 * 1024;
/// The secrets a cluster may have in the keychain.
const SECRETS: &[&str] = &["sasl", "key", "registry"];

#[derive(Debug, Default)]
pub(crate) struct Inner {
    broker: broker::Broker,
    registries: Mutex<HashMap<String, Arc<registry::Client>>>,
    /// Reads that go on now, by the name their caller gave them.
    reads: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

/// A read that can be stopped; it is forgotten when it ends.
struct Reading<'a> {
    inner: &'a Inner,
    id: Option<String>,
    stop: Arc<AtomicBool>,
}

impl<'a> Reading<'a> {
    fn new(inner: &'a Inner, id: Option<String>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(id) = &id {
            lock(&inner.reads).insert(id.clone(), Arc::clone(&stop));
        }
        Self { inner, id, stop }
    }
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        // Also when the caller went away in the middle of it.
        self.stop.store(true, Ordering::Relaxed);
        if let Some(id) = &self.id {
            lock(&self.inner.reads).remove(id);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Inner {
    pub(crate) fn close(&self) {
        lock(&self.registries).clear();
    }
}

pub(crate) async fn invoke(
    inner: &Arc<Inner>,
    ctx: &ModuleContext,
    command: &str,
    p: Value,
) -> R<Value> {
    match command {
        "kafka.cluster.save" => cluster_save(inner, ctx, p).await,
        "kafka.cluster.remove" => cluster_remove(inner, ctx, p).await,
        "kafka.cluster.list" => cluster_list(ctx, p).await,
        "kafka.cluster.get" => cluster_get(ctx, p).await,
        "kafka.cluster.test" => cluster_test(inner, ctx, p).await,
        "kafka.secret.set" => secret_set(inner, ctx, p).await,
        "kafka.topics" => topics(ctx, p).await,
        "kafka.topic.describe" => topic_describe(ctx, p).await,
        "kafka.topic.configs" => topic_configs(ctx, p).await,
        "kafka.topic.create" => topic_create(ctx, p).await,
        "kafka.topic.delete" => topic_delete(ctx, p).await,
        "kafka.consume" => consume(inner, ctx, p).await,
        "kafka.consume.stop" => consume_stop(inner, p),
        "kafka.exports" => exports(ctx),
        "kafka.produce" => produce(inner, ctx, p).await,
        "kafka.replay" => replay(inner, ctx, p).await,
        "kafka.collection.save" => collection_save(ctx, p).await,
        "kafka.collection.remove" => collection_remove(ctx, p).await,
        "kafka.collection.list" => collection_list(ctx, p).await,
        "kafka.collection.send" => collection_send(inner, ctx, p).await,
        "kafka.schema" => schema(inner, ctx, p).await,
        "kafka.groups" => groups(ctx, p).await,
        "kafka.group.lag" => group_lag(ctx, p).await,
        "kafka.group.reset" => group_reset(ctx, p).await,
        "kafka.topology" => topology_cmd(ctx, p).await,
        "kafka.links" => links_cmd(ctx, p).await,
        "kafka.broker.install" => inner.broker.install(ctx).await,
        "kafka.broker.start" => broker_start(inner, ctx, p).await,
        "kafka.broker.stop" => inner.broker.stop(ctx).await,
        "kafka.broker.status" => {
            #[derive(Deserialize, Default)]
            struct P {
                #[serde(default)]
                lines: Option<usize>,
            }
            let p: P = params(p)?;
            Ok(inner.broker.status(ctx, p.lines.unwrap_or(50)))
        }
        other => Err(PluginError::UnknownCommand(other.to_owned())),
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> R<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(format!("Kafka task failed: {e}")))?
        .map_err(fail)
}

// ----------------------------------------------------------------- clusters

/// Which cluster: `cluster` in workspace `ws` (falling back to clusters
/// saved for every workspace).
#[derive(Debug, Clone, Default, Deserialize)]
struct Which {
    cluster: String,
    #[serde(default)]
    ws: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

struct Loaded {
    ws: String,
    cluster: Cluster,
}

async fn load(ctx: &ModuleContext, which: &Which) -> R<Loaded> {
    let ws = which.ws.clone().unwrap_or_default();
    for scope in [ws.as_str(), ""] {
        let rows = ctx
            .query(
                "SELECT body FROM kafka_clusters WHERE ws = ?1 AND name = ?2",
                vec![json!(scope), json!(which.cluster)],
            )
            .await?;
        if let Some(body) = rows
            .first()
            .and_then(|r| r.get("body"))
            .and_then(Value::as_str)
        {
            let cluster: Cluster =
                serde_json::from_str(body).map_err(|e| fail(format!("stored cluster: {e}")))?;
            return Ok(Loaded {
                ws: scope.to_owned(),
                cluster,
            });
        }
        if ws.is_empty() {
            break;
        }
    }
    Err(fail(format!("no Kafka cluster named `{}`", which.cluster)))
}

fn secret(ctx: &ModuleContext, ws: &str, name: &str, kind: &str) -> R<Option<String>> {
    Ok(ctx
        .secret(&secret_key(ws, name, kind))?
        .map(|s| s.expose().to_owned()))
}

fn conn(ctx: &ModuleContext, l: &Loaded, which: &Which) -> R<Conn> {
    let creds = Creds {
        sasl: secret(ctx, &l.ws, &l.cluster.name, "sasl")?,
        key: secret(ctx, &l.ws, &l.cluster.name, "key")?,
    };
    conn_with(ctx, l, which, &creds)
}

fn conn_with(ctx: &ModuleContext, l: &Loaded, which: &Which, creds: &Creds) -> R<Conn> {
    for b in &l.cluster.bootstrap {
        ctx.check_network(b)?;
    }
    let settings = l.cluster.client_settings(creds).map_err(fail)?;
    let ms = which
        .timeout_ms
        .or_else(|| ctx.setting(TIMEOUT).and_then(|v| v.as_u64()))
        .unwrap_or(10_000)
        .clamp(500, 120_000);
    Ok(Conn {
        label: l.cluster.name.clone(),
        settings,
        timeout: Duration::from_millis(ms),
    })
}

fn registry_for(
    inner: &Inner,
    ctx: &ModuleContext,
    l: &Loaded,
) -> R<Option<Arc<registry::Client>>> {
    if l.cluster.registry.is_none() {
        return Ok(None);
    }
    let key = format!("{}/{}", l.ws, l.cluster.name);
    if let Some(c) = lock(&inner.registries).get(&key) {
        return Ok(Some(Arc::clone(c)));
    }
    let pw = secret(ctx, &l.ws, &l.cluster.name, "registry")?;
    let made = registry_with(ctx, l, pw)?;
    if let Some(c) = &made {
        lock(&inner.registries).insert(key, Arc::clone(c));
    }
    Ok(made)
}

fn registry_with(
    ctx: &ModuleContext,
    l: &Loaded,
    pw: Option<String>,
) -> R<Option<Arc<registry::Client>>> {
    let Some(r) = &l.cluster.registry else {
        return Ok(None);
    };
    ctx.check_network(&registry::target(&r.url))?;
    let ca_path =
        r.ca.as_ref()
            .or_else(|| l.cluster.tls.as_ref().and_then(|t| t.ca.as_ref()));
    let ca = match ca_path {
        Some(p) => {
            Some(std::fs::read(p).map_err(|e| fail(format!("cannot read the CA file {p}: {e}")))?)
        }
        None => None,
    };
    let auth = match r.auth {
        RegistryAuth::None => registry::Auth::None,
        RegistryAuth::Basic => registry::Auth::Basic(
            r.username.clone().unwrap_or_default(),
            pw.ok_or_else(|| {
                fail(format!(
                    "set the schema registry password for `{}` first",
                    l.cluster.name
                ))
            })?,
        ),
        RegistryAuth::Bearer => registry::Auth::Bearer(pw.ok_or_else(|| {
            fail(format!(
                "set the schema registry token for `{}` first",
                l.cluster.name
            ))
        })?),
    };
    registry::Client::new(&r.url, auth, ca.as_deref())
        .map(|c| Some(Arc::new(c)))
        .map_err(fail)
}

fn guard(ctx: &ModuleContext, c: &Cluster, what: &str, confirm: Option<&Value>) -> R<()> {
    if !c.local() && ctx.setting(REMOTE_WRITES) == Some(Value::Bool(false)) {
        let by = if ctx.setting_locked(REMOTE_WRITES) {
            "your organization's policy"
        } else {
            "your settings"
        };
        return Err(fail(format!(
            "writes to clusters on other machines are turned off by {by} (`{REMOTE_WRITES}`)"
        )));
    }
    c.allow_write(what, confirm).map_err(fail)
}

async fn cluster_save(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        cluster: Cluster,
        #[serde(default)]
        ws: Option<String>,
        /// The profile this one takes the place of, when its name or
        /// workspace changed; its secrets go along.
        #[serde(default)]
        was: Option<Was>,
    }
    let p: P = params(p)?;
    let mut c = p.cluster;
    c.validate().map_err(fail)?;
    if c.production && c.color.is_none() {
        c.color = Some("#d93025".to_owned());
    }
    if c.writes && !c.local() && ctx.setting(REMOTE_WRITES) == Some(Value::Bool(false)) {
        return Err(fail(format!(
            "writes to clusters on other machines are turned off (`{REMOTE_WRITES}`)"
        )));
    }
    let ws = p.ws.unwrap_or_default();
    let summary = format!(
        "Saved Kafka cluster {}{}",
        c.name,
        if c.production { " (production)" } else { "" }
    );
    ctx.record(
        "kafka.cluster.saved",
        (!ws.is_empty()).then(|| ws.clone()),
        json!({"ws": ws, "cluster": c, "summary": summary}),
    )
    .await?;
    lock(&inner.registries).remove(&format!("{ws}/{}", c.name));
    if let Some(was) = p.was {
        let old = was.ws.unwrap_or_default();
        if (old.as_str(), was.name.as_str()) != (ws.as_str(), c.name.as_str()) {
            for kind in SECRETS {
                if let Some(v) = secret(ctx, &old, &was.name, kind)? {
                    ctx.set_secret(&secret_key(&ws, &c.name, kind), Secret::new(v))?;
                }
            }
            forget(inner, ctx, &old, &was.name).await?;
        }
    }
    Ok(json!({"saved": c.name, "local": c.local(), "read_only": !c.local() && !c.writes}))
}

/// Another profile, named by its workspace.
#[derive(Debug, Clone, Deserialize)]
struct Was {
    name: String,
    #[serde(default)]
    ws: Option<String>,
}

/// Takes a profile away, and its secrets out of the keychain.
async fn forget(inner: &Inner, ctx: &ModuleContext, ws: &str, name: &str) -> R<()> {
    ctx.record(
        "kafka.cluster.removed",
        (!ws.is_empty()).then(|| ws.to_owned()),
        json!({"ws": ws, "name": name, "summary": format!("Removed Kafka cluster {name}")}),
    )
    .await?;
    lock(&inner.registries).remove(&format!("{ws}/{name}"));
    for kind in SECRETS {
        let key = secret_key(ws, name, kind);
        if ctx.secret(&key)?.is_some() {
            ctx.delete_secret(&key)?;
        }
    }
    Ok(())
}

async fn cluster_remove(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let l = load(ctx, &w).await?;
    forget(inner, ctx, &l.ws, &l.cluster.name).await?;
    Ok(json!({"removed": l.cluster.name}))
}

fn view(ctx: &ModuleContext, ws: &str, c: &Cluster) -> Value {
    let mut has = BTreeMap::new();
    for kind in SECRETS {
        has.insert(
            *kind,
            ctx.secret(&secret_key(ws, &c.name, kind))
                .ok()
                .flatten()
                .is_some(),
        );
    }
    let mut v = c.view(&has);
    v["ws"] = json!(ws);
    v
}

async fn cluster_list(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        #[serde(default)]
        ws: Option<String>,
    }
    let p: P = params(p)?;
    let ws = p.ws.unwrap_or_default();
    let rows = ctx
        .query(
            "SELECT ws, body FROM kafka_clusters WHERE ws = ?1 OR ws = '' ORDER BY ws DESC, name",
            vec![json!(ws)],
        )
        .await?;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for r in rows {
        let scope = r.get("ws").and_then(Value::as_str).unwrap_or("");
        let Some(c) = r
            .get("body")
            .and_then(Value::as_str)
            .and_then(|b| serde_json::from_str::<Cluster>(b).ok())
        else {
            continue;
        };
        // A workspace's own profile hides a shared one of the same name.
        if seen.insert(c.name.clone()) {
            out.push(view(ctx, scope, &c));
        }
    }
    Ok(json!({
        "clusters": out,
        "remote_writes": {
            "allowed": ctx.setting(REMOTE_WRITES) != Some(Value::Bool(false)),
            "locked": ctx.setting_locked(REMOTE_WRITES),
        },
    }))
}

async fn cluster_get(ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let l = load(ctx, &w).await?;
    Ok(view(ctx, &l.ws, &l.cluster))
}

/// Tries a profile: a saved one by name, or one as it is being written, with
/// secrets that are typed but not kept yet (`was` names the saved profile
/// whose secrets stand in for those left empty).
async fn cluster_test(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct Draft {
        profile: Cluster,
        #[serde(default)]
        secrets: HashMap<String, String>,
        #[serde(default)]
        was: Option<Was>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    }
    let (c, reg) = if p.get("profile").is_some() {
        let d: Draft = params(p)?;
        d.profile.validate().map_err(fail)?;
        let given = |kind: &str| -> R<Option<String>> {
            if let Some(v) = d.secrets.get(kind).filter(|v| !v.is_empty()) {
                return Ok(Some(v.clone()));
            }
            match &d.was {
                Some(w) => secret(ctx, w.ws.as_deref().unwrap_or(""), &w.name, kind),
                None => Ok(None),
            }
        };
        let creds = Creds {
            sasl: given("sasl")?,
            key: given("key")?,
        };
        let pw = given("registry")?;
        let l = Loaded {
            ws: String::new(),
            cluster: d.profile.clone(),
        };
        let w = Which {
            timeout_ms: d.timeout_ms,
            ..Which::default()
        };
        (conn_with(ctx, &l, &w, &creds)?, registry_with(ctx, &l, pw))
    } else {
        let w: Which = params(p)?;
        let l = load(ctx, &w).await?;
        (conn(ctx, &l, &w)?, registry_for(inner, ctx, &l))
    };
    let m = blocking(move || client::metadata(&c, None)).await?;
    let registry = match reg {
        Ok(Some(r)) => match blocking(move || r.subjects()).await {
            Ok(s) => json!({"ok": true, "subjects": s.len()}),
            Err(e) => json!({"ok": false, "error": e.to_string()}),
        },
        Ok(None) => Value::Null,
        Err(e) => json!({"ok": false, "error": e.to_string()}),
    };
    Ok(json!({
        "ok": true,
        "brokers": m.brokers,
        "topics": m.topics.iter().filter(|t| !t.internal()).count(),
        "elapsed_ms": m.elapsed_ms,
        "registry": registry,
    }))
}

async fn secret_set(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        cluster: String,
        #[serde(default)]
        ws: Option<String>,
        kind: String,
        value: String,
    }
    let p: P = params(p)?;
    if !SECRETS.contains(&p.kind.as_str()) {
        return Err(fail("kind should be sasl, key or registry"));
    }
    let ws = p.ws.unwrap_or_default();
    let key = secret_key(&ws, &p.cluster, &p.kind);
    lock(&inner.registries).remove(&format!("{ws}/{}", p.cluster));
    if p.value.is_empty() {
        ctx.delete_secret(&key)?;
        return Ok(json!({"removed": p.kind}));
    }
    ctx.set_secret(&key, Secret::new(p.value))?;
    Ok(json!({"set": p.kind}))
}

// ------------------------------------------------------------------- topics

fn topic_name_ok(t: &str) -> R<()> {
    let ok = !t.is_empty()
        && t.len() <= 249
        && t != "."
        && t != ".."
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if ok {
        Ok(())
    } else {
        Err(fail(format!(
            "`{t}` is not a valid topic name (letters, digits, `.`, `_`, `-`)"
        )))
    }
}

async fn topics(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        #[serde(default)]
        internal: bool,
        #[serde(default)]
        counts: bool,
        #[serde(default)]
        query: Option<String>,
    }
    let p: P = params(p)?;
    let l = load(ctx, &p.which).await?;
    let c = conn(ctx, &l, &p.which)?;
    let mut v =
        blocking(move || client::topics(&c, p.internal, p.counts, p.query.as_deref())).await?;
    v["cluster"] = json!(l.cluster.name);
    v["read_only"] = json!(!l.cluster.local() && !l.cluster.writes);
    v["production"] = json!(l.cluster.production);
    Ok(v)
}

#[derive(Deserialize)]
struct TopicP {
    #[serde(flatten)]
    which: Which,
    topic: String,
}

async fn topic_describe(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: TopicP = params(p)?;
    let l = load(ctx, &p.which).await?;
    let c = conn(ctx, &l, &p.which)?;
    blocking(move || client::describe(&c, &p.topic)).await
}

async fn topic_configs(ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: TopicP = params(p)?;
    let l = load(ctx, &p.which).await?;
    let c = conn(ctx, &l, &p.which)?;
    let entries = client::configs(&c, &p.topic).await.map_err(fail)?;
    Ok(json!({"topic": p.topic, "configs": entries}))
}

async fn settle(c: Conn, topic: &str, there: bool) -> R<()> {
    let topic = topic.to_owned();
    blocking(move || {
        client::settle(&c, &topic, there);
        Ok(())
    })
    .await
}

async fn topic_create(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        topic: String,
        #[serde(default)]
        partitions: Option<i32>,
        #[serde(default)]
        replication: Option<i32>,
        #[serde(default)]
        configs: BTreeMap<String, String>,
        #[serde(default)]
        confirm: Option<Value>,
    }
    let p: P = params(p)?;
    topic_name_ok(&p.topic)?;
    let l = load(ctx, &p.which).await?;
    guard(
        ctx,
        &l.cluster,
        &format!("create topic `{}`", p.topic),
        p.confirm.as_ref(),
    )?;
    let parts = p.partitions.unwrap_or(1).clamp(1, 10_000);
    let rf = p
        .replication
        .unwrap_or(if l.cluster.local() { 1 } else { 3 })
        .clamp(1, 32);
    let c = conn(ctx, &l, &p.which)?;
    client::create_topic(&c, &p.topic, parts, rf, &p.configs)
        .await
        .map_err(fail)?;
    settle(c, &p.topic, true).await?;
    ctx.record(
        "kafka.topic.created",
        (!l.ws.is_empty()).then(|| l.ws.clone()),
        json!({"cluster": l.cluster.name, "topic": p.topic, "partitions": parts, "replication": rf,
               "summary": format!("Created topic {} on {}", p.topic, l.cluster.name)}),
    )
    .await?;
    Ok(json!({"created": p.topic, "partitions": parts, "replication": rf}))
}

async fn topic_delete(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        topic: String,
        #[serde(default)]
        confirm: Option<Value>,
    }
    let p: P = params(p)?;
    let l = load(ctx, &p.which).await?;
    // Deleting loses data, so it is confirmed by the topic's name
    // everywhere, and by the cluster's rules on top.
    let named = p.confirm.as_ref().and_then(Value::as_str) == Some(p.topic.as_str());
    if l.cluster.production {
        return Err(fail(format!(
            "deleting `{}` from production cluster `{}` is not done from here",
            p.topic, l.cluster.name
        )));
    }
    {
        if !named {
            return Err(fail(format!(
                "confirm by giving the topic's name to delete `{}`",
                p.topic
            )));
        }
        guard(
            ctx,
            &l.cluster,
            &format!("delete topic `{}`", p.topic),
            Some(&json!(true)),
        )?;
    }
    let c = conn(ctx, &l, &p.which)?;
    client::delete_topic(&c, &p.topic).await.map_err(fail)?;
    settle(c, &p.topic, false).await?;
    ctx.record(
        "kafka.topic.deleted",
        (!l.ws.is_empty()).then(|| l.ws.clone()),
        json!({"cluster": l.cluster.name, "topic": p.topic,
               "summary": format!("Deleted topic {} on {}", p.topic, l.cluster.name)}),
    )
    .await?;
    Ok(json!({"deleted": p.topic}))
}

// ------------------------------------------------------------------ consume

/// Which messages to keep.
#[derive(Debug, Clone, Default, Deserialize)]
struct Filter {
    /// Anywhere in the key, value or headers.
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    value: Option<String>,
    /// A header `name` or `name=value`.
    #[serde(default)]
    header: Option<String>,
    /// A dotted path into the decoded value (`customer.id`, `items.0.sku`).
    #[serde(default)]
    path: Option<String>,
    /// What the path must equal (any JSON); without it the path must exist.
    #[serde(default)]
    equals: Option<Value>,
    #[serde(default)]
    regex: bool,
    #[serde(default)]
    ignore_case: bool,
}

enum Matcher {
    Sub(String, bool),
    Re(Regex),
}

impl Matcher {
    fn new(s: &str, f: &Filter) -> R<Self> {
        if f.regex {
            let re = RegexBuilder::new(s)
                .case_insensitive(f.ignore_case)
                .size_limit(1 << 20)
                .build()
                .map_err(|e| fail(format!("bad filter pattern: {e}")))?;
            Ok(Self::Re(re))
        } else {
            Ok(Self::Sub(
                if f.ignore_case {
                    s.to_lowercase()
                } else {
                    s.to_owned()
                },
                f.ignore_case,
            ))
        }
    }

    fn hit(&self, text: &str) -> bool {
        match self {
            Self::Sub(s, true) => text.to_lowercase().contains(s.as_str()),
            Self::Sub(s, false) => text.contains(s.as_str()),
            Self::Re(r) => r.is_match(text),
        }
    }
}

struct Compiled {
    text: Option<Matcher>,
    key: Option<Matcher>,
    value: Option<Matcher>,
    header: Option<(String, Option<Matcher>)>,
    path: Option<(Vec<String>, Option<Value>)>,
}

impl Compiled {
    fn new(f: &Filter) -> R<Self> {
        let m = |s: &Option<String>| s.as_deref().map(|s| Matcher::new(s, f)).transpose();
        let header = match &f.header {
            Some(h) => {
                let (n, v) = h
                    .split_once('=')
                    .map_or((h.as_str(), None), |(n, v)| (n, Some(v)));
                Some((n.to_owned(), v.map(|v| Matcher::new(v, f)).transpose()?))
            }
            None => None,
        };
        Ok(Self {
            text: m(&f.text)?,
            key: m(&f.key)?,
            value: m(&f.value)?,
            header,
            path: f
                .path
                .as_ref()
                .map(|p| (p.split('.').map(str::to_owned).collect(), f.equals.clone())),
        })
    }

    fn keep(&self, key: &Value, value: &Value, headers: &[(String, String)]) -> bool {
        let (kt, vt) = (codec::text(key), codec::text(value));
        if let Some(m) = &self.key
            && !m.hit(&kt)
        {
            return false;
        }
        if let Some(m) = &self.value
            && !m.hit(&vt)
        {
            return false;
        }
        if let Some((name, m)) = &self.header {
            let ok = headers
                .iter()
                .any(|(k, v)| k == name && m.as_ref().is_none_or(|m| m.hit(v)));
            if !ok {
                return false;
            }
        }
        if let Some(m) = &self.text {
            let ok = m.hit(&kt) || m.hit(&vt) || headers.iter().any(|(k, v)| m.hit(k) || m.hit(v));
            if !ok {
                return false;
            }
        }
        if let Some((path, want)) = &self.path {
            let mut cur = value;
            for seg in path {
                let next = match cur {
                    Value::Object(o) => o.get(seg),
                    Value::Array(a) => seg.parse::<usize>().ok().and_then(|i| a.get(i)),
                    _ => None,
                };
                let Some(n) = next else { return false };
                cur = n;
            }
            if let Some(w) = want {
                let same = cur == w
                    || (cur.as_str().is_some() && cur.as_str() == w.as_str())
                    || codec::text(cur) == codec::text(w);
                if !same {
                    return false;
                }
            }
        }
        true
    }
}

fn iso(ms: i64) -> Option<String> {
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
}

fn parse_time(v: &Value) -> R<i64> {
    if let Some(n) = v.as_i64() {
        return Ok(n);
    }
    let s = v
        .as_str()
        .ok_or_else(|| fail("timestamp should be milliseconds or an RFC 3339 time"))?;
    let t = time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .map_err(|e| fail(format!("`{s}` is not an RFC 3339 time: {e}")))?;
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).map_err(|e| fail(e.to_string()))
}

#[derive(Debug, Deserialize)]
struct ConsumeP {
    #[serde(flatten)]
    which: Which,
    topic: String,
    /// Names the read, so that `kafka.consume.stop` can end it.
    #[serde(default)]
    read: Option<String>,
    /// `latest` (default), `beginning`, `end`, `offset`, `timestamp`, or
    /// `next` to go on where an earlier read ended.
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    offset: Option<i64>,
    #[serde(default)]
    timestamp: Option<Value>,
    /// The `next` offset of each partition, as an earlier read told it.
    #[serde(default)]
    next: BTreeMap<String, i64>,
    /// Wait for new messages and answer as soon as some are there.
    #[serde(default)]
    follow: bool,
    /// Keys and values as text: JSON exactly as it was sent, so that long
    /// numbers stay what they are.
    #[serde(default)]
    text: bool,
    #[serde(default)]
    partitions: Option<Vec<i32>>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    max_scan: Option<u64>,
    #[serde(default)]
    wait_ms: Option<u64>,
    #[serde(default)]
    key_format: Format,
    #[serde(default)]
    value_format: Format,
    #[serde(default)]
    filter: Filter,
    /// Also write the messages (with their raw bytes) to a JSON Lines file.
    #[serde(default)]
    export: bool,
}

fn message_json(
    m: &Raw,
    kf: Format,
    vf: Format,
    reg: Option<&registry::Client>,
    raw: bool,
) -> (Value, Value, Value, Vec<(String, String)>) {
    let k = codec::decode(m.key.as_deref(), kf, reg);
    let v = codec::decode(m.value.as_deref(), vf, reg);
    let headers: Vec<(String, String)> = m
        .headers
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                v.as_deref()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
                    .unwrap_or_default(),
            )
        })
        .collect();
    let mut out = json!({
        "partition": m.partition,
        "offset": m.offset,
        "timestamp": m.timestamp,
        "time": m.timestamp.and_then(iso),
        "timestamp_type": m.ts_type,
        "key": k.value,
        "key_format": k.format,
        "value": v.value,
        "value_format": v.format,
        "headers": headers.iter().map(|(k, v)| json!({"key": k, "value": v})).collect::<Vec<_>>(),
        "size": m.value.as_ref().map_or(0, Vec::len) + m.key.as_ref().map_or(0, Vec::len),
    });
    if let Some(id) = v.schema_id {
        out["schema_id"] = json!(id);
    }
    if let Some(id) = k.schema_id {
        out["key_schema_id"] = json!(id);
    }
    let notes: Vec<String> = [
        k.note.map(|n| format!("key: {n}")),
        v.note.map(|n| format!("value: {n}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !notes.is_empty() {
        out["note"] = json!(notes.join("; "));
    }
    if raw {
        out["key_b64"] = json!(m.key.as_deref().map(crate::base64::encode));
        out["value_b64"] = json!(m.value.as_deref().map(crate::base64::encode));
        out["headers_b64"] = json!(
            m.headers
                .iter()
                .map(|(k, v)| json!({"key": k, "value": v.as_deref().map(crate::base64::encode)}))
                .collect::<Vec<_>>()
        );
    }
    let (kv, vv) = (out["key"].clone(), out["value"].clone());
    (out, kv, vv, headers)
}

/// A decoded key or value as text; JSON as its bytes have it.
fn shown(raw: Option<&[u8]>, decoded: &Value, format: &Value) -> Option<String> {
    let raw = raw?;
    Some(match (format.as_str(), std::str::from_utf8(raw)) {
        (Some("json"), Ok(s)) => s.to_owned(),
        _ => codec::text(decoded),
    })
}

fn exports_dir(ctx: &ModuleContext) -> R<PathBuf> {
    Ok(ctx
        .data_dir("cache")
        .ok_or_else(|| fail("no cache directory"))?
        .join("kafka")
        .join("exports"))
}

/// The exports on this computer, the newest first.
fn exports(ctx: &ModuleContext) -> R<Value> {
    let mut out: Vec<(u64, Value)> = std::fs::read_dir(exports_dir(ctx)?)
        .map(|rd| rd.flatten().collect::<Vec<_>>())
        .unwrap_or_default()
        .iter()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let at = m
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0));
            Some((at, json!({"file": e.path(), "bytes": m.len(), "at_ms": at})))
        })
        .collect();
    out.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    out.truncate(100);
    Ok(json!({"exports": out.into_iter().map(|(_, v)| v).collect::<Vec<_>>()}))
}

/// Ends a read; it answers with what it has.
fn consume_stop(inner: &Inner, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        read: String,
    }
    let p: P = params(p)?;
    let known = lock(&inner.reads).get(&p.read).cloned();
    if let Some(s) = &known {
        s.store(true, Ordering::Relaxed);
    }
    Ok(json!({"stopped": known.is_some()}))
}

async fn consume(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ConsumeP = params(p)?;
    let reading = Reading::new(inner, p.read.clone());
    let l = load(ctx, &p.which).await?;
    let c = conn(ctx, &l, &p.which)?;
    let reg = registry_for(inner, ctx, &l)?;
    let limit = p.limit.unwrap_or(100).clamp(1, MAX_LIMIT);
    let from = match p.from.as_deref().unwrap_or("latest") {
        "beginning" | "earliest" => From::Beginning,
        "end" | "new" => From::End,
        "latest" => From::Latest(i64::try_from(limit).unwrap_or(100)),
        "offset" => From::Offset(p.offset.ok_or_else(|| fail("from offset needs `offset`"))?),
        "timestamp" | "time" => From::Timestamp(parse_time(
            p.timestamp
                .as_ref()
                .ok_or_else(|| fail("from timestamp needs `timestamp`"))?,
        )?),
        "next" => From::Next,
        other => return Err(fail(format!("unknown start `{other}`"))),
    };
    let wait = Duration::from_millis(
        p.wait_ms
            .unwrap_or(if from == From::End || p.follow {
                5_000
            } else {
                15_000
            })
            .clamp(100, 120_000),
    );
    let max_scan = p.max_scan.unwrap_or(200_000).clamp(1, 10_000_000);
    let filter = Compiled::new(&p.filter)?;
    let export_path = if p.export {
        let dir = exports_dir(ctx)?;
        std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
        Some(dir.join(format!("{}-{}-{}.jsonl", l.cluster.name, p.topic, now_ms())))
    } else {
        None
    };
    let (kf, vf, export) = (p.key_format, p.value_format, export_path.clone());
    let topic = p.topic.clone();
    let partitions = p.partitions.clone();
    let as_text = p.text;
    let stop = Arc::clone(&reading.stop);
    let ask = Ask {
        from,
        starts: p
            .next
            .iter()
            .filter_map(|(k, v)| k.parse().ok().map(|k| (k, *v)))
            .collect(),
        follow: p.follow,
        limit: if matches!(from, From::Latest(_)) {
            usize::MAX
        } else {
            limit
        },
        max_scan,
        max_bytes: MAX_ANSWER,
        wait,
    };
    let t0 = Instant::now();
    let (mut msgs, stats) = blocking(move || {
        let mut file = match &export {
            Some(path) => Some(std::io::BufWriter::new(
                std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?,
            )),
            None => None,
        };
        let mut msgs: Vec<(i64, Value)> = Vec::new();
        let mut werr: Option<String> = None;
        let stats = client::read(&c, &topic, partitions.as_deref(), &ask, &stop, &mut |m| {
            let (j, k, v, h) = message_json(&m, kf, vf, reg.as_deref(), export.is_some());
            if !filter.keep(&k, &v, &h) {
                return false;
            }
            let mut j = j;
            if let Some(f) = file.as_mut()
                && let Err(e) = writeln!(f, "{j}")
            {
                werr = Some(e.to_string());
            }
            if let Some(o) = j.as_object_mut() {
                o.remove("key_b64");
                o.remove("value_b64");
                o.remove("headers_b64");
            }
            if as_text {
                j["key"] = json!(shown(m.key.as_deref(), &j["key"], &j["key_format"]));
                j["value"] = json!(shown(m.value.as_deref(), &j["value"], &j["value_format"]));
            }
            msgs.push((m.timestamp.unwrap_or(0), j));
            true
        })?;
        if let Some(mut f) = file {
            f.flush().map_err(|e| e.to_string())?;
        }
        if let Some(e) = werr {
            return Err(format!("writing the export failed: {e}"));
        }
        Ok((msgs, stats))
    })
    .await?;
    msgs.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1["partition"].as_i64().cmp(&b.1["partition"].as_i64()))
            .then(a.1["offset"].as_i64().cmp(&b.1["offset"].as_i64()))
    });
    let matched = msgs.len();
    if matches!(from, From::Latest(_)) && msgs.len() > limit {
        msgs.drain(..msgs.len() - limit);
    }
    Ok(json!({
        "topic": p.topic,
        "cluster": l.cluster.name,
        "messages": msgs.into_iter().map(|(_, m)| m).collect::<Vec<_>>(),
        "matched": matched,
        "scanned": stats.scanned,
        "reached_end": stats.reached_end,
        "timed_out": stats.timed_out,
        "stopped": stats.stopped,
        "full": stats.full,
        "partitions": stats.partitions,
        "export": export_path,
        "elapsed_ms": u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
    }))
}

// ------------------------------------------------------------------ produce

/// A message as the user writes it.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
struct Draft {
    #[serde(default)]
    key: Value,
    #[serde(default)]
    value: Value,
    /// `{"name": "value"}` or `[{"key": …, "value": …}]`.
    #[serde(default)]
    headers: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    partition: Option<i32>,
    #[serde(default)]
    key_format: Format,
    #[serde(default)]
    value_format: Format,
}

fn header_pairs(h: &Value) -> R<Vec<(String, Value)>> {
    Ok(match h {
        Value::Null => Vec::new(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Value::Array(a) => a
            .iter()
            .map(|x| {
                let k = x
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| fail("each header needs a `key`"))?;
                Ok((k.to_owned(), x.get("value").cloned().unwrap_or(Value::Null)))
            })
            .collect::<R<Vec<_>>>()?,
        _ => return Err(fail("headers should be an object or a list")),
    })
}

/// Expands templates and encodes `count` copies of a draft.
fn build(
    d: &Draft,
    topic: &str,
    count: u64,
    reg: Option<&registry::Client>,
) -> Result<Vec<Out>, String> {
    let headers = header_pairs(&d.headers).map_err(|e| e.to_string())?;
    let now = now_ms();
    let mut out = Vec::new();
    for seq in 1..=count {
        let c = template::Ctx { seq, now_ms: now };
        let key = codec::encode(
            &template::expand(&d.key, c),
            d.key_format,
            &format!("{topic}-key"),
            reg,
        )
        .map_err(|e| format!("key: {e}"))?;
        let value = codec::encode(
            &template::expand(&d.value, c),
            d.value_format,
            &format!("{topic}-value"),
            reg,
        )
        .map_err(|e| format!("value: {e}"))?;
        let headers = headers
            .iter()
            .map(|(k, v)| {
                let v = template::expand(v, c);
                (
                    k.clone(),
                    (!v.is_null()).then(|| codec::text(&v).into_bytes()),
                )
            })
            .collect();
        out.push(Out {
            key,
            value,
            headers,
            partition: d.partition,
        });
    }
    Ok(out)
}

async fn send(
    inner: &Inner,
    ctx: &ModuleContext,
    which: &Which,
    topic: &str,
    confirm: Option<&Value>,
    make: impl FnOnce(Option<&registry::Client>) -> Result<Vec<Out>, String> + Send + 'static,
) -> R<Value> {
    let l = load(ctx, which).await?;
    guard(ctx, &l.cluster, &format!("produce to `{topic}`"), confirm)?;
    let c = conn(ctx, &l, which)?;
    let reg = registry_for(inner, ctx, &l)?;
    let t = topic.to_owned();
    let t0 = Instant::now();
    let results = blocking(move || {
        let msgs = make(reg.as_deref())?;
        if msgs.is_empty() {
            return Err("nothing to send".to_owned());
        }
        client::produce(&c, &t, &msgs)
    })
    .await?;
    let sent = results.iter().filter(|r| r.is_ok()).count();
    let failed = results.len() - sent;
    if !l.cluster.local() {
        ctx.record(
            "kafka.produced",
            (!l.ws.is_empty()).then(|| l.ws.clone()),
            json!({"cluster": l.cluster.name, "topic": topic, "count": sent, "failed": failed,
                   "summary": format!("Sent {sent} message{} to {topic} on {}", if sent == 1 { "" } else { "s" }, l.cluster.name)}),
        )
        .await?;
    }
    let shown: Vec<Value> = results
        .iter()
        .take(50)
        .map(|r| match r {
            Ok((p, o)) => json!({"partition": p, "offset": o}),
            Err(e) => json!({"error": e}),
        })
        .collect();
    if sent == 0 {
        let why = results
            .iter()
            .find_map(|r| r.as_ref().err())
            .cloned()
            .unwrap_or_default();
        return Err(fail(format!("nothing was sent: {why}")));
    }
    Ok(
        json!({"topic": topic, "sent": sent, "failed": failed, "results": shown,
              "elapsed_ms": u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX)}),
    )
}

async fn produce(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        topic: String,
        #[serde(flatten)]
        draft: Draft,
        #[serde(default)]
        count: Option<u64>,
        #[serde(default)]
        confirm: Option<Value>,
    }
    let p: P = params(p)?;
    let count = p.count.unwrap_or(1).clamp(1, MAX_PRODUCE);
    let (d, t) = (p.draft, p.topic.clone());
    send(
        inner,
        ctx,
        &p.which,
        &p.topic,
        p.confirm.as_ref(),
        move |reg| build(&d, &t, count, reg),
    )
    .await
}

async fn replay(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        topic: String,
        file: PathBuf,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        keep_partitions: bool,
        #[serde(default)]
        key_format: Format,
        #[serde(default)]
        value_format: Format,
        #[serde(default)]
        confirm: Option<Value>,
    }
    let p: P = params(p)?;
    let limit = p.limit.unwrap_or(MAX_PRODUCE as usize).clamp(1, 100_000);
    let (file, topic, keep, kf, vf) = (
        p.file.clone(),
        p.topic.clone(),
        p.keep_partitions,
        p.key_format,
        p.value_format,
    );
    send(
        inner,
        ctx,
        &p.which,
        &p.topic,
        p.confirm.as_ref(),
        move |reg| {
            let f = std::fs::File::open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let mut out = Vec::new();
            for (i, line) in std::io::BufReader::new(f).lines().enumerate() {
                if out.len() >= limit {
                    break;
                }
                let line = line.map_err(|e| e.to_string())?;
                if line.trim().is_empty() {
                    continue;
                }
                let v: Value =
                    serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", i + 1))?;
                let raw = |k: &str| -> Result<Option<Option<Vec<u8>>>, String> {
                    match v.get(k) {
                        None => Ok(None),
                        Some(Value::Null) => Ok(Some(None)),
                        Some(Value::String(s)) => crate::base64::decode(s)
                            .map(|b| Some(Some(b)))
                            .ok_or_else(|| format!("line {}: bad base64 in {k}", i + 1)),
                        Some(_) => Err(format!("line {}: {k} should be base64", i + 1)),
                    }
                };
                let key = match raw("key_b64")? {
                    Some(b) => b,
                    None => codec::encode(
                        v.get("key").unwrap_or(&Value::Null),
                        kf,
                        &format!("{topic}-key"),
                        reg,
                    )?,
                };
                let value = match raw("value_b64")? {
                    Some(b) => b,
                    None => codec::encode(
                        v.get("value").unwrap_or(&Value::Null),
                        vf,
                        &format!("{topic}-value"),
                        reg,
                    )?,
                };
                let hs = v
                    .get("headers_b64")
                    .or_else(|| v.get("headers"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let b64 = v.get("headers_b64").is_some();
                let headers = header_pairs(&hs)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|(k, hv)| {
                        let bytes = match (&hv, b64) {
                            (Value::Null, _) => None,
                            (Value::String(s), true) => crate::base64::decode(s),
                            (other, _) => Some(codec::text(other).into_bytes()),
                        };
                        (k, bytes)
                    })
                    .collect();
                out.push(Out {
                    key,
                    value,
                    headers,
                    partition: if keep {
                        v.get("partition")
                            .and_then(Value::as_i64)
                            .and_then(|n| i32::try_from(n).ok())
                    } else {
                        None
                    },
                });
            }
            Ok(out)
        },
    )
    .await
}

// -------------------------------------------------------------- collections

async fn collection_save(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        ws: Option<String>,
        collection: Value,
    }
    let p: P = params(p)?;
    let name = p
        .collection
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let topic = p
        .collection
        .get("topic")
        .and_then(Value::as_str)
        .unwrap_or("");
    if name.is_empty() || name.len() > 100 {
        return Err(fail("a saved message needs a `name`"));
    }
    topic_name_ok(topic)?;
    let _: Draft = serde_json::from_value(p.collection.clone())
        .map_err(|e| fail(format!("invalid message: {e}")))?;
    let ws = p.ws.unwrap_or_default();
    ctx.record(
        "kafka.collection.saved",
        (!ws.is_empty()).then(|| ws.clone()),
        json!({"ws": ws, "collection": p.collection}),
    )
    .await?;
    Ok(json!({"saved": name}))
}

async fn collection_remove(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        ws: Option<String>,
        name: String,
    }
    let p: P = params(p)?;
    let ws = p.ws.unwrap_or_default();
    ctx.record(
        "kafka.collection.removed",
        (!ws.is_empty()).then(|| ws.clone()),
        json!({"ws": ws, "name": p.name}),
    )
    .await?;
    Ok(json!({"removed": p.name}))
}

async fn collections(ctx: &ModuleContext, ws: &str) -> R<Vec<Value>> {
    let rows = ctx
        .query(
            "SELECT body FROM kafka_collections WHERE ws = ?1 OR ws = '' ORDER BY name",
            vec![json!(ws)],
        )
        .await?;
    Ok(rows
        .iter()
        .filter_map(|r| r.get("body").and_then(Value::as_str))
        .filter_map(|b| serde_json::from_str(b).ok())
        .collect())
}

async fn collection_list(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        #[serde(default)]
        ws: Option<String>,
    }
    let p: P = params(p)?;
    Ok(json!({"collections": collections(ctx, &p.ws.unwrap_or_default()).await?}))
}

async fn collection_send(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        ws: Option<String>,
        name: String,
        #[serde(default)]
        cluster: Option<String>,
        #[serde(default)]
        count: Option<u64>,
        #[serde(default)]
        confirm: Option<Value>,
    }
    let p: P = params(p)?;
    let ws = p.ws.clone().unwrap_or_default();
    let all = collections(ctx, &ws).await?;
    let saved = all
        .into_iter()
        .find(|c| c.get("name").and_then(Value::as_str) == Some(p.name.as_str()))
        .ok_or_else(|| fail(format!("no saved message `{}`", p.name)))?;
    let cluster = p
        .cluster
        .or_else(|| {
            saved
                .get("cluster")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .ok_or_else(|| fail("say which cluster to send it to"))?;
    let topic = saved
        .get("topic")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let draft: Draft = serde_json::from_value(saved).map_err(|e| fail(e.to_string()))?;
    let which = Which {
        cluster,
        ws: p.ws,
        timeout_ms: None,
    };
    let count = p.count.unwrap_or(1).clamp(1, MAX_PRODUCE);
    let t = topic.clone();
    send(inner, ctx, &which, &topic, p.confirm.as_ref(), move |reg| {
        build(&draft, &t, count, reg)
    })
    .await
}

async fn schema(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        #[serde(default)]
        id: Option<u32>,
        #[serde(default)]
        subject: Option<String>,
        #[serde(default)]
        topic: Option<String>,
        #[serde(default)]
        key: bool,
    }
    let p: P = params(p)?;
    let l = load(ctx, &p.which).await?;
    let reg = registry_for(inner, ctx, &l)?
        .ok_or_else(|| fail(format!("`{}` has no schema registry", l.cluster.name)))?;
    let subject = p.subject.or_else(|| {
        p.topic
            .map(|t| format!("{t}-{}", if p.key { "key" } else { "value" }))
    });
    let s = match (p.id, subject) {
        (Some(id), _) => blocking(move || reg.by_id(id)).await?,
        (None, Some(sub)) => blocking(move || reg.latest(&sub)).await?,
        (None, None) => return Err(fail("give an `id`, a `subject` or a `topic`")),
    };
    let parsed: Value = serde_json::from_str(&s.text).unwrap_or(Value::String(s.text.clone()));
    Ok(json!({"id": s.id, "kind": s.kind.name(), "schema": parsed}))
}

// ------------------------------------------------------------------- groups

async fn groups(ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let l = load(ctx, &w).await?;
    let c = conn(ctx, &l, &w)?;
    let g = blocking(move || client::groups(&c, None)).await?;
    Ok(json!({"groups": g}))
}

async fn group_lag(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        group: String,
        #[serde(default)]
        topics: Vec<String>,
    }
    let p: P = params(p)?;
    let l = load(ctx, &p.which).await?;
    let c = conn(ctx, &l, &p.which)?;
    let c2 = c.clone();
    let (group, topics) = (p.group.clone(), p.topics.clone());
    let rows = blocking(move || client::lag(&c, &group, &topics)).await?;
    let g = p.group.clone();
    // Members and state, where the cluster allows listing groups.
    let info = blocking(move || client::groups(&c2, Some(&g))).await;
    let mut by_topic: BTreeMap<String, (i64, Vec<&client::Lag>)> = BTreeMap::new();
    for r in &rows {
        let e = by_topic.entry(r.topic.clone()).or_default();
        e.0 += r.lag.unwrap_or(0);
        e.1.push(r);
    }
    let total: i64 = by_topic.values().map(|(n, _)| n).sum();
    let mut out = json!({
        "group": p.group,
        "total_lag": total,
        "topics": by_topic.iter().map(|(t, (n, ps))| json!({"topic": t, "lag": n, "partitions": ps})).collect::<Vec<_>>(),
    });
    match info {
        Ok(g) => {
            if let Some(first) = g.first() {
                out["state"] = first["state"].clone();
                out["members"] = first["members"].clone();
            }
        }
        Err(e) => out["state_note"] = json!(e.to_string()),
    }
    Ok(out)
}

async fn group_reset(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        group: String,
        topic: String,
        /// `earliest`, `latest`, `offset`, `timestamp` or `shift`.
        to: String,
        #[serde(default)]
        value: Option<Value>,
        #[serde(default)]
        partitions: Option<Vec<i32>>,
        /// Without it, only the plan is returned.
        #[serde(default)]
        apply: bool,
        #[serde(default)]
        confirm: Option<Value>,
    }
    let p: P = params(p)?;
    let num = |v: &Option<Value>| {
        v.as_ref()
            .and_then(Value::as_i64)
            .ok_or_else(|| fail(format!("`{}` needs a number `value`", p.to)))
    };
    let to = match p.to.as_str() {
        "earliest" => To::Earliest,
        "latest" => To::Latest,
        "offset" => To::Offset(num(&p.value)?),
        "shift" => To::Shift(num(&p.value)?),
        "timestamp" => To::Timestamp(parse_time(
            p.value
                .as_ref()
                .ok_or_else(|| fail("`timestamp` needs a `value`"))?,
        )?),
        other => return Err(fail(format!("unknown reset `{other}`"))),
    };
    let l = load(ctx, &p.which).await?;
    if p.apply {
        guard(
            ctx,
            &l.cluster,
            &format!("move the offsets of `{}`", p.group),
            p.confirm.as_ref(),
        )?;
    }
    let c = conn(ctx, &l, &p.which)?;
    let (group, topic, parts, apply) = (
        p.group.clone(),
        p.topic.clone(),
        p.partitions.clone(),
        p.apply,
    );
    let plan =
        blocking(move || client::reset(&c, &group, &topic, parts.as_deref(), to, apply)).await?;
    if p.apply {
        ctx.record(
            "kafka.offsets.reset",
            (!l.ws.is_empty()).then(|| l.ws.clone()),
            json!({"cluster": l.cluster.name, "group": p.group, "topic": p.topic, "to": p.to, "plan": plan,
                   "summary": format!("Moved {} on {} to {} ({})", p.group, p.topic, p.to, l.cluster.name)}),
        )
        .await?;
    }
    Ok(json!({"group": p.group, "topic": p.topic, "applied": p.apply, "partitions": plan}))
}

// ---------------------------------------------------------- topology, links

async fn topology_cmd(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        text: Option<String>,
        /// A run of the run manager (`ws/name` or `name`).
        #[serde(default)]
        run: Option<String>,
        #[serde(default)]
        ws: Option<String>,
        /// An HTTP endpoint on this machine that serves the description.
        #[serde(default)]
        url: Option<String>,
    }
    let p: P = params(p)?;
    let (text, source) = if let Some(t) = p.text {
        (t, "text")
    } else if let Some(run) = p.run {
        let mut target = json!({"run": run});
        if let Some(ws) = &p.ws {
            target["ws"] = json!(ws);
        }
        let mut q = target.clone();
        q["query"] = json!("Topologies:");
        q["limit"] = json!(1);
        let hit = ctx.invoke("run.logs", q).await?;
        let n = hit["lines"]
            .as_array()
            .and_then(|a| a.last())
            .and_then(|l| l["n"].as_u64())
            .ok_or_else(|| {
                fail("the run has not logged a topology (Kafka Streams logs it at start)")
            })?;
        let mut q = target;
        q["after"] = json!(n.saturating_sub(1));
        q["limit"] = json!(2_000);
        let lines = ctx.invoke("run.logs", q).await?;
        let text: Vec<&str> = lines["lines"]
            .as_array()
            .map(|a| a.iter().filter_map(|l| l["text"].as_str()).collect())
            .unwrap_or_default();
        (text.join("\n"), "run")
    } else if let Some(url) = p.url {
        (fetch_local(ctx, &url).await?, "url")
    } else {
        return Err(fail("give `text`, `run` or `url`"));
    };
    let t = topology::parse(&text).map_err(fail)?;
    Ok(json!({"source": source, "topology": t, "mermaid": t.mermaid()}))
}

async fn fetch_local(ctx: &ModuleContext, url: &str) -> R<String> {
    let target = registry::target(url);
    let host = crate::cluster::split_host(&target)
        .map(|(h, _)| h.to_owned())
        .unwrap_or_default();
    let local = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !local || !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(fail(
            "topologies are read from apps on this machine only (http://localhost:…)",
        ));
    }
    ctx.check_network(&target)?;
    let url = url.to_owned();
    blocking(move || {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .new_agent();
        let resp = agent.get(&url).call().map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let body = resp
            .into_body()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!("{url} answered {status}"));
        }
        // An endpoint may wrap the description in JSON.
        if let Ok(v) = serde_json::from_str::<Value>(&body) {
            let mut found = None;
            let mut stack = vec![&v];
            while let Some(x) = stack.pop() {
                match x {
                    Value::String(s) if s.contains("Sub-topology") => {
                        found = Some(s.clone());
                        break;
                    }
                    Value::Object(o) => stack.extend(o.values()),
                    Value::Array(a) => stack.extend(a.iter()),
                    _ => {}
                }
            }
            if let Some(s) = found {
                return Ok(s);
            }
        }
        Ok(body)
    })
    .await
}

async fn links_cmd(ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        ws: Option<String>,
        #[serde(default)]
        roots: Vec<PathBuf>,
        #[serde(default)]
        topic: Option<String>,
    }
    let p: P = params(p)?;
    let mut roots = p.roots;
    if let Some(ws) = &p.ws {
        let rows = ctx
            .query(
                "SELECT path FROM workspace_worktrees WHERE ws = ?1",
                vec![json!(ws)],
            )
            .await?;
        roots.extend(
            rows.iter()
                .filter_map(|r| r.get("path").and_then(Value::as_str))
                .map(PathBuf::from),
        );
    }
    if roots.is_empty() {
        return Err(fail("give a workspace (`ws`) or folders (`roots`)"));
    }
    roots.retain(|r| r.is_dir());
    let t0 = Instant::now();
    let found = blocking(move || Ok(links::scan(&roots))).await?;
    let topics: Vec<Value> = found
        .topics
        .iter()
        .filter(|(t, _)| p.topic.as_ref().is_none_or(|w| w == *t))
        .map(|(t, sites)| {
            let by = |role: &str| sites.iter().filter(|s| s.role == role).collect::<Vec<_>>();
            json!({"topic": t, "producers": by("produces"), "consumers": by("consumes"), "config": by("config")})
        })
        .collect();
    Ok(json!({
        "topics": topics,
        "unresolved": found.unresolved,
        "files_scanned": found.files_scanned,
        "elapsed_ms": u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
    }))
}

// ------------------------------------------------------------------- broker

async fn broker_start(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        #[serde(default)]
        port: Option<u16>,
        #[serde(default)]
        fresh: bool,
    }
    let p: P = params(p)?;
    let mut v = inner.broker.start(ctx, p.port, p.fresh).await?;
    let Some(bootstrap) = v["bootstrap"].as_str().map(str::to_owned) else {
        return Ok(v);
    };
    // Keep a `local` profile pointing at it.
    let existing = load(
        ctx,
        &Which {
            cluster: "local".to_owned(),
            ws: None,
            timeout_ms: None,
        },
    )
    .await
    .ok();
    let up_to_date = existing
        .as_ref()
        .is_some_and(|l| l.cluster.bootstrap == [bootstrap.clone()]);
    if !up_to_date {
        let mut c = existing.map_or_else(
            || Cluster {
                name: "local".to_owned(),
                ..Cluster::default()
            },
            |l| l.cluster,
        );
        c.bootstrap = vec![bootstrap];
        ctx.record(
            "kafka.cluster.saved",
            None,
            json!({"ws": "", "cluster": c, "summary": "Saved Kafka cluster local"}),
        )
        .await?;
    }
    v["cluster"] = json!("local");
    Ok(v)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn f(v: Value) -> Compiled {
        Compiled::new(&serde_json::from_value(v).unwrap()).unwrap()
    }

    #[test]
    fn filters() {
        let k = json!("order-17");
        let v = json!({"customer": {"id": 42, "tier": "Gold"}, "items": [{"sku": "A-1"}]});
        let h = vec![("trace".to_owned(), "abc".to_owned())];
        assert!(f(json!({})).keep(&k, &v, &h));
        assert!(f(json!({"key": "order-1"})).keep(&k, &v, &h));
        assert!(!f(json!({"key": "order-2"})).keep(&k, &v, &h));
        assert!(f(json!({"value": "gold", "ignore_case": true})).keep(&k, &v, &h));
        assert!(!f(json!({"value": "gold"})).keep(&k, &v, &h));
        assert!(
            f(json!({"text": "abc"})).keep(&k, &v, &h),
            "headers are searched"
        );
        assert!(f(json!({"header": "trace=ab"})).keep(&k, &v, &h));
        assert!(!f(json!({"header": "span"})).keep(&k, &v, &h));
        assert!(f(json!({"path": "customer.id", "equals": 42})).keep(&k, &v, &h));
        assert!(f(json!({"path": "customer.id", "equals": "42"})).keep(&k, &v, &h));
        assert!(f(json!({"path": "items.0.sku"})).keep(&k, &v, &h));
        assert!(!f(json!({"path": "items.1.sku"})).keep(&k, &v, &h));
        assert!(f(json!({"key": r"^order-\d+$", "regex": true})).keep(&k, &v, &h));
        assert!(
            Compiled::new(&serde_json::from_value(json!({"key": "(", "regex": true})).unwrap())
                .is_err()
        );
    }

    #[test]
    fn topic_names() {
        assert!(topic_name_ok("orders.v1_x-y").is_ok());
        for bad in ["", ".", "a b", "a/b", &"x".repeat(250)] {
            assert!(topic_name_ok(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_time(&json!("1970-01-01T00:00:01Z")).unwrap(), 1000);
        assert_eq!(parse_time(&json!(5)).unwrap(), 5);
        assert!(parse_time(&json!("yesterday")).is_err());
    }
}
