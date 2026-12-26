//! What stands around a pod or a workload: the way to it, who may reach it, and
//! how much it may use.

use serde_json::{Value, json};

use crate::shrink;

type Labels = serde_json::Map<String, Value>;

/// The labels its pods carry.
fn labels(o: &Value) -> Labels {
    let at = match o["kind"].as_str() {
        Some("Pod") => "/metadata/labels",
        Some("CronJob") => "/spec/jobTemplate/spec/template/metadata/labels",
        _ => "/spec/template/metadata/labels",
    };
    o.pointer(at)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn has_all(own: &Labels, want: &Value) -> bool {
    want.as_object()
        .is_none_or(|w| w.iter().all(|(k, v)| own.get(k) == Some(v)))
}

/// Whether a selector means these labels; an empty one means all.
fn chooses(own: &Labels, selector: &Value) -> bool {
    has_all(own, &selector["matchLabels"])
        && selector["matchExpressions"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|e| {
                let value = own.get(e["key"].as_str().unwrap_or(""));
                let one_of =
                    value.is_some_and(|v| e["values"].as_array().is_some_and(|l| l.contains(v)));
                match e["operator"].as_str() {
                    Some("In") => one_of,
                    Some("NotIn") => !one_of,
                    Some("Exists") => value.is_some(),
                    Some("DoesNotExist") => value.is_none(),
                    _ => false,
                }
            })
}

/// Services that lead to it, addresses that lead to those, and rules about who may.
#[must_use]
pub fn network(of: &Value, items: &[Value]) -> Value {
    let own = labels(of);
    let kind = |k: &'static str| items.iter().filter(move |i| i["kind"] == k);
    let services: Vec<&Value> = kind("Service")
        .filter(|s| {
            let want = &s["spec"]["selector"];
            want.as_object().is_some_and(|w| !w.is_empty()) && has_all(&own, want)
        })
        .collect();
    let to = |name: &Value| services.iter().any(|s| s["metadata"]["name"] == *name);
    let addresses: Vec<Value> = kind("Ingress")
        .map(shrink::thing)
        .filter_map(|mut i| {
            let rules = i["rules"].as_array_mut()?;
            rules.retain(|r| to(&r["to"]));
            (!rules.is_empty()).then_some(i)
        })
        .collect();
    let policies: Vec<Value> = kind("NetworkPolicy")
        .filter(|p| chooses(&own, &p["spec"]["podSelector"]))
        .map(shrink::thing)
        .collect();
    json!({
        "services": services.into_iter().map(shrink::thing).collect::<Vec<_>>(),
        "addresses": addresses,
        "policies": policies,
    })
}

/// What each container asks for and may have, how healthy it is found to be,
/// what scales it, and what its namespace allows.
#[must_use]
pub fn limits(of: &Value, owner: &Value, items: &[Value]) -> Value {
    let spec = match of["kind"].as_str() {
        Some("Pod") => &of["spec"],
        Some("CronJob") => &of["spec"]["jobTemplate"]["spec"]["template"]["spec"],
        _ => &of["spec"]["template"]["spec"],
    };
    let containers: Vec<Value> = ["initContainers", "containers"]
        .iter()
        .flat_map(|k| {
            let of = spec[*k].as_array().into_iter().flatten();
            of.map(move |c| (c, *k == "initContainers"))
        })
        .map(|(c, first)| {
            let probes: Vec<Value> = ["startupProbe", "readinessProbe", "livenessProbe"]
                .iter()
                .filter(|p| c[**p].is_object())
                .map(|p| json!({"kind": p.trim_end_matches("Probe"), "how": probe(&c[*p])}))
                .collect();
            json!({
                "name": c["name"],
                "first": first,
                "asks": c["resources"]["requests"],
                "may": c["resources"]["limits"],
                "probes": probes,
            })
        })
        .collect();
    let scaled: Vec<Value> = items
        .iter()
        .filter(|i| i["kind"] == "HorizontalPodAutoscaler")
        .filter(|i| {
            let t = &i["spec"]["scaleTargetRef"];
            (t["kind"] == of["kind"] && t["name"] == of["metadata"]["name"])
                || (t["kind"] == owner["kind"] && t["name"] == owner["name"])
        })
        .map(shrink::thing)
        .collect();
    let space: Vec<Value> = items
        .iter()
        .filter(|i| i["kind"] == "ResourceQuota" || i["kind"] == "LimitRange")
        .map(shrink::thing)
        .collect();
    json!({
        "containers": containers,
        "class": of["status"]["qosClass"],
        "account": spec["serviceAccountName"],
        "scaled": scaled,
        "space": space,
    })
}

fn probe(p: &Value) -> String {
    let port = |v: &Value| {
        v.as_str()
            .map_or_else(|| v.as_i64().unwrap_or(0).to_string(), str::to_owned)
    };
    let how = if let Some(h) = p["httpGet"].as_object() {
        format!(
            "asks {} on port {}",
            h.get("path").and_then(Value::as_str).unwrap_or("/"),
            port(h.get("port").unwrap_or(&Value::Null))
        )
    } else if p["tcpSocket"].is_object() {
        format!("connects to port {}", port(&p["tcpSocket"]["port"]))
    } else if p["grpc"].is_object() {
        format!("asks gRPC on port {}", port(&p["grpc"]["port"]))
    } else {
        "runs a command in it".to_owned()
    };
    format!(
        "{how}, every {} s",
        p["periodSeconds"].as_i64().unwrap_or(10)
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn deployment() -> Value {
        json!({"kind": "Deployment", "metadata": {"name": "api"},
            "spec": {"template": {"metadata": {"labels": {"app": "api", "tier": "web"}},
                "spec": {"containers": [{"name": "app",
                    "resources": {"requests": {"cpu": "250m"}, "limits": {"memory": "1Gi"}},
                    "readinessProbe": {"httpGet": {"path": "/health", "port": "http"}, "periodSeconds": 5}}]}}}})
    }

    #[test]
    fn the_way_to_it_and_who_may() {
        let items = [
            json!({"kind": "Service", "metadata": {"name": "api"}, "spec": {"selector": {"app": "api"}}}),
            json!({"kind": "Service", "metadata": {"name": "mail"}, "spec": {"selector": {"app": "mail"}}}),
            // Without a selector it leads to nothing by itself.
            json!({"kind": "Service", "metadata": {"name": "outside"}, "spec": {}}),
            json!({"kind": "Ingress", "metadata": {"name": "web"}, "spec": {"rules": [{"host": "a.example.com",
                "http": {"paths": [{"path": "/api", "backend": {"service": {"name": "api"}}},
                    {"path": "/mail", "backend": {"service": {"name": "mail"}}}]}}]}}),
            json!({"kind": "NetworkPolicy", "metadata": {"name": "all"}, "spec": {"podSelector": {}}}),
            json!({"kind": "NetworkPolicy", "metadata": {"name": "not-web"}, "spec": {"podSelector":
                {"matchExpressions": [{"key": "tier", "operator": "NotIn", "values": ["web"]}]}}}),
        ];
        let n = network(&deployment(), &items);
        assert_eq!(n["services"].as_array().unwrap().len(), 1);
        assert_eq!(n["addresses"][0]["rules"].as_array().unwrap().len(), 1);
        assert_eq!(
            n["addresses"][0]["rules"][0]["url"],
            "http://a.example.com/api"
        );
        assert_eq!(n["policies"].as_array().unwrap().len(), 1);
        assert_eq!(n["policies"][0]["name"], "all");
    }

    #[test]
    fn what_it_may_use() {
        let items = [
            json!({"kind": "HorizontalPodAutoscaler", "metadata": {"name": "api"},
                "spec": {"scaleTargetRef": {"kind": "Deployment", "name": "api"}, "maxReplicas": 5}}),
            json!({"kind": "HorizontalPodAutoscaler", "metadata": {"name": "mail"},
                "spec": {"scaleTargetRef": {"kind": "Deployment", "name": "mail"}, "maxReplicas": 5}}),
            json!({"kind": "ResourceQuota", "metadata": {"name": "q"},
                "status": {"hard": {"pods": "10"}, "used": {"pods": "3"}}}),
        ];
        let l = limits(&deployment(), &Value::Null, &items);
        assert_eq!(l["containers"][0]["asks"]["cpu"], "250m");
        assert_eq!(
            l["containers"][0]["probes"][0]["how"],
            "asks /health on port http, every 5 s"
        );
        assert_eq!(l["scaled"].as_array().unwrap().len(), 1);
        assert_eq!(l["space"][0]["used"]["pods"], "3");
    }
}
