#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Through the kernel, with a `kubectl` that is a small script: what it is
//! told is written down, what it answers is made up.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use serde_json::{Value, json};

const CONFIG: &str = r#"apiVersion: v1
kind: Config
current-context: test
clusters:
- {name: a, cluster: {server: "https://a.example.com"}}
users:
- {name: me, user: {token: made-up-token}}
contexts:
- {name: test, context: {cluster: a, user: me, namespace: shop}}
- {name: live, context: {cluster: a, user: me}}
"#;

const KUBECTL: &str = r#"#!/bin/sh
echo "$KUBECONFIG | $*" >> "$(dirname "$0")/told"
case "$*" in
  "config view"*) cat "$KUBECONFIG" ;;
  "get --raw /version"*) echo '{"gitVersion":"v1.31.0"}' ;;
  "auth can-i"*) echo yes ;;
  "get namespaces"*) printf 'namespace/shop\nnamespace/other\n' ;;
  "get pods,"*) cat "$(dirname "$0")/all.json"; echo 'Error from server (Forbidden): jobs.batch is forbidden' >&2; exit 1 ;;
  "get pods --watch-only"*)
    sleep 1
    printf '{\n    "type": "ADDED",\n    "object": {"kind": "Pod", "metadata": {"name": "api-2", "namespace": "shop", "uid": "u2"}}\n}\n'
    exec sleep 60 ;;
  "top pods"*) printf 'api-1 app 5m 20Mi\napi-1 proxy 1m 2Mi\n' ;;
  "get pods -o json"*) echo '{"items":[{"kind":"Pod","metadata":{"name":"api-1","namespace":"shop"},"spec":{"nodeName":"n1","containers":[{"name":"app","resources":{"requests":{"cpu":"100m"},"limits":{"memory":"40Mi"}}},{"name":"proxy"}]},"status":{"containerStatuses":[{"name":"app","restartCount":2,"state":{"running":{"startedAt":"2026-01-01T00:00:00Z"}},"lastState":{"terminated":{"reason":"OOMKilled","exitCode":137,"finishedAt":"2026-01-01T00:00:00Z"}}}]}}]}' ;;
  "get services -o go-template"*) [ -f "$(dirname "$0")/prometheus" ] && echo 'mon prometheus-server 80,' ;;
  *"container_cpu"*) t=$(date +%s); echo "{\"data\":{\"result\":[{\"metric\":{\"pod\":\"api-1\",\"container\":\"app\"},\"values\":[[$((t-600)),\"0.1\"],[$((t-300)),\"0.9\"]]}]}}" ;;
  *"container_memory"*) t=$(date +%s); echo "{\"data\":{\"result\":[{\"metric\":{\"pod\":\"api-0\",\"container\":\"app\"},\"values\":[[$((t-900)),\"41943040\"]]}]}}" ;;
  "get secrets"*) printf 'shop\tdb\tOpaque\t2026-01-01T00:00:00Z\tpassword user \n' ;;
  "get configmaps"*) echo '{"items":[{"kind":"ConfigMap","metadata":{"name":"app","namespace":"shop"},"data":{"a":"1"}}]}' ;;
  "get deployment.apps/api -o json"*) echo '{"kind":"Deployment","metadata":{"name":"api"},"spec":{"template":{"metadata":{"labels":{"app":"api"}},"spec":{"containers":[{"name":"app","resources":{"limits":{"memory":"1Gi"}}}]}}}}' ;;
  "get services,"*) echo '{"items":[{"kind":"Service","metadata":{"name":"api"},"spec":{"selector":{"app":"api"}}},{"kind":"Service","metadata":{"name":"mail"},"spec":{"selector":{"app":"mail"}}}]}'; echo 'Error from server (Forbidden): networkpolicies is forbidden' >&2; exit 1 ;;
  "get resourcequotas,"*) echo '{"items":[{"kind":"ResourceQuota","metadata":{"name":"q"},"status":{"hard":{"pods":"10"},"used":{"pods":"3"}}}]}' ;;
  "get events"*) echo '{"items":[{"kind":"Event","metadata":{"name":"a"},"involvedObject":{"kind":"ReplicaSet","name":"api-7d9"},"lastTimestamp":"2026-01-01T00:00:00Z"},{"kind":"Event","metadata":{"name":"b"},"involvedObject":{"kind":"Pod","name":"mail-1"},"lastTimestamp":"2026-01-01T00:00:01Z"}]}' ;;
  "get secret/db"*) printf 'opened' ;;
  "logs "*) printf '[pod/api-1/app] 2026-01-01T00:00:00.1Z one\n[pod/api-1/app] 2026-01-01T00:00:00.2Z two\n' ;;
  "port-forward pod/gone"*) echo 'Error from server (NotFound): pods "gone" not found' >&2; exit 1 ;;
  "port-forward"*) echo 'Forwarding from 127.0.0.1:45678 -> 8080'; exec sleep 60 ;;
  *) echo "no answer for $*" >&2; exit 1 ;;
