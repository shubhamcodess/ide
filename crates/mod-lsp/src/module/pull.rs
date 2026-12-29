//! Diagnostics of a server that waits to be asked (LSP 3.17 "pull"
//! diagnostics, as the Kotlin server does). One task per server asks again
//! after each change and when the server says so, and puts the answers where
//! pushed ones go, so everything above sees no difference (ADR-0062).

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use plugin_sdk::PluginError;

use super::{REQUEST_TIMEOUT, Said, Server, fail, files, lock};

/// The longest one answer may take: a large file after a large change.
const ASK_TIMEOUT: Duration = Duration::from_secs(60);
/// How soon a question that failed is asked again.
const AGAIN: Duration = Duration::from_millis(500);
/// How often the task looks whether its server is still there.
const LOOK: Duration = Duration::from_secs(30);
/// How often a question that waits looks whether the server is ready.
const READY_LOOK: Duration = Duration::from_millis(50);
/// A server set up by a person, which may never say so, is taken for ready
/// after this long.
const BELIEVE_AFTER: Duration = Duration::from_secs(60);

/// Whether a server is asked for diagnostics.
pub(super) fn pulls(caps: &Value) -> bool {
    caps.get("diagnosticProvider").is_some_and(|p| !p.is_null())
}

/// Starts the task; it ends with its server.
pub(super) fn start(server: &Arc<Server>, news: files::News) {
    if !pulls(&server.caps) {
        return;
    }
    let weak = Arc::downgrade(server);
    let poke = Arc::clone(&server.poke);
    tokio::spawn(run(weak, poke, news));
}

async fn run(weak: Weak<Server>, poke: Arc<tokio::sync::Notify>, news: files::News) {
    let mut wait = LOOK;
    loop {
        let _ = tokio::time::timeout(wait, poke.notified()).await;
        let Some(server) = weak.upgrade() else { return };
        if server.client.is_closed() {
            return;
        }
        wait = if server.ask(&news).await { LOOK } else { AGAIN };
    }
}

impl Server {
    /// Whether it has read its project. The Kotlin server we set up says so,
    /// however long a large project takes; any other is believed after a while.
    fn is_ready(&self) -> bool {
        !pulls(&self.caps)
            || lock(&self.pushed).ready
            || (self.layout.is_none() && self.started_at.elapsed() > BELIEVE_AFTER)
    }

    /// Waits until the server has read its project: before that it answers
    /// "nothing" to every question, which would read as "no such definition".
    pub(super) async fn settled(&self) -> Result<(), PluginError> {
        let until = Instant::now() + REQUEST_TIMEOUT;
        while self.layout.is_some() && !self.is_ready() && !self.client.is_closed() {
            if Instant::now() > until {
                return Err(fail(
                    "the language server is still reading the project; try again in a moment",
                ));
            }
            tokio::time::sleep(READY_LOOK).await;
        }
        Ok(())
    }

    /// Asks about every open file, the one just changed first: the others may
    /// use what changed. False when one has to be asked again.
    async fn ask(&self, news: &files::News) -> bool {
        let mut open: Vec<(Instant, String)> = lock(&self.docs)
            .iter()
            .map(|(uri, d)| (d.changed_at, uri.clone()))
            .collect();
        open.sort_by(|a, b| b.cmp(a));
        let mut all = true;
        for (_, uri) in open {
            let at = Instant::now();
            let r = self
                .client
                .request(
                    "textDocument/diagnostic",
                    json!({ "textDocument": { "uri": uri } }),
                    ASK_TIMEOUT,
                )
                .await;
            let list = match r {
                Ok(v) => v.get("items").cloned().unwrap_or_else(|| json!([])),
                Err(e) => {
                    tracing::debug!(error = %e, "diagnostics not answered; asked again");
                    all = false;
                    continue;
                }
            };
            all &= self.heard(&uri, at, list, news);
        }
        all
    }

    /// Keeps an answer. Until the server has read its project it answers
    /// "nothing", which would show a file as clean that is not: not believed.
    fn heard(&self, uri: &str, at: Instant, list: Value, news: &files::News) -> bool {
        let empty = list.as_array().is_none_or(Vec::is_empty);
        if empty && !self.is_ready() {
            return false;
        }
        let Some(changed_at) = lock(&self.docs).get(uri).map(|d| d.changed_at) else {
            // Closed meanwhile.
            return true;
        };
        let list = crate::style::with_levels(&self.levels, list);
        {
            let mut pushed = lock(&self.pushed);
            if let Some(old) = pushed.diagnostics.get_mut(uri)
                && old.list == list
                && old.at >= changed_at
            {
                old.at = at;
                return true;
            }
        }
        news.send_modify(|seq| {
            *seq += 1;
            lock(&self.pushed).diagnostics.insert(
                uri.to_owned(),
                Said {
                    at,
                    seq: *seq,
                    list,
                },
            );
        });
        // Typed in while it was asked: the answer is about older text.
        at >= changed_at
    }
}
