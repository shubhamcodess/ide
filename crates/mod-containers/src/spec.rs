//! A container as the IDE runs it: what a saved profile, a compose service
//! or a one-off start describes, checked, and turned into the Docker Engine
//! API's create body. Ports bind to loopback, memory and CPU are capped.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Label prefix on everything this module creates.
pub const LABEL: &str = "dev.core.containers";

/// A published port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    /// The port inside the container.
    pub container: u16,
    /// The port on this machine; a free one is picked when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<u16>,
    /// `tcp` (default) or `udp`.
    #[serde(default = "tcp")]
    pub protocol: String,
}

fn tcp() -> String {
    "tcp".to_owned()
}

/// A bind mount (absolute `source`) or a named volume (plain name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    /// An absolute host path, a volume name, or nothing for an anonymous
    /// volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Where it appears in the container.
    pub target: String,
    #[serde(default)]
    pub read_only: bool,
}

/// The engine's own health check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    /// `["CMD", ...]` or `["CMD-SHELL", "..."]`.
    pub test: Vec<String>,
    #[serde(default = "five_s")]
    pub interval_ms: u64,
    #[serde(default = "five_s")]
    pub timeout_ms: u64,
    #[serde(default = "three")]
    pub retries: u32,
    #[serde(default)]
    pub start_period_ms: u64,
}

fn five_s() -> u64 {
    5_000
}
fn three() -> u32 {
    3
}

/// When a started container counts as ready.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// A container port whose published host port accepts connections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// A line in the container's output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// A container to run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub name: String,
    pub image: String,
    /// The engine's name for it; `<ws>-<name>` (or `name`) when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoint: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Variables read from the keychain at start: name → key under
    /// `containers/`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secret_env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<Port>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<Volume>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// A run group it starts with (beside JVM services of the same group).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Profiles started (and ready) before this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Health>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// A network shared with others (a compose project's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    /// Names others on the network reach it by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// The compose project it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

/// Defaults applied when a spec leaves something out.
#[derive(Debug, Clone)]
pub struct Defaults {
    pub memory_mb: u64,
    pub cpus: f64,
    pub bind_address: String,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            memory_mb: 512,
            cpus: 1.0,
            bind_address: "127.0.0.1".to_owned(),
        }
    }
}

fn valid_name(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_ascii_alphanumeric())
        && s.len() <= 63
        && s.chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
}

/// Lower-cased, with anything not allowed in an engine name replaced.
#[must_use]
pub fn sanitize(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_.-".contains(c) {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while out.starts_with(['-', '_', '.']) {
        out.remove(0);
    }
    out.truncate(63);
    out
}

impl Spec {
    /// Checks what can be checked without an engine.
    ///
    /// # Errors
    /// The first problem, in words.
    pub fn validate(&self) -> Result<(), String> {
        if !valid_name(&self.name) {
            return Err(format!(
                "`{}` is not a valid name (letters, digits, `_`, `.`, `-`; up to 63)",
                self.name
            ));
        }
        if let Some(c) = &self.container_name
            && !valid_name(c)
        {
            return Err(format!("`{c}` is not a valid container name"));
        }
        if self.image.trim().is_empty() || self.image.chars().any(char::is_whitespace) {
            return Err(format!("`{}` needs an image", self.name));
        }
        for p in &self.ports {
            if p.container == 0 || p.host == Some(0) {
                return Err(format!("`{}`: ports run from 1 to 65535", self.name));
            }
            if p.protocol != "tcp" && p.protocol != "udp" {
                return Err(format!(
                    "`{}`: port protocol is tcp or udp, not {}",
                    self.name, p.protocol
                ));
            }
        }
        for v in &self.volumes {
            if !v.target.starts_with('/') {
                return Err(format!(
                    "`{}`: a volume's target must be an absolute path in the container",
                    self.name
                ));
            }
            if let Some(s) = &v.source
                && s.contains(['/', '\\'])
                && !std::path::Path::new(s).is_absolute()
            {
                return Err(format!(
                    "`{}`: a bind mount's source must be an absolute path ({s})",
                    self.name
                ));
            }
        }
        if self.memory_mb.is_some_and(|m| m != 0 && m < 6) {
            return Err(format!("`{}`: memory below 6 MB cannot start", self.name));
        }
        if self.cpus.is_some_and(|c| !(0.0..=256.0).contains(&c)) {
            return Err(format!("`{}`: cpus must be between 0 and 256", self.name));
        }
        for (k, v) in &self.secret_env {
            if k.is_empty() || v.is_empty() {
                return Err(format!("`{}`: secret_env needs names and keys", self.name));
            }
        }
        if let Some(h) = &self.health
            && !matches!(
                h.test.first().map(String::as_str),
                Some("CMD" | "CMD-SHELL")
            )
        {
            return Err(format!(
                "`{}`: a health test starts with CMD or CMD-SHELL",
                self.name
            ));
        }
        Ok(())
    }

