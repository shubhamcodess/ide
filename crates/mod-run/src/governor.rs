//! Admission control (§7.4): before a heavy start, check the projected use
//! against the memory budget, and propose freezing or stopping idle runs
//! instead of overcommitting.

use serde::Serialize;
use serde_json::{Value, json};

/// Budget share of physical memory.
pub const BUDGET_PERCENT: u64 = 60;
/// Budget share in economy mode.
pub const ECONOMY_PERCENT: u64 = 50;

/// A run as the governor sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Seat {
    pub run: String,
    /// Its caps added up.
    pub projected_mb: u64,
    /// Measured resident memory, when known.
    pub rss_mb: Option<u64>,
    /// Minutes since its last log line.
    pub idle_min: u64,
    /// Whether a freeze keeps its state (CRaC) or is a stop.
    pub crac: bool,
}

impl Seat {
    /// What it counts for: the larger of its caps and what it really uses.
    #[must_use]
    pub fn counted_mb(&self) -> u64 {
        self.projected_mb.max(self.rss_mb.unwrap_or(0))
    }
}

/// The budget in MB.
#[must_use]
pub fn budget_mb(physical_mb: u64, economy: bool, explicit: Option<u64>) -> u64 {
    explicit.unwrap_or_else(|| {
        physical_mb
            * if economy {
                ECONOMY_PERCENT
            } else {
                BUDGET_PERCENT
            }
            / 100
    })
}

/// `None` when the start fits; otherwise the answer to give, with
/// proposals (most idle first) that would free enough. `others_mb` is what
/// the IDE's other processes use (the daemon, language servers, build
/// jobs): it counts against the budget but cannot be frozen from here.
#[must_use]
pub fn admit(
    budget_mb: u64,
    others_mb: u64,
    seats: &[Seat],
    need_mb: u64,
    starting: &str,
) -> Option<Value> {
    let used: u64 = others_mb + seats.iter().map(Seat::counted_mb).sum::<u64>();
    if used + need_mb <= budget_mb {
        return None;
    }
    let mut idle: Vec<&Seat> = seats.iter().collect();
    idle.sort_by(|a, b| {
        b.idle_min
            .cmp(&a.idle_min)
            .then(b.counted_mb().cmp(&a.counted_mb()))
    });
    let short = used + need_mb - budget_mb;
    let mut freed = 0;
    let mut proposals = Vec::new();
    for s in idle {
        if freed >= short {
            break;
        }
        freed += s.counted_mb();
        let (action, command) = if s.crac {
            ("freeze", "run.freeze")
        } else {
            ("stop", "run.freeze")
        };
        proposals.push(json!({
            "run": s.run,
            "action": action,
            "idle_min": s.idle_min,
            "frees_mb": s.counted_mb(),
            "message": format!(
                "{} `{}` (idle {} min) to start `{}`?",
                if s.crac { "Freeze" } else { "Freeze (stop, fast restart later)" },
                s.run, s.idle_min, starting
            ),
            "command": command,
            "params": { "run": s.run },
        }));
    }
    Some(json!({
        "admission": "over_budget",
        "budget_mb": budget_mb,
        "used_mb": used,
        "others_mb": others_mb,
        "need_mb": need_mb,
        "short_mb": short,
        "enough": freed >= short,
        "proposals": proposals,
        "note": "start again with `force: true` to go over the budget",
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn seat(run: &str, mb: u64, idle: u64) -> Seat {
        Seat {
            run: run.into(),
            projected_mb: mb,
            rss_mb: None,
            idle_min: idle,
            crac: false,
        }
    }

    #[test]
    fn proposes_the_most_idle_runs() {
        assert_eq!(budget_mb(16_000, false, None), 9_600);
        assert_eq!(budget_mb(16_000, true, None), 8_000);
        assert_eq!(budget_mb(16_000, true, Some(3_000)), 3_000);
        let seats = vec![seat("a", 600, 2), seat("b", 600, 22), seat("c", 600, 5)];
        assert!(admit(2_000, 0, &seats[..1], 600, "x").is_none());
        assert!(
            admit(2_000, 900, &seats[..1], 600, "x").is_some(),
            "other processes count"
        );
        let v = admit(2_000, 0, &seats, 600, "router").unwrap();
        assert_eq!(v["short_mb"], 400);
        assert_eq!(v["proposals"].as_array().unwrap().len(), 1);
        assert_eq!(v["proposals"][0]["run"], "b");
        assert!(
            v["proposals"][0]["message"]
                .as_str()
                .unwrap()
                .contains("idle 22 min")
        );
        let mut big = seat("d", 100, 1);
        big.rss_mb = Some(900);
        assert_eq!(big.counted_mb(), 900);
    }
}
