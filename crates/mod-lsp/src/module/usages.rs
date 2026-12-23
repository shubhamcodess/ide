//! How often declarations of a file are used: the counts the editor shows
//! beside classes, methods and fields. The editor asks for what is in view,
//! a few at a time, so a large file never costs more than what is looked at.

use std::path::PathBuf;
use std::sync::Arc;

use plugin_sdk::PluginError;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::{Inner, REQUEST_TIMEOUT, locations};

/// Searches at the same time: few, so that completion and checks go first.
const AT_ONCE: usize = 2;
/// Declarations one call may ask about.
const MOST: usize = 50;

#[derive(Debug, Clone, Copy, Deserialize)]
struct At {
    line: u32,
    character: u32,
}

#[derive(Debug, Deserialize)]
pub(super) struct UsagesParams {
    path: PathBuf,
    /// Where the names are written.
    at: Vec<At>,
}

impl Inner {
    /// The number of usages in this repository for each position, in the order
    /// asked; `null` where the server gave no answer.
    pub(super) async fn usages(self: &Arc<Self>, q: UsagesParams) -> Result<Value, PluginError> {
        if q.at.len() > MOST {
            return Err(super::fail(format!("at most {MOST} positions at a time")));
        }
        let (server, uri) = self.ensure_open(&q.path).await?;
        let gate = Arc::new(Semaphore::new(AT_ONCE));
        let mut running = JoinSet::new();
        for (i, at) in q.at.iter().copied().enumerate() {
            let (server, uri, gate) = (Arc::clone(&server), uri.clone(), Arc::clone(&gate));
            let (inner, path) = (Arc::clone(self), q.path.clone());
            running.spawn(async move {
                let _turn = gate.acquire().await;
                let found = server
                    .client
                    .request(
                        "textDocument/references",
                        json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": at.line, "character": at.character },
                            "context": { "includeDeclaration": false },
                        }),
                        REQUEST_TIMEOUT,
                    )
                    .await;
                let Ok(found) = found else { return (i, None) };
                let kotlin = inner
                    .kotlin_count(&server, &path, at.line, at.character)
                    .await;
                (
                    i,
                    Some(server.without_made(locations(&found)).len() + kotlin),
                )
            });
        }
        let mut counts: Vec<Option<usize>> = vec![None; q.at.len()];
        while let Some(done) = running.join_next().await {
            if let Ok((i, n)) = done
                && let Some(slot) = counts.get_mut(i)
            {
                *slot = n;
            }
        }
        server.touch();
        Ok(json!({ "counts": counts }))
    }
}