    /// The engine's name for it.
    #[must_use]
    pub fn engine_name(&self, ws: &str) -> String {
        if let Some(c) = &self.container_name {
            return c.clone();
        }
        if ws.is_empty() {
            self.name.clone()
        } else {
            sanitize(&format!("{ws}-{}", self.name))
        }
    }

    /// The Docker Engine API create body. `env` carries resolved secrets on
    /// top of the spec's own variables; `host_ports` maps container ports
    /// to the host ports picked for them.
    #[must_use]
    pub fn create_body(
        &self,
        ws: &str,
        d: &Defaults,
        secrets: &BTreeMap<String, String>,
        host_ports: &BTreeMap<String, u16>,
    ) -> Value {
        let mut env: Vec<String> = self.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        env.extend(secrets.iter().map(|(k, v)| format!("{k}={v}")));
        let mut exposed = serde_json::Map::new();
        let mut bindings = serde_json::Map::new();
        for p in &self.ports {
            let key = format!("{}/{}", p.container, p.protocol);
            exposed.insert(key.clone(), json!({}));
            let host = host_ports
                .get(&key)
                .copied()
                .or(p.host)
                .map_or_else(String::new, |h| h.to_string());
            bindings.insert(key, json!([{"HostIp": d.bind_address, "HostPort": host}]));
        }
        let binds: Vec<String> = self
            .volumes
            .iter()
            .filter_map(|v| {
                v.source
                    .as_ref()
                    .map(|s| format!("{s}:{}{}", v.target, if v.read_only { ":ro" } else { "" }))
            })
            .collect();
        let anonymous: serde_json::Map<String, Value> = self
            .volumes
            .iter()
            .filter(|v| v.source.is_none())
            .map(|v| (v.target.clone(), json!({})))
            .collect();
        let mem = self.memory_mb.unwrap_or(d.memory_mb);
        let cpus = self.cpus.unwrap_or(d.cpus);
        let mut host = json!({
            "PortBindings": bindings,
            "Binds": binds,
            "Init": true,
        });
        if mem > 0 {
            let bytes = i64::try_from(mem.saturating_mul(1024 * 1024)).unwrap_or(i64::MAX);
            host["Memory"] = json!(bytes);
            // No swap beyond the cap.
            host["MemorySwap"] = json!(bytes);
        }
        if cpus > 0.0 {
            #[allow(clippy::cast_possible_truncation)]
            let nano = (cpus * 1e9).round() as i64;
            host["NanoCpus"] = json!(nano);
        }
        if let Some(n) = &self.network {
            host["NetworkMode"] = json!(n);
        }
        let mut labels: serde_json::Map<String, Value> = self
            .labels
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect();
        labels.insert(format!("{LABEL}.managed"), json!("true"));
        labels.insert(format!("{LABEL}.name"), json!(self.name));
        labels.insert(format!("{LABEL}.ws"), json!(ws));
        if let Some(g) = &self.group {
            labels.insert(format!("{LABEL}.group"), json!(g));
        }
        if let Some(p) = &self.project {
            labels.insert(format!("{LABEL}.project"), json!(p));
        }
        let mut body = json!({
            "Image": self.image,
            "Env": env,
            "Labels": labels,
            "ExposedPorts": exposed,
            "HostConfig": host,
        });
        if !anonymous.is_empty() {
            body["Volumes"] = Value::Object(anonymous);
        }
        if !self.command.is_empty() {
            body["Cmd"] = json!(self.command);
        }
        if let Some(e) = &self.entrypoint {
            body["Entrypoint"] = json!(e);
        }
        if let Some(w) = &self.workdir {
            body["WorkingDir"] = json!(w);
        }
        if let Some(u) = &self.user {
            body["User"] = json!(u);
        }
        if let Some(h) = &self.health {
            let ns = |ms: u64| ms.saturating_mul(1_000_000);
            body["Healthcheck"] = json!({
                "Test": h.test,
                "Interval": ns(h.interval_ms),
                "Timeout": ns(h.timeout_ms),
                "Retries": h.retries,
                "StartPeriod": ns(h.start_period_ms),
            });
        }
        if let Some(n) = &self.network {
            let aliases = if self.aliases.is_empty() {
                vec![self.name.clone()]
            } else {
                self.aliases.clone()
            };
            body["NetworkingConfig"] = json!({"EndpointsConfig": {n: {"Aliases": aliases}}});
        }
        // A fingerprint of everything above, so an unchanged container is
        // reused and a changed one recreated.
        let hash = fnv(&body.to_string());
        body["Labels"][format!("{LABEL}.hash")] = json!(format!("{hash:016x}"));
        body
    }
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Orders specs so each comes after what it depends on.
///
/// # Errors
/// A dependency that is missing or a cycle.
pub fn start_order(specs: &[Spec]) -> Result<Vec<Spec>, String> {
    let mut out: Vec<Spec> = Vec::new();
    let mut visiting: Vec<String> = Vec::new();
    fn visit(
        s: &Spec,
        all: &[Spec],
        out: &mut Vec<Spec>,
        visiting: &mut Vec<String>,
    ) -> Result<(), String> {
        if out.iter().any(|o| o.name == s.name) {
            return Ok(());
        }
        if visiting.contains(&s.name) {
            return Err(format!(
                "`{}` depends on itself through {}",
                s.name,
                visiting.join(" → ")
            ));
        }
        visiting.push(s.name.clone());
        for d in &s.depends_on {
            let dep = all
                .iter()
                .find(|x| &x.name == d)
                .ok_or_else(|| format!("`{}` depends on `{d}`, which is not defined", s.name))?;
            visit(dep, all, out, visiting)?;
        }
        visiting.pop();
        out.push(s.clone());
        Ok(())
    }
    for s in specs {
        visit(s, specs, &mut out, &mut visiting)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn pg() -> Spec {
        serde_json::from_value(json!({
            "name": "pg", "image": "postgres:16-alpine",
            "env": {"POSTGRES_DB": "orders"},
            "secret_env": {"POSTGRES_PASSWORD": "containers/pg/password"},
            "ports": [{"container": 5432}],
            "volumes": [{"source": "pgdata", "target": "/var/lib/postgresql/data"}],
            "health": {"test": ["CMD-SHELL", "pg_isready -U postgres"], "interval_ms": 1000},
        }))
        .unwrap()
    }

    #[test]
    fn create_body_caps_and_loopback() {
        let s = pg();
        s.validate().unwrap();
        let secrets = BTreeMap::from([("POSTGRES_PASSWORD".to_owned(), "pw".to_owned())]);
        let ports = BTreeMap::from([("5432/tcp".to_owned(), 15432)]);
        let b = s.create_body("payments", &Defaults::default(), &secrets, &ports);
        assert_eq!(b["Image"], "postgres:16-alpine");
        assert_eq!(b["HostConfig"]["Memory"], 512 * 1024 * 1024);
        assert_eq!(b["HostConfig"]["MemorySwap"], 512 * 1024 * 1024);
        assert_eq!(b["HostConfig"]["NanoCpus"], 1_000_000_000_i64);
        assert_eq!(
            b["HostConfig"]["PortBindings"]["5432/tcp"],
            json!([{"HostIp": "127.0.0.1", "HostPort": "15432"}])
        );
        assert_eq!(
            b["HostConfig"]["Binds"],
            json!(["pgdata:/var/lib/postgresql/data"])
        );
        assert!(
            b["Env"]
                .as_array()
                .unwrap()
                .contains(&json!("POSTGRES_PASSWORD=pw"))
        );
        assert_eq!(b["Labels"]["dev.core.containers.ws"], "payments");
        assert_eq!(b["Healthcheck"]["Interval"], 1_000_000_000_u64);
        let model: bollard::models::ContainerCreateBody =
            serde_json::from_value(b.clone()).unwrap();
        assert_eq!(model.exposed_ports, Some(vec!["5432/tcp".to_owned()]));
        assert_eq!(s.engine_name("payments"), "payments-pg");
        // Same spec, same fingerprint; a change gives a new one.
        let again = s.create_body("payments", &Defaults::default(), &secrets, &ports);
        assert_eq!(
            b["Labels"]["dev.core.containers.hash"],
            again["Labels"]["dev.core.containers.hash"]
        );
        let mut s2 = s.clone();
        s2.memory_mb = Some(256);
        let changed = s2.create_body("payments", &Defaults::default(), &secrets, &ports);
        assert_ne!(
            b["Labels"]["dev.core.containers.hash"],
            changed["Labels"]["dev.core.containers.hash"]
        );
    }

    #[test]
    fn validation() {
        let mut s = pg();
        s.name = "bad name".to_owned();
        assert!(s.validate().unwrap_err().contains("not a valid name"));
        let mut s = pg();
        s.volumes[0].source = Some("./data".to_owned());
        assert!(s.validate().unwrap_err().contains("absolute"));
        let mut s = pg();
        s.memory_mb = Some(2);
        assert!(s.validate().is_err());
        let mut s = pg();
        s.health.as_mut().unwrap().test = vec!["pg_isready".to_owned()];
        assert!(s.validate().is_err());
        assert_eq!(sanitize("My WS/Orders"), "my-ws-orders");
    }

    #[test]
    fn order() {
        let mk = |n: &str, d: &[&str]| Spec {
            name: n.to_owned(),
            image: "x".to_owned(),
            depends_on: d.iter().map(|s| (*s).to_owned()).collect(),
            ..Spec::default()
        };
        let o = start_order(&[
            mk("app", &["db", "cache"]),
            mk("db", &[]),
            mk("cache", &["db"]),
        ])
        .unwrap();
        let names: Vec<_> = o.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["db", "cache", "app"]);
        assert!(
            start_order(&[mk("a", &["b"]), mk("b", &["a"])])
                .unwrap_err()
                .contains("itself")
        );
        assert!(
            start_order(&[mk("a", &["zz"])])
                .unwrap_err()
                .contains("not defined")
        );
    }
}
