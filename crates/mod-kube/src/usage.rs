//! What pods use of processor and memory: now, and in the time before.
//!
//! A cluster measures only the present. What was before comes from where it is
//! kept: Google Cloud for its own clusters, a Prometheus in the cluster, or
//! what this program measured itself while somebody looked or asked.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use plugin_sdk::ModuleContext;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::config::is_name;
use crate::tool::{Asks, Target, shell};
use crate::{R, fail, lock};

/// Setting: whether Google Cloud or a Prometheus is asked for the time before.
const OUTSIDE: &str = "kube.usage.outside";
/// Setting: for how many minutes it goes on measuring after a question; 0 for not at all.
const KEEP: &str = "kube.usage.keep_minutes";
/// What was measured here is forgotten after this.
const PAST: i64 = 3600;
const EVERY: Duration = Duration::from_secs(60);
/// Where a cluster has its Prometheus is looked for again after this.
const FOUND: Duration = Duration::from_secs(600);
/// So many points are told of one line.
const POINTS: i64 = 15;
const GOOGLE: &str = "monitoring.googleapis.com";
/// Hosts this module speaks to by itself.
pub(crate) const HOSTS: &[&str] = &["monitoring.googleapis.com:443"];

/// Processor time in thousandths of a core: `250m`, `1`, `0.5`.
#[must_use]
pub fn cores(q: &str) -> Option<u64> {
    let n = match q.strip_suffix('m') {
        Some(m) => m.parse::<f64>().ok()?,
        None => q.parse::<f64>().ok()? * 1000.0,
    };
    whole(n)
}

/// Memory in bytes: `512Mi`, `1G`, `128974848`.
#[must_use]
pub fn bytes(q: &str) -> Option<u64> {
    let cut = q.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let by = match q.get(cut.len()..)? {
        "" => 1.0,
        "m" => 0.001,
        "k" => 1e3,
        "M" => 1e6,
        "G" => 1e9,
        "T" => 1e12,
        "Ki" => 1024.0,
        "Mi" => 1_048_576.0,
        "Gi" => 1_073_741_824.0,
        "Ti" => 1_099_511_627_776.0,
        _ => return None,
    };
    whole(cut.parse::<f64>().ok()? * by)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(n: f64) -> Option<u64> {
    (n.is_finite() && n >= 0.0).then(|| n.round() as u64)
}

/// One container at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    /// Empty when one namespace was asked for.
    pub namespace: String,
    pub pod: String,
    pub container: String,
    pub cpu: u64,
    pub memory: u64,
}

/// The rows of `kubectl top pods --containers --no-headers`.
#[must_use]
pub fn rows(text: &str, all: bool) -> Vec<Use> {
    text.lines()
        .filter_map(|line| {
            let mut w = line.split_whitespace();
            let namespace = if all { w.next()? } else { "" };
            Some(Use {
                namespace: namespace.to_owned(),
                pod: w.next()?.to_owned(),
                container: w.next()?.to_owned(),
                cpu: cores(w.next()?)?,
                memory: bytes(w.next()?)?,
            })
        })
        .collect()
}

/// The same for whole pods, as the window shows them.
#[must_use]
pub fn by_pod(rows: &[Use]) -> serde_json::Map<String, Value> {
    let mut sums: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for u in rows {
        let key = if u.namespace.is_empty() {
            u.pod.clone()
        } else {
            format!("{}/{}", u.namespace, u.pod)
        };
        let s = sums.entry(key).or_default();
        s.0 = s.0.saturating_add(u.cpu);
        s.1 = s.1.saturating_add(u.memory);
    }
    sums.into_iter()
        .map(|(k, (c, m))| (k, json!([c, m])))
        .collect()
}

pub(crate) const TOP: &[&str] = &["top", "pods", "--containers", "--no-headers"];

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

