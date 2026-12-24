//! The part of the Compose file format teams use for local dependencies:
//! services from images, their environment, ports, volumes, health checks,
//! limits and start order. Services that `build` an image are refused with
//! a clear message (the IDE runs services from source itself).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};
use yaml_rust2::{Yaml, YamlLoader};

use crate::spec::{Health, Port, Ready, Spec, Volume, sanitize};

/// A parsed compose project.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub name: String,
    /// The network every service joins, reachable by service name.
    pub network: String,
    pub services: Vec<Spec>,
    /// Named volumes to create (engine names).
    pub volumes: Vec<String>,
    /// Things left out, in words.
    pub ignored: Vec<String>,
    /// Services that only say how their image is built: not run here.
    pub builds: Vec<String>,
}

fn to_json(y: &Yaml) -> Value {
    match y {
        Yaml::Real(s) => s
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map_or_else(|| json!(s), Value::Number),
        Yaml::Integer(i) => json!(i),
        Yaml::String(s) => json!(s),
        Yaml::Boolean(b) => json!(b),
        Yaml::Array(a) => Value::Array(a.iter().map(to_json).collect()),
        Yaml::Hash(h) => {
            let mut m = Map::new();
            // `<<` merges come first so the mapping's own keys win.
            for (k, v) in h {
                if k.as_str() == Some("<<") {
                    let merged: Vec<&Yaml> = match v {
                        Yaml::Array(a) => a.iter().collect(),
                        other => vec![other],
                    };
                    for one in merged {
                        if let Value::Object(o) = to_json(one) {
                            m.extend(o);
                        }
                    }
                }
            }
            for (k, v) in h {
                let key = match k {
                    Yaml::String(s) => s.clone(),
                    Yaml::Integer(i) => i.to_string(),
                    Yaml::Real(r) => r.clone(),
                    Yaml::Boolean(b) => b.to_string(),
                    _ => continue,
                };
                if key == "<<" {
                    continue;
                }
                m.insert(key, to_json(v));
            }
            Value::Object(m)
        }
        Yaml::Alias(_) | Yaml::Null | Yaml::BadValue => Value::Null,
    }
}

/// Reads `KEY=value` lines (a `.env` file).
#[must_use]
pub fn parse_env_file(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .or_else(|| v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
                .unwrap_or(v);
            out.insert(k.trim().to_owned(), v.to_owned());
        }
    }
    out
}

/// `${VAR}`, `${VAR:-default}`, `${VAR-default}`, `${VAR:?msg}`, `$VAR`
/// and `$$`.
///
/// # Errors
/// A `${VAR:?msg}` whose variable is unset, or an unclosed `${`.
pub fn interpolate(s: &str, vars: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match it.peek().map(|(_, n)| *n) {
            Some('$') => {
                it.next();
                out.push('$');
            }
            Some('{') => {
                let rest = &s[i + 2..];
                let end = rest
                    .find('}')
                    .ok_or_else(|| format!("unclosed ${{ in `{s}`"))?;
                let inner = &rest[..end];
                // `{`, the name and its operator, `}`.
                for _ in 0..inner.chars().count() + 2 {
                    it.next();
                }
                let (name, op, arg) = if let Some(p) = inner.find([':', '-', '?']) {
                    let (n, tail) = inner.split_at(p);
                    if let Some(a) = tail.strip_prefix(":-") {
                        (n, ":-", a)
                    } else if let Some(a) = tail.strip_prefix(":?") {
                        (n, ":?", a)
                    } else if let Some(a) = tail.strip_prefix('-') {
                        (n, "-", a)
                    } else if let Some(a) = tail.strip_prefix('?') {
                        (n, "?", a)
                    } else {
                        (inner, "", "")
                    }
                } else {
                    (inner, "", "")
                };
                let v = vars(name);
                let val = match op {
                    ":-" => v
                        .filter(|x| !x.is_empty())
                        .unwrap_or_else(|| arg.to_owned()),
                    "-" => v.unwrap_or_else(|| arg.to_owned()),
                    ":?" | "?" => match v {
                        Some(x) if op == "?" || !x.is_empty() => x,
                        _ => {
                            return Err(format!(
                                "{name}: {}",
                                if arg.is_empty() { "is required" } else { arg }
                            ));
                        }
                    },
                    _ => v.unwrap_or_default(),
                };
                out.push_str(&val);
            }
            Some(n) if n.is_ascii_alphabetic() || n == '_' => {
                let mut name = String::new();
                while let Some((_, n)) = it.peek() {
                    if n.is_ascii_alphanumeric() || *n == '_' {
                        name.push(*n);
                        it.next();
                    } else {
                        break;
                    }
                }
                out.push_str(&vars(&name).unwrap_or_default());
            }
            _ => out.push('$'),
        }
    }
    Ok(out)
}

