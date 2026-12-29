//! Command handlers.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use plugin_sdk::{ModuleContext, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{self, Context, is_name};
use crate::tool::{Asks, Target, kubectl, shell};
use crate::{R, around, fail, forward, lock, logs, params, shrink, usage, watch};

/// A command that fetches a file may open the browser to sign in.
const FETCH: Duration = Duration::from_secs(300);
/// A fetched or pasted file that was never saved goes after this.
const PENDING: Duration = Duration::from_secs(3600);
const MAX_FILE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub(crate) struct Inner {
    asks: Arc<Asks>,
    watches: Arc<watch::Watches>,
    logs: Arc<logs::Logs>,
    forwards: Arc<forward::Forwards>,
    /// Which `kubectl`, and its version: asked once.
    version: std::sync::Mutex<Option<(PathBuf, String)>>,
}

impl Inner {
    pub(crate) async fn close(&self) {
        // The host ends the processes themselves.
        self.watches.end(None, |_| true).await;
        self.watches.usage.end(|_| true);
        self.logs.end();
        self.forwards.end();
    }
}

pub(crate) async fn invoke(
    inner: &Arc<Inner>,
    ctx: &ModuleContext,
    command: &str,
    p: Value,
) -> R<Value> {
    match command {
        "kube.tool" => tool(inner, ctx).await,
        "kube.look" => look(inner, ctx, p).await,
        "kube.save" => save(inner, ctx, p).await,
        "kube.remove" => remove(inner, ctx, p).await,
        "kube.list" => list(ctx).await,
        "kube.again" => again(inner, ctx, p).await,
        "kube.test" => test(inner, ctx, p).await,
        "kube.namespaces" => namespaces(inner, ctx, p).await,
        "kube.overview" => overview(inner, ctx, p).await,
        "kube.things" => things(inner, ctx, p).await,
        "kube.usage" => used(inner, ctx, p).await,
        "kube.text" => text(inner, ctx, p).await,
        "kube.around" => around_it(inner, ctx, p).await,
        "kube.data" => data(inner, ctx, p).await,
        "kube.log.open" => log_open(inner, ctx, p).await,
        "kube.log.read" => {
            let p: LogAt = params(p)?;
            Ok(inner.logs.read(p.id, p.after))
        }
        "kube.log.close" => {
            let p: LogAt = params(p)?;
            inner.logs.close(ctx, p.id).await;
            Ok(json!({}))
        }
        "kube.forward" => forward(inner, ctx, p).await,
        "kube.forward.stop" => {
            #[derive(Deserialize)]
            struct P {
                id: u64,
            }
            let p: P = params(p)?;
            inner.forwards.stop(ctx, |id, _| id == p.id).await;
            Ok(json!({}))
        }
        "kube.forwards" => Ok(json!({"forwards": inner.forwards.list()})),
        "kube.shell" => shell_for(ctx, p).await,
        other => Err(PluginError::UnknownCommand(other.to_owned())),
    }
}

#[derive(Debug, Deserialize)]
struct LogAt {
    id: u64,
    #[serde(default)]
    after: u64,
}

async fn tool(inner: &Inner, ctx: &ModuleContext) -> R<Value> {
    let path = match kubectl(ctx) {
        Ok(p) => p,
        Err(e) => return Ok(json!({"path": null, "why": plain(&e)})),
    };
    let known = lock(&inner.version)
        .as_ref()
        .filter(|(p, _)| *p == path)
        .map(|(_, v)| v.clone());
    let version = match known {
        Some(v) => v,
        None => {
            let said = inner
                .asks
                .run(
                    ctx,
                    path.clone(),
                    ["version", "--client", "-o", "json"]
                        .map(str::to_owned)
                        .to_vec(),
                    std::collections::BTreeMap::new(),
                    Duration::from_secs(20),
                )
                .await?;
            let v = serde_json::from_slice::<Value>(&said.out)
                .ok()
                .and_then(|v| v["clientVersion"]["gitVersion"].as_str().map(str::to_owned))
                .unwrap_or_default();
            *lock(&inner.version) = Some((path.clone(), v.clone()));
            v
        }
    };
    Ok(json!({"path": path, "version": version}))
}

