//! What the window needs of the cluster's objects, and no more: a pod is
//! some 10 KB of JSON, a row of it 300 bytes.

use serde_json::{Map, Value, json};

fn s<'a>(v: &'a Value, path: &str) -> &'a str {
    v.pointer(path).and_then(Value::as_str).unwrap_or("")
}
fn n(v: &Value, path: &str) -> i64 {
    v.pointer(path).and_then(Value::as_i64).unwrap_or(0)
}
fn list<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    v.pointer(path)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}
fn put(m: &mut Map<String, Value>, key: &str, v: impl Into<Value>) {
    let v = v.into();
    let nothing = match &v {
        Value::Null | Value::Bool(false) => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Number(n) => n.as_i64() == Some(0),
        Value::Object(o) => o.is_empty(),
        Value::Bool(true) => false,
    };
    if !nothing {
        m.insert(key.to_owned(), v);
    }
}

fn base(o: &Value) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("name".into(), json!(s(o, "/metadata/name")));
    m.insert("namespace".into(), json!(s(o, "/metadata/namespace")));
    put(&mut m, "created", s(o, "/metadata/creationTimestamp"));
    m
}

/// The port a JVM waits on for a debugger, told in the options of a program.
#[must_use]
pub fn debug_port(told: &str) -> Option<u16> {
    let at = told.find("jdwp")?;
    let rest = told.get(at..)?;
    let options = rest.split_whitespace().next()?;
    let address = options.split_once("address=")?.1.split(',').next()?;
    address.rsplit(':').next()?.trim_matches('"').parse().ok()
}

fn waits_for_debugger(container: &Value) -> Option<u16> {
    let env = list(container, "/env").iter().map(|e| s(e, "/value"));
    let words = ["/command", "/args"]
        .into_iter()
        .flat_map(|p| list(container, p).iter().filter_map(Value::as_str));
    env.chain(words).find_map(debug_port)
}

/// How a container stands: `runs`, `waits` or `ended`, why, and its last code.
fn container(spec: &Value, status: Option<&Value>, first: bool) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), json!(s(spec, "/name")));
    put(&mut m, "image", s(spec, "/image"));
    put(&mut m, "first", first);
    put(&mut m, "debug", waits_for_debugger(spec).map(i64::from));
    let ports: Vec<Value> = list(spec, "/ports")
        .iter()
        .filter(|p| s(p, "/protocol") != "UDP")
        .map(|p| json!({"port": n(p, "/containerPort"), "name": s(p, "/name")}))
        .collect();
    put(&mut m, "ports", ports);
    let Some(st) = status else {
        return Value::Object(m);
    };
    put(&mut m, "ready", st["ready"].as_bool().unwrap_or(false));
    put(&mut m, "restarts", n(st, "/restartCount"));
    let state = &st["state"];
    if state["running"].is_object() {
        put(&mut m, "state", "runs");
        put(&mut m, "since", s(state, "/running/startedAt"));
    } else if state["terminated"].is_object() {
        put(&mut m, "state", "ended");
        put(&mut m, "why", s(state, "/terminated/reason"));
        put(&mut m, "code", n(state, "/terminated/exitCode"));
    } else if state["waiting"].is_object() {
        put(&mut m, "state", "waits");
        put(&mut m, "why", s(state, "/waiting/reason"));
        put(&mut m, "message", s(state, "/waiting/message"));
    }
    if st["lastState"]["terminated"].is_object() {
        put(&mut m, "last_why", s(st, "/lastState/terminated/reason"));
        put(&mut m, "last_code", n(st, "/lastState/terminated/exitCode"));
        put(&mut m, "last_at", s(st, "/lastState/terminated/finishedAt"));
    }
    Value::Object(m)
}

/// The workload a pod belongs to: a replica set stands for its deployment.
fn owner(o: &Value) -> Option<Value> {
    let own = list(o, "/metadata/ownerReferences").first()?;
    let (kind, name) = (s(own, "/kind"), s(own, "/name"));
    let hash = s(o, "/metadata/labels/pod-template-hash");
    if kind == "ReplicaSet"
        && !hash.is_empty()
        && let Some(of) = name.strip_suffix(hash).and_then(|n| n.strip_suffix('-'))
    {
        return Some(json!({"kind": "Deployment", "name": of}));
    }
    Some(json!({"kind": kind, "name": name}))
}