fn interpolate_all(v: &mut Value, vars: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    match v {
        Value::String(s) => *s = interpolate(s, vars)?,
        Value::Array(a) => {
            for x in a {
                interpolate_all(x, vars)?;
            }
        }
        Value::Object(o) => {
            for x in o.values_mut() {
                interpolate_all(x, vars)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn strings(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(scalar).collect(),
        Value::String(s) => shell_words(s),
        _ => Vec::new(),
    }
}

/// Splits a command string the way Compose does (quotes, no expansion).
fn shell_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                any = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() || any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if !cur.is_empty() || any {
        out.push(cur);
    }
    out
}

/// `"1g"`, `"512m"`, `"256M"`, `"1.5gb"`, `1073741824` → megabytes.
fn memory_mb(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_u64() {
        return Some(n / (1024 * 1024));
    }
    let s = v.as_str()?.trim().to_ascii_lowercase();
    let s = s.strip_suffix('b').unwrap_or(&s);
    let (num, mul) = match s.chars().last()? {
        'k' => (&s[..s.len() - 1], 1.0 / 1024.0),
        'm' => (&s[..s.len() - 1], 1.0),
        'g' => (&s[..s.len() - 1], 1024.0),
        _ => (s, 1.0 / (1024.0 * 1024.0)),
    };
    let n: f64 = num.trim().parse().ok()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((n * mul).ceil() as u64)
}

/// `"30s"`, `"1m30s"`, `"500ms"` → milliseconds.
fn duration_ms(v: &Value) -> Option<u64> {
    let s = v.as_str()?;
    let mut total = 0f64;
    let mut num = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        let n: f64 = num.parse().ok()?;
        num.clear();
        let unit = match c {
            'h' => 3_600_000.0,
            'm' if chars.peek() == Some(&'s') => {
                chars.next();
                1.0
            }
            'm' => 60_000.0,
            's' => 1000.0,
            'u' | 'µ' => {
                chars.next();
                0.001
            }
            'n' => {
                chars.next();
                0.000_001
            }
            _ => return None,
        };
        total += n * unit;
    }
    if !num.is_empty() {
        total += num.parse::<f64>().ok()? * 1000.0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(total.round() as u64)
}

fn parse_port(v: &Value, svc: &str) -> Result<Vec<Port>, String> {
    if let Some(o) = v.as_object() {
        let target = o
            .get("target")
            .and_then(|t| scalar(t)?.parse::<u16>().ok())
            .ok_or_else(|| format!("{svc}: a long-form port needs a target"))?;
        let published = o
            .get("published")
            .and_then(|p| scalar(p)?.parse::<u16>().ok());
        return Ok(vec![Port {
            container: target,
            host: published,
            protocol: o
                .get("protocol")
                .and_then(Value::as_str)
                .unwrap_or("tcp")
                .to_owned(),
        }]);
    }
    let s = scalar(v).ok_or_else(|| format!("{svc}: a port must be a string or mapping"))?;
    let (s, proto) = s
        .split_once('/')
        .map_or((s.as_str(), "tcp"), |(a, b)| (a, b));
    // [ip:]host:container, ranges allowed on both sides.
    let parts: Vec<&str> = if s.starts_with('[') {
        // [::1]:8080:80
        let close = s.find(']').unwrap_or(0);
        let rest: Vec<&str> = s[close + 1..].trim_start_matches(':').split(':').collect();
        rest
    } else {
        let p: Vec<&str> = s.split(':').collect();
        if p.len() == 3 { p[1..].to_vec() } else { p }
    };
    let range = |r: &str| -> Result<Vec<u16>, String> {
        let bad = || format!("{svc}: `{v}` is not a port");
        match r.split_once('-') {
            Some((a, b)) => {
                let (a, b): (u16, u16) =
                    (a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?);
                if b < a || b - a > 1000 {
                    return Err(bad());
                }
                Ok((a..=b).collect())
            }
            None => Ok(vec![r.parse().map_err(|_| bad())?]),
        }
    };
    let (host, cont) = match parts.as_slice() {
        [c] => (None, range(c)?),
        ["", c] => (None, range(c)?),
        [h, c] => (Some(range(h)?), range(c)?),
        _ => return Err(format!("{svc}: `{s}` is not a port mapping")),
    };
    if let Some(h) = &host
        && h.len() != cont.len()
    {
        return Err(format!("{svc}: port ranges `{s}` differ in length"));
    }
    Ok(cont
        .iter()
        .enumerate()
        .map(|(i, c)| Port {
            container: *c,
            host: host.as_ref().and_then(|h| h.get(i).copied()),
            protocol: proto.to_owned(),
        })
        .collect())
}

fn parse_volume(
    v: &Value,
    svc: &str,
    project: &str,
    dir: &Path,
    named: &mut Vec<String>,
) -> Result<Volume, String> {
    let (source, target, read_only) = if let Some(o) = v.as_object() {
        (
            o.get("source").and_then(Value::as_str).map(str::to_owned),
            o.get("target")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{svc}: a long-form volume needs a target"))?
                .to_owned(),
            o.get("read_only").and_then(Value::as_bool).unwrap_or(false),
        )
    } else {
        let s = scalar(v).ok_or_else(|| format!("{svc}: a volume must be a string or mapping"))?;
        // Windows drive letters (C:\x:/y) keep their colon.
        let parts: Vec<&str> = {
            let mut p: Vec<&str> = Vec::new();
            let mut start = 0;
            let b = s.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b':' && !(i == start + 1 && b[start].is_ascii_alphabetic()) {
                    p.push(&s[start..i]);
                    start = i + 1;
                }
                i += 1;
            }
            p.push(&s[start..]);
            p
        };
        match parts.as_slice() {
            [t] => (None, (*t).to_owned(), false),
            [src, t] => (Some((*src).to_owned()), (*t).to_owned(), false),
            [src, t, mode] => (
                Some((*src).to_owned()),
                (*t).to_owned(),
                mode.split(',').any(|m| m == "ro"),
            ),
            _ => return Err(format!("{svc}: `{s}` is not a volume")),
        }
    };
    let source = source.map(|s| {
        let is_path = s.starts_with(['.', '/', '~']) || s.contains(['/', '\\']);
        if !is_path {
            let n = format!("{project}_{s}");
            if !named.contains(&n) {
                named.push(n.clone());
            }
            n
        } else if let Some(rest) = s.strip_prefix("~/") {
            std::env::var_os("HOME").map_or_else(
                || s.clone(),
                |h| Path::new(&h).join(rest).display().to_string(),
            )
        } else if Path::new(&s).is_absolute() {
            s
        } else {
            let p = dir.join(&s);
            // Lexically tidy `./data` → `<dir>/data`.
            let mut clean = std::path::PathBuf::new();
            for c in p.components() {
                match c {
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir => {
                        clean.pop();
                    }
                    other => clean.push(other),
                }
            }
            clean.display().to_string()
        }
    });
    Ok(Volume {
        source,
        target,
        read_only,
    })
}

fn kv(v: &Value) -> BTreeMap<String, String> {
    match v {
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| (k.clone(), scalar(v).unwrap_or_default()))
            .collect(),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|s| {
                s.split_once('=')
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .or_else(|| std::env::var(s).ok().map(|v| (s.to_owned(), v)))
            })
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// Parses a compose file. `dir` resolves relative paths and `.env`;
/// `env` overrides the process environment for interpolation.
///
/// # Errors
/// YAML errors, services that build images, malformed entries.
pub fn parse(
    text: &str,
    dir: &Path,
    project: Option<&str>,
    env: &BTreeMap<String, String>,
) -> Result<Project, String> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| format!("compose file: {e}"))?;
    let doc = docs.first().ok_or("compose file is empty")?;
    let mut root = to_json(doc);
    let dotenv = std::fs::read_to_string(dir.join(".env"))
        .map(|t| parse_env_file(&t))
        .unwrap_or_default();
    let vars = |k: &str| {
        env.get(k)
            .cloned()
            .or_else(|| std::env::var(k).ok())
            .or_else(|| dotenv.get(k).cloned())
    };
    interpolate_all(&mut root, &vars)?;
    let name = project
        .map(str::to_owned)
        .or_else(|| root.get("name").and_then(Value::as_str).map(str::to_owned))
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "compose".to_owned());
    let name = sanitize(&name);
    if name.is_empty() {
        return Err("the compose project needs a name".to_owned());
    }
    let network = format!("{name}_default");
    let services = root
        .get("services")
        .and_then(Value::as_object)
        .ok_or("compose file has no services")?;
    let mut out = Vec::new();
    let mut named = Vec::new();
    let mut ignored = Vec::new();
    let mut builds = Vec::new();
    for (svc, def) in services {
        let o = def
            .as_object()
            .ok_or_else(|| format!("{svc}: a service must be a mapping"))?;
        if o.contains_key("build") && !o.contains_key("image") {
            builds.push(sanitize(svc));
            continue;
        }
        if o.contains_key("build") {
            ignored.push(format!("{svc}: build (the image is used)"));
        }
        let image = o
            .get("image")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{svc}: needs an image"))?
            .to_owned();
        let mut env_map = BTreeMap::new();
        if let Some(files) = o.get("env_file") {
            let list: Vec<String> = match files {
                Value::String(s) => vec![s.clone()],
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| {
                        x.as_str()
                            .map(str::to_owned)
                            .or_else(|| x.get("path").and_then(Value::as_str).map(str::to_owned))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            for f in list {
                let p = dir.join(&f);
                let t = std::fs::read_to_string(&p)
                    .map_err(|e| format!("{svc}: env_file {}: {e}", p.display()))?;
                env_map.extend(parse_env_file(&t));
            }
        }
        if let Some(e) = o.get("environment") {
            env_map.extend(kv(e));
        }
        let mut ports = Vec::new();
        for p in o
            .get("ports")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            ports.extend(parse_port(p, svc)?);
        }
        let mut volumes = Vec::new();
        for v in o
            .get("volumes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            volumes.push(parse_volume(v, svc, &name, dir, &mut named)?);
        }
        let depends_on: Vec<String> = match o.get("depends_on") {
            Some(Value::Array(a)) => a.iter().filter_map(scalar).collect(),
            Some(Value::Object(m)) => m.keys().cloned().collect(),
            _ => Vec::new(),
        };
        let health = match o.get("healthcheck") {
            Some(h) if h.get("disable").and_then(Value::as_bool) == Some(true) => None,
            Some(h) => h.get("test").map(|t| {
                let test = match t {
                    Value::String(s) => vec!["CMD-SHELL".to_owned(), s.clone()],
                    other => strings(other),
                };
                Health {
                    test,
                    interval_ms: h.get("interval").and_then(duration_ms).unwrap_or(5_000),
                    timeout_ms: h.get("timeout").and_then(duration_ms).unwrap_or(5_000),
                    retries: h
                        .get("retries")
                        .and_then(Value::as_u64)
                        .and_then(|r| u32::try_from(r).ok())
                        .unwrap_or(3),
                    start_period_ms: h.get("start_period").and_then(duration_ms).unwrap_or(0),
                }
            }),
            None => None,
        };
        let limits = o
            .get("deploy")
            .and_then(|d| d.get("resources"))
            .and_then(|r| r.get("limits"));
        let memory = o
            .get("mem_limit")
            .and_then(memory_mb)
            .or_else(|| limits.and_then(|l| l.get("memory")).and_then(memory_mb));
        let cpus = o
            .get("cpus")
            .or_else(|| limits.and_then(|l| l.get("cpus")))
            .and_then(|c| scalar(c)?.parse::<f64>().ok());
        for k in o.keys() {
            if !matches!(
                k.as_str(),
                "image"
                    | "build"
                    | "container_name"
                    | "command"
                    | "entrypoint"
                    | "environment"
                    | "env_file"
                    | "ports"
                    | "volumes"
                    | "depends_on"
                    | "healthcheck"
                    | "mem_limit"
                    | "cpus"
                    | "deploy"
                    | "labels"
                    | "working_dir"
                    | "user"
                    | "restart"
                    | "expose"
                    | "networks"
                    | "hostname"
            ) && !k.starts_with("x-")
            {
                ignored.push(format!("{svc}: {k}"));
            }
        }
        let spec = Spec {
            name: sanitize(svc),
            image,
            container_name: Some(
                o.get("container_name")
                    .and_then(Value::as_str)
                    .map_or_else(|| sanitize(&format!("{name}-{svc}")), str::to_owned),
            ),
            command: o.get("command").map(strings).unwrap_or_default(),
            entrypoint: o.get("entrypoint").map(strings),
            env: env_map,
            ports,
            volumes,
            memory_mb: memory,
            cpus,
            labels: o.get("labels").map(kv).unwrap_or_default(),
            depends_on: depends_on.iter().map(|d| sanitize(d)).collect(),
            ready: health.as_ref().map(|_| Ready::default()),
            health,
            workdir: o
                .get("working_dir")
                .and_then(Value::as_str)
                .map(str::to_owned),
            user: o.get("user").and_then(scalar),
            network: Some(network.clone()),
            aliases: vec![svc.clone()],
            project: Some(name.clone()),
            ..Spec::default()
        };
        spec.validate().map_err(|e| format!("{svc}: {e}"))?;
        out.push(spec);
    }
    // One that is built here may be needed by others: who starts them says so.
    let known: Vec<Spec> = out
        .iter()
        .cloned()
        .map(|mut s| {
            s.depends_on.retain(|d| !builds.contains(d));
            s
        })
        .collect();
    crate::spec::start_order(&known)?;
    Ok(Project {
        name,
        network,
        services: out,
        volumes: named,
        ignored,
        builds,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const FILE: &str = r#"
name: Orders Stack
x-common: &common
  restart: unless-stopped
  labels:
    team: payments
services:
  db:
    <<: *common
    image: postgres:${PG_VERSION:-16}-alpine
    environment:
      POSTGRES_DB: orders
      POSTGRES_PASSWORD: ${PG_PASSWORD:?set PG_PASSWORD}
    ports:
      - "5432"
      - "127.0.0.1:15433:5433/tcp"
    volumes:
      - pgdata:/var/lib/postgresql/data
      - ./init:/docker-entrypoint-initdb.d:ro
    healthcheck:
      test: pg_isready -U postgres
      interval: 2s
      timeout: 1500ms
      retries: 10
      start_period: 1m30s
    mem_limit: 1g
  cache:
    image: redis:7-alpine
    command: redis-server --save "" --appendonly no
    ports:
      - target: 6379
        published: 16379
    deploy:
      resources:
        limits: { cpus: "0.5", memory: 256M }
    depends_on:
      db:
        condition: service_healthy
  app:
    image: ghcr.io/acme/orders:1.2
    build: .
    environment: ["SPRING_PROFILES_ACTIVE=local", "COST=$$5"]
    depends_on: [db, cache]
    ports: ["8080-8081:8080-8081"]
    secrets: [x]
volumes:
  pgdata: {}
"#;

    #[test]
    fn parses_the_common_subset() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".env"), "PG_VERSION=15\n").unwrap();
        let env = BTreeMap::from([("PG_PASSWORD".to_owned(), "pw".to_owned())]);
        let p = parse(FILE, dir.path(), None, &env).unwrap();
        assert_eq!(p.name, "orders-stack");
        assert_eq!(p.network, "orders-stack_default");
        assert_eq!(p.volumes, ["orders-stack_pgdata"]);
        let db = p.services.iter().find(|s| s.name == "db").unwrap();
        assert_eq!(db.image, "postgres:15-alpine", ".env fills the default");
        assert_eq!(db.env["POSTGRES_PASSWORD"], "pw");
        assert_eq!(db.labels["team"], "payments", "<< merges anchors");
        assert_eq!(
            db.ports[0],
            Port {
                container: 5432,
                host: None,
                protocol: "tcp".into()
            }
        );
        assert_eq!(db.ports[1].host, Some(15433));
        assert_eq!(db.volumes[0].source.as_deref(), Some("orders-stack_pgdata"));
        let init = db.volumes[1].source.as_deref().unwrap();
        assert!(init.starts_with(dir.path().to_str().unwrap()) && init.ends_with("init"));
        assert!(db.volumes[1].read_only);
        let h = db.health.as_ref().unwrap();
        assert_eq!(h.test, ["CMD-SHELL", "pg_isready -U postgres"]);
        assert_eq!(
            (h.interval_ms, h.timeout_ms, h.retries, h.start_period_ms),
            (2000, 1500, 10, 90_000)
        );
        assert_eq!(db.memory_mb, Some(1024));
        assert_eq!(db.container_name.as_deref(), Some("orders-stack-db"));
        let cache = p.services.iter().find(|s| s.name == "cache").unwrap();
        assert_eq!(
            cache.command,
            ["redis-server", "--save", "", "--appendonly", "no"]
        );
        assert_eq!(cache.memory_mb, Some(256));
        assert_eq!(cache.cpus, Some(0.5));
        assert_eq!(cache.ports[0].host, Some(16379));
        assert_eq!(cache.depends_on, ["db"]);
        let app = p.services.iter().find(|s| s.name == "app").unwrap();
        assert_eq!(app.env["COST"], "$5");
        assert_eq!(app.ports.len(), 2);
        assert_eq!(
            app.ports[1],
            Port {
                container: 8081,
                host: Some(8081),
                protocol: "tcp".into()
            }
        );
        assert!(p.ignored.iter().any(|i| i == "app: secrets"));
        assert!(p.ignored.iter().any(|i| i.starts_with("app: build")));
        // Order: db, cache, app.
        let order = crate::spec::start_order(&p.services).unwrap();
        assert_eq!(
            order.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["db", "cache", "app"]
        );
    }

    #[test]
    fn refusals_and_interpolation() {
        let dir = tempfile::tempdir().unwrap();
        let err = parse(FILE, dir.path(), None, &BTreeMap::new()).unwrap_err();
        assert!(err.contains("set PG_PASSWORD"), "{err}");
        let built = parse(
            "services:\n  app:\n    build: .\n",
            dir.path(),
            Some("x"),
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(built.builds, ["app"]);
        assert!(built.services.is_empty());
        let vars = |k: &str| (k == "A").then(|| "1".to_owned());
        assert_eq!(
            interpolate("$A-${B-x}-${A:-y}-$$-${B:-}", &vars).unwrap(),
            "1-x-1-$-"
        );
        assert!(interpolate("${A", &vars).is_err());
        assert_eq!(
            shell_words(r#"a "b c" 'd e' f\ g"#),
            ["a", "b c", "d e", "f g"]
        );
        assert_eq!(memory_mb(&json!("512m")), Some(512));
        assert_eq!(memory_mb(&json!("1.5gb")), Some(1536));
        assert_eq!(duration_ms(&json!("1h")), Some(3_600_000));
    }
}