pub(crate) fn plain(e: &PluginError) -> String {
    match e {
        PluginError::Failed(s) => s.clone(),
        other => other.to_string(),
    }
}

// ------------------------------------------------------------ connections

/// A connection under its name.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct Connection {
    name: String,
    context: String,
    /// What is looked at first; the one of the context when empty, `*` for all.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    namespace: String,
    #[serde(default)]
    production: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    /// A file of ours, by its name in the folder for them. Else the person's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    kept: String,
    /// The person's own files, as `KUBECONFIG` names them; the usual place when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    files: String,
    /// Fetches the file anew.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    command: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    server: String,
}

/// The folder for files we keep, for nobody else to read.
fn folder(ctx: &ModuleContext) -> R<PathBuf> {
    let dir = ctx
        .data_dir("clusters")
        .ok_or_else(|| fail("no place to keep files"))?;
    std::fs::create_dir_all(&dir).map_err(|e| fail(format!("{}: {e}", dir.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// Writes a file that only its owner may read; never for a moment another way.
fn write_own(path: &Path, content: &str) -> R<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
        .and_then(|mut f| f.write_all(content.as_bytes()))
        .map_err(|e| fail(format!("{}: {e}", path.display())))
}

fn some_id() -> R<String> {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).map_err(|e| fail(e.to_string()))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// An id of ours, never a path out of the folder.
fn ours(dir: &Path, name: &str) -> R<PathBuf> {
    let fine = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if fine {
        Ok(dir.join(format!("{name}.yaml")))
    } else {
        Err(fail("no such file"))
    }
}

fn read_file(path: &Path) -> R<String> {
    let len = std::fs::metadata(path)
        .map_err(|e| fail(format!("{} cannot be read: {e}", path.display())))?
        .len();
    if len > MAX_FILE {
        return Err(fail(format!(
            "{} is too large for a kubeconfig",
            path.display()
        )));
    }
    std::fs::read_to_string(path)
        .map_err(|e| fail(format!("{} cannot be read: {e}", path.display())))
}

/// The person's own files, where `kubectl` looks for them.
fn usual() -> Vec<PathBuf> {
    if let Some(v) = std::env::var_os("KUBECONFIG").filter(|v| !v.is_empty()) {
        return std::env::split_paths(&v)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    home.map(|h| PathBuf::from(h).join(".kube").join("config"))
        .into_iter()
        .collect()
}

/// Contexts of several files; the first that names one has it.
fn contexts_of(files: &[PathBuf]) -> R<Vec<Context>> {
    let mut out: Vec<Context> = Vec::new();
    let mut failed = None;
    for f in files {
        match read_file(f).and_then(|t| config::contexts(&t).map_err(fail)) {
            Ok(more) => {
                for c in more {
                    if !out.iter().any(|o| o.name == c.name) {
                        out.push(c);
                    }
                }
            }
            Err(e) => failed = Some(e),
        }
    }
    match failed {
        Some(e) if out.is_empty() => Err(e),
        _ => Ok(out),
    }
}

/// Takes away what was fetched or pasted and never saved.
fn tidy(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = f
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|e| e > PENDING);
        if old && f.file_name().to_string_lossy().starts_with("new-") {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Runs the person's command with a new file in `KUBECONFIG`; what it wrote
/// there, or else what it printed, is the kubeconfig.
async fn fetch(inner: &Inner, ctx: &ModuleContext, command: &str, into: &Path) -> R<()> {
    let _ = std::fs::remove_file(into);
    let (program, args) = shell(command);
    let mut env = std::collections::BTreeMap::new();
    env.insert("KUBECONFIG".to_owned(), into.to_string_lossy().into_owned());
    let said = inner.asks.run(ctx, program, args, env, FETCH).await?;
    let printed = said.text();
    let wrote = std::fs::metadata(into).is_ok_and(|m| m.len() > 0);
    if wrote {
        // Whoever wrote it may have let others read it.
        let content = read_file(into)?;
        write_own(into, &content)?;
    } else if printed.contains("contexts:") || printed.contains("\"contexts\"") {
        write_own(into, &printed)?;
    } else {
        let mut lines = said.err;
        lines.extend(printed.lines().map(str::to_owned));
        let from = lines.len().saturating_sub(12);
        let words = lines.split_off(from).join("\n");
        return Err(fail(if said.ok {
            format!("The command wrote no kubeconfig.\n{words}")
        } else {
            format!("The command failed.\n{words}")
        }));
    }
    Ok(())
}

/// What a file, a text, a command or the person's own place holds: its
/// contexts, before anything is kept or run.
async fn look(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize, Default)]
    struct P {
        path: Option<String>,
        text: Option<String>,
        command: Option<String>,
        /// All of it was saved, or none will be.
        forget: Option<String>,
    }
    let p: P = params(p)?;
    let dir = folder(ctx)?;
    tidy(&dir);
    if let Some(id) = p.forget {
        if id.starts_with("new-") {
            drop_kept(ctx, &id);
        }
        return Ok(json!({}));
    }
    if let Some(path) = p.path {
        return Ok(json!({"path": path, "contexts": contexts_of(&[PathBuf::from(&path)])?}));
    }
    if p.text.is_none() && p.command.is_none() {
        let files: Vec<PathBuf> = usual().into_iter().filter(|f| f.is_file()).collect();
        let contexts = if files.is_empty() {
            Vec::new()
        } else {
            contexts_of(&files)?
        };
        return Ok(json!({"usual": true, "files": files, "contexts": contexts}));
    }
    let pending = format!("new-{}", some_id()?);
    let file = ours(&dir, &pending)?;
    let got = match (&p.text, &p.command) {
        (Some(t), _) => write_own(&file, t),
        (_, Some(c)) => fetch(inner, ctx, c, &file).await,
        _ => Ok(()),
    }
    .and_then(|()| contexts_of(std::slice::from_ref(&file)));
    match got {
        Ok(contexts) => Ok(json!({
            "pending": pending,
            "contexts": contexts,
            "secret": p.command.as_deref().is_some_and(config::has_secret),
        })),
        Err(e) => {
            let _ = std::fs::remove_file(&file);
            Err(e)
        }
    }
}

async fn all(ctx: &ModuleContext) -> R<Vec<Connection>> {
    let rows = ctx
        .query(
            "SELECT body FROM kube_connections ORDER BY name COLLATE NOCASE",
            vec![],
        )
        .await?;
    Ok(rows
        .iter()
        .filter_map(|r| serde_json::from_str(r.get("body")?.as_str()?).ok())
        .collect())
}

async fn load(ctx: &ModuleContext, name: &str) -> R<Connection> {
    all(ctx)
        .await?
        .into_iter()
        .find(|c| c.name == name)
        .ok_or_else(|| fail(format!("no connection named {name}")))
}

fn target(ctx: &ModuleContext, c: &Connection, namespace: Option<&str>) -> R<Target> {
    let namespace = namespace.unwrap_or(&c.namespace);
    if !matches!(namespace, "" | "*") && !is_name(namespace) {
        return Err(fail(format!("{namespace} is no namespace")));
    }
    let files = if c.kept.is_empty() {
        c.files.clone()
    } else {
        ours(&folder(ctx)?, &c.kept)?.to_string_lossy().into_owned()
    };
    Ok(Target {
        files,
        context: c.context.clone(),
        namespace: namespace.to_owned(),
    })
}

/// Where a connection's file comes from.
#[derive(Debug, Default, Deserialize)]
struct From {
    path: Option<String>,
    pending: Option<String>,
    #[serde(default)]
    usual: bool,
}

/// Makes the one context of a file a file of its own, with all it needs
/// inside. `kubectl` does it, so nothing of the file is lost on the way.
async fn keep(inner: &Inner, ctx: &ModuleContext, from: &Path, context: &str) -> R<String> {
    let dir = folder(ctx)?;
    let t = Target {
        files: from.to_string_lossy().into_owned(),
        context: context.to_owned(),
        namespace: String::new(),
    };
    let own = ["config", "view", "--raw", "--flatten", "--minify"];
    let text = inner.asks.ask(ctx, &t, &own).await?;
    config::contexts(&text).map_err(fail)?;
    let id = some_id()?;
    write_own(&ours(&dir, &id)?, &text)?;
    Ok(id)
}

fn drop_kept(ctx: &ModuleContext, id: &str) {
    if let Ok(f) = folder(ctx).and_then(|d| ours(&d, id)) {
        let _ = std::fs::remove_file(f);
    }
}

async fn save(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        connection: Connection,
        #[serde(default)]
        from: Option<From>,
        #[serde(default)]
        was: Option<String>,
    }
    let p: P = params(p)?;
    let mut c = p.connection;
    c.name = c.name.trim().to_owned();
    if c.name.is_empty() || c.name.chars().count() > 80 || c.name.chars().any(char::is_control) {
        return Err(fail("Give it a name of up to 80 letters."));
    }
    c.namespace = c.namespace.trim().to_owned();
    if !matches!(c.namespace.as_str(), "" | "*") && !is_name(&c.namespace) {
        return Err(fail(format!("{} is no namespace.", c.namespace)));
    }
    if config::has_secret(&c.command) {
        c.command.clear();
    }
    let have = all(ctx).await?;
    if have
        .iter()
        .any(|o| o.name == c.name && p.was.as_deref() != Some(&o.name))
    {
        return Err(fail(format!(
            "There is a connection named {} already.",
            c.name
        )));
    }
    let old = p
        .was
        .as_ref()
        .and_then(|w| have.iter().find(|o| o.name == *w));
    (c.kept, c.files) = old.map_or_else(Default::default, |o| (o.kept.clone(), o.files.clone()));
    let from = p.from.unwrap_or_default();
    let source = match (&from.path, &from.pending) {
        (Some(f), _) => Some(PathBuf::from(f)),
        (_, Some(id)) => Some(ours(&folder(ctx)?, id)?),
        _ => None,
    };
    if let Some(f) = &source {
        c.kept = keep(inner, ctx, f, &c.context).await?;
        c.files.clear();
    } else if from.usual {
        // The person's own file stays where it is: their other tools renew it there.
        c.kept.clear();
        c.files = std::env::join_paths(usual())
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default();
    } else if old.is_none() {
        return Err(fail("Where is its kubeconfig?"));
    }
    if let Some(at) = contexts_of(&files_of(ctx, &c)?)?
        .into_iter()
        .find(|x| x.name == c.context)
    {
        c.server = at.server;
    } else {
        if source.is_some() {
            drop_kept(ctx, &c.kept);
        }
        return Err(fail(format!("The file has no context {}.", c.context)));
    }
    ctx.record(
        "kube.connection.saved",
        None,
        json!({"connection": c, "was": p.was, "summary": format!("Saved cluster connection {}", c.name)}),
    )
    .await?;
    if let Some(o) = old {
        if !o.kept.is_empty() && o.kept != c.kept {
            drop_kept(ctx, &o.kept);
        }
        end(inner, ctx, &o.name).await;
    }
    Ok(json!({"saved": c.name}))
}

fn files_of(ctx: &ModuleContext, c: &Connection) -> R<Vec<PathBuf>> {
    let t = target(ctx, c, Some(""))?;
    Ok(if t.files.is_empty() {
        usual()
    } else {
        std::env::split_paths(&t.files).collect()
    }
    .into_iter()
    .filter(|f| f.is_file())
    .collect())
}

/// Ends all that goes on for a connection.
async fn end(inner: &Inner, ctx: &ModuleContext, name: &str) {
    let key = format!("{name}\n");
    inner.watches.end(Some(ctx), |k| k.starts_with(&key)).await;
    inner.watches.usage.end(|k| k.starts_with(&key));
    inner
        .forwards
        .stop(ctx, |_, about| about["connection"] == name)
        .await;
}

#[derive(Debug, Deserialize)]
struct Which {
    connection: String,
    #[serde(default)]
    namespace: Option<String>,
}

async fn remove(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let c = load(ctx, &w.connection).await?;
    end(inner, ctx, &c.name).await;
    ctx.record(
        "kube.connection.removed",
        None,
        json!({"name": c.name, "summary": format!("Removed cluster connection {}", c.name)}),
    )
    .await?;
    if !c.kept.is_empty() {
        drop_kept(ctx, &c.kept);
    }
    Ok(json!({"removed": c.name}))
}

async fn list(ctx: &ModuleContext) -> R<Value> {
    let mut out = Vec::new();
    for c in all(ctx).await? {
        let mut v = serde_json::to_value(&c).unwrap_or_default();
        let at = files_of(ctx, &c)
            .and_then(|f| contexts_of(&f))
            .ok()
            .and_then(|l| l.into_iter().find(|x| x.name == c.context));
        v["missing"] = json!(at.is_none());
        if let Some(at) = at {
            v["sign_in"] = json!(at.sign_in);
            v["runs"] = json!(at.command);
            v["insecure"] = json!(at.insecure);
            if c.namespace.is_empty() {
                v["usual_namespace"] = json!(at.namespace);
            }
        }
        out.push(v);
    }
    Ok(json!({"connections": out}))
}

/// Fetches a connection's file anew with the command it came from.
async fn again(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let mut c = load(ctx, &w.connection).await?;
    if c.command.is_empty() || c.kept.is_empty() {
        return Err(fail("Its file did not come from a command."));
    }
    let file = ours(&folder(ctx)?, &format!("new-{}", some_id()?))?;
    let kept = match fetch(inner, ctx, &c.command, &file).await {
        Ok(()) => keep(inner, ctx, &file, &c.context).await,
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&file);
    let old = std::mem::replace(&mut c.kept, kept?);
    ctx.record(
        "kube.connection.saved",
        None,
        json!({"connection": c, "summary": format!("Fetched the kubeconfig of {} again", c.name)}),
    )
    .await?;
    drop_kept(ctx, &old);
    end(inner, ctx, &c.name).await;
    Ok(json!({"saved": c.name}))
}

/// Whether the cluster answers and lets this person see pods.
async fn test(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        connection: Option<String>,
        #[serde(default)]
        context: String,
        #[serde(default)]
        namespace: String,
        #[serde(default)]
        from: From,
    }
    let p: P = params(p)?;
    let t = match (&p.connection, &p.from) {
        (Some(name), _) => target(ctx, &load(ctx, name).await?, None)?,
        (_, from) => {
            let files = match (&from.path, &from.pending) {
                (Some(f), _) => f.clone(),
                (_, Some(id)) => ours(&folder(ctx)?, id)?.to_string_lossy().into_owned(),
                _ => String::new(),
            };
            let c = Connection {
                context: p.context,
                namespace: p.namespace,
                files,
                ..Connection::default()
            };
            target(ctx, &c, None)?
        }
    };
    let began = Instant::now();
    let said = inner
        .asks
        .ask(
            ctx,
            &Target {
                namespace: String::new(),
                ..t.clone()
            },
            &["get", "--raw", "/version"],
        )
        .await?;
    let elapsed = began.elapsed();
    let version = serde_json::from_str::<Value>(&said)
        .ok()
        .and_then(|v| v["gitVersion"].as_str().map(str::to_owned));
    let may = inner
        .asks
        .try_ask(ctx, &t, &["auth", "can-i", "list", "pods"])
        .await?;
    // `yes` or `no`; a failure to sign in is neither.
    let word = may.text();
    if !matches!(word.trim(), "yes" | "no") {
        return Err(fail(may.why()));
    }
    Ok(json!({
        "version": version,
        "sees_pods": word.trim() == "yes",
        "elapsed_ms": u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
    }))
}

// ---------------------------------------------------------------- reading

async fn at(ctx: &ModuleContext, w: &Which) -> R<Target> {
    target(
        ctx,
        &load(ctx, &w.connection).await?,
        w.namespace.as_deref(),
    )
}

async fn namespaces(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let mut t = at(ctx, &w).await?;
    t.namespace.clear();
    let own = ["get", "namespaces", "-o", "name"];
    let said = inner.asks.try_ask(ctx, &t, &own).await?;
    if !said.ok {
        // Many may not list them, and know theirs by name.
        let why = said.why();
        return if why.contains("orbidden") {
            Ok(json!({"namespaces": [], "forbidden": true}))
        } else {
            Err(fail(why))
        };
    }
    let text = said.text();
    let names: Vec<&str> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("namespace/"))
        .collect();
    Ok(json!({"namespaces": names}))
}

