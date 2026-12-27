//! The single writer: every durable event goes ledger → state → bus, in
//! that order, from one task. Batching keeps fsyncs and SQLite transactions
//! cheap; ordering guarantees the bus never announces something the ledger
//! does not hold.

use std::sync::{Arc, Mutex, PoisonError};

use core_events::{BusEvent, Emitted, EventBus, EventSink};
use core_ledger::{Actor, EventDraft, Ledger, LedgerEvent};
use core_state::StateStore;
use tokio::sync::{mpsc, oneshot};

use crate::KernelError;

const MAX_BATCH: usize = 256;

pub(crate) enum WriteOp {
    Record {
        draft: EventDraft,
        reply: Option<oneshot::Sender<Result<LedgerEvent, KernelError>>>,
    },
    Snapshot {
        reply: oneshot::Sender<Result<u64, KernelError>>,
    },
}

/// Cheap handle used by services (as an [`EventSink`]) and by the kernel.
#[derive(Debug, Clone)]
pub(crate) struct Recorder {
    tx: mpsc::UnboundedSender<WriteOp>,
    bus: EventBus,
}

impl Recorder {
    pub(crate) fn spawn(
        ledger: Arc<Mutex<Ledger>>,
        state: Arc<Mutex<StateStore>>,
        bus: EventBus,
        snapshot_every: u64,
    ) -> (Self, tokio::task::JoinHandle<()>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(writer(rx, ledger, state, bus.clone(), snapshot_every));
        (Self { tx, bus }, task)
    }

    pub(crate) async fn record(&self, draft: EventDraft) -> Result<LedgerEvent, KernelError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(WriteOp::Record {
                draft,
                reply: Some(reply),
            })
            .map_err(|_| KernelError::Closed)?;
        rx.await.map_err(|_| KernelError::Closed)?
    }

    pub(crate) async fn snapshot(&self) -> Result<u64, KernelError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(WriteOp::Snapshot { reply })
            .map_err(|_| KernelError::Closed)?;
        rx.await.map_err(|_| KernelError::Closed)?
    }

    /// Emits on behalf of a plugin.
    pub(crate) fn emit_as(
        &self,
        actor: Actor,
        module: &str,
        event_type: &str,
        data: serde_json::Value,
    ) {
        let draft = EventDraft::new(actor, module, event_type, data);
        let _ = self.tx.send(WriteOp::Record { draft, reply: None });
    }
}

impl Recorder {
    /// Publishes without recording.
    pub(crate) fn tell(&self, topic: &str, payload: serde_json::Value) {
        self.bus.publish(BusEvent {
            topic: topic.to_owned(),
            payload,
            seq: None,
        });
    }
}

impl EventSink for Recorder {
    fn emit(&self, event: Emitted) {
        if event.durable {
            self.emit_as(
                Actor::system(),
                &event.module,
                &event.event_type,
                event.data,
            );
        } else {
            self.bus.publish(BusEvent {
                topic: event.event_type,
                payload: event.data,
                seq: None,
            });
        }
    }
}

struct Outcome {
    results: Vec<Result<LedgerEvent, KernelError>>,
    snapshot: Option<Result<u64, KernelError>>,
}

async fn writer(
    mut rx: mpsc::UnboundedReceiver<WriteOp>,
    ledger: Arc<Mutex<Ledger>>,
    state: Arc<Mutex<StateStore>>,
    bus: EventBus,
    snapshot_every: u64,
) {
    let mut last_snapshot = {
        let l = ledger.lock().unwrap_or_else(PoisonError::into_inner);
        l.latest_snapshot()
            .ok()
            .flatten()
            .map_or(0, |s| s.manifest.seq)
    };
    while let Some(first) = rx.recv().await {
        let mut ops = vec![first];
        while ops.len() < MAX_BATCH {
            match rx.try_recv() {
                Ok(op) => ops.push(op),
                Err(_) => break,
            }
        }
        let mut drafts = Vec::new();
        let mut replies = Vec::new();
        let mut snapshot_replies = Vec::new();
        for op in ops {
            match op {
                WriteOp::Record { draft, reply } => {
                    drafts.push(draft);
                    replies.push(reply);
                }
                WriteOp::Snapshot { reply } => snapshot_replies.push(reply),
            }
        }
        let want_snapshot = !snapshot_replies.is_empty();
        let (l, s) = (Arc::clone(&ledger), Arc::clone(&state));
        let since = last_snapshot;
        let outcome = tokio::task::spawn_blocking(move || {
            commit(&l, &s, drafts, want_snapshot, since, snapshot_every)
        })
        .await
        .unwrap_or_else(|e| Outcome {
            results: vec![Err(KernelError::Internal(format!(
                "ledger writer failed: {e}"
            )))],
            snapshot: None,
        });

        if let Some(Ok(seq)) = &outcome.snapshot {
            last_snapshot = *seq;
        }
        for (result, reply) in outcome.results.into_iter().zip(replies) {
            match &result {
                Ok(event) => {
                    bus.publish(BusEvent {
                        topic: event.event_type.clone(),
                        payload: event.data.clone(),
                        seq: Some(event.seq),
                    });
                }
                Err(e) => tracing::error!(error = %e, "event not recorded"),
            }
            if let Some(reply) = reply {
                let _ = reply.send(result);
            }
        }
        for reply in snapshot_replies {
            let _ = reply.send(match &outcome.snapshot {
                Some(Ok(seq)) => Ok(*seq),
                Some(Err(e)) => Err(KernelError::Internal(e.to_string())),
                None => Err(KernelError::Internal("snapshot not taken".to_owned())),
            });
        }
    }
}

fn commit(
    ledger: &Mutex<Ledger>,
    state: &Mutex<StateStore>,
    drafts: Vec<EventDraft>,
    force_snapshot: bool,
    last_snapshot: u64,
    snapshot_every: u64,
) -> Outcome {
    let mut ledger = ledger.lock().unwrap_or_else(PoisonError::into_inner);
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    let mut results = Vec::with_capacity(drafts.len());
    let mut committed = Vec::with_capacity(drafts.len());
    for draft in drafts {
        match ledger.append(draft) {
            Ok(ev) => {
                committed.push(ev.clone());
                results.push(Ok(ev));
            }
            Err(e) => results.push(Err(KernelError::Ledger(e))),
        }
    }
    if let Err(e) = state.apply(&committed) {
        // The ledger is the source of truth; derived state catches up on
        // the next start (or we retry by replaying from the cursor now).
        tracing::error!(error = %e, "state projection failed; replaying from ledger");
        if let Err(e) = state.catch_up(&ledger) {
            tracing::error!(error = %e, "state catch-up failed; state will be rebuilt on next start");
        }
    }
    let head = ledger.head();
    let due = snapshot_every > 0 && head.saturating_sub(last_snapshot) >= snapshot_every;
    let snapshot =
        (force_snapshot || due).then(|| state.snapshot(&ledger).map_err(KernelError::State));
    Outcome { results, snapshot }
}