#[must_use]
pub fn pod(o: &Value) -> Value {
    let mut m = base(o);
    put(&mut m, "id", s(o, "/metadata/uid"));
    put(&mut m, "phase", s(o, "/status/phase"));
    put(&mut m, "why", s(o, "/status/reason"));
    put(&mut m, "message", s(o, "/status/message"));
    put(&mut m, "node", s(o, "/spec/nodeName"));
    put(&mut m, "ip", s(o, "/status/podIP"));
    put(
        &mut m,
        "ending",
        o.pointer("/metadata/deletionTimestamp").is_some(),
    );
    if let Some(of) = owner(o) {
        m.insert("owner".into(), of);
    }
    // Why it has no place yet.
    if let Some(c) = list(o, "/status/conditions")
        .iter()
        .find(|c| s(c, "/type") == "PodScheduled" && s(c, "/status") == "False")
    {
        put(&mut m, "unplaced", s(c, "/message"));
    }
    let mut all = Vec::new();
    for (specs, statuses, first) in [
        (
            "/spec/initContainers",
            "/status/initContainerStatuses",
            true,
        ),
        ("/spec/containers", "/status/containerStatuses", false),
    ] {
        for c in list(o, specs) {
            let status = list(o, statuses).iter().find(|x| x["name"] == c["name"]);
            // Those that run beside the others all the time are no step before them.
            let beside = first && s(c, "/restartPolicy") == "Always";
            all.push(container(c, status, first && !beside));
        }
    }
    m.insert("containers".into(), json!(all));
    Value::Object(m)
}

/// `a=b,c in (d,e)`: how `kubectl -l` wants to be told.
fn selector(sel: &Value) -> String {
    let mut out: Vec<String> = sel["matchLabels"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some(format!("{k}={}", v.as_str()?)))
        .collect();
    for e in list(sel, "/matchExpressions") {
        let key = s(e, "/key");
        let values: Vec<&str> = list(e, "/values")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        match s(e, "/operator") {
            "In" => out.push(format!("{key} in ({})", values.join(","))),
            "NotIn" => out.push(format!("{key} notin ({})", values.join(","))),
            "Exists" => out.push(key.to_owned()),
            "DoesNotExist" => out.push(format!("!{key}")),
            _ => {}
        }
    }
    out.join(",")
}

/// A deployment, stateful set, daemon set, job or cron job.
#[must_use]
pub fn workload(o: &Value) -> Value {
    let kind = s(o, "/kind");
    let mut m = base(o);
    m.insert("kind".into(), json!(kind));
    let (want, ready) = match kind {
        "DaemonSet" => (
            n(o, "/status/desiredNumberScheduled"),
            n(o, "/status/numberReady"),
        ),
        "Job" => (
            o.pointer("/spec/completions")
                .and_then(Value::as_i64)
                .unwrap_or(1),
            n(o, "/status/succeeded"),
        ),
        "CronJob" => (0, 0),
        _ => (
            o.pointer("/spec/replicas")
                .and_then(Value::as_i64)
                .unwrap_or(1),
            n(o, "/status/readyReplicas"),
        ),
    };
    m.insert("want".into(), json!(want));
    m.insert("ready".into(), json!(ready));
    put(&mut m, "failed", n(o, "/status/failed"));
    put(
        &mut m,
        "active",
        n(o, "/status/active").max(i64::try_from(list(o, "/status/active").len()).unwrap_or(0)),
    );
    put(&mut m, "schedule", s(o, "/spec/schedule"));
    put(&mut m, "last", s(o, "/status/lastScheduleTime"));
    put(
        &mut m,
        "off",
        o.pointer("/spec/suspend") == Some(&Value::Bool(true)),
    );
    put(&mut m, "selector", selector(&o["spec"]["selector"]));
    if let Some(of) = list(o, "/metadata/ownerReferences").first() {
        m.insert(
            "owner".into(),
            json!({"kind": s(of, "/kind"), "name": s(of, "/name")}),
        );
    }
    let template = if kind == "CronJob" {
        "/spec/jobTemplate/spec/template/spec/containers"
    } else {
        "/spec/template/spec/containers"
    };
    let images: Vec<&str> = list(o, template).iter().map(|c| s(c, "/image")).collect();
    put(&mut m, "images", json!(images));
    // Only what keeps it from being there.
    if let Some(c) = list(o, "/status/conditions").iter().find(|c| {
        matches!(
            (s(c, "/type"), s(c, "/status")),
            ("Available" | "Progressing", "False") | ("ReplicaFailure" | "Failed", "True")
        )
    }) {
        put(&mut m, "trouble", s(c, "/message"));
    }
    Value::Object(m)
}

