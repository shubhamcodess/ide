//! A Schema Registry client (the Confluent REST API, also served by
//! Redpanda, Apicurio's compatibility layer and Karapace).
//!
//! Registry-framed messages start with a zero byte and a 4-byte schema id;
//! the schema is fetched once per id and cached. Avro is decoded and
//! encoded; JSON Schema payloads are plain JSON after the header; Protobuf
//! is shown raw for now (ADR-0029). Corporate CAs come from the profile,
//! proxies from the usual environment variables (never for this machine).

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::avro;

/// The largest schema document read.
const MAX_SCHEMA_BYTES: u64 = 4 * 1024 * 1024;
/// How long "latest version of a subject" is trusted.
const SUBJECT_TTL: Duration = Duration::from_secs(60);

/// The kind of a registered schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Avro,
    Json,
    Protobuf,
}

impl Kind {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Avro => "avro",
            Self::Json => "json-schema",
            Self::Protobuf => "protobuf",
        }
    }
}

/// A schema from the registry.
#[derive(Debug, Clone)]
pub struct Schema {
    pub id: u32,
    pub kind: Kind,
    pub text: String,
    /// Parsed, for Avro.
    pub avro: Option<Arc<avro::Parsed>>,
}

/// Splits a registry-framed payload into its schema id and body.
#[must_use]
pub fn unframe(data: &[u8]) -> Option<(u32, &[u8])> {
    match data {
        [0, a, b, c, d, rest @ ..] => Some((u32::from_be_bytes([*a, *b, *c, *d]), rest)),
        _ => None,
    }
}

