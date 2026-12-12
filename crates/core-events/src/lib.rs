//! The event bus (northstar §5.1, rule M6): modules talk through events and
//! contracts, never through each other's internals.
//!
//! * [`EventBus`] fans events out to any number of subscribers. It is
//!   in-memory and lossy for slow subscribers (they observe
//!   [`RecvError::Lagged`]); durable history lives in the ledger.
//! * [`EventSink`] is what kernel services (supervisor, plugin host, ...)
//!   emit through. The kernel implements it by appending to the ledger and
//!   then publishing on the bus, so those services stay independent of both.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

/// One event as seen on the bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusEvent {
    /// Namespaced topic, for example `process.state_changed`.
    pub topic: String,
    /// Payload.
    pub payload: Value,
    /// Ledger seq when the event was also recorded durably.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
}

/// Why [`Subscription::recv`] returned no event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvError {
    /// The bus was dropped.
    Closed,
    /// The subscriber fell behind and missed this many events.
    Lagged(u64),
}

impl std::fmt::Display for RecvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => f.write_str("event bus closed"),
            Self::Lagged(n) => write!(f, "subscriber lagged and missed {n} events"),
        }
    }
}

impl std::error::Error for RecvError {}

/// Cheap-to-clone handle to the bus.
#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Arc<BusEvent>>,
}

impl EventBus {
    /// Creates a bus that buffers up to `capacity` events per subscriber.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(16));
        Self { tx }
    }

    /// Publishes an event. Returns the number of subscribers reached.
    pub fn publish(&self, event: BusEvent) -> usize {
        tracing::trace!(topic = %event.topic, "bus publish");
        self.tx.send(Arc::new(event)).unwrap_or(0)
    }

    /// Subscribes to every topic.
    #[must_use]
    pub fn subscribe(&self) -> Subscription {
        Subscription {
            rx: self.tx.subscribe(),
            prefixes: Vec::new(),
        }
    }

    /// Subscribes to topics starting with any of `prefixes` (for example
    /// `"process."`). An empty list means every topic.
    #[must_use]
    pub fn subscribe_to(&self, prefixes: &[&str]) -> Subscription {
        Subscription {
            rx: self.tx.subscribe(),
            prefixes: prefixes.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    /// Current number of subscribers.
    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(1024)
    }
}

/// A filtered receiver.
#[derive(Debug)]
pub struct Subscription {
    rx: broadcast::Receiver<Arc<BusEvent>>,
    prefixes: Vec<String>,
}

impl Subscription {
    /// Waits for the next matching event.
    ///
    /// # Errors
    /// [`RecvError::Lagged`] once after events were dropped for this
    /// subscriber (it keeps working), [`RecvError::Closed`] when the bus is gone.
    pub async fn recv(&mut self) -> Result<Arc<BusEvent>, RecvError> {
        loop {
            match self.rx.recv().await {
                Ok(ev) => {
                    if self.matches(&ev.topic) {
                        return Ok(ev);
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return Err(RecvError::Closed),
                Err(broadcast::error::RecvError::Lagged(n)) => return Err(RecvError::Lagged(n)),
            }
        }
    }

    fn matches(&self, topic: &str) -> bool {
        self.prefixes.is_empty() || self.prefixes.iter().any(|p| topic.starts_with(p.as_str()))
    }
}

/// An event a kernel service wants recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Emitted {
    /// Owning module namespace (`process`, `plugin`, ...).
    pub module: String,
    /// Namespaced type, `<module>.<name>`.
    pub event_type: String,
    /// Payload (references and metadata only; never secrets).
    pub data: Value,
    /// Whether the event belongs in the durable ledger (most do) or is
    /// only interesting live (for example high-frequency metrics).
    pub durable: bool,
}

impl Emitted {
    /// A durable event.
    #[must_use]
    pub fn durable(module: &str, event_type: &str, data: Value) -> Self {
        Self {
            module: module.to_owned(),
            event_type: event_type.to_owned(),
            data,
            durable: true,
        }
    }

    /// A live-only event (bus, not ledger).
    #[must_use]
    pub fn live(module: &str, event_type: &str, data: Value) -> Self {
        Self {
            module: module.to_owned(),
            event_type: event_type.to_owned(),
            data,
            durable: false,
        }
    }
}

/// Where kernel services send their events. Must not block.
pub trait EventSink: Send + Sync + std::fmt::Debug {
    /// Hands an event over for recording/publishing.
    fn emit(&self, event: Emitted);
}

/// A sink that only publishes on a bus (no ledger). Useful in tests and
/// for services running without a kernel.
#[derive(Debug, Clone)]
pub struct BusSink(pub EventBus);

impl EventSink for BusSink {
    fn emit(&self, event: Emitted) {
        self.0.publish(BusEvent {
            topic: event.event_type,
            payload: event.data,
            seq: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn prefix_filtering_and_fan_out() {
        let bus = EventBus::new(16);
        let mut all = bus.subscribe();
        let mut procs = bus.subscribe_to(&["process."]);
        bus.publish(BusEvent {
            topic: "plugin.loaded".into(),
            payload: json!(1),
            seq: None,
        });
        bus.publish(BusEvent {
            topic: "process.started".into(),
            payload: json!(2),
            seq: Some(9),
        });
        assert_eq!(
            all.recv().await.ok().map(|e| e.topic.clone()).as_deref(),
            Some("plugin.loaded")
        );
        let p = procs.recv().await.ok();
        assert_eq!(p.as_ref().map(|e| e.seq), Some(Some(9)));
    }

    #[tokio::test]
    async fn slow_subscribers_see_lag_then_continue() {
        let bus = EventBus::new(16);
        let mut sub = bus.subscribe();
        for i in 0..40 {
            bus.publish(BusEvent {
                topic: "t.x".into(),
                payload: json!(i),
                seq: None,
            });
        }
        assert!(matches!(sub.recv().await, Err(RecvError::Lagged(_))));
        assert!(sub.recv().await.is_ok());
    }
}