fn at(t: i64) -> String {
    OffsetDateTime::from_unix_timestamp(t)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

/// Namespace (empty when one was asked for), pod and container.
type Whose = (String, String, String);
/// Moments with a value.
type Points = Vec<(i64, u64)>;

/// The time before of each container: processor and memory.
#[derive(Debug, Default)]
struct Before(BTreeMap<Whose, (Points, Points)>);

/// What was measured here in one place.
#[derive(Debug, Default)]
struct Past {
    of: HashMap<Whose, VecDeque<(i64, u64, u64)>>,
    last: i64,
    /// Until when it is measured without anybody looking.
    until: Option<Instant>,
}

/// Where a cluster has its Prometheus, and when that was looked for.
type Place = (Instant, Option<String>);

#[derive(Debug, Default)]
pub(crate) struct Usage {
    past: Mutex<HashMap<String, Past>>,
    keeps: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    places: Mutex<HashMap<String, Place>>,
}

/// What is asked for.
#[derive(Debug, Clone)]
pub(crate) struct Ask {
    /// Part of the name of the pods; all when empty.
    pub name: String,
    pub minutes: i64,
    /// `namespace/service:port`, when the caller knows it.
    pub prometheus: String,
    /// Where the connection says that its cluster is.
    pub google: Option<Google>,
}

/// A cluster of Google.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Google {
    pub project: String,
    /// Empty when it is not known: pods are told apart by their names then.
    pub cluster: String,
}

fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c))
}

/// Which project of Google a connection belongs to, by what it says itself.
pub(crate) fn google(context: &str, server: &str, command: &str) -> Option<Google> {
    if let Some(rest) = context.strip_prefix("gke_") {
        let w: Vec<&str> = rest.splitn(3, '_').collect();
        if let [project, _, cluster] = w[..] {
            return Some(Google {
                project: project.to_owned(),
                cluster: cluster.to_owned(),
            })
            .filter(|g| plain(&g.project) && plain(&g.cluster));
        }
    }
    let words: Vec<&str> = command.split_whitespace().collect();
    if words.contains(&"gcloud") {
        let project = words.iter().enumerate().find_map(|(i, w)| {
            w.strip_prefix("--project=")
                .or_else(|| (*w == "--project").then(|| words.get(i + 1).copied())?)
        });
        if let Some(project) = project.filter(|p| plain(p)) {
            let cluster = words
                .iter()
                .position(|w| *w == "get-credentials")
                .and_then(|i| words.get(i + 1))
                .filter(|c| !c.starts_with('-') && plain(c));
            return Some(Google {
                project: project.to_owned(),
                cluster: cluster.map_or_else(String::new, |c| (*c).to_owned()),
            });
        }
    }
    // The door of a fleet has the number of the project in its address.
    if server.contains("connectgateway.googleapis.com") {
        let project = server.split("/projects/").nth(1)?.split('/').next()?;
        return plain(project).then(|| Google {
            project: project.to_owned(),
            cluster: String::new(),
        });
    }
    None
}

/// `gce://project/zone/machine`, as the machines of Google are named.
fn of_machine(id: &str) -> Option<Google> {
    let project = id.trim().strip_prefix("gce://")?.split('/').next()?;
    plain(project).then(|| Google {
        project: project.to_owned(),
        cluster: String::new(),
    })
}

/// The two questions: processor and memory.
fn queries(namespace: &str, name: &str, step: i64, google: Option<&Google>) -> [String; 2] {
    let (ns, pod, container) = if google.is_some() {
        ("namespace_name", "pod_name", "container_name")
    } else {
        ("namespace", "pod", "container")
    };
    let mut which = Vec::new();
    if !matches!(namespace, "" | "*") {
        which.push(format!("{ns}=\"{namespace}\""));
    }
    if !name.is_empty() {
        which.push(format!("{pod}=~\".*{name}.*\""));
    }
    let (cpu, memory, wide) = if let Some(g) = google {
        which.push("monitored_resource=\"k8s_container\"".to_owned());
        if !g.cluster.is_empty() {
            which.push(format!("cluster_name=\"{}\"", g.cluster));
        }
        // Google measures once a minute.
        (
            "kubernetes_io:container_cpu_core_usage_time",
            "kubernetes_io:container_memory_used_bytes",
            step.max(180),
        )
    } else {
        which.push(format!("{container}!=\"\""));
        which.push(format!("{container}!=\"POD\""));
        (
            "container_cpu_usage_seconds_total",
            "container_memory_working_set_bytes",
            step.max(120),
        )
    };
    let which = which.join(",");
    let by = format!("max by ({ns},{pod},{container})");
    let kept = if google.is_some() {
        ",memory_type=\"non-evictable\""
    } else {
        ""
    };
    [
        format!("{by} (rate({cpu}{{{which}}}[{wide}s]))"),
        // The highest in each step, so that no spike between two of them is lost.
        format!("{by} (max_over_time({memory}{{{which}{kept}}}[{wide}s]))"),
    ]
}