/// Frames a body with its schema id.
#[must_use]
pub fn frame(id: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    out.push(0);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// How to sign in.
#[derive(Debug, Clone)]
pub enum Auth {
    None,
    Basic(String, String),
    Bearer(String),
}

/// A client for one registry.
pub struct Client {
    base: String,
    auth: Auth,
    agent: ureq::Agent,
    by_id: Mutex<HashMap<u32, Arc<Schema>>>,
    by_subject: Mutex<HashMap<String, (Instant, Arc<Schema>)>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let hostport = rest.split(['/', '?']).next().unwrap_or("");
    let hostport = hostport.rsplit_once('@').map_or(hostport, |(_, h)| h);
    if let Some(h) = hostport.strip_prefix('[') {
        return h.split(']').next().unwrap_or("");
    }
    hostport.split(':').next().unwrap_or("")
}

/// `host:port` of a registry URL, for the network permission check.
#[must_use]
pub fn target(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let hostport = rest.split(['/', '?']).next().unwrap_or("");
    let hostport = hostport.rsplit_once('@').map_or(hostport, |(_, h)| h);
    if hostport
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
        && !hostport.ends_with(']')
    {
        hostport.to_owned()
    } else {
        let port = if url.starts_with("https://") { 443 } else { 80 };
        format!("{hostport}:{port}")
    }
}

impl Client {
    /// A client for `base`, trusting the CA in `ca_pem` (else the system's).
    ///
    /// # Errors
    /// An unreadable CA file.
    pub fn new(base: &str, auth: Auth, ca_pem: Option<&[u8]>) -> Result<Self, String> {
        let roots = match ca_pem {
            Some(pem) => {
                let certs = pem_certs(pem)?;
                ureq::tls::RootCerts::new_with_certs(&certs)
            }
            None => ureq::tls::RootCerts::PlatformVerifier,
        };
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(roots)
            .build();
        let proxy = if is_local(host_of(base)) {
            None
        } else {
            ureq::Proxy::try_from_env()
        };
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .proxy(proxy)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .new_agent();
        Ok(Self {
            base: base.trim_end_matches('/').to_owned(),
            auth,
            agent,
            by_id: Mutex::new(HashMap::new()),
            by_subject: Mutex::new(HashMap::new()),
        })
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let mut req = self.agent.get(&url).header(
            "Accept",
            "application/vnd.schemaregistry.v1+json, application/json",
        );
        match &self.auth {
            Auth::None => {}
            Auth::Basic(u, p) => {
                let token = crate::base64::encode(format!("{u}:{p}").as_bytes());
                req = req.header("Authorization", &format!("Basic {token}"));
            }
            Auth::Bearer(t) => req = req.header("Authorization", &format!("Bearer {t}")),
        }
        let resp = req
            .call()
            .map_err(|e| format!("cannot reach the schema registry: {e}"))?;
        let status = resp.status().as_u16();
        let mut bytes = Vec::new();
        resp.into_body()
            .into_with_config()
            .limit(u64::MAX)
            .reader()
            .take(MAX_SCHEMA_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("schema registry: {e}"))?;
        if bytes.len() as u64 > MAX_SCHEMA_BYTES {
            return Err("the schema registry sent more than 4 MB".to_owned());
        }
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        match status {
            200 => Ok(v),
            401 | 403 => Err(format!(
                "the schema registry refused the sign-in ({status})"
            )),
            404 => Err(format!(
                "not in the schema registry: {}",
                v.get("message").and_then(Value::as_str).unwrap_or(path)
            )),
            s => Err(format!(
                "the schema registry answered {s}: {}",
                v.get("message").and_then(Value::as_str).unwrap_or("")
            )),
        }
    }

    fn schema_of(id: u32, v: &Value) -> Result<Schema, String> {
        let text = v
            .get("schema")
            .and_then(Value::as_str)
            .ok_or("the registry sent no schema")?
            .to_owned();
        let kind = match v.get("schemaType").and_then(Value::as_str) {
            None | Some("AVRO") => Kind::Avro,
            Some("JSON") => Kind::Json,
            Some("PROTOBUF") => Kind::Protobuf,
            Some(other) => return Err(format!("unknown schema type {other}")),
        };
        let avro = match kind {
            Kind::Avro => Some(Arc::new(
                avro::parse(&text).map_err(|e| format!("schema {id}: {e}"))?,
            )),
            _ => None,
        };
        Ok(Schema {
            id,
            kind,
            text,
            avro,
        })
    }

    /// The schema with this id.
    ///
    /// # Errors
    /// Network, auth or parse failure.
    pub fn by_id(&self, id: u32) -> Result<Arc<Schema>, String> {
        if let Some(s) = self
            .by_id
            .lock()
            .map_err(|_| "registry cache poisoned")?
            .get(&id)
        {
            return Ok(Arc::clone(s));
        }
        let v = self.get(&format!("/schemas/ids/{id}"))?;
        let s = Arc::new(Self::schema_of(id, &v)?);
        self.by_id
            .lock()
            .map_err(|_| "registry cache poisoned")?
            .insert(id, Arc::clone(&s));
        Ok(s)
    }

    /// The registry's subjects (a reachability and sign-in check too).
    ///
    /// # Errors
    /// Network or auth failure.
    pub fn subjects(&self) -> Result<Vec<String>, String> {
        let v = self.get("/subjects")?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The latest schema of a subject (`<topic>-value`, `<topic>-key`).
    ///
    /// # Errors
    /// Network, auth or parse failure.
    pub fn latest(&self, subject: &str) -> Result<Arc<Schema>, String> {
        if let Some((at, s)) = self
            .by_subject
            .lock()
            .map_err(|_| "registry cache poisoned")?
            .get(subject)
            && at.elapsed() < SUBJECT_TTL
        {
            return Ok(Arc::clone(s));
        }
        let path: String = subject
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let v = self.get(&format!("/subjects/{path}/versions/latest"))?;
        let id = v
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|i| u32::try_from(i).ok())
            .ok_or("the registry sent no schema id")?;
        let s = Arc::new(Self::schema_of(id, &v)?);
        self.by_id
            .lock()
            .map_err(|_| "registry cache poisoned")?
            .insert(id, Arc::clone(&s));
        self.by_subject
            .lock()
            .map_err(|_| "registry cache poisoned")?
            .insert(subject.to_owned(), (Instant::now(), Arc::clone(&s)));
        Ok(s)
    }
}

fn is_local(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The certificates in a PEM file.
fn pem_certs(pem: &[u8]) -> Result<Vec<ureq::tls::Certificate<'static>>, String> {
    let text = String::from_utf8_lossy(pem);
    let mut out = Vec::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("-----BEGIN CERTIFICATE-----") {
        let after = &rest[start..];
        let Some(end) = after.find("-----END CERTIFICATE-----") else {
            break;
        };
        let block = &after[..end + "-----END CERTIFICATE-----".len()];
        let cert = ureq::tls::Certificate::from_pem(block.as_bytes())
            .map_err(|e| format!("the CA file has a bad certificate: {e}"))?
            .to_owned();
        out.push(cert);
        rest = &after[block.len()..];
    }
    if out.is_empty() {
        return Err("the CA file has no PEM certificates".to_owned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn wire_format() {
        let f = frame(258, b"abc");
        assert_eq!(f, [0, 0, 0, 1, 2, b'a', b'b', b'c']);
        assert_eq!(unframe(&f), Some((258, &b"abc"[..])));
        assert_eq!(unframe(b"{\"a\":1}"), None);
        assert_eq!(unframe(&[0, 0, 0]), None);
    }

    #[test]
    fn targets_and_hosts() {
        assert_eq!(target("https://sr.corp.example/api"), "sr.corp.example:443");
        assert_eq!(target("http://127.0.0.1:8081"), "127.0.0.1:8081");
        assert_eq!(target("http://user@[::1]:8081/x"), "[::1]:8081");
        assert_eq!(host_of("http://u:p@[::1]:8081/x"), "::1");
        assert_eq!(host_of("https://sr.corp.example:8443/x"), "sr.corp.example");
        assert!(is_local("localhost"));
        assert!(!is_local("sr.corp.example"));
        assert!(pem_certs(b"nothing").unwrap_err().contains("no PEM"));
    }
}
