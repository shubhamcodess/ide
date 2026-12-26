//! Logs of one pod or of all that a workload has, followed by one process.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use plugin_sdk::{ModuleContext, ServiceSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::tool::{MEMORY, Target, kubectl, why};
use crate::{R, fail, lock};

/// Logs open at a time; the one that was not read for longest makes room.
const PLACES: usize = 6;
const KEPT: usize = 20_000;
const AT_ONCE: usize = 5_000;
/// Nobody read it for so long: it ends.
const IDLE: Duration = Duration::from_secs(60);
/// A line that never ends is cut.
const WIDE: usize = 64 * 1024;

#[derive(Debug, Default)]
struct Log {
    lines: VecDeque<(u64, Value)>,
    n: u64,
    ended: bool,
    why: String,
    read: Option<Instant>,
}

#[derive(Debug)]
struct Open {
    place: usize,
    log: Arc<Mutex<Log>>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Debug, Default)]
pub(crate) struct Logs {
    all: Mutex<BTreeMap<u64, Open>>,
    next: std::sync::atomic::AtomicU64,
    /// One is opened at a time: two would take the same place.
    opens: tokio::sync::Mutex<()>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Which {
    #[serde(default)]
    pod: Option<String>,
    /// All pods that fit: `app=shop`.
    #[serde(default)]
    selector: Option<String>,
    #[serde(default)]
    container: Option<String>,
    /// What it said before it was started again.
    #[serde(default)]
    previous: bool,
    #[serde(default)]
    tail: Option<u32>,
    /// Only what was said since then.
    #[serde(default)]
    since: Option<String>,
}

/// `[pod/shop-1/app] 2026-01-01T00:00:00.1Z text`
fn cut(line: &str) -> Value {
    let (from, rest) = match line.strip_prefix("[pod/").and_then(|l| l.split_once("] ")) {
        Some((f, rest)) => (f, rest),
        None => ("", line),
    };
    let (pod, container) = from.split_once('/').unwrap_or((from, ""));
    let (stamp, text) = match rest.split_once(' ') {
        Some((s, t)) if s.len() >= 20 && s.as_bytes().get(10) == Some(&b'T') => (s, t),
        // An empty line has only its time.
        None if rest.len() >= 20 && rest.as_bytes().get(10) == Some(&b'T') => (rest, ""),
        _ => ("", rest),
    };
    json!({"pod": pod, "container": container, "stamp": stamp, "line": text})
}

impl Logs {
    pub(crate) async fn open(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        t: &Target,
        w: Which,
    ) -> R<Value> {
        let mut own = vec![
            "logs".to_owned(),
            "--timestamps".to_owned(),
            "--prefix".to_owned(),
            format!("--tail={}", w.tail.unwrap_or(2_000).min(20_000)),
        ];
        match (&w.pod, &w.selector) {
            (Some(p), _) if crate::config::is_name(p) => own.push(format!("pod/{p}")),
            (None, Some(sel)) if !sel.trim().is_empty() => {
                own.push(format!("--selector={sel}"));
                own.push("--max-log-requests=50".to_owned());
                own.push("--ignore-errors".to_owned());
            }
            _ => return Err(fail("which pod?")),
        }
        match w.container.as_deref().filter(|c| !c.is_empty()) {
            Some(c) => own.push(format!("--container={c}")),
            None => own.push("--all-containers".to_owned()),
        }
        own.push(if w.previous { "--previous" } else { "--follow" }.to_owned());
        if let Some(s) = w.since.filter(|s| !s.is_empty()) {
            own.push(format!("--since-time={s}"));
        }
        let own: Vec<&str> = own.iter().map(String::as_str).collect();
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let _one = self.opens.lock().await;
        let place = self.place(ctx).await;
        let name = format!("log-{place}");
        let io = ctx
            .spawn_service(ServiceSpec {
                name: name.clone(),
                program: kubectl(ctx)?,
                args: t.args(&own),
                cwd: None,
                env: t.env(),
                memory_bytes: Some(MEMORY),
                log_lines: 20,
            })
            .await?;
        drop(io.stdin);
        let log = Arc::new(Mutex::new(Log {
            read: Some(Instant::now()),
            ..Log::default()
        }));
        let task = tokio::spawn(read(
            Arc::clone(self),
            ctx.clone(),
            Arc::clone(&log),
            BufReader::new(io.stdout),
            id,
            name,
        ));
        lock(&self.all).insert(id, Open { place, log, task });
        Ok(json!({"id": id}))
    }