/// One rule of a network policy: who, and which ports. Empty means anybody, any.
fn rule(r: &Value, peer: &str) -> Value {
    let who: Vec<String> = list(r, peer)
        .iter()
        .map(|p| {
            if let Some(b) = p["ipBlock"].as_object() {
                let but: Vec<&str> = list(&p["ipBlock"], "/except")
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                let range = b.get("cidr").and_then(Value::as_str).unwrap_or("");
                return if but.is_empty() {
                    range.to_owned()
                } else {
                    format!("{range} but not {}", but.join(", "))
                };
            }
            let words = |v: &Value, all: &str, some: &str| {
                let sel = selector(v);
                if sel.is_empty() {
                    all.to_owned()
                } else {
                    format!("{some} {sel}")
                }
            };
            match (
                p["namespaceSelector"].is_object(),
                p["podSelector"].is_object(),
            ) {
                (true, true) => format!(
                    "{} in {}",
                    words(&p["podSelector"], "all pods", "pods"),
                    words(&p["namespaceSelector"], "all namespaces", "namespaces")
                ),
                (true, false) => words(&p["namespaceSelector"], "all namespaces", "namespaces"),
                _ => words(&p["podSelector"], "all pods here", "pods"),
            }
        })
        .collect();
    let ports: Vec<String> = list(r, "/ports")
        .iter()
        .map(|p| {
            let port = p["port"]
                .as_str()
                .map_or_else(|| n(p, "/port").to_string(), str::to_owned);
            match s(p, "/protocol") {
                "" | "TCP" => port,
                other => format!("{port} {other}"),
            }
        })
        .collect();
    json!({"who": who, "ports": ports})
}