/// An answer of Prometheus, which Google's service gives in the same form.
fn series(v: &Value, all: bool, by: f64) -> Vec<(Whose, Points)> {
    let told = |m: &Value, a: &str, b: &str| {
        m[a].as_str()
            .or_else(|| m[b].as_str())
            .unwrap_or("")
            .to_owned()
    };
    v["data"]["result"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let m = &r["metric"];
            let namespace = if all {
                told(m, "namespace", "namespace_name")
            } else {
                String::new()
            };
            let whose = (
                namespace,
                told(m, "pod", "pod_name"),
                told(m, "container", "container_name"),
            );
            let points = r["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    #[allow(clippy::cast_possible_truncation)]
                    let t = p[0].as_f64()? as i64;
                    Some((t, whole(p[1].as_str()?.parse::<f64>().ok()? * by)?))
                })
                .collect();
            (whose, points)
        })
        .collect()
}

fn joined(cpu: &Value, memory: &Value, all: bool) -> Before {
    let mut out = Before::default();
    for (w, p) in series(cpu, all, 1000.0) {
        out.0.entry(w).or_default().0 = p;
    }
    for (w, p) in series(memory, all, 1.0) {
        out.0.entry(w).or_default().1 = p;
    }
    out
}

/// One line made small: its average, its highest and when, and a few points
/// that each stand for the highest of their part of the time.
fn told(points: &[(i64, u64)], from: i64, to: i64) -> Value {
    let Some(peak) = points.iter().max_by_key(|p| p.1) else {
        return Value::Null;
    };
    let sum: u128 = points.iter().map(|p| u128::from(p.1)).sum();
    let average = sum / (points.len().max(1) as u128);
    let wide = ((to - from) / POINTS).max(1);
    let mut parts: BTreeMap<i64, (i64, u64)> = BTreeMap::new();
    for p in points {
        let part = parts.entry((p.0 - from) / wide).or_insert(*p);
        if p.1 > part.1 {
            *part = *p;
        }
    }
    json!({
        "average": u64::try_from(average).unwrap_or(u64::MAX),
        "peak": peak.1,
        "peak_at": at(peak.0),
        "points": parts.values().map(|(t, v)| json!([at(*t), v])).collect::<Vec<_>>(),
    })
}

fn escaped(s: &str) -> String {
    use std::fmt::Write as _;
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// `namespace/service:port`; nothing else gets into an address.
fn place(p: &str) -> Option<(&str, &str)> {
    let (namespace, rest) = p.split_once('/')?;
    let (service, port) = rest.split_once(':')?;
    (is_name(namespace)
        && is_name(service)
        && !port.is_empty()
        && port.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    .then_some((namespace, rest))
}

/// The service among all of a cluster that is its Prometheus.
fn prometheus_of(lines: &str) -> Option<String> {
    const NOT: &[&str] = &[
        "alertmanager",
        "exporter",
        "operator",
        "pushgateway",
        "adapter",
        "state-metrics",
        "sidecar",
        "discovery",
    ];
    lines
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (ns, name, ports) = (w.next()?, w.next()?, w.next()?);
            if NOT.iter().any(|n| name.contains(n)) {
                return None;
            }
            let ports: Vec<&str> = ports.split(',').collect();
            let known: &[&str] = if name.contains("prometheus") {
                &["9090", "80"]
            } else if name.contains("thanos-query") {
                &["9090", "10902", "80"]
            } else if name.contains("vmsingle") || name.contains("victoria") {
                &["8428", "8429"]
            } else {
                return None;
            };
            let (rank, port) = known.iter().enumerate().find(|(_, k)| ports.contains(k))?;
            Some((rank, name.len(), format!("{ns}/{name}:{port}")))
        })
        .min()
        .map(|(_, _, p)| p)
}

