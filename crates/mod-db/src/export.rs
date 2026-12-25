//! Saving all rows of a query to a file while the window goes on. Each export
//! has a connection of its own and writes into the cache; the shell puts the
//! finished file where the person said, so a half one never stands there.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::helper::{Failure, Helper, lock};
use crate::module::{self, Inner};
use crate::{R, fail, params, sql};

/// At once; each holds a connection of the database.
const MOST: usize = 3;
/// Finished ones that are still listed.
const KEPT: usize = 20;
const FORMS: &[&str] = &["csv", "tsv", "json", "jsonl", "markdown", "table", "insert"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Runs,
    Done,
    Failed,
    Stopped,
}

#[derive(Debug, Clone)]
pub(crate) struct Export {
    /// The connection it belongs to.
    conn: String,
    name: String,
    /// Where the person wants it; the shell puts it there.
    to: String,
    file: PathBuf,
    state: State,
    rows: u64,
    why: Option<String>,
    since: SystemTime,
}

impl Export {
    fn view(&self, id: u64) -> Value {
        json!({
            "id": id, "conn": self.conn, "name": self.name, "to": self.to, "rows": self.rows,
            "state": match self.state {
                State::Runs => "runs",
                State::Done => "done",
                State::Failed => "failed",
                State::Stopped => "stopped",
            },
            "file": self.file, "why": self.why,
            "bytes": std::fs::metadata(&self.file).map(|m| m.len()).unwrap_or(0),
            "ms": self.since.elapsed().unwrap_or_default().as_millis() as u64,
        })
    }
}

fn helper_key(id: u64) -> String {
    format!("out|{id}")
}

/// Begins one and gives its number at once.
pub(crate) async fn start(inner: &Arc<Inner>, ctx: &ModuleContext, p: Value) -> R<Value> {
    static COUNT: AtomicU64 = AtomicU64::new(1);
    #[derive(Deserialize)]
    struct P {
        id: String,
        sql: String,
        form: String,
        /// The name of the file, to show.
        name: String,
        #[serde(default)]
        to: String,
        /// The table of `insert into`, as a statement needs it.
        #[serde(default)]
        into: String,
        #[serde(default)]
        values: BTreeMap<String, sql::Given>,
    }
    let p: P = params(p)?;
    if !FORMS.contains(&p.form.as_str()) {
        return Err(fail(format!("there is no form `{}`", p.form)));
    }
    let running = lock(&inner.exports)
        .values()
        .filter(|e| e.state == State::Runs)
        .count();
    if running >= MOST {
        return Err(fail(format!(
            "{MOST} exports are running; wait for one or stop it"
        )));
    }
    let (_, o) = module::open(inner, ctx, &p.id).await?;
    let text = sql::fill(&p.sql, &o.engine, &p.values).map_err(fail)?;
    sql::may_read(&text, o.held).map_err(fail)?;

    let dir = ctx
        .data_dir("cache")
        .ok_or_else(|| fail("the host has no cache directory"))?
        .join("db-out");
    let id = COUNT.fetch_add(1, Ordering::Relaxed);
    if id == 1 {
        // What an earlier run of the IDE left behind.
        let _ = std::fs::remove_dir_all(&dir);
    }
    std::fs::create_dir_all(&dir).map_err(|e| fail(format!("{}: {e}", dir.display())))?;
    let file = dir.join(format!("{}-{id}", std::process::id()));
    {
        let mut all = lock(&inner.exports);
        all.insert(
            id,
            Export {
                conn: p.id.clone(),
                name: p.name,
                to: p.to,
                file: file.clone(),
                state: State::Runs,
                rows: 0,
                why: None,
                since: SystemTime::now(),
            },
        );
        while all.len() > KEPT {
            let Some(old) = all
                .iter()
                .find(|(_, e)| e.state != State::Runs)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(e) = all.remove(&old) {
                let _ = std::fs::remove_file(e.file);
            }
        }
    }
    let (inner, ctx) = (Arc::clone(inner), ctx.clone());
    tokio::spawn(async move {
        let key = helper_key(id);
        let into = if p.into.is_empty() { "result" } else { &p.into };
        let done = async {
            let h = module::another(&inner, &ctx, &p.id, &key).await?;
            let path = file.to_string_lossy().into_owned();
            let parts = ["export", &key, &key, &text, &path, &p.form, into, &o.engine];
            let done = counted(&inner, id, &key, &h, h.ask(&parts)).await;
            let _ = h.ask(&["close", &key]).await;
            done.map_err(|e| module::said(&e))
        }
        .await;
        let mut all = lock(&inner.exports);
        let Some(e) = all.get_mut(&id) else {
            let _ = std::fs::remove_file(&file);
            return;
        };
        match done {
            Ok(v) if e.state == State::Runs => {
                e.rows = v["rows"].as_u64().unwrap_or(e.rows);
                e.state = State::Done;
            }
            Err(why) if e.state == State::Runs => {
                e.state = State::Failed;
                e.why = Some(why.to_string());
            }
            _ => {}
        }
        if e.state != State::Done {
            let _ = std::fs::remove_file(&file);
        }
    });
    Ok(json!({ "export": id }))
}

/// Waits for the end of an export and keeps its count of rows current.
async fn counted(
    inner: &Inner,
    id: u64,
    key: &str,
    h: &Helper,
    done: impl Future<Output = Result<Value, Failure>>,
) -> Result<Value, Failure> {
    let mut done = std::pin::pin!(done);
    loop {
        tokio::select! {
            v = &mut done => return v,
            () = tokio::time::sleep(Duration::from_millis(500)) => {
                let n = h.ask(&["wrote", key]).await.ok().and_then(|v| v["rows"].as_u64());
                let stopped = {
                    let mut all = lock(&inner.exports);
                    match all.get_mut(&id) {
                        Some(e) => {
                            e.rows = n.unwrap_or(e.rows);
                            e.state == State::Stopped
                        }
                        None => true,
                    }
                };
                // Said again until it holds: it may have come before the statement began.
                if stopped {
                    let _ = h.ask(&["stop", key, key]).await;
                }
            }
        }
    }
}

pub(crate) fn list(inner: &Inner) -> Value {
    let all = lock(&inner.exports);
    json!({ "exports": all.iter().map(|(id, e)| e.view(*id)).collect::<Vec<_>>() })
}

#[derive(Debug, Deserialize)]
struct One {
    export: u64,
}

/// Stops one that runs, and forgets one that ended.
pub(crate) async fn stop(inner: &Inner, p: Value) -> R<Value> {
    let One { export: id } = params(p)?;
    let runs = {
        let mut all = lock(&inner.exports);
        match all.get_mut(&id) {
            Some(e) if e.state == State::Runs => {
                e.state = State::Stopped;
                true
            }
            Some(_) => {
                if let Some(e) = all.remove(&id) {
                    let _ = std::fs::remove_file(e.file);
                }
                false
            }
            None => false,
        }
    };
    if runs && let Some(h) = module::running(inner).await {
        let key = helper_key(id);
        let _ = h.ask(&["stop", &key, &key]).await;
    }
    Ok(json!({ "stopped": runs }))
}