async fn overview(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        #[serde(default)]
        rev: u64,
    }
    let p: P = params(p)?;
    let t = at(ctx, &p.which).await?;
    let key = format!("{}\n{}", p.which.connection, t.namespace);
    Ok(inner.watches.look(ctx, &inner.asks, &key, t, p.rev).await)
}

/// What containers use, may use and used, and how they ended.
async fn used(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        minutes: Option<i64>,
        #[serde(default)]
        prometheus: Option<String>,
    }
    let p: P = params(p)?;
    let c = load(ctx, &p.which.connection).await?;
    let t = target(ctx, &c, p.which.namespace.as_deref())?;
    let key = format!("{}\n{}", p.which.connection, t.namespace);
    let ask = usage::Ask {
        name: p.name.unwrap_or_default(),
        minutes: p.minutes.unwrap_or(30).clamp(5, 24 * 60),
        prometheus: p.prometheus.unwrap_or_default(),
        google: usage::google(&c.context, &c.server, &c.command),
    };
    let usage = &inner.watches.usage;
    usage.tell(ctx, &inner.asks, &key, &t, ask).await
}

async fn things(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        which: Which,
        part: String,
        /// Events of these only.
        #[serde(default)]
        of: Vec<Of>,
    }
    #[derive(Deserialize)]
    struct Of {
        kind: String,
        name: String,
    }
    let p: P = params(p)?;
    let t = at(ctx, &p.which).await?;
    let kinds = match p.part.as_str() {
        "network" => "services,ingresses.networking.k8s.io,networkpolicies.networking.k8s.io",
        "config" => "configmaps",
        "limits" => "resourcequotas,limitranges,horizontalpodautoscalers.autoscaling",
        "events" => "events",
        other => return Err(fail(format!("no part {other}"))),
    };
    let own = ["get", kinds, "-o", "json"];
    let secrets = async {
        if p.part != "config" {
            return Ok(Vec::new());
        }
        // Names only: the values stay out of this program.
        const NAMES: &str = "go-template={{range .items}}{{.metadata.namespace}}{{\"\\t\"}}{{.metadata.name}}{{\"\\t\"}}{{.type}}{{\"\\t\"}}{{.metadata.creationTimestamp}}{{\"\\t\"}}{{range $k, $v := .data}}{{$k}} {{end}}{{\"\\n\"}}{{end}}";
        let said = inner
            .asks
            .try_ask(ctx, &t, &["get", "secrets", "-o", NAMES])
            .await?;
        if !said.ok {
            return Err(fail(said.why()));
        }
        Ok(said
            .text()
            .lines()
            .filter_map(|l| {
                let mut w = l.split('\t');
                let (namespace, name) = (w.next()?, w.next()?);
                let (kind, created) = (w.next()?, w.next()?);
                let keys: Vec<&str> = w.next().unwrap_or("").split_whitespace().collect();
                Some(
                    json!({"kind": "Secret", "namespace": namespace, "name": name,
                    "type": kind, "created": created, "keys": keys}),
                )
            })
            .collect::<Vec<_>>())
    };
    let (rest, secrets) = tokio::join!(inner.asks.try_ask(ctx, &t, &own), secrets);
    let said = rest?;
    let parsed = serde_json::from_slice::<Value>(&said.out).ok();
    let mut notes: Vec<String> = Vec::new();
    let mut out: Vec<Value> = parsed
        .as_ref()
        .and_then(|v| v["items"].as_array())
        .into_iter()
        .flatten()
        .map(shrink::thing)
        .collect();
    if !said.ok {
        notes.push(said.why());
    }
    match secrets {
        Ok(more) => out.extend(more),
        Err(e) => notes.push(plain(&e)),
    }
    if out.is_empty() && !notes.is_empty() && (parsed.is_none() || p.part != "config") {
        return Err(fail(notes.join("\n")));
    }
    if p.part == "events" {
        if !p.of.is_empty() {
            out.retain(|e| {
                p.of.iter().any(|o| {
                    e["of"]["name"] == o.name.as_str() && e["of"]["kind"] == o.kind.as_str()
                        // The replica sets of a deployment carry its name and a hash.
                        || o.kind == "Deployment"
                            && e["of"]["kind"] == "ReplicaSet"
                            && e["of"]["name"]
                                .as_str()
                                .and_then(|n| n.rsplit_once('-'))
                                .is_some_and(|(n, _)| n == o.name)
                })
            });
        }
        out.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
        out.truncate(2_000);
    }
    Ok(json!({"things": out, "notes": notes}))
}