impl Usage {
    /// Keeps what was measured, for as long as it may be of use.
    pub(crate) fn note(&self, key: &str, rows: &[Use]) {
        let t = now();
        let mut all = lock(&self.past);
        all.retain(|k, p| k == key || p.last > t - PAST);
        let past = all.entry(key.to_owned()).or_default();
        past.last = t;
        for u in rows {
            past.of
                .entry((u.namespace.clone(), u.pod.clone(), u.container.clone()))
                .or_default()
                .push_back((t, u.cpu, u.memory));
        }
        for line in past.of.values_mut() {
            while line.front().is_some_and(|p| p.0 < t - PAST) {
                line.pop_front();
            }
        }
        past.of.retain(|_, line| !line.is_empty());
    }

    fn own(&self, key: &str, name: &str, from: i64) -> Before {
        let mut out = Before::default();
        if let Some(past) = lock(&self.past).get(key) {
            for (w, line) in past.of.iter().filter(|(w, _)| w.1.contains(name)) {
                let line: Vec<_> = line.iter().filter(|p| p.0 >= from).collect();
                if !line.is_empty() {
                    out.0.insert(
                        w.clone(),
                        (
                            line.iter().map(|p| (p.0, p.1)).collect(),
                            line.iter().map(|p| (p.0, p.2)).collect(),
                        ),
                    );
                }
            }
        }
        out
    }

    /// Goes on measuring for a while, so that the next question finds more.
    /// Gives for how many minutes.
    fn keep(self: &Arc<Self>, ctx: &ModuleContext, asks: &Arc<Asks>, key: &str, t: &Target) -> u64 {
        let minutes = ctx
            .setting(KEEP)
            .and_then(|v| v.as_u64())
            .unwrap_or(30)
            .min(240);
        if minutes == 0 {
            return 0;
        }
        lock(&self.past).entry(key.to_owned()).or_default().until =
            Some(Instant::now() + Duration::from_secs(minutes * 60));
        let mut keeps = lock(&self.keeps);
        if keeps
            .get(key)
            .is_none_or(tokio::task::JoinHandle::is_finished)
        {
            let (me, ctx, asks) = (Arc::downgrade(self), ctx.clone(), Arc::clone(asks));
            let (place, t) = (key.to_owned(), t.clone());
            let task = tokio::spawn(async move {
                let mut failed = 0;
                while failed < 3 {
                    tokio::time::sleep(EVERY).await;
                    let Some(me) = me.upgrade() else { return };
                    let (until, last) = lock(&me.past)
                        .get(&place)
                        .map_or((None, 0), |p| (p.until, p.last));
                    if until.is_none_or(|u| u < Instant::now()) {
                        return;
                    }
                    // The window measures already.
                    if now() - last < 45 {
                        continue;
                    }
                    match asks.try_ask(&ctx, &t, TOP).await {
                        Ok(said) if said.ok => {
                            failed = 0;
                            me.note(&place, &rows(&said.text(), t.namespace == "*"));
                        }
                        _ => failed += 1,
                    }
                }
            });
            keeps.insert(key.to_owned(), task);
        }
        minutes
    }

    /// Forgets the places that fit.
    pub(crate) fn end(&self, fits: impl Fn(&str) -> bool) {
        lock(&self.keeps).retain(|k, task| {
            let gone = fits(k);
            if gone {
                task.abort();
            }
            !gone
        });
        lock(&self.past).retain(|k, _| !fits(k));
        lock(&self.places).retain(|k, _| !fits(k));
    }

