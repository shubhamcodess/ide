//! What runs in a namespace, kept up to date while somebody looks.
//!
//! A full list is read at first, then again when the watch says that a pod
//! changed, and once a minute. When nobody asked for a while, all of it ends.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use plugin_sdk::{ModuleContext, ServiceSpec};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Notify;

use crate::tool::{Asks, MEMORY, Target, kubectl, why};
use crate::{fail, lock, shrink, usage};

/// Nobody asked for so long: it ends.
const IDLE: Duration = Duration::from_secs(30);
/// Between two full lists, however much changes.
const PAUSE: Duration = Duration::from_secs(3);
const EVERY: Duration = Duration::from_secs(60);
/// Without a watch, or after a failure, it looks more often.
const EVERY_BLIND: Duration = Duration::from_secs(10);
const USE_EVERY: Duration = Duration::from_secs(20);
const KINDS: &str = "pods,deployments,statefulsets,daemonsets,jobs,cronjobs";

#[derive(Debug, Default)]
struct Seen {
    /// Goes up with each change, so that a window that knows it is told nothing twice.
    rev: u64,
    ready: bool,
    pods: BTreeMap<String, Value>,
    work: Vec<Value>,
    uses: Option<Map<String, Value>>,
    /// Kinds this person may not see.
    notes: Vec<String>,
    error: Option<String>,
    asked: Option<Instant>,
}

#[derive(Debug, Default)]
struct One {
    seen: Mutex<Seen>,
    /// Something changed in the cluster.
    dirty: Notify,
    /// Something changed for the window.
    told: Notify,
    blind: std::sync::atomic::AtomicBool,
}

/// A place that is looked at, and what works for it.
type Kept = (Arc<One>, Vec<tokio::task::JoinHandle<()>>);

#[derive(Debug, Default)]
pub(crate) struct Watches {
    all: Mutex<HashMap<String, Kept>>,
    /// What was measured is kept for whoever asks later.
    pub(crate) usage: Arc<usage::Usage>,
}

fn name_of(key: &str) -> String {
    // Short, and the same for the same place, so that the supervisor knows one of it.
    let h = key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("watch-{h:016x}")
}

impl Watches {
    /// What is there now. Waits a little when the caller knows all of it
    /// (`rev`), or when nothing was read yet.
    pub(crate) async fn look(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        asks: &Arc<Asks>,
        key: &str,
        t: Target,
        rev: u64,
    ) -> Value {
        let one = {
            let mut all = lock(&self.all);
            let (one, _) = all.entry(key.to_owned()).or_insert_with(|| {
                let one = Arc::new(One::default());
                {
                    let mut s = lock(&one.seen);
                    s.asked = Some(Instant::now());
                    // Never a number that a window still has from the one before.
                    s.rev = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0));
                }
                let tasks = vec![
                    tokio::spawn(follow(
                        ctx.clone(),
                        Arc::clone(&one),
                        t.clone(),
                        name_of(key),
                    )),
                    tokio::spawn(tell(
                        Arc::clone(self),
                        ctx.clone(),
                        Arc::clone(asks),
                        Arc::clone(&one),
                        t,
                        key.to_owned(),
                    )),
                ];
                (one, tasks)
            });
            Arc::clone(one)
        };
        let until = tokio::time::Instant::now() + Duration::from_secs(8);
        loop {
            let news = one.told.notified();
            {
                let mut s = lock(&one.seen);
                s.asked = Some(Instant::now());
                if s.rev != rev && (s.ready || s.error.is_some()) {
                    return json!({
                        "rev": s.rev,
                        "pods": s.pods.values().collect::<Vec<_>>(),
                        "work": s.work,
                        "uses": s.uses,
                        "notes": s.notes,
                        "error": s.error,
                    });
                }
            }
            if tokio::time::timeout_at(until, news).await.is_err() {
                return json!({"rev": rev, "same": true});
            }
        }
    }

    /// Ends what matches: one connection's, or all.
    pub(crate) async fn end(&self, ctx: Option<&ModuleContext>, fits: impl Fn(&str) -> bool) {
        let gone: Vec<_> = {
            let mut all = lock(&self.all);
            let keys: Vec<String> = all.keys().filter(|k| fits(k)).cloned().collect();
            keys.into_iter()
                .filter_map(|k| all.remove(&k).map(|(_, tasks)| (k, tasks)))
                .collect()
        };
        for (key, tasks) in gone {
            for t in tasks {
                t.abort();
            }
            if let Some(ctx) = ctx {
                let _ = ctx.stop_service(&name_of(&key), 0).await;
            }
        }
    }
}

fn idle(one: &One) -> bool {
    lock(&one.seen).asked.is_none_or(|a| a.elapsed() > IDLE)
}