#[derive(Debug, Deserialize)]
struct Thing {
    #[serde(flatten)]
    which: Which,
    kind: String,
    name: String,
    #[serde(default)]
    key: Option<String>,
}

const KINDS: &[&str] = &[
    "Pod",
    "Deployment",
    "StatefulSet",
    "DaemonSet",
    "ReplicaSet",
    "Job",
    "CronJob",
    "Service",
    "Ingress",
    "ConfigMap",
    "Secret",
    "Node",
    "NetworkPolicy",
    "ResourceQuota",
    "LimitRange",
    "HorizontalPodAutoscaler",
];

/// What `kubectl` wants to hear for a thing; never something else than a thing.
fn named(kind: &str, name: &str) -> R<String> {
    if !KINDS.contains(&kind) || !is_name(name) {
        return Err(fail(format!("no {kind} {name}")));
    }
    // With its group, as another one may have kinds of the same name.
    let kind = match kind {
        "Deployment" | "StatefulSet" | "DaemonSet" | "ReplicaSet" => {
            format!("{}.apps", kind.to_lowercase())
        }
        "Job" | "CronJob" => format!("{}.batch", kind.to_lowercase()),
        "Ingress" | "NetworkPolicy" => format!("{}.networking.k8s.io", kind.to_lowercase()),
        "HorizontalPodAutoscaler" => "horizontalpodautoscaler.autoscaling".to_owned(),
        k => k.to_lowercase(),
    };
    Ok(format!("{kind}/{name}"))
}

