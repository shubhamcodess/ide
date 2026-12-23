//! GitHub's API as the modules use it (ADR-0044): GitHub.com and GitHub
//! Enterprise Server.
//!
//! Every answer keeps what GitHub says beside it: the rights of the token, the
//! right that was needed, when the token ends, where single sign-on is given,
//! and how much of the hourly limit is left. The limits are counted once for
//! the whole program, so two modules with one key know about each other.
//!
//! Calls block; run them off the async threads. A token goes only to the
//! address the client was made for, over HTTPS (or to this computer).

pub mod app;
pub mod borrow;
pub mod cli;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use core_secrets::Secret;
use serde::Serialize;
use serde_json::Value;

/// API base for GitHub.com.
pub const GITHUB_COM_API: &str = "https://api.github.com";
/// The largest answer that is read.
const LARGEST: u64 = 32 * 1024 * 1024;
/// Background work stops when less than this part of the limit is left.
const KEEP: u64 = 5;

/// A refusal or a failure.
#[derive(Debug, Clone, thiserror::Error)]
pub enum HostError {
    /// The server was not reached.
    #[error("{host} was not reached: {message}")]
    Offline {
        /// Server.
        host: String,
        /// Transport error.
        message: String,
    },
    /// The server said no.
    #[error("{message} (status {status})")]
    Refused {
        /// HTTP status.
        status: u16,
        /// GitHub's own words.
        message: String,
        /// Where single sign-on is given for the token.
        sso: Option<String>,
        /// The right that would have been enough.
        accepted: Option<String>,
    },
    /// The hourly limit is used up, or the server asks to wait.
    #[error("GitHub asks to wait {} min: the hourly limit of this key is used up", (.until.saturating_sub(now()) / 60).max(1))]
    Wait {
        /// Unix time when asking works again.
        until: u64,
    },
    /// The keychain would ask the person before giving the key: never done
    /// for work that nobody clicked for.
    #[error("the keychain keeps {name} locked")]
    Locked {
        /// Name of the key.
        name: String,
    },
    /// Not what GitHub documents.
    #[error("unexpected answer from {host}: {message}")]
    Decode {
        /// Server.
        host: String,
        /// Detail.
        message: String,
    },
}

/// What is left of a key's hour.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Limit {
    /// Requests an hour.
    pub limit: u64,
    /// Requests left.
    pub remaining: u64,
    /// Unix time of the next full hour.
    pub reset: u64,
    /// No request before this Unix time.
    #[serde(skip)]
    pub not_before: u64,
}

/// An answer, with what came in its headers.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    /// HTTP status (2xx).
    pub status: u16,
    /// JSON body; `Null` when empty.
    pub body: Value,
    /// Rights of a classic token; `None` for the other kinds.
    pub scopes: Option<Vec<String>>,
    /// When the token ends, as GitHub writes it.
    pub expires: Option<String>,
    /// What is left of the key's hour, when the answer says it.
    pub limit: Option<Limit>,
}

static LIMITS: Mutex<Option<HashMap<String, Limit>>> = Mutex::new(None);
/// Changes go one at a time, as GitHub asks.
static WRITES: Mutex<()> = Mutex::new(());

fn limits() -> MutexGuard<'static, Option<HashMap<String, Limit>>> {
    LIMITS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Unix seconds.
#[must_use]
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The last known limit of a key.
#[must_use]
pub fn limit_of(key: &str) -> Option<Limit> {
    limits().as_ref()?.get(key).copied()
}

/// Whether work nobody waits for may use this key now: a fifth of the hour is
/// kept for what the person clicks.
#[must_use]
pub fn may_refresh(key: &str) -> bool {
    limit_of(key).is_none_or(|l| {
        let t = now();
        t >= l.not_before && (l.reset <= t || l.remaining.saturating_mul(KEEP) > l.limit)
    })
}

/// Starts counting for a key that was just added or renewed.
pub fn remember(key: &str, limit: Option<Limit>) {
    note(key, |l| *l = limit.unwrap_or_default());
}

fn note(key: &str, change: impl FnOnce(&mut Limit)) {
    // A key that is only being tried has no name yet, and no count.
    if key.is_empty() {
        return;
    }
    change(
        limits()
            .get_or_insert_with(HashMap::new)
            .entry(key.to_owned())
            .or_default(),
    );
}

