//! Cluster connection profiles and the write guard (northstar §13).
//!
//! A profile names the brokers, how to authenticate (TLS with a corporate
//! CA or a client certificate, SASL PLAIN/SCRAM, OAuth bearer tokens from an
//! OIDC endpoint) and an optional Schema Registry. Passwords, key
//! passphrases and client secrets live in the keychain, never in the
//! profile. Clusters whose brokers are not all on this machine are
//! read-only unless the profile opts in to writes, and every write on them
//! must be confirmed; a cluster marked production must be confirmed by
//! typing its name.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How the client talks to the brokers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Security {
    #[default]
    Plaintext,
    Ssl,
    SaslPlaintext,
    SaslSsl,
}

impl Security {
    fn protocol(self) -> &'static str {
        match self {
            Self::Plaintext => "plaintext",
            Self::Ssl => "ssl",
            Self::SaslPlaintext => "sasl_plaintext",
            Self::SaslSsl => "sasl_ssl",
        }
    }

    fn tls(self) -> bool {
        matches!(self, Self::Ssl | Self::SaslSsl)
    }

    fn sasl(self) -> bool {
        matches!(self, Self::SaslPlaintext | Self::SaslSsl)
    }
}

/// SASL mechanisms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mechanism {
    #[serde(rename = "PLAIN")]
    Plain,
    #[serde(rename = "SCRAM-SHA-256")]
    ScramSha256,
    #[serde(rename = "SCRAM-SHA-512")]
    ScramSha512,
    #[serde(rename = "OAUTHBEARER")]
    OAuthBearer,
    /// Kerberos. Accepted in profiles, but the bundled client is built
    /// without it (ADR-0029), so connecting says so.
    #[serde(rename = "GSSAPI")]
    Gssapi,
}

impl Mechanism {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "PLAIN",
            Self::ScramSha256 => "SCRAM-SHA-256",
            Self::ScramSha512 => "SCRAM-SHA-512",
            Self::OAuthBearer => "OAUTHBEARER",
            Self::Gssapi => "GSSAPI",
        }
    }
}

/// SASL settings. The password (or OAuth client secret) is the secret
/// `kafka/<ws>/<cluster>/sasl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sasl {
    pub mechanism: Mechanism,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// OIDC client-credentials token endpoint, for OAUTHBEARER.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// TLS files. The key passphrase, if any, is the secret
/// `kafka/<ws>/<cluster>/key`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tls {
    /// PEM file of the CA(s) that signed the brokers' certificates, for
    /// corporate CAs. Without it the system's CAs are used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<String>,
    /// Client certificate (PEM) for mutual TLS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert: Option<String>,
    /// Client key (PEM) for mutual TLS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Check that the broker's certificate names its host (default on).
    #[serde(default = "yes")]
    pub verify_hostname: bool,
}

impl Default for Tls {
    fn default() -> Self {
        Self {
            ca: None,
            cert: None,
            key: None,
            verify_hostname: true,
        }
    }
}

fn yes() -> bool {
    true
}

/// How to sign in to the Schema Registry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistryAuth {
    #[default]
    None,
    /// Username and the secret `kafka/<ws>/<cluster>/registry` as password.
    Basic,
    /// The secret `kafka/<ws>/<cluster>/registry` as a bearer token.
    Bearer,
}

/// Schema Registry settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    pub url: String,
    #[serde(default)]
    pub auth: RegistryAuth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// PEM file of a CA for the registry's certificate (defaults to the
    /// cluster's TLS CA, then the system's CAs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<String>,
}

/// A cluster connection profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cluster {
    pub name: String,
    /// `host:port` of one or more brokers.
    pub bootstrap: Vec<String>,
    #[serde(default)]
    pub security: Security,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sasl: Option<Sasl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<Registry>,
    /// Allow writes (produce, topic and offset changes) on a cluster that is
    /// not on this machine. Each write still needs `confirm`.
    #[serde(default)]
    pub writes: bool,
    /// A production cluster: writes need `confirm` set to its name.
    #[serde(default)]
    pub production: bool,
    /// Colour shown with the cluster (`#rrggbb`), e.g. red for production.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Extra client settings, from an allow-list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, String>,
}

