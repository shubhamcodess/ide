//! Tells local history (ADR-0086) what happens to files. It is another
//! module's: without it, or when it fails, files are written all the same.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plugin_sdk::ModuleContext;
use serde_json::{Value, json};

use crate::docs::Docs;

/// Unsaved text is kept once nothing was typed for this long.
const IDLE: Duration = Duration::from_secs(30);

/// Changes that belong together, as whoever makes them says.
#[derive(Debug, Default)]
pub(crate) struct Act {
    action: Value,
    what: Value,
}

impl Act {
    pub(crate) fn of(params: &Value) -> Self {
        let text = |k: &str| params.get(k).filter(|v| v.is_string()).cloned();
        Self {
            action: text("action").unwrap_or_default(),
            what: text("what").unwrap_or_default(),
        }
    }
}

/// Files that are ours to make again: the sources of libraries.
fn ours(ctx: &ModuleContext, root: &Path) -> bool {
    ["cache", "toolchains"]
        .iter()
        .filter_map(|k| ctx.data_dir(k))
        .any(|d| core_index::canonical(root).starts_with(core_index::canonical(&d)))
}

/// Files as they are on disk now.
pub(crate) async fn seen(ctx: &ModuleContext, root: &Path, path: &str, cause: &str, act: &Act) {
    if ours(ctx, root) {
        return;
    }
    let what = json!({ "root": root, "paths": [path], "cause": cause,
        "action": act.action, "what": act.what });
    if let Err(e) = ctx.invoke("localhistory.keep", what).await {
        tracing::debug!(error = %e, "no local history");
    }
}

/// What a file says before it is written over or goes.
pub(crate) async fn before(ctx: &ModuleContext, root: &Path, path: &str) {
    seen(ctx, root, path, "before", &Act::default()).await;
}

pub(crate) async fn moved(ctx: &ModuleContext, root: &Path, from: &str, to: &str, act: &Act) {
    let what = json!({ "root": root, "from": from, "to": to,
        "action": act.action, "what": act.what });
    if let Err(e) = ctx.invoke("localhistory.moved", what).await {
        tracing::debug!(error = %e, "no local history");
    }
}

/// Text that is not saved, by root and path.
pub(crate) async fn unsaved(ctx: &ModuleContext, list: Vec<(std::path::PathBuf, String, String)>) {
    for (root, path, text) in list {
        let what = json!({ "root": root, "cause": "unsaved",
            "files": [{ "path": path, "text": text }] });
        if let Err(e) = ctx.invoke("localhistory.keep", what).await {
            tracing::debug!(error = %e, "no local history");
        }
    }
}

/// Keeps unsaved text when typing stops; ends when all is kept or saved.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    runs: Arc<AtomicBool>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Watch {
    pub(crate) fn typed(&self, ctx: &ModuleContext, docs: &Arc<Docs>) {
        if self.runs.swap(true, Ordering::AcqRel) {
            return;
        }
        let (ctx, docs, runs) = (ctx.clone(), Arc::clone(docs), Arc::clone(&self.runs));
        let task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(IDLE / 3).await;
                unsaved(&ctx, docs.idle(IDLE)).await;
                if docs.typed() {
                    continue;
                }
                runs.store(false, Ordering::Release);
                // Typed in between: go on, unless another began.
                if !docs.typed() || runs.swap(true, Ordering::AcqRel) {
                    return;
                }
            }
        });
        *self.task.lock().unwrap_or_else(PoisonError::into_inner) = Some(task);
    }

    /// The program ends: it does not wait for this.
    pub(crate) fn stop(&self) {
        let task = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(t) = task {
            t.abort();
        }
    }
}