/// The API address of a server: `github.com` or a company's own.
#[must_use]
pub fn api_base(server: &str) -> String {
    if server == "github.com" {
        GITHUB_COM_API.to_owned()
    } else if server.ends_with(".ghe.com") {
        // GitHub's own cloud for one company has its API beside it.
        format!("https://api.{server}")
    } else {
        format!("https://{server}/api/v3")
    }
}

/// The server of an API address, without a port.
#[must_use]
pub fn server_of(api: &str) -> String {
    let rest = api.split("://").nth(1).unwrap_or(api);
    let host = rest.split(['/', ':', '?']).next().unwrap_or(rest);
    if host == "api.github.com" {
        "github.com".to_owned()
    } else if let Some(h) = host
        .strip_prefix("api.")
        .filter(|h| h.ends_with(".ghe.com"))
    {
        h.to_ascii_lowercase()
    } else {
        host.to_ascii_lowercase()
    }
}

/// Whether a token may be sent there: HTTPS, or this computer.
#[must_use]
pub fn safe(api: &str) -> bool {
    api.starts_with("https://")
        || ["http://127.0.0.1", "http://localhost"].iter().any(|h| {
            api.strip_prefix(h)
                .is_some_and(|r| r.is_empty() || r.starts_with([':', '/']))
        })
}

/// One server's API with one key.
#[derive(Debug, Clone)]
pub struct Client {
    api: String,
    /// The key's id: limits are counted under it.
    key: String,
    token: Secret,
    agent: ureq::Agent,
}

impl Client {
    /// A client for `api`, counting under `key`; an empty one counts nowhere.
    ///
    /// # Errors
    /// An address that a token must not be sent to.
    pub fn new(api: &str, key: &str, token: Secret) -> Result<Self, HostError> {
        if !safe(api) {
            return Err(HostError::Offline {
                host: server_of(api),
                message: "the address must use https".to_owned(),
            });
        }
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        Ok(Self {
            api: api.trim_end_matches('/').to_owned(),
            key: key.to_owned(),
            token,
            agent: ureq::Agent::config_builder()
                .tls_config(tls)
                .http_status_as_error(false)
                // A redirect could lead to another server.
                .max_redirects(0)
                .max_redirects_will_error(false)
                .timeout_global(Some(Duration::from_secs(20)))
                .user_agent(concat!("host-github/", env!("CARGO_PKG_VERSION")))
                .build()
                .new_agent(),
        })
    }

    /// Reads.
    ///
    /// # Errors
    /// [`HostError`].
    pub fn get(&self, path: &str) -> Result<Answer, HostError> {
        self.ask(&self.url(path), None)
    }

    /// Creates or changes something.
    ///
    /// # Errors
    /// [`HostError`].
    pub fn post(&self, path: &str, body: &Value) -> Result<Answer, HostError> {
        let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        self.ask(&self.url(path), Some(body))
    }