async fn text(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        of: Thing,
        what: String,
    }
    let p: P = params(p)?;
    let t = at(ctx, &p.of.which).await?;
    let name = named(&p.of.kind, &p.of.name)?;
    let text = match p.what.as_str() {
        "describe" => inner.asks.ask(ctx, &t, &["describe", &name]).await?,
        "yaml" if p.of.kind == "Secret" => {
            return Err(fail("The YAML of a secret would show its values."));
        }
        "yaml" => {
            inner
                .asks
                .ask(ctx, &t, &["get", &name, "-o", "yaml"])
                .await?
        }
        other => return Err(fail(format!("no text {other}"))),
    };
    Ok(json!({"text": text}))
}

/// What stands around a pod or a workload: `network` or `limits`.
async fn around_it(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        of: Thing,
        what: String,
        /// The workload a pod belongs to.
        #[serde(default)]
        owner: Value,
    }
    let p: P = params(p)?;
    let kinds = match p.what.as_str() {
        "network" => "services,ingresses.networking.k8s.io,networkpolicies.networking.k8s.io",
        "limits" => "resourcequotas,limitranges,horizontalpodautoscalers.autoscaling",
        other => return Err(fail(format!("no {other} around it"))),
    };
    let t = at(ctx, &p.of.which).await?;
    let name = named(&p.of.kind, &p.of.name)?;
    let (own, rest) = (["get", &name, "-o", "json"], ["get", kinds, "-o", "json"]);
    let (it, rest) = tokio::join!(
        inner.asks.ask(ctx, &t, &own),
        inner.asks.try_ask(ctx, &t, &rest)
    );
    let it: Value = serde_json::from_str(&it?).map_err(|e| fail(format!("no answer: {e}")))?;
    let rest = rest?;
    // What one may not see is said; the rest is shown.
    let found: Value = serde_json::from_slice(&rest.out).unwrap_or_default();
    let items = found["items"].as_array().map_or(&[][..], Vec::as_slice);
    let mut out = if p.what == "network" {
        around::network(&it, items)
    } else {
        around::limits(&it, &p.owner, items)
    };
    out["notes"] = if rest.ok {
        json!([])
    } else {
        json!([rest.why()])
    };
    Ok(out)
}