esac
"#;

struct Trial {
    dir: tempfile::TempDir,
    kernel: Kernel,
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Trial {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        executable(&dir.path().join("kubectl"), KUBECTL);
        std::fs::write(
            dir.path().join("all.json"),
            json!({"items": [
                {"kind": "Pod", "metadata": {"name": "api-1", "namespace": "shop", "uid": "u1"},
                 "status": {"phase": "Running"}},
                {"kind": "Deployment", "metadata": {"name": "api", "namespace": "shop"},
                 "spec": {"replicas": 2}, "status": {"readyReplicas": 1}},
            ]})
            .to_string(),
        )
        .unwrap();
        let mut c = KernelConfig::new(Paths::under(dir.path().join("home")));
        c.secrets = Arc::new(MemoryStore::default());
        c.api_enabled = false;
        c.snapshot_every = 0;
        let (kube, projectors) = mod_kube::KubeModule::bundle();
        c.modules = vec![kube];
        c.projectors = projectors;
        let kernel = Kernel::start(c).await.unwrap();
        kernel
            .handle()
            .settings()
            .write()
            .unwrap()
            .set_user("kube.kubectl", json!(dir.path().join("kubectl")))
            .unwrap();
        Self { dir, kernel }
    }
    async fn ask(&self, cmd: &str, p: Value) -> Result<Value, String> {
        self.kernel
            .handle()
            .plugins()
            .invoke(cmd, p)
            .await
            .map_err(|e| e.to_string())
    }
    async fn call(&self, cmd: &str, p: Value) -> Value {
        self.ask(cmd, p)
            .await
            .unwrap_or_else(|e| panic!("{cmd}: {e}"))
    }
    fn told(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("told")).unwrap_or_default()
    }
    fn kept(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = std::fs::read_dir(self.dir.path().join("home/clusters"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .collect();
        all.sort();
        all
    }
    async fn saved(&self) {
        let l = self.call("kube.look", json!({"text": CONFIG})).await;
        self.call(
            "kube.save",
            json!({"connection": {"name": "Shop test", "context": "test"},
                "from": {"pending": l["pending"]}}),
        )
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_kept_under_a_name_for_its_owner_only() {
    let t = Trial::start().await;
    let l = t.call("kube.look", json!({"text": CONFIG})).await;
    assert_eq!(l["contexts"][0]["name"], "test");
    assert!(!l.to_string().contains("made-up-token"));
    t.saved().await;
    let all = t.call("kube.list", json!({})).await;
    let c = &all["connections"][0];
    assert_eq!(c["server"], "https://a.example.com");
    assert_eq!(c["usual_namespace"], "shop");
    assert_eq!(c["sign_in"], "token");
    assert!(!all.to_string().contains("made-up-token"));
    for f in t.kept() {
        let mode = std::fs::metadata(&f).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", f.display());
    }
    // The same name once more, a name out of the folder, a context that is not there.
    let more = |name: &str, context: &str, pending: &str| json!({"connection": {"name": name, "context": context}, "from": {"pending": pending}});
    let id = l["pending"].as_str().unwrap();
    for (p, why) in [
        (more("Shop test", "test", id), "already"),
        (more("b", "test", "../home"), "no such file"),
        (more("c", "nope", id), "no context"),
    ] {
        let e = t.ask("kube.save", p).await.unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    let tested = t
        .call("kube.test", json!({"connection": "Shop test"}))
        .await;
    assert_eq!(
        (&tested["version"], &tested["sees_pods"]),
        (&json!("v1.31.0"), &json!(true))
    );
    t.call("kube.remove", json!({"connection": "Shop test"}))
        .await;
    let left = t.kept();
    assert!(
        left.iter()
            .all(|f| f.file_name().unwrap().to_string_lossy().starts_with("new-")),
        "{left:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_fetches_the_file_and_fetches_it_again() {
    let t = Trial::start().await;
    let from = t.dir.path().join("from.yaml");
    std::fs::write(&from, CONFIG).unwrap();
    let writes = format!("cp '{}' \"$KUBECONFIG\"", from.display());
    let l = t.call("kube.look", json!({"command": writes})).await;
    assert_eq!(l["secret"], false);
    t.call(
        "kube.save",
        json!({"connection": {"name": "a", "context": "live", "command": writes},
            "from": {"pending": l["pending"]}}),
    )
    .await;
    std::fs::write(&from, CONFIG.replace("a.example.com", "b.example.com")).unwrap();
    t.call("kube.again", json!({"connection": "a"})).await;
    let s = t
        .call(
            "kube.shell",
            json!({"connection": "a", "namespace": "other"}),
        )
        .await;
    let files = s["env"]["KUBECONFIG"].as_str().unwrap().to_owned();
    let (first, kept) = files.split_once(':').unwrap();
    assert!(
        std::fs::read_to_string(kept)
            .unwrap()
            .contains("b.example.com")
    );
    let first = std::fs::read_to_string(first).unwrap();
    assert!(first.contains("\"current-context\":\"live\"") && first.contains("other"));
    // One that prints it, and one that fails.
    let prints = format!("cat '{}'", from.display());
    t.call("kube.look", json!({"command": prints})).await;
    let e = t
        .ask(
            "kube.look",
            json!({"command": "echo not signed in >&2; exit 3"}),
        )
        .await
        .unwrap_err();
    assert!(e.contains("not signed in"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_runs_is_seen_and_changes_come_by_themselves() {
    let t = Trial::start().await;
    t.saved().await;
    let who = json!({"connection": "Shop test", "namespace": "shop"});
    let ask = |rev: u64| json!({"connection": "Shop test", "namespace": "shop", "rev": rev});
    let mut o = t.call("kube.overview", ask(0)).await;
    assert_eq!(o["pods"][0]["name"], "api-1");
    assert_eq!(o["work"][0]["want"], 2);
    // What this person may not see is said beside the rest.
    assert!(o["notes"][0].as_str().unwrap().contains("jobs"));
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while o["pods"].as_array().is_none_or(|p| p.len() < 2) {
        assert!(tokio::time::Instant::now() < until, "{o}");
        let next = t
            .call("kube.overview", ask(o["rev"].as_u64().unwrap()))
            .await;
        if next["same"].is_null() {
            o = next;
        }
    }
    assert_eq!(o["pods"][1]["name"], "api-2");
    assert_eq!(o["uses"]["api-1"][0], 6);
    let n = t.call("kube.namespaces", who.clone()).await;
    assert_eq!(n["namespaces"], json!(["shop", "other"]));
    let c = t
        .call(
            "kube.things",
            json!({"connection": "Shop test", "part": "config"}),
        )
        .await;
    assert_eq!(c["things"][0]["keys"], json!(["a"]));
    assert_eq!(c["things"][1]["keys"], json!(["password", "user"]));
    let told = t.told();
    assert!(told.contains("--context=test --namespace=shop"), "{told}");
    for word in ["delete", "apply", "patch", "scale", "edit", "create"] {
        assert!(!told.contains(word), "{word} was asked");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_stands_around_a_workload_and_what_happened_to_it() {
    let t = Trial::start().await;
    t.saved().await;
    let about = |what: &str| json!({"connection": "Shop test", "namespace": "shop", "kind": "Deployment", "name": "api", "what": what});
    let n = t.call("kube.around", about("network")).await;
    assert_eq!(n["services"].as_array().unwrap().len(), 1, "{n}");
    assert_eq!(n["services"][0]["name"], "api");
    // What one may not see is said beside what one may.
    assert!(n["notes"][0].as_str().unwrap().contains("networkpolicies"));
    let l = t.call("kube.around", about("limits")).await;
    assert_eq!(l["containers"][0]["may"]["memory"], "1Gi");
    assert_eq!(l["space"][0]["used"]["pods"], "3");
    assert_eq!(l["notes"], json!([]));
    assert!(t.ask("kube.around", about("secrets")).await.is_err());

    let events = |of: Value| json!({"connection": "Shop test", "namespace": "shop", "part": "events", "of": of});
    let all = t.call("kube.things", events(json!([]))).await;
    assert_eq!(all["things"].as_array().unwrap().len(), 2);
    let own = t
        .call(
            "kube.things",
            events(json!([{"kind": "Deployment", "name": "api"}])),
        )
        .await;
    let own = own["things"].as_array().unwrap();
    assert_eq!((own.len(), &own[0]["of"]["name"]), (1, &json!("api-7d9")));
}

#[tokio::test(flavor = "multi_thread")]
async fn use_is_told_now_and_before() {
    let t = Trial::start().await;
    t.saved().await;
    let ask = json!({"connection": "Shop test", "namespace": "shop", "name": "api"});
    // Nobody keeps it for the cluster: it is measured here from now on.
    let v = t.call("kube.usage", ask.clone()).await;
    assert_eq!(v["source"], "what the IDE measured itself", "{v}");
    let app = &v["containers"][0];
    assert_eq!(
        (&app["cpu"]["now"], &app["cpu"]["asks"]),
        (&json!(5), &json!(100))
    );
    assert_eq!(app["memory"]["may"], 40 << 20);
    assert_eq!(app["memory"]["before"]["peak"], 20 << 20);
    assert_eq!(
        (&app["last_why"], &app["restarts"]),
        (&json!("OOMKilled"), &json!(2))
    );
    assert_eq!(v["containers"][1]["container"], "proxy");
    // Told where its Prometheus is; a pod that is gone is there, too.
    let mut with = ask.clone();
    with["prometheus"] = json!("mon/prom:9090");
    let v = t.call("kube.usage", with).await;
    assert_eq!(v["source"], "Prometheus mon/prom:9090", "{v}");
    assert_eq!(v["containers"][0]["cpu"]["before"]["peak"], 900);
    let gone = &v["containers"][2];
    assert_eq!(
        (&gone["pod"], &gone["gone"]),
        (&json!("api-0"), &json!(true))
    );
    let told = t.told();
    assert!(told.contains("/api/v1/namespaces/mon/services/prom:9090/proxy/api/v1/query_range?"));
    for (key, bad) in [("prometheus", "mon/../x"), ("name", "a\"}")] {
        let mut p = ask.clone();
        p[key] = json!(bad);
        assert!(t.ask("kube.usage", p).await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prometheus_in_the_cluster_is_found() {
    let t = Trial::start().await;
    t.saved().await;
    std::fs::write(t.dir.path().join("prometheus"), "").unwrap();
    let ask = json!({"connection": "Shop test", "namespace": "shop"});
    let v = t.call("kube.usage", ask.clone()).await;
    assert_eq!(v["source"], "Prometheus mon/prometheus-server:80", "{v}");
    // Switched off, nobody else is asked.
    let all = t.kernel.handle();
    all.settings()
        .write()
        .unwrap()
        .set_user("kube.usage.outside", json!(false))
        .unwrap();
    let v = t.call("kube.usage", ask).await;
    assert_eq!(v["source"], "what the IDE measured itself");
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_ports_and_values() {
    let t = Trial::start().await;
    t.saved().await;
    let with = |more: Value| {
        let mut v = json!({"connection": "Shop test", "namespace": "shop"});
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let log = t.call("kube.log.open", with(json!({"pod": "api-1"}))).await;
    let mut lines = Vec::new();
    let mut after = 0;
    for _ in 0..50 {
        let r = t
            .call("kube.log.read", json!({"id": log["id"], "after": after}))
            .await;
        lines.extend(r["lines"].as_array().unwrap().clone());
        after = r["at"].as_u64().unwrap();
        if r["ended"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(lines.len(), 2);
    assert_eq!(
        (&lines[1]["line"], &lines[1]["container"]),
        (&json!("two"), &json!("app"))
    );
    let e = t
        .ask("kube.log.open", with(json!({"pod": "--all"})))
        .await
        .unwrap_err();
    assert!(e.contains("which pod"), "{e}");

    let to = with(json!({"kind": "Deployment", "name": "api", "port": 8080}));
    let f = t.call("kube.forward", to.clone()).await;
    assert_eq!(f["local"], 45678);
    // Asked twice it is the same one.
    assert_eq!(t.call("kube.forward", to).await["id"], f["id"]);
    let all = t.call("kube.forwards", json!({})).await;
    assert_eq!(all["forwards"].as_array().unwrap().len(), 1);
    t.call("kube.forward.stop", json!({"id": f["id"]})).await;
    let all = t.call("kube.forwards", json!({})).await;
    assert_eq!(all["forwards"], json!([]));
    let e = t
        .ask(
            "kube.forward",
            with(json!({"kind": "Pod", "name": "gone", "port": 1})),
        )
        .await
        .unwrap_err();
    assert!(e.contains("not found"), "{e}");

    let v = t
        .call(
            "kube.data",
            with(json!({"kind": "Secret", "name": "db", "key": "password"})),
        )
        .await;
    assert_eq!(v["value"], "opened");
    let e = t
        .ask(
            "kube.text",
            with(json!({"kind": "Secret", "name": "db", "what": "yaml"})),
        )
        .await
        .unwrap_err();
    assert!(e.contains("would show"), "{e}");
}