    /// Asks a GraphQL question; it changes nothing, so it waits for no other.
    /// Parts that were refused are named in the body's `errors`.
    ///
    /// # Errors
    /// [`HostError`], also when the server answered with nothing but errors.
    pub fn query(&self, text: &str, variables: &Value) -> Result<Answer, HostError> {
        // A company's own server has it beside its other API, not below it.
        let url = match self.api.strip_suffix("/api/v3") {
            Some(server) => format!("{server}/api/graphql"),
            None => format!("{}/graphql", self.api),
        };
        let a = self.ask(
            &url,
            Some(&serde_json::json!({ "query": text, "variables": variables })),
        )?;
        let empty = match &a.body["data"] {
            Value::Object(o) => o.values().all(Value::is_null),
            _ => true,
        };
        let Some(first) = a.body["errors"].get(0).filter(|_| empty) else {
            return Ok(a);
        };
        if first["type"] == "RATE_LIMITED" {
            return Err(HostError::Wait { until: now() + 300 });
        }
        Err(HostError::Refused {
            status: if first["type"] == "NOT_FOUND" {
                404
            } else {
                403
            },
            message: first["message"].as_str().unwrap_or("refused").to_owned(),
            sso: None,
            accepted: None,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.api, path.trim_start_matches('/'))
    }

    fn ask(&self, url: &str, body: Option<&Value>) -> Result<Answer, HostError> {
        if let Some(l) = limit_of(&self.key)
            && l.not_before > now()
        {
            return Err(HostError::Wait {
                until: l.not_before,
            });
        }
        let host = server_of(&self.api);
        let offline = |e: ureq::Error| HostError::Offline {
            host: host.clone(),
            message: e.to_string(),
        };
        let auth = format!("Bearer {}", self.token.expose());
        let mut resp = match body {
            None => self
                .agent
                .get(url)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .header("Authorization", &auth)
                .call(),
            Some(b) => self
                .agent
                .post(url)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .header("Content-Type", "application/json")
                .header("Authorization", &auth)
                .send(b.to_string().as_bytes()),
        }
        .map_err(offline)?;
        let header = |name: &str| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let number = |name: &str| header(name).and_then(|v| v.parse::<u64>().ok());
        let status = resp.status().as_u16();
        let (remaining, reset) = (number("x-ratelimit-remaining"), number("x-ratelimit-reset"));
        // Searches and GraphQL have limits of their own, which say nothing about this one.
        let core = header("x-ratelimit-resource").is_none_or(|r| r == "core");
        let limit = remaining.filter(|_| core).map(|remaining| Limit {
            limit: number("x-ratelimit-limit").unwrap_or(0),
            remaining,
            reset: reset.unwrap_or(0),
            not_before: 0,
        });
        if core {
            note(&self.key, |l| {
                l.limit = number("x-ratelimit-limit").unwrap_or(l.limit);
                l.remaining = remaining.unwrap_or(l.remaining);
                l.reset = reset.unwrap_or(l.reset);
            });
        }
        let wait = number("retry-after").map(|s| now().saturating_add(s.min(3600)));
        let scopes = header("x-oauth-scopes").map(|s| {
            s.split(',')
                .map(|x| x.trim().to_owned())
                .filter(|x| !x.is_empty())
                .collect()
        });
        let expires = header("github-authentication-token-expiration");
        let sso = header("x-github-sso").and_then(|v| {
            v.split(';')
                .find_map(|p| p.trim().strip_prefix("url=").map(str::to_owned))
        });
        let accepted = header("x-accepted-github-permissions")
            .or_else(|| header("x-accepted-oauth-scopes"))
            .filter(|s| !s.is_empty());
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(LARGEST)
            .read_to_vec()
            .map_err(|e| HostError::Decode {
                host: host.clone(),
                message: e.to_string(),
            })?;
        let read = serde_json::from_slice::<Value>(&bytes);
        if (200..300).contains(&status) {
            let body = if bytes.is_empty() {
                Value::Null
            } else {
                read.map_err(|e| HostError::Decode {
                    host,
                    message: e.to_string(),
                })?
            };
            return Ok(Answer {
                status,
                body,
                scopes,
                expires,
                limit,
            });
        }
        if matches!(status, 403 | 429) && (wait.is_some() || remaining == Some(0)) {
            let until = wait.or(reset).unwrap_or_else(|| now() + 60);
            note(&self.key, |l| l.not_before = until);
            return Err(HostError::Wait { until });
        }
        let message = read
            .ok()
            .and_then(|b| b["message"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "refused".to_owned());
        Err(HostError::Refused {
            status,
            message,
            sso,
            accepted,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_and_addresses() {
        assert_eq!(server_of(&api_base("github.com")), "github.com");
        assert_eq!(server_of(&api_base("git.corp.example")), "git.corp.example");
        assert!(safe("https://api.github.com") && safe("http://127.0.0.1:80/x"));
        assert!(!safe("http://127.0.0.1.evil.example") && !safe("http://git.corp.example"));
    }

    #[test]
    fn a_fifth_of_the_hour_is_kept() {
        let set = |remaining| {
            note("k", |l| {
                *l = Limit {
                    limit: 5000,
                    remaining,
                    reset: now() + 600,
                    not_before: 0,
                }
            });
        };
        set(1001);
        assert!(may_refresh("k"));
        set(1000);
        assert!(!may_refresh("k"));
        note("k", |l| l.reset = 1);
        assert!(may_refresh("k") && may_refresh("another"));
    }
}
