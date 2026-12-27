//! How much of a plan is used, as the maker's own program says it.
//!
//! Claude's and Codex's adapters answer `quota/status` of the protocol.
//! Copilot's program has no word for it there; its server mode, which the
//! maker's SDK speaks, answers `account.getQuota`. We never see a token and
//! never ask a server ourselves.

use std::sync::Arc;
use std::time::Duration;

use core_lsp::{Framing, Handler};
use plugin_sdk::{ModuleContext, PluginError};
use serde_json::{Value, json};

use crate::peer::{Command, Peer, fail};

const TIMEOUT: Duration = Duration::from_secs(20);

struct Deaf;
impl Handler for Deaf {}

/// Pools and meters of `quota/status`, with only what a person reads.
#[must_use]
pub fn of_acp(answer: &Value) -> Vec<Value> {
    let list = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
    list(answer, "pools")
        .iter()
        .map(|p| {
            let meters: Vec<Value> = list(p, "meters")
                .iter()
                .map(|m| {
                    let share = m["usedPercent"].as_f64().or_else(|| {
                        let (used, limit) = (m["used"].as_f64()?, m["limit"].as_f64()?);
                        (limit > 0.0).then(|| used / limit * 100.0)
                    });
                    json!({
                        "id": m["meterId"],
                        "label": m["label"],
                        "percent": share,
                        "used": m["used"],
                        "limit": m["limit"],
                        "resets": m["resetsAt"],
                        "state": m["status"],
                    })
                })
                .collect();
            json!({
                "id": p["poolId"],
                "label": p["label"],
                "note": p["description"],
                // The maker's own page about it, where the program names one.
                "url": p["url"].as_str().filter(|u| u.starts_with("https://")),
                "state": p["state"],
                "meters": meters,
            })
        })
        .collect()
}

/// The snapshots of `account.getQuota`; a kind without a limit says so.
#[must_use]
pub fn of_copilot(answer: &Value) -> Vec<Value> {
    let Some(all) = answer["quotaSnapshots"].as_object() else {
        return Vec::new();
    };
    let meters: Vec<Value> = all
        .iter()
        .map(|(kind, q)| {
            let label = match kind.as_str() {
                "premium_interactions" => "Premium requests".to_owned(),
                "chat" => "Chat".to_owned(),
                "completions" => "Completions".to_owned(),
                other => other.replace('_', " "),
            };
            let limit = q["entitlementRequests"].as_f64();
            let free = q["isUnlimitedEntitlement"] == true || limit.is_some_and(|l| l < 0.0);
            let left = q["remainingPercentage"].as_f64();
            json!({
                "id": kind,
                "label": label,
                "percent": left.filter(|_| !free).map(|l| (100.0 - l).max(0.0)),
                "used": q["usedRequests"],
                "limit": if free { Value::Null } else { q["entitlementRequests"].clone() },
                "resets": q["resetDate"],
                "unlimited": free,
                "state": (!free && left.is_some_and(|l| l <= 0.0)).then_some("exceeded"),
            })
        })
        .collect();
    vec![json!({ "id": "copilot", "label": null, "note": null, "state": null, "meters": meters })]
}

/// Starts Copilot's program for the one question and ends it again.
pub(crate) async fn ask_copilot(
    ctx: &ModuleContext,
    id: &str,
    mut command: Command,
) -> Result<Value, PluginError> {
    command.args = [
        "--headless",
        "--no-auto-update",
        "--log-level",
        "error",
        "--stdio",
    ]
    .map(str::to_owned)
    .to_vec();
    let peer = Peer::start(
        ctx,
        &format!("agent-usage-{id}"),
        &command,
        Some(1024 * 1024 * 1024),
        Framing::ContentLength,
        Arc::new(Deaf),
    )
    .await?;
    let r = peer
        .client
        .request("account.getQuota", json!({}), TIMEOUT)
        .await;
    peer.stop(ctx, false).await;
    r.map_err(|e| fail(format!("Copilot did not say what is used: {e}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn plans_read_alike() {
        let a = of_acp(&json!({ "pools": [{ "poolId": "plan", "label": "Plan",
            "url": "https://example.com/usage", "meters": [
            { "meterId": "five_hour", "label": "5-hour limit", "usedPercent": 41.5,
              "resetsAt": "2026-12-26T20:00:00Z" },
            { "meterId": "own", "used": 5, "limit": 20 },
            { "meterId": "odd", "used": 5, "limit": 0 },
        ]}]}));
        assert_eq!(a[0]["meters"][0]["percent"], 41.5);
        assert_eq!(a[0]["url"], "https://example.com/usage");
        let odd = of_acp(&json!({ "pools": [{ "url": "file:///etc" }] }));
        assert_eq!(odd[0]["url"], Value::Null);
        assert_eq!(a[0]["meters"][1]["percent"], 25.0);
        assert_eq!(a[0]["meters"][2]["percent"], Value::Null);
        assert!(of_acp(&Value::Null).is_empty());

        let c = of_copilot(&json!({ "quotaSnapshots": {
            "chat": { "entitlementRequests": -1, "remainingPercentage": 100 },
            "premium_interactions": { "entitlementRequests": 300, "usedRequests": 75,
                "remainingPercentage": 75.0, "resetDate": "2027-01-01T00:00:00Z" },
        }}));
        let of = |id: &str| {
            let m = c[0]["meters"].as_array().unwrap();
            m.iter().find(|m| m["id"] == id).unwrap().clone()
        };
        assert_eq!(of("chat")["unlimited"], true);
        assert_eq!(of("chat")["percent"], Value::Null);
        assert_eq!(of("premium_interactions")["percent"], 25.0);
        assert_eq!(of("premium_interactions")["limit"], 300);
        assert!(of_copilot(&json!({})).is_empty());
    }
}