/// What a config map holds, or one value of a secret when a person asks to see it.
async fn data(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Thing = params(p)?;
    let t = at(ctx, &p.which).await?;
    let name = named(&p.kind, &p.name)?;
    match p.kind.as_str() {
        "ConfigMap" => {
            let said = inner
                .asks
                .ask(ctx, &t, &["get", &name, "-o", "json"])
                .await?;
            let v: Value =
                serde_json::from_str(&said).map_err(|e| fail(format!("no answer: {e}")))?;
            Ok(json!({"data": v["data"]}))
        }
        "Secret" => {
            let key = p.key.unwrap_or_default();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                return Err(fail("which value?"));
            }
            let own = format!("go-template={{{{index .data \"{key}\" | base64decode}}}}");
            let value = inner.asks.ask(ctx, &t, &["get", &name, "-o", &own]).await?;
            Ok(json!({"value": value}))
        }
        _ => Err(fail("It holds no values.")),
    }
}

async fn log_open(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p.clone())?;
    let which: logs::Which = params(p)?;
    let t = at(ctx, &w).await?;
    inner.logs.open(ctx, &t, which).await
}

async fn forward(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    #[derive(Deserialize)]
    struct P {
        #[serde(flatten)]
        of: Thing,
        port: u16,
        #[serde(default)]
        local: Option<u16>,
    }
    let p: P = params(p)?;
    let c = load(ctx, &p.of.which.connection).await?;
    let t = target(ctx, &c, p.of.which.namespace.as_deref())?;
    let to = named(&p.of.kind, &p.of.name)?;
    let about = json!({
        "connection": c.name,
        "production": c.production,
        "namespace": t.namespace,
        "kind": p.of.kind,
        "name": p.of.name,
        "port": p.port,
    });
    inner
        .forwards
        .start(ctx, t, to, p.port, p.local.filter(|l| *l > 0), about)
        .await
}

/// What a terminal needs so that `kubectl` and all that reads the same file
/// mean this cluster and this namespace.
async fn shell_for(ctx: &ModuleContext, p: Value) -> R<Value> {
    let w: Which = params(p)?;
    let c = load(ctx, &w.connection).await?;
    let t = target(ctx, &c, w.namespace.as_deref())?;
    let files = files_of(ctx, &c)?;
    let at = contexts_of(&files)?
        .into_iter()
        .find(|x| x.name == c.context)
        .ok_or_else(|| fail(format!("The file has no context {}.", c.context)))?;
    let namespace = match t.namespace.as_str() {
        "" | "*" => at.namespace.clone(),
        n => n.to_owned(),
    };
    let id: String = c
        .name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .chain(['-'])
        .chain(
            namespace
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }),
        )
        .collect();
    let first = ours(&folder(ctx)?, &format!("shell-{id}"))?;
    write_own(&first, &config::overlay(&at, &namespace))?;
    let paths = std::env::join_paths(std::iter::once(first).chain(files))
        .map_err(|e| fail(e.to_string()))?;
    Ok(json!({
        "env": {"KUBECONFIG": paths.to_string_lossy()},
        "kubectl": kubectl(ctx)?,
        "namespace": namespace,
    }))
}