/// Client settings a profile may add. Anything that names files, plugins
/// or commands (for example `sasl.kerberos.kinit.cmd`) is refused, so a
/// shared profile cannot make the client run programs or read other files.
const ALLOWED_PROPS: &[&str] = &[
    "client.id",
    "client.rack",
    "socket.timeout.ms",
    "socket.keepalive.enable",
    "socket.connection.setup.timeout.ms",
    "request.timeout.ms",
    "metadata.max.age.ms",
    "topic.metadata.refresh.interval.ms",
    "broker.address.family",
    "broker.address.ttl",
    "reconnect.backoff.ms",
    "reconnect.backoff.max.ms",
    "message.max.bytes",
    "receive.message.max.bytes",
    "fetch.max.bytes",
    "fetch.message.max.bytes",
    "fetch.wait.max.ms",
    "max.partition.fetch.bytes",
    "isolation.level",
    "compression.type",
    "linger.ms",
    "batch.size",
    "acks",
    "enable.idempotence",
    "ssl.cipher.suites",
    "ssl.curves.list",
    "ssl.sigalgs.list",
    "api.version.request",
    "broker.version.fallback",
    "allow.auto.create.topics",
];

/// Secrets a profile uses, looked up by the caller.
#[derive(Debug, Default, Clone)]
pub struct Creds {
    pub sasl: Option<String>,
    pub key: Option<String>,
}

/// The keychain key for one of a cluster's secrets.
#[must_use]
pub fn secret_key(ws: &str, cluster: &str, kind: &str) -> String {
    let ws = if ws.is_empty() {
        "_".to_owned()
    } else {
        key_part(ws)
    };
    format!("kafka/{ws}/{}/{kind}", key_part(cluster))
}

/// One part of a keychain key, which allows `a-z 0-9 . _ -` only. Another
/// name (`Prod-EU`, a folder's path) keeps what can be read of it and gets a
/// checksum, so that no two names meet.
fn key_part(s: &str) -> String {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
    if !s.is_empty() && s.chars().all(ok) {
        return s.to_owned();
    }
    let read: String = s
        .to_lowercase()
        .chars()
        .map(|c| if ok(c) { c } else { '-' })
        .collect();
    let end: String = read
        .chars()
        .skip(read.chars().count().saturating_sub(40))
        .collect();
    let sum = core_fetch::sha256_bytes(s.as_bytes());
    format!(
        "{}-{}",
        end.trim_matches('-'),
        sum.get(..12).unwrap_or(&sum)
    )
}

/// Host and port of `host:port` (IPv6 as `[::1]:9092`).
#[must_use]
pub fn split_host(target: &str) -> Option<(&str, u16)> {
    let (host, port) = target.rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = port.parse().ok()?;
    (!host.is_empty()).then_some((host, port))
}

fn loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