    async fn find(
        &self,
        ctx: &ModuleContext,
        asks: &Arc<Asks>,
        cluster: &str,
        t: &Target,
    ) -> Option<String> {
        if let Some((when, found)) = lock(&self.places).get(cluster)
            && when.elapsed() < FOUND
        {
            return found.clone();
        }
        const LIST: &str = "go-template={{range .items}}{{.metadata.namespace}} {{.metadata.name}} {{range .spec.ports}}{{.port}},{{end}}{{\"\\n\"}}{{end}}";
        let mut found = None;
        // Not everybody may look everywhere.
        for namespace in ["*", t.namespace.as_str()] {
            let mut t = t.clone();
            namespace.clone_into(&mut t.namespace);
            if let Ok(said) = asks
                .try_ask(ctx, &t, &["get", "services", "-o", LIST])
                .await
                && said.ok
            {
                found = prometheus_of(&said.text());
                break;
            }
        }
        lock(&self.places).insert(cluster.to_owned(), (Instant::now(), found.clone()));
        found
    }

    /// The time before, where it comes from, and why others did not tell.
    async fn before(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        asks: &Arc<Asks>,
        (key, t, namespace): (&str, &Target, &str),
        (ask, machine): (&Ask, Option<&str>),
        (from, to): (i64, i64),
    ) -> (Before, String, Vec<String>) {
        let mut notes = Vec::new();
        let all = t.namespace == "*";
        // Sixty points, but none closer than half a minute.
        let step = ask.minutes.max(30);
        let outside = ctx.setting(OUTSIDE).and_then(|v| v.as_bool()) != Some(false);
        let mut anywhere = t.clone();
        anywhere.namespace.clear();
        if outside && ask.prometheus.is_empty() {
            let mut google = ask.google.clone();
            if let (None, Some(node)) = (&google, machine.filter(|n| is_name(n))) {
                let own = ["get", "node", node, "-o", "jsonpath={.spec.providerID}"];
                if let Ok(said) = asks.try_ask(ctx, &anywhere, &own).await
                    && said.ok
                {
                    google = of_machine(&said.text());
                }
            }
            if let Some(g) = google {
                let q = queries(namespace, &ask.name, step, Some(&g));
                match from_google(ctx, asks, &g, q, (from, to, step)).await {
                    Ok((c, m)) => {
                        let b = joined(&c, &m, all);
                        if !b.0.is_empty() {
                            return (b, "Google Cloud Monitoring".to_owned(), notes);
                        }
                        notes.push("Google Cloud Monitoring has nothing about these pods".into());
                    }
                    Err(e) => notes.push(format!(
                        "Google Cloud Monitoring did not tell: {}",
                        crate::module::plain(&e)
                    )),
                }
            }
        }
        if outside {
            let cluster = key.split('\n').next().unwrap_or(key);
            let found = if ask.prometheus.is_empty() {
                self.find(ctx, asks, &format!("{cluster}\n"), t).await
            } else {
                Some(ask.prometheus.clone())
            };
            if let Some(p) = found {
                let q = queries(namespace, &ask.name, step, None);
                match from_prometheus(ctx, asks, &anywhere, &p, q, (from, to, step)).await {
                    Ok((c, m)) => {
                        let b = joined(&c, &m, all);
                        if !b.0.is_empty() {
                            return (b, format!("Prometheus {p}"), notes);
                        }
                        notes.push(format!("Prometheus {p} has nothing about these pods"));
                    }
                    Err(e) => notes.push(format!(
                        "Prometheus {p} did not tell: {}",
                        crate::module::plain(&e)
                    )),
                }
            } else {
                notes.push("no Prometheus was found in the cluster".to_owned());
            }
        }
        let own = self.own(key, &ask.name, from);
        let minutes = self.keep(ctx, asks, key, t);
        if minutes > 0 {
            notes.push(format!(
                "the IDE measures by itself once a minute for the next {minutes} minutes: ask again to see more"
            ));
        }
        (own, "what the IDE measured itself".to_owned(), notes)
    }

