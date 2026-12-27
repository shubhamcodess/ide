//! A swarm does not use up a plan by itself (ADR-0117): once an account has
//! used the share that is set, no new part is begun with it. What is at work
//! ends. The rest goes on when the plan is new again, or when the person says.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use plugin_sdk::ModuleContext;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{State, number};
use crate::module::{Inner, UsageOf};
use crate::peer::lock;
use crate::session::now;

/// The share of a plan, in percent, from which on no part is begun; 0 for any.
const USAGE: &str = "ai.swarm.usage";
const DEFAULT_USAGE: u64 = 90;
/// When it is not known when a plan is new again, it is looked at this often.
const LOOK: Duration = Duration::from_secs(30 * 60);

/// Why a part waits though it is its turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Held {
    percent: u64,
    label: String,
    /// When that limit begins anew, in milliseconds.
    resets: Option<u64>,
}

fn time_of(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_u64() {
        // Seconds, or milliseconds already.
        return Some(if n < 100_000_000_000 { n * 1000 } else { n });
    }
    let format = &time::format_description::well_known::Rfc3339;
    let t = time::OffsetDateTime::parse(v.as_str()?, format).ok()?;
    u64::try_from(t.unix_timestamp()).ok().map(|s| s * 1000)
}

/// The fullest limit at or over a share, as the maker's program says it.
fn fullest(usage: &Value, from: u64, now: u64) -> Option<Held> {
    let pools = usage["pools"].as_array()?;
    let meters = pools.iter().filter_map(|p| p["meters"].as_array());
    meters
        .flatten()
        .filter_map(|m| {
            // Rounded down: 89.9 % is not 90 % yet.
            let percent = format!("{:.0}", m["percent"].as_f64()?.max(0.0).floor());
            let held = Held {
                percent: percent.parse().ok()?,
                label: m["label"].as_str().unwrap_or("limit").to_owned(),
                resets: time_of(&m["resets"]),
            };
            // One that began anew meanwhile holds nobody back.
            let over = held.resets.is_some_and(|t| t <= now);
            (held.percent >= from && !over).then_some(held)
        })
        .max_by_key(|h| h.percent)
}

impl Inner {
    /// Whether an account has room for one more part.
    pub(super) async fn held(
        &self,
        ctx: &ModuleContext,
        agent: &str,
        before: Option<Held>,
    ) -> Option<Held> {
        let from = number(ctx, USAGE, DEFAULT_USAGE).min(100);
        if from == 0 {
            return None;
        }
        // It cannot be less before the limit begins anew.
        if let Some(h) = before
            && h.percent >= from
            && h.resets.is_some_and(|t| t > now())
        {
            return Some(h);
        }
        let q = UsageOf {
            agent: agent.to_owned(),
            ask: true,
        };
        // Who does not say how much is used is not held back.
        fullest(&self.usage(ctx, q).await.ok()?, from, now())
    }

    /// Looks again once a limit may have begun anew.
    pub(super) fn look_again(self: &Arc<Self>) {
        let next = lock(&self.teams.all)
            .values()
            .flat_map(|s| s.parts.iter())
            .filter(|p| p.state == State::Waits)
            .filter_map(|p| p.held.as_ref())
            .map(|h| {
                h.resets.map_or(LOOK, |t| {
                    Duration::from_millis(t.saturating_sub(now())) + Duration::from_secs(5)
                })
            })
            .min();
        let Some(next) = next else { return };
        if self.teams.looks.swap(true, Ordering::Relaxed) {
            return;
        }
        let me = Arc::downgrade(self);
        // It holds nothing while it waits: the kernel could not end meanwhile.
        // A computer that slept is late, so it never waits for long at once.
        tokio::spawn(async move {
            tokio::time::sleep(next.min(LOOK)).await;
            let Some(me) = me.upgrade() else { return };
            me.teams.looks.store(false, Ordering::Relaxed);
            let Ok(ctx) = me.ctx() else { return };
            me.advance(ctx).await;
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    #[test]
    fn the_fullest_limit_that_still_counts() {
        let usage = json!({ "pools": [{ "meters": [
            { "label": "Weekly", "percent": 91.7, "resets": "1970-01-01T01:00:00Z" },
            { "label": "Five hours", "percent": 97.0, "resets": 1800 },
            { "label": "Extra", "percent": null },
        ] }] });
        let h = fullest(&usage, 90, 0).unwrap();
        assert_eq!((h.percent, h.resets), (97, Some(1_800_000)));
        // The one of five hours began anew.
        let h = fullest(&usage, 90, 2_000_000).unwrap();
        assert_eq!((h.label.as_str(), h.percent), ("Weekly", 91));
        assert_eq!(h.resets, Some(3_600_000));
        assert_eq!(fullest(&usage, 92, 2_000_000), None);
        assert_eq!(fullest(&json!({ "pools": [] }), 1, 0), None);
    }
}