impl Cluster {
    /// Checks the profile; the message says what to fix.
    ///
    /// # Errors
    /// A missing or malformed field.
    pub fn validate(&self) -> Result<(), String> {
        let ok_name = !self.name.is_empty()
            && self.name.len() <= 64
            && self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        if !ok_name {
            return Err(
                "the cluster name should be 1-64 letters, digits, `.`, `_` or `-`".to_owned(),
            );
        }
        if self.bootstrap.is_empty() {
            return Err("add at least one broker as host:port".to_owned());
        }
        for b in &self.bootstrap {
            if split_host(b).is_none() || b.contains(',') || b.contains("://") {
                return Err(format!("`{b}` should be host:port"));
            }
        }
        match (&self.sasl, self.security.sasl()) {
            (None, true) => return Err("SASL security needs `sasl` settings".to_owned()),
            (Some(_), false) => {
                return Err(
                    "`sasl` is set but security is not sasl_plaintext or sasl_ssl".to_owned(),
                );
            }
            (Some(s), true) => match s.mechanism {
                Mechanism::Plain | Mechanism::ScramSha256 | Mechanism::ScramSha512
                    if s.username.is_none() =>
                {
                    return Err(format!("{} needs a username", s.mechanism.name()));
                }
                Mechanism::OAuthBearer if s.token_url.is_none() || s.client_id.is_none() => {
                    return Err("OAUTHBEARER needs token_url and client_id".to_owned());
                }
                Mechanism::OAuthBearer
                    if !s
                        .token_url
                        .as_deref()
                        .is_some_and(|u| u.starts_with("https://")) =>
                {
                    return Err("the token endpoint should be an https:// address".to_owned());
                }
                _ => {}
            },
            (None, false) => {}
        }
        if let Some(t) = &self.tls {
            if !self.security.tls() {
                return Err("`tls` is set but security is not ssl or sasl_ssl".to_owned());
            }
            if t.cert.is_some() != t.key.is_some() {
                return Err("mutual TLS needs both `cert` and `key`".to_owned());
            }
        }
        if let Some(r) = &self.registry {
            let u = r.url.trim_end_matches('/');
            if !(u.starts_with("https://") || u.starts_with("http://")) {
                return Err("the registry url should start with https:// or http://".to_owned());
            }
            if r.auth == RegistryAuth::Basic && r.username.is_none() {
                return Err("registry basic auth needs a username".to_owned());
            }
        }
        if let Some(c) = &self.color {
            let ok =
                c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit());
            if !ok {
                return Err("color should look like #d93025".to_owned());
            }
        }
        for k in self.props.keys() {
            if !ALLOWED_PROPS.contains(&k.as_str()) {
                return Err(format!(
                    "the client setting `{k}` cannot be set in a profile"
                ));
            }
        }
        Ok(())
    }

    /// All brokers are on this machine (and it is not marked production).
    #[must_use]
    pub fn local(&self) -> bool {
        !self.production
            && self
                .bootstrap
                .iter()
                .all(|b| split_host(b).is_some_and(|(h, _)| loopback(h)))
    }

    /// Checks that a write may go ahead. `confirm` is the caller's
    /// confirmation: `true`, or the cluster's name for production.
    ///
    /// # Errors
    /// The message says what the user has to do.
    pub fn allow_write(
        &self,
        what: &str,
        confirm: Option<&serde_json::Value>,
    ) -> Result<(), String> {
        if self.local() {
            return Ok(());
        }
        if !self.writes {
            return Err(format!(
                "`{}` is read-only: turn on writes for this cluster to {what}",
                self.name
            ));
        }
        if self.production {
            if confirm.and_then(serde_json::Value::as_str) != Some(self.name.as_str()) {
                return Err(format!(
                    "`{}` is a production cluster: confirm by giving its name to {what}",
                    self.name
                ));
            }
        } else if !confirm
            .is_some_and(|c| c.as_bool() == Some(true) || c.as_str() == Some(self.name.as_str()))
        {
            return Err(format!("confirm to {what} on `{}`", self.name));
        }
        Ok(())
    }

    /// The librdkafka settings for this profile.
    ///
    /// # Errors
    /// A mechanism this build does not support.
    pub fn client_settings(&self, creds: &Creds) -> Result<BTreeMap<String, String>, String> {
        let mut m = BTreeMap::new();
        let mut set = |k: &str, v: &str| {
            m.insert(k.to_owned(), v.to_owned());
        };
        set("bootstrap.servers", &self.bootstrap.join(","));
        set("security.protocol", self.security.protocol());
        set("client.id", "kafka-explorer");
        set("socket.connection.setup.timeout.ms", "10000");
        if self.security.tls() {
            let tls = self.tls.clone().unwrap_or_default();
            // The client carries its own TLS library, which does not know
            // where this system keeps its CAs; `probe` finds them (Windows
            // uses its certificate store by default).
            match (&tls.ca, cfg!(windows)) {
                (Some(ca), _) => set("ssl.ca.location", ca),
                (None, false) => set("ssl.ca.location", "probe"),
                (None, true) => {}
            }
            if let (Some(cert), Some(key)) = (&tls.cert, &tls.key) {
                set("ssl.certificate.location", cert);
                set("ssl.key.location", key);
                if let Some(p) = &creds.key {
                    set("ssl.key.password", p);
                }
            }
            set(
                "ssl.endpoint.identification.algorithm",
                if tls.verify_hostname { "https" } else { "none" },
            );
        }
        if let Some(s) = &self.sasl {
            set("sasl.mechanism", s.mechanism.name());
            match s.mechanism {
                Mechanism::Plain | Mechanism::ScramSha256 | Mechanism::ScramSha512 => {
                    set("sasl.username", s.username.as_deref().unwrap_or(""));
                    let pw = creds.sasl.as_deref().ok_or_else(|| {
                        format!("set the SASL password for `{}` first", self.name)
                    })?;
                    set("sasl.password", pw);
                }
                Mechanism::OAuthBearer => {
                    set("sasl.oauthbearer.method", "oidc");
                    set(
                        "sasl.oauthbearer.token.endpoint.url",
                        s.token_url.as_deref().unwrap_or(""),
                    );
                    set(
                        "sasl.oauthbearer.client.id",
                        s.client_id.as_deref().unwrap_or(""),
                    );
                    let secret = creds.sasl.as_deref().ok_or_else(|| {
                        format!("set the OAuth client secret for `{}` first", self.name)
                    })?;
                    set("sasl.oauthbearer.client.secret", secret);
                    if let Some(sc) = &s.scope {
                        set("sasl.oauthbearer.scope", sc);
                    }
                    if let Some(ca) = self.tls.as_ref().and_then(|t| t.ca.as_ref()) {
                        set("https.ca.location", ca);
                    } else if !cfg!(windows) {
                        set("https.ca.location", "probe");
                    }
                }
                Mechanism::Gssapi => {
                    return Err("Kerberos (GSSAPI) is not supported by this build yet".to_owned());
                }
            }
        }
        for (k, v) in &self.props {
            m.insert(k.clone(), v.clone());
        }
        Ok(m)
    }

    /// The profile as shown to the user (no secrets are ever in it).
    #[must_use]
    pub fn view(&self, has: &BTreeMap<&str, bool>) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        v["local"] = serde_json::Value::Bool(self.local());
        v["read_only"] = serde_json::Value::Bool(!self.local() && !self.writes);
        v["secrets_set"] = serde_json::to_value(has).unwrap_or_default();
        v
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use serde_json::json;

    use super::*;

    fn c(v: serde_json::Value) -> Cluster {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn keychain_keys_take_any_name() {
        assert_eq!(secret_key("", "stage", "sasl"), "kafka/_/stage/sasl");
        let (a, b) = (
            secret_key("/work/Shop", "Prod-EU", "sasl"),
            secret_key("/work/shop", "prod-eu", "sasl"),
        );
        assert_ne!(a, b);
        assert!(a.starts_with("kafka/work-shop-"), "{a}");
        assert!(
            a.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "/._-".contains(c)),
            "{a}"
        );
    }

    #[test]
    fn local_clusters_write_and_remote_ones_are_guarded() {
        let local = c(
            json!({"name": "dev", "bootstrap": ["localhost:9092", "127.0.0.1:9093", "[::1]:9094"]}),
        );
        assert!(local.validate().is_ok());
        assert!(local.local());
        assert!(local.allow_write("produce", None).is_ok());

        let mut remote = c(json!({"name": "stage", "bootstrap": ["kafka.stage.corp:9093"]}));
        assert!(!remote.local());
        let e = remote
            .allow_write("produce", Some(&json!(true)))
            .unwrap_err();
        assert!(e.contains("read-only"), "{e}");
        remote.writes = true;
        assert!(
            remote
                .allow_write("produce", None)
                .unwrap_err()
                .contains("confirm")
        );
        assert!(remote.allow_write("produce", Some(&json!(false))).is_err());
        assert!(remote.allow_write("produce", Some(&json!(true))).is_ok());

        let mut prod =
            c(json!({"name": "prod-eu", "bootstrap": ["127.0.0.1:9092"], "production": true}));
        assert!(!prod.local(), "a production mark wins over a local address");
        assert!(
            prod.allow_write("produce", Some(&json!("prod-eu")))
                .unwrap_err()
                .contains("read-only")
        );
        prod.writes = true;
        assert!(
            prod.allow_write("produce", Some(&json!(true)))
                .unwrap_err()
                .contains("its name")
        );
        assert!(prod.allow_write("produce", Some(&json!("prod-eu"))).is_ok());
    }

    #[test]
    fn validation_names_the_problem() {
        let bad = |v: serde_json::Value, want: &str| {
            let e = c(v).validate().unwrap_err();
            assert!(e.contains(want), "{e} should mention {want}");
        };
        bad(json!({"name": "a b", "bootstrap": ["h:1"]}), "cluster name");
        bad(json!({"name": "a", "bootstrap": []}), "at least one");
        bad(json!({"name": "a", "bootstrap": ["h"]}), "host:port");
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "security": "sasl_ssl"}),
            "sasl",
        );
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "security": "sasl_ssl", "sasl": {"mechanism": "SCRAM-SHA-512"}}),
            "username",
        );
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "security": "sasl_ssl", "sasl": {"mechanism": "OAUTHBEARER", "token_url": "http://idp/token", "client_id": "x"}}),
            "https",
        );
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "tls": {"ca": "/ca.pem"}}),
            "security is not ssl",
        );
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "security": "ssl", "tls": {"cert": "/c.pem"}}),
            "both",
        );
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "props": {"sasl.kerberos.kinit.cmd": "rm -rf /"}}),
            "cannot be set",
        );
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "color": "red"}),
            "color",
        );
        bad(
            json!({"name": "a", "bootstrap": ["h:1"], "registry": {"url": "registry:8081"}}),
            "registry url",
        );
    }

    #[test]
    fn client_settings_for_each_kind_of_auth() {
        let scram = c(json!({
            "name": "corp", "bootstrap": ["b1.corp:9093", "b2.corp:9093"], "security": "sasl_ssl",
            "sasl": {"mechanism": "SCRAM-SHA-512", "username": "svc-orders"},
            "tls": {"ca": "/etc/corp-ca.pem"},
            "props": {"client.id": "orders-debug"}
        }));
        scram.validate().unwrap();
        assert!(
            scram
                .client_settings(&Creds::default())
                .unwrap_err()
                .contains("password")
        );
        let m = scram
            .client_settings(&Creds {
                sasl: Some("pw".into()),
                key: None,
            })
            .unwrap();
        assert_eq!(m["bootstrap.servers"], "b1.corp:9093,b2.corp:9093");
        assert_eq!(m["security.protocol"], "sasl_ssl");
        assert_eq!(m["sasl.mechanism"], "SCRAM-SHA-512");
        assert_eq!(m["sasl.username"], "svc-orders");
        assert_eq!(m["sasl.password"], "pw");
        assert_eq!(m["ssl.ca.location"], "/etc/corp-ca.pem");
        assert_eq!(m["ssl.endpoint.identification.algorithm"], "https");
        assert_eq!(m["client.id"], "orders-debug", "profile settings win");

        let mtls = c(
            json!({"name": "m", "bootstrap": ["b:9093"], "security": "ssl",
            "tls": {"cert": "/c.pem", "key": "/k.pem", "verify_hostname": false}}),
        );
        mtls.validate().unwrap();
        let m = mtls
            .client_settings(&Creds {
                sasl: None,
                key: Some("kp".into()),
            })
            .unwrap();
        assert_eq!(m["ssl.certificate.location"], "/c.pem");
        assert_eq!(m["ssl.key.password"], "kp");
        assert_eq!(m["ssl.endpoint.identification.algorithm"], "none");
        if !cfg!(windows) {
            assert_eq!(m["ssl.ca.location"], "probe");
        }

        let oauth = c(
            json!({"name": "o", "bootstrap": ["b:9093"], "security": "sasl_ssl",
            "sasl": {"mechanism": "OAUTHBEARER", "token_url": "https://idp/token", "client_id": "cid", "scope": "kafka"}}),
        );
        oauth.validate().unwrap();
        let m = oauth
            .client_settings(&Creds {
                sasl: Some("cs".into()),
                key: None,
            })
            .unwrap();
        assert_eq!(m["sasl.oauthbearer.method"], "oidc");
        assert_eq!(m["sasl.oauthbearer.client.secret"], "cs");
        assert_eq!(m["sasl.oauthbearer.scope"], "kafka");

        let krb = c(
            json!({"name": "k", "bootstrap": ["b:9093"], "security": "sasl_plaintext", "sasl": {"mechanism": "GSSAPI"}}),
        );
        assert!(
            krb.client_settings(&Creds::default())
                .unwrap_err()
                .contains("GSSAPI")
        );
        assert_eq!(secret_key("", "dev", "sasl"), "kafka/_/dev/sasl");
    }
}