    /// What containers use, may use and used, and how the last ones ended.
    pub(crate) async fn tell(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        asks: &Arc<Asks>,
        key: &str,
        t: &Target,
        ask: Ask,
    ) -> R<Value> {
        if !ask.name.is_empty() && !is_name(&ask.name) {
            return Err(fail(format!("{} is no name of a pod", ask.name)));
        }
        if !ask.prometheus.is_empty() && place(&ask.prometheus).is_none() {
            return Err(fail("a Prometheus is given as namespace/service:port"));
        }
        let all = t.namespace == "*";
        let (pods, top) = tokio::join!(
            asks.ask(ctx, t, &["get", "pods", "-o", "json"]),
            asks.try_ask(ctx, t, TOP)
        );
        let pods: Value =
            serde_json::from_str(&pods?).map_err(|e| fail(format!("no answer: {e}")))?;
        let every = pods["items"].as_array().map_or(&[][..], Vec::as_slice);
        let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
        let fits: Vec<&Value> = every
            .iter()
            .filter(|p| text(&p["metadata"]["name"]).contains(&ask.name))
            .collect();
        let mut notes = Vec::new();
        let used = match top {
            Ok(said) if said.ok => rows(&said.text(), all),
            Ok(said) => {
                notes.push(format!(
                    "the cluster does not tell current use: {}",
                    said.why()
                ));
                Vec::new()
            }
            Err(e) => {
                notes.push(format!(
                    "the cluster does not tell current use: {}",
                    crate::module::plain(&e)
                ));
                Vec::new()
            }
        };
        if !used.is_empty() {
            self.note(key, &used);
        }
        // The one of the context has a name, too: a pod of it says which.
        let namespace = if t.namespace.is_empty() {
            every
                .first()
                .map_or_else(String::new, |p| text(&p["metadata"]["namespace"]))
        } else {
            t.namespace.clone()
        };
        if namespace.is_empty() {
            return Err(fail(
                "nothing runs there; name a namespace to see what was before",
            ));
        }
        let to = now();
        let from = to - ask.minutes * 60;
        let machine = every.iter().find_map(|p| p["spec"]["nodeName"].as_str());
        let (mut before, source, more) = self
            .before(ctx, asks, (key, t, &namespace), (&ask, machine), (from, to))
            .await;
        notes.extend(more);
        let mut out = Vec::new();
        for p in fits {
            let pod = text(&p["metadata"]["name"]);
            let ns = if all {
                text(&p["metadata"]["namespace"])
            } else {
                String::new()
            };
            let small = crate::shrink::pod(p);
            for c in small["containers"].as_array().into_iter().flatten() {
                let name = text(&c["name"]);
                let spec = ["containers", "initContainers"].iter().find_map(|k| {
                    p["spec"][*k]
                        .as_array()?
                        .iter()
                        .find(|x| x["name"] == c["name"])
                });
                let limit = |what: &str, of: &str, read: fn(&str) -> Option<u64>| {
                    spec.and_then(|s| s["resources"][what][of].as_str())
                        .and_then(read)
                };
                let whose = (ns.clone(), pod.clone(), name.clone());
                let is = used
                    .iter()
                    .find(|u| u.pod == pod && u.container == name && u.namespace == ns);
                let was = before.0.remove(&whose).unwrap_or_default();
                // A step before the others that is over has nothing to say.
                if c["first"] == true && is.is_none() && was.0.is_empty() && c["code"].is_null() {
                    continue;
                }
                let mut row = json!({
                    "namespace": ns, "pod": pod, "container": name,
                    "cpu": {
                        "now": is.map(|u| u.cpu),
                        "asks": limit("requests", "cpu", cores),
                        "may": limit("limits", "cpu", cores),
                        "before": told(&was.0, from, to),
                    },
                    "memory": {
                        "now": is.map(|u| u.memory),
                        "asks": limit("requests", "memory", bytes),
                        "may": limit("limits", "memory", bytes),
                        "before": told(&was.1, from, to),
                    },
                });
                for k in [
                    "state",
                    "since",
                    "ready",
                    "restarts",
                    "why",
                    "code",
                    "last_why",
                    "last_code",
                    "last_at",
                ] {
                    row[k] = c[k].clone();
                }
                out.push(row);
            }
        }
        // Those that are gone, for example before the last rollout, or thrown out.
        for ((ns, pod, container), was) in before.0 {
            if !pod.is_empty() {
                out.push(json!({
                    "namespace": ns, "pod": pod, "container": container, "gone": true,
                    "cpu": {"before": told(&was.0, from, to)},
                    "memory": {"before": told(&was.1, from, to)},
                }));
            }
        }
        Ok(json!({
            "containers": out, "from": at(from), "to": at(to), "source": source, "notes": notes,
        }))
    }
}