/// Reads the list again whenever it has to, until nobody looks.
async fn tell(
    all: Arc<Watches>,
    ctx: ModuleContext,
    asks: Arc<Asks>,
    one: Arc<One>,
    t: Target,
    key: String,
) {
    let mut used: Option<Instant> = None;
    let mut no_uses = 0;
    loop {
        let read = Instant::now();
        full(&ctx, &asks, &one, &t).await;
        if no_uses < 2 && used.is_none_or(|u| u.elapsed() > USE_EVERY) {
            used = Some(Instant::now());
            match asks.try_ask(&ctx, &t, usage::TOP).await {
                Ok(said) if said.ok => {
                    no_uses = 0;
                    let rows = usage::rows(&said.text(), t.namespace == "*");
                    all.usage.note(&key, &rows);
                    let u = usage::by_pod(&rows);
                    let mut s = lock(&one.seen);
                    if s.uses.as_ref() != Some(&u) {
                        s.uses = Some(u);
                        s.rev += 1;
                    }
                }
                // This cluster measures nothing, or does not tell: it is not asked for ever.
                _ => no_uses += 1,
            }
            one.told.notify_waiters();
        }
        let blind =
            one.blind.load(std::sync::atomic::Ordering::Relaxed) || lock(&one.seen).error.is_some();
        let next = read + if blind { EVERY_BLIND } else { EVERY };
        loop {
            if idle(&one) {
                // Not in this task's own way: ending it would abort it here.
                tokio::spawn(async move { all.end(Some(&ctx), |k| k == key).await });
                return;
            }
            let wait = next
                .saturating_duration_since(Instant::now())
                .min(Duration::from_secs(5));
            if wait.is_zero() {
                break;
            }
            if tokio::time::timeout(wait, one.dirty.notified())
                .await
                .is_ok()
            {
                tokio::time::sleep(PAUSE.saturating_sub(read.elapsed())).await;
                break;
            }
            if used.is_some_and(|u| u.elapsed() > USE_EVERY)
                && no_uses < 2
                && lock(&one.seen).error.is_none()
            {
                break;
            }
        }
    }
}

async fn full(ctx: &ModuleContext, asks: &Arc<Asks>, one: &One, t: &Target) {
    let got = asks
        .try_ask(ctx, t, &["get", KINDS, "-o", "json"])
        .await
        .and_then(|said| {
            // What may not be seen is said beside the rest, which is there all the same.
            match serde_json::from_slice::<Value>(&said.out) {
                Ok(v) if v["items"].is_array() => Ok((v, said)),
                _ => Err(fail(said.why())),
            }
        });
    let mut s = lock(&one.seen);
    match got {
        Ok((v, said)) => {
            let mut pods = BTreeMap::new();
            let mut work = Vec::new();
            for o in v["items"].as_array().into_iter().flatten() {
                if o["kind"] == "Pod" {
                    let p = shrink::pod(o);
                    pods.insert(p["id"].as_str().unwrap_or("").to_owned(), p);
                } else {
                    work.push(shrink::workload(o));
                }
            }
            let notes: Vec<String> = if said.ok {
                Vec::new()
            } else {
                said.err
                    .iter()
                    .filter(|l| l.contains("orbidden"))
                    .cloned()
                    .collect()
            };
            if !s.ready || s.error.is_some() || s.pods != pods || s.work != work || s.notes != notes
            {
                (s.pods, s.work, s.notes) = (pods, work, notes);
                (s.ready, s.error) = (true, None);
                s.rev += 1;
            }
        }
        Err(e) => {
            let e = e.to_string();
            if s.error.as_ref() != Some(&e) {
                s.error = Some(e);
                s.rev += 1;
            }
        }
    }
    drop(s);
    one.told.notify_waiters();
}

/// One process that says each change of a pod; it is started again when the
/// cluster closes it, which clusters do now and then.
async fn follow(ctx: ModuleContext, one: Arc<One>, t: Target, name: String) {
    let mut wait = Duration::from_secs(1);
    loop {
        // Not before the first list: signing in once is enough to begin with.
        while !lock(&one.seen).ready {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let began = Instant::now();
        let _ = watch(&ctx, &one, &t, &name).await;
        let _ = ctx.stop_service(&name, 1_000).await;
        if began.elapsed() < Duration::from_secs(5) {
            tracing::debug!(why = %why(&ctx.service_logs(&name, 20)), "no watch");
            one.blind.store(true, std::sync::atomic::Ordering::Relaxed);
            wait = (wait * 2).min(Duration::from_secs(60));
        } else {
            wait = Duration::from_secs(1);
        }
        tokio::time::sleep(wait).await;
        one.dirty.notify_one();
    }
}

async fn watch(ctx: &ModuleContext, one: &One, t: &Target, name: &str) -> crate::R<()> {
    let own = [
        "get",
        "pods",
        "--watch-only",
        "--output-watch-events",
        "-o",
        "json",
    ];
    let io = ctx
        .spawn_service(ServiceSpec {
            name: name.to_owned(),
            program: kubectl(ctx)?,
            args: t.args(&own),
            cwd: None,
            env: t.env(),
            memory_bytes: Some(MEMORY),
            log_lines: 50,
        })
        .await?;
    drop(io.stdin);
    let mut lines = BufReader::new(io.stdout).lines();
    let mut doc = String::new();
    // It says nothing while nothing changes; when it still stands after a while it works.
    let settled = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(settled);
    let mut works = false;
    loop {
        let line = tokio::select! {
            l = lines.next_line() => l.map_err(|e| fail(e.to_string()))?,
            () = &mut settled, if !works => {
                works = true;
                one.blind.store(false, std::sync::atomic::Ordering::Relaxed);
                continue;
            }
        };
        let Some(line) = line else {
            return Ok(());
        };
        doc.push_str(&line);
        // Each event is written over many lines, its last a brace alone.
        if line != "}" {
            continue;
        }
        let event = serde_json::from_str::<Value>(&doc);
        doc.clear();
        let Ok(event) = event else { continue };
        let kind = event["type"].as_str().unwrap_or("");
        if kind == "BOOKMARK" {
            continue;
        }
        if event["object"]["kind"] == "Pod" {
            let p = shrink::pod(&event["object"]);
            let id = p["id"].as_str().unwrap_or("").to_owned();
            let mut s = lock(&one.seen);
            let changed = if kind == "DELETED" {
                s.pods.remove(&id).is_some()
            } else {
                let same = s.pods.get(&id) == Some(&p);
                if !same {
                    s.pods.insert(id, p);
                }
                !same
            };
            if changed {
                s.rev += 1;
            }
            drop(s);
            if changed {
                one.told.notify_waiters();
            }
        }
        // How many of a deployment are ready is known by the list only.
        one.dirty.notify_one();
    }
}