/// Things that are listed when their part of the window is open.
#[must_use]
pub fn thing(o: &Value) -> Value {
    let kind = s(o, "/kind");
    let mut m = base(o);
    m.insert("kind".into(), json!(kind));
    match kind {
        "Service" => {
            put(&mut m, "type", s(o, "/spec/type"));
            put(&mut m, "ip", s(o, "/spec/clusterIP"));
            let ports: Vec<Value> = list(o, "/spec/ports")
                .iter()
                .filter(|p| s(p, "/protocol") != "UDP")
                .map(|p| {
                    json!({
                        "port": n(p, "/port"),
                        "name": s(p, "/name"),
                        "to": p["targetPort"],
                    })
                })
                .collect();
            put(&mut m, "ports", ports);
            let outside: Vec<&str> = list(o, "/status/loadBalancer/ingress")
                .iter()
                .map(|i| {
                    if s(i, "/hostname").is_empty() {
                        s(i, "/ip")
                    } else {
                        s(i, "/hostname")
                    }
                })
                .collect();
            put(&mut m, "outside", json!(outside));
            put(
                &mut m,
                "selector",
                selector(&json!({"matchLabels": o["spec"]["selector"]})),
            );
        }
        "NetworkPolicy" => {
            let sel = &o["spec"]["podSelector"];
            put(&mut m, "selector", selector(sel));
            let types: Vec<&str> = list(o, "/spec/policyTypes")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            // Without a word about it, it speaks of what comes in, and of what goes out if it says so.
            for (key, word, own, peer, usual) in [
                ("in", "Ingress", "/spec/ingress", "/from", true),
                (
                    "out",
                    "Egress",
                    "/spec/egress",
                    "/to",
                    o.pointer("/spec/egress").is_some(),
                ),
            ] {
                if types.contains(&word) || (types.is_empty() && usual) {
                    let rules: Vec<Value> = list(o, own).iter().map(|r| rule(r, peer)).collect();
                    m.insert(key.into(), json!(rules));
                }
            }
        }
        "ResourceQuota" => {
            let hard = if o["status"]["hard"].is_object() {
                &o["status"]["hard"]
            } else {
                &o["spec"]["hard"]
            };
            m.insert("hard".into(), hard.clone());
            m.insert("used".into(), o["status"]["used"].clone());
        }
        "LimitRange" => {
            m.insert("limits".into(), o["spec"]["limits"].clone());
        }
        "HorizontalPodAutoscaler" => {
            m.insert(
                "of".into(),
                json!({"kind": s(o, "/spec/scaleTargetRef/kind"), "name": s(o, "/spec/scaleTargetRef/name")}),
            );
            m.insert("min".into(), json!(n(o, "/spec/minReplicas").max(1)));
            m.insert("max".into(), json!(n(o, "/spec/maxReplicas")));
            m.insert("now".into(), json!(n(o, "/status/currentReplicas")));
            m.insert("want".into(), json!(n(o, "/status/desiredReplicas")));
            let by: Vec<Value> = list(o, "/spec/metrics")
                .iter()
                .map(|x| {
                    let name = s(x, "/resource/name");
                    let now = list(o, "/status/currentMetrics")
                        .iter()
                        .find(|c| !name.is_empty() && s(c, "/resource/name") == name)
                        .and_then(|c| c.pointer("/resource/current/averageUtilization"));
                    json!({
                        "name": if name.is_empty() { s(x, "/type") } else { name },
                        "aim": x.pointer("/resource/target/averageUtilization"),
                        "now": now,
                    })
                })
                .collect();
            put(&mut m, "by", by);
        }
        "Ingress" => {
            let tls: Vec<&str> = list(o, "/spec/tls")
                .iter()
                .flat_map(|t| list(t, "/hosts").iter().filter_map(Value::as_str))
                .collect();
            let rules: Vec<Value> = list(o, "/spec/rules")
                .iter()
                .flat_map(|r| {
                    let host = s(r, "/host");
                    let scheme = if tls.contains(&host) { "https" } else { "http" };
                    list(r, "/http/paths").iter().map(move |p| {
                        json!({
                            "host": host,
                            "url": if host.is_empty() || host.contains('*') { String::new() }
                                else { format!("{scheme}://{host}{}", s(p, "/path")) },
                            "path": s(p, "/path"),
                            "to": s(p, "/backend/service/name"),
                        })
                    })
                })
                .collect();
            put(&mut m, "rules", rules);
        }
        "ConfigMap" => {
            let mut keys: Vec<&String> = ["data", "binaryData"]
                .iter()
                .filter_map(|k| o[*k].as_object())
                .flat_map(Map::keys)
                .collect();
            keys.sort();
            put(&mut m, "keys", json!(keys));
        }
        "Event" => {
            let last = [
                s(o, "/lastTimestamp"),
                s(o, "/series/lastObservedTime"),
                s(o, "/eventTime"),
                s(o, "/metadata/creationTimestamp"),
            ];
            put(
                &mut m,
                "at",
                last.into_iter().find(|t| !t.is_empty()).unwrap_or(""),
            );
            put(&mut m, "warns", s(o, "/type") == "Warning");
            put(&mut m, "why", s(o, "/reason"));
            put(&mut m, "message", s(o, "/message"));
            put(&mut m, "times", n(o, "/count").max(n(o, "/series/count")));
            m.insert(
                "of".into(),
                json!({"kind": s(o, "/involvedObject/kind"), "name": s(o, "/involvedObject/name")}),
            );
            // Its own name says nothing to anyone; it tells two of them apart.
            put(&mut m, "id", s(o, "/metadata/uid"));
        }
        _ => {}
    }
    Value::Object(m)
}