async fn from_prometheus(
    ctx: &ModuleContext,
    asks: &Arc<Asks>,
    t: &Target,
    p: &str,
    q: [String; 2],
    (from, to, step): (i64, i64, i64),
) -> R<(Value, Value)> {
    let (namespace, service) =
        place(p).ok_or_else(|| fail("a Prometheus is given as namespace/service:port"))?;
    let [cpu, memory] = q.map(|q| {
        format!(
            "/api/v1/namespaces/{namespace}/services/{service}/proxy/api/v1/query_range?query={}&start={from}&end={to}&step={step}",
            escaped(&q)
        )
    });
    let (own, more) = (["get", "--raw", &cpu], ["get", "--raw", &memory]);
    let (c, m) = tokio::join!(asks.ask(ctx, t, &own), asks.ask(ctx, t, &more));
    let read = |s: String| {
        serde_json::from_str::<Value>(&s).map_err(|_| fail("its answer is not one of Prometheus"))
    };
    Ok((read(c?)?, read(m?)?))
}

/// Google's service speaks as Prometheus does. The person's own sign-in is
/// asked for, used for these two questions and forgotten.
async fn from_google(
    ctx: &ModuleContext,
    asks: &Arc<Asks>,
    g: &Google,
    q: [String; 2],
    (from, to, step): (i64, i64, i64),
) -> R<(Value, Value)> {
    let host = format!("{GOOGLE}:443");
    ctx.check_network(&host)?;
    let (program, args) = shell("gcloud auth print-access-token");
    let said = asks
        .run(ctx, program, args, BTreeMap::new(), Duration::from_secs(30))
        .await?;
    // A shell may greet before it.
    let token = said
        .text()
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .filter(|l| said.ok && !l.contains(char::is_whitespace))
        .map(str::to_owned)
        .ok_or_else(|| fail(said.why()))?;
    let url = format!(
        "https://{GOOGLE}/v1/projects/{}/location/global/prometheus/api/v1/query_range",
        g.project
    );
    let ask = |q: String| {
        let (url, token, host) = (url.clone(), token.clone(), host.clone());
        tokio::task::spawn_blocking(move || {
            let body = json!({
                "query": q, "start": from.to_string(), "end": to.to_string(),
                "step": format!("{step}s"),
            });
            core_fetch::Fetcher::new("ide")
                .post_json_as(&token, &url, &body, 8 << 20, &|t| t == host)
        })
    };
    let [cpu, memory] = q;
    let (c, m) = tokio::join!(ask(cpu), ask(memory));
    let read = |r: Result<Result<Value, core_fetch::FetchError>, tokio::task::JoinError>| {
        r.map_err(|e| fail(e.to_string()))?.map_err(|e| match e {
            core_fetch::FetchError::Http { status: 403, .. } => fail(
                "this account may not read the measurements of the project (role Monitoring Viewer)",
            ),
            e => fail(e.to_string()),
        })
    };
    Ok((read(c)?, read(m)?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn amounts_are_read_as_kubernetes_writes_them() {
        assert_eq!(
            ["250m", "1", "0.5", "x"].map(cores),
            [Some(250), Some(1000), Some(500), None]
        );
        assert_eq!(
            ["512Mi", "1G", "1.5Gi", "42", "1Zi"].map(bytes),
            [
                Some(536_870_912),
                Some(1_000_000_000),
                Some(1_610_612_736),
                Some(42),
                None
            ]
        );
        let r = rows(
            "shop api-1 app 5m 20Mi\nshop api-1 proxy 7m 1Mi\nbad\n",
            true,
        );
        assert_eq!(by_pod(&r)["shop/api-1"], json!([12, 21 << 20]));
    }

    #[test]
    fn a_cluster_of_google_says_so() {
        let g = |p: &str, c: &str| {
            Some(Google {
                project: p.into(),
                cluster: c.into(),
            })
        };
        assert_eq!(
            google("gke_p-1_europe-west1_shop_a", "", ""),
            g("p-1", "shop_a")
        );
        let c = "gcloud container clusters get-credentials shop --region r --project p-2";
        assert_eq!(google("own", "", c), g("p-2", "shop"));
        let s =
            "https://connectgateway.googleapis.com/v1/projects/12/locations/global/memberships/a";
        assert_eq!(google("own", s, ""), g("12", ""));
        assert_eq!(google("own", "https://a.example.com", "aws eks x"), None);
        assert_eq!(of_machine("gce://p-3/zone/vm"), g("p-3", ""));
        assert_eq!(of_machine("aws:///zone/i-1"), None);
    }

    #[test]
    fn the_prometheus_of_a_cluster_is_found() {
        let all = "a shop 80,\nmon prometheus-alertmanager 9093,\nmon prometheus-operated 9090,\n\
                   mon prometheus-server 80,\nmon prometheus-node-exporter 9100,\n";
        assert_eq!(prometheus_of(all).unwrap(), "mon/prometheus-operated:9090");
        assert_eq!(prometheus_of("a shop 80,\n"), None);
        assert!(place("mon/prom:9090").is_some());
        for bad in ["mon/prom", "mon/../x:1", "mon/p:1/proxy", "m n/p:1"] {
            assert!(place(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_spike_stays_in_the_few_points() {
        let mut line: Vec<(i64, u64)> = (0..180).map(|i| (i * 10, 100)).collect();
        line[91].1 = 900;
        let v = told(&line, 0, 1800);
        assert_eq!(v["peak"], 900);
        assert_eq!(v["peak_at"], "1970-01-01T00:15:10Z");
        let points = v["points"].as_array().unwrap();
        assert!(points.len() <= 16 && points.iter().any(|p| p[1] == 900));
        assert_eq!(told(&[], 0, 1), Value::Null);
    }

    #[test]
    fn answers_of_both_are_read() {
        let v = json!({"data": {"result": [{"metric":
            {"namespace_name": "shop", "pod_name": "api-1", "container_name": "app"},
            "values": [[10, "0.25"], [20.5, "NaN"]]}]}});
        let b = joined(&v, &json!({}), false);
        let whose = (String::new(), "api-1".to_owned(), "app".to_owned());
        assert_eq!(b.0[&whose].0, [(10, 250)]);
        let g = Google {
            project: "p".into(),
            cluster: "c".into(),
        };
        let [cpu, memory] = queries("shop", "api", 30, Some(&g));
        assert!(
            cpu.contains("kubernetes_io:container_cpu_core_usage_time{namespace_name=\"shop\"")
        );
        assert!(memory.contains("cluster_name=\"c\",memory_type=\"non-evictable\"}[180s]"));
        assert!(!queries("*", "", 30, None)[0].contains("namespace=\""));
        assert_eq!(escaped("a{b=\"c\"}"), "a%7Bb%3D%22c%22%7D");
    }

    #[test]
    fn what_was_measured_here_is_kept_by_place() {
        let u = Usage::default();
        u.note("a\nshop", &rows("api-1 app 5m 20Mi", false));
        assert_eq!(u.own("a\nshop", "api", now() - 60).0.len(), 1);
        assert!(u.own("a\nshop", "mail", now() - 60).0.is_empty());
        u.end(|k| k.starts_with("a\n"));
        assert!(u.own("a\nshop", "api", 0).0.is_empty());
    }
}