    /// A free place, made when there is none.
    async fn place(&self, ctx: &ModuleContext) -> usize {
        let (free, old) = {
            let all = lock(&self.all);
            let free = (0..PLACES).find(|p| all.values().all(|o| o.place != *p));
            let old = all
                .iter()
                .min_by_key(|(_, o)| lock(&o.log).read)
                .map(|(id, o)| (*id, o.place));
            (free, old)
        };
        if let Some(p) = free {
            return p;
        }
        let Some((id, place)) = old else { return 0 };
        self.close(ctx, id).await;
        place
    }

    pub(crate) fn read(&self, id: u64, after: u64) -> Value {
        let Some(log) = lock(&self.all).get(&id).map(|o| Arc::clone(&o.log)) else {
            return json!({"gone": true});
        };
        let mut l = lock(&log);
        l.read = Some(Instant::now());
        let first = l.lines.partition_point(|(n, _)| *n <= after);
        let lines: Vec<&Value> = l
            .lines
            .iter()
            .skip(first)
            .take(AT_ONCE)
            .map(|(_, v)| v)
            .collect();
        let to = after.max(
            l.lines
                .get(first + lines.len().saturating_sub(1))
                .map_or(after, |(n, _)| *n),
        );
        let ended = l.ended && to >= l.n;
        json!({"lines": lines, "at": to, "ended": ended, "why": if ended { l.why.as_str() } else { "" }})
    }

    pub(crate) async fn close(&self, ctx: &ModuleContext, id: u64) {
        let open = lock(&self.all).remove(&id);
        if let Some(o) = open {
            o.task.abort();
            let _ = ctx.stop_service(&format!("log-{}", o.place), 0).await;
        }
    }

    pub(crate) fn end(&self) {
        for (_, o) in std::mem::take(&mut *lock(&self.all)) {
            o.task.abort();
        }
    }
}

async fn read(
    all: Arc<Logs>,
    ctx: ModuleContext,
    log: Arc<Mutex<Log>>,
    mut from: BufReader<plugin_sdk::ServiceReader>,
    id: u64,
    name: String,
) {
    let mut line = Vec::new();
    loop {
        // Also one that says something all the time.
        if lock(&log).read.is_none_or(|r| r.elapsed() > IDLE) {
            // A task that ends itself would be cut off in the middle of it.
            tokio::spawn(async move { all.close(&ctx, id).await });
            return;
        }
        let got = tokio::time::timeout(Duration::from_secs(5), from.read_until(b'\n', &mut line));
        match got.await {
            Err(_) => continue,
            Ok(Err(_) | Ok(0)) => break,
            Ok(Ok(_)) => {}
        }
        while line.last().is_some_and(|b| matches!(b, b'\n' | b'\r')) {
            line.pop();
        }
        line.truncate(WIDE);
        let said = cut(&String::from_utf8_lossy(&line));
        line.clear();
        let mut l = lock(&log);
        l.n += 1;
        let n = l.n;
        l.lines.push_back((n, said));
        if l.lines.len() > KEPT {
            l.lines.pop_front();
        }
    }
    let _ = ctx.stop_service(&name, 2_000).await;
    let ok = ctx.service_exit(&name).is_some_and(|e| e.code == Some(0));
    let mut l = lock(&log);
    l.ended = true;
    if !ok {
        l.why = why(&ctx.service_logs(&name, 20));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_line_says_who_and_when() {
        let l = cut("[pod/shop-1/app] 2026-01-02T03:04:05.123456789Z ERROR [x] no");
        assert_eq!(l["pod"], "shop-1");
        assert_eq!(l["container"], "app");
        assert_eq!(l["stamp"], "2026-01-02T03:04:05.123456789Z");
        assert_eq!(l["line"], "ERROR [x] no");
        assert_eq!(cut("[pod/a/b] 2026-01-02T03:04:05Z")["line"], "");
        assert_eq!(cut("said by the tool")["line"], "said by the tool");
    }
}