/// The rows of `kubectl top pods`: name, thousandths of a core, bytes.
#[must_use]
pub fn uses(text: &str, all: bool) -> Map<String, Value> {
    let mut out = Map::new();
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let namespace = if all { w.next().unwrap_or("") } else { "" };
        let (Some(name), Some(cpu), Some(mem)) = (w.next(), w.next(), w.next()) else {
            continue;
        };
        let cpu = match cpu.strip_suffix('m') {
            Some(m) => m.parse::<u64>().ok(),
            None => cpu.parse::<u64>().ok().map(|c| c * 1000),
        };
        let cut = mem.trim_end_matches(|c: char| !c.is_ascii_digit());
        let unit = match mem.get(cut.len()..).unwrap_or("") {
            "Ki" => 1u64 << 10,
            "Mi" => 1 << 20,
            "Gi" => 1 << 30,
            _ => 1,
        };
        if let (Some(cpu), Ok(mem)) = (cpu, cut.parse::<u64>()) {
            let key = if all {
                format!("{namespace}/{name}")
            } else {
                name.to_owned()
            };
            out.insert(key, json!([cpu, mem.saturating_mul(unit)]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_pod_is_made_small() {
        let p = pod(&json!({
            "metadata": {"name": "shop-api-7c9-x1", "namespace": "shop", "uid": "u1",
                "labels": {"pod-template-hash": "7c9"},
                "ownerReferences": [{"kind": "ReplicaSet", "name": "shop-api-7c9"}]},
            "spec": {"nodeName": "n1", "containers": [{"name": "app", "image": "shop:1",
                "env": [{"name": "JAVA_TOOL_OPTIONS", "value":
                    "-Xmx1g -agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005"},
                    {"name": "DB_PASSWORD", "value": "do-not-tell"}],
                "ports": [{"containerPort": 8080}]}]},
            "status": {"phase": "Running", "containerStatuses": [{"name": "app", "ready": false,
                "restartCount": 4, "state": {"waiting": {"reason": "CrashLoopBackOff"}},
                "lastState": {"terminated": {"reason": "OOMKilled", "exitCode": 137}}}]}
        }));
        assert_eq!(
            p["owner"],
            json!({"kind": "Deployment", "name": "shop-api"})
        );
        let c = &p["containers"][0];
        assert_eq!(c["debug"], 5005);
        assert_eq!(
            (&c["why"], &c["last_why"]),
            (&json!("CrashLoopBackOff"), &json!("OOMKilled"))
        );
        assert_eq!(c["restarts"], 4);
        assert!(!p.to_string().contains("do-not-tell"));
    }

    #[test]
    fn a_port_for_debugging_is_found() {
        assert_eq!(
            debug_port("-agentlib:jdwp=transport=dt_socket,address=5005"),
            Some(5005)
        );
        assert_eq!(
            debug_port("java -Xrunjdwp:address=0.0.0.0:8000,server=y -jar a"),
            Some(8000)
        );
        assert_eq!(debug_port("java -jar a.jar"), None);
    }

    #[test]
    fn workloads_say_how_many_and_what_is_wrong() {
        let d = workload(
            &json!({"kind": "Deployment", "metadata": {"name": "a", "namespace": "n"},
            "spec": {"replicas": 3, "selector": {"matchLabels": {"app": "a"},
                "matchExpressions": [{"key": "tier", "operator": "In", "values": ["x", "y"]}]},
                "template": {"spec": {"containers": [{"image": "a:1"}]}}},
            "status": {"readyReplicas": 1, "conditions":
                [{"type": "Available", "status": "False", "message": "too few"}]}}),
        );
        assert_eq!((&d["want"], &d["ready"]), (&json!(3), &json!(1)));
        assert_eq!(d["selector"], "app=a,tier in (x,y)");
        assert_eq!(d["trouble"], "too few");
    }

    #[test]
    fn what_pods_use_is_read() {
        let u = uses(
            "shop  api-1  12m  340Mi\nshop  api-2  2  1Gi\nbroken\n",
            true,
        );
        assert_eq!(u["shop/api-1"], json!([12, 340 * 1024 * 1024]));
        assert_eq!(u["shop/api-2"], json!([2000, 1024 * 1024 * 1024]));
        assert_eq!(uses("api-1 1m 5Mi", false)["api-1"][0], 1);
    }
}
