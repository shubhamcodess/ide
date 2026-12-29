//! Verified downloads and safe unpacking for tools installed per user
//! (northstar §10.2): JDKs and language servers.
//!
//! Rules this crate enforces for every caller:
//! - HTTPS only. Plain HTTP is allowed for loopback addresses alone, which
//!   tests and local mirrors use.
//! - Every hop of a redirect is checked against the caller's network
//!   permission (`host:port`), so a redirect cannot reach a host the caller
//!   did not allow.
//! - A download is written to a `.part` file, hashed while it streams and
//!   renamed into place only when its SHA-256 matches. Nothing unverified
//!   is ever unpacked.
//! - Archives unpack into a staging directory next to the destination and
//!   are renamed into place in one step. Absolute paths, `..` components
//!   and links that point outside the archive are refused; sizes and entry
//!   counts are capped.
//! - The system's TLS roots (and `HTTPS_PROXY`) are used, so corporate
//!   proxies and CAs work.

mod unpack;

#[cfg(feature = "test-server")]
pub mod test_server;

pub mod programs;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256, Sha512};
use ureq::http::Uri;

pub use unpack::{Format, Limits, install};

/// Why a fetch or an install failed.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// The URL could not be parsed.
    #[error("invalid URL `{0}`")]
    Url(String),
    /// Plain HTTP to a host that is not loopback.
    #[error("refusing plain HTTP to `{0}`; only HTTPS is allowed")]
    Insecure(String),
    /// The one who asked for it ended it.
    #[error("the download was stopped")]
    Stopped,
    /// The caller's network permission does not cover the target.
    #[error("network access to `{0}` is not allowed")]
    Denied(String),
    /// A non-success HTTP status.
    #[error("{url} answered HTTP {status}")]
    Http {
        /// Status code.
        status: u16,
        /// The URL that answered.
        url: String,
    },
    /// More redirects than allowed.
    #[error("too many redirects from `{0}`")]
    Redirects(String),
    /// Connection, TLS or protocol failure.
    #[error("download failed: {0}")]
    Transport(String),
    /// The body is bigger than allowed.
    #[error("{what} is larger than the {limit} byte limit")]
    TooLarge {
        /// What was too large.
        what: String,
        /// The limit in bytes.
        limit: u64,
    },
    /// The SHA-256 does not match.
    #[error("checksum mismatch: expected {expected}, got {actual}")]
    Checksum {
        /// Expected hex digest.
        expected: String,
        /// Actual hex digest.
        actual: String,
    },
    /// A JSON answer could not be parsed.
    #[error("invalid JSON from {url}: {reason}")]
    Json {
        /// The URL.
        url: String,
        /// Parser message.
        reason: String,
    },
    /// The archive is malformed or unsafe.
    #[error("cannot unpack archive: {0}")]
    Archive(String),
    /// The install destination already exists.
    #[error("{} already exists", .0.display())]
    Exists(PathBuf),
    /// Filesystem error.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// How many redirects one fetch follows.
pub const MAX_REDIRECTS: u32 = 8;

/// Default cap on a JSON answer.
pub const MAX_JSON_BYTES: u64 = 8 * 1024 * 1024;

/// An HTTP client for downloads.
#[derive(Debug)]
pub struct Fetcher {
    /// Through `HTTPS_PROXY` when set.
    proxied: ureq::Agent,
    /// Never through a proxy (loopback targets).
    direct: ureq::Agent,
}

fn agent(user_agent: &str, proxy: Option<ureq::Proxy>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(proxy)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(30 * 60)))
        .user_agent(user_agent)
        .build()
        .new_agent()
}

/// Whether a host name is a loopback address.
#[must_use]
pub fn is_loopback(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    h.eq_ignore_ascii_case("localhost")
        || h.parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The `host:port` a URL connects to, and whether it is loopback.
///
/// # Errors
/// Unparsable URL, or plain HTTP to a non-loopback host.
pub fn target_of(url: &str) -> Result<(String, bool), FetchError> {
    let uri: Uri = url.parse().map_err(|_| FetchError::Url(url.to_owned()))?;
    let host = uri
        .host()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| FetchError::Url(url.to_owned()))?;
    let loopback = is_loopback(host);
    let port = match uri.scheme_str() {
        Some("https") => uri.port_u16().unwrap_or(443),
        Some("http") if loopback => uri.port_u16().unwrap_or(80),
        Some("http") => return Err(FetchError::Insecure(url.to_owned())),
        _ => return Err(FetchError::Url(url.to_owned())),
    };
    Ok((format!("{host}:{port}"), loopback))
}

/// Resolves a `Location` header against the URL that sent it.
fn resolve(base: &str, location: &str) -> Result<String, FetchError> {
    if location.starts_with("https://") || location.starts_with("http://") {
        return Ok(location.to_owned());
    }
    let uri: Uri = base.parse().map_err(|_| FetchError::Url(base.to_owned()))?;
    let scheme = uri.scheme_str().unwrap_or("https");
    let authority = uri
        .authority()
        .map(ToString::to_string)
        .ok_or_else(|| FetchError::Url(base.to_owned()))?;
    if let Some(rest) = location.strip_prefix("//") {
        return Ok(format!("{scheme}://{rest}"));
    }
    if location.starts_with('/') {
        return Ok(format!("{scheme}://{authority}{location}"));
    }
    let path = uri.path();
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    Ok(format!("{scheme}://{authority}{dir}/{location}"))
}

fn transport(e: ureq::Error) -> FetchError {
    FetchError::Transport(e.to_string())
}

/// Lower-case hex SHA-256 of a file.
///
/// # Errors
/// The file cannot be read.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(buf.get(..n).unwrap_or_default());
    }
    Ok(hex(&h.finalize()))
}

/// Lower-case hex SHA-256 of bytes.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Whether a string is a 64-digit hex SHA-256.
#[must_use]
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether a string is a 128-digit hex SHA-512, as some projects publish
/// with their archives.
#[must_use]
pub fn is_sha512(s: &str) -> bool {
    s.len() == 128 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The digest that a checksum of this length was made with.
enum Digester {
    S256(Sha256),
    S512(Sha512),
}

impl Digester {
    fn update(&mut self, b: &[u8]) {
        match self {
            Self::S256(h) => h.update(b),
            Self::S512(h) => h.update(b),
        }
    }

    fn done(self) -> String {
        match self {
            Self::S256(h) => hex(&h.finalize()),
            Self::S512(h) => hex(&h.finalize()),
        }
    }
}

fn read_json(
    body: ureq::Body,
    url: String,
    max_bytes: u64,
) -> Result<serde_json::Value, FetchError> {
    let mut bytes = Vec::new();
    body.into_with_config()
        .limit(u64::MAX)
        .reader()
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| FetchError::Transport(e.to_string()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(FetchError::TooLarge {
            what: url,
            limit: max_bytes,
        });
    }
    serde_json::from_slice(&bytes).map_err(|e| FetchError::Json {
        url,
        reason: e.to_string(),
    })
}

impl Fetcher {
    /// A client that names itself `user_agent`.
    #[must_use]
    pub fn new(user_agent: &str) -> Self {
        Self {
            proxied: agent(user_agent, ureq::Proxy::try_from_env()),
            direct: agent(user_agent, None),
        }
    }

    /// Follows redirects by hand so every hop is checked.
    fn open(
        &self,
        url: &str,
        allow: &dyn Fn(&str) -> bool,
    ) -> Result<(ureq::Body, String), FetchError> {
        let mut url = url.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            let (target, loopback) = target_of(&url)?;
            if !allow(&target) {
                return Err(FetchError::Denied(target));
            }
            let agent = if loopback {
                &self.direct
            } else {
                &self.proxied
            };
            tracing::debug!(%url, "fetch");
            let resp = agent.get(&url).call().map_err(transport)?;
            let status = resp.status().as_u16();
            if (300..400).contains(&status) {
                let location = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| FetchError::Http {
                        status,
                        url: url.clone(),
                    })?;
                url = resolve(&url, location)?;
                continue;
            }
            if status != 200 {
                return Err(FetchError::Http { status, url });
            }
            return Ok((resp.into_body(), url));
        }
        Err(FetchError::Redirects(url))
    }

    /// Fetches and parses a JSON document of at most `max_bytes`.
    ///
    /// # Errors
    /// Network, permission, size or parse failure.
    pub fn get_json(
        &self,
        url: &str,
        max_bytes: u64,
        allow: &dyn Fn(&str) -> bool,
    ) -> Result<serde_json::Value, FetchError> {
        let (body, url) = self.open(url, allow)?;
        read_json(body, url, max_bytes)
    }

    /// Sends a JSON document and parses the JSON answer. Nothing is sent on to
    /// where a redirect points.
    ///
    /// # Errors
    /// Network, permission, size or parse failure.
    pub fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
        max_bytes: u64,
        allow: &dyn Fn(&str) -> bool,
    ) -> Result<serde_json::Value, FetchError> {
        self.post(None, url, body, max_bytes, allow)
    }

    /// The same for somebody who is signed in: `token` goes along as a bearer.
    ///
    /// # Errors
    /// Network, permission, size or parse failure.
    pub fn post_json_as(
        &self,
        token: &str,
        url: &str,
        body: &serde_json::Value,
        max_bytes: u64,
        allow: &dyn Fn(&str) -> bool,
    ) -> Result<serde_json::Value, FetchError> {
        self.post(Some(token), url, body, max_bytes, allow)
    }

    fn post(
        &self,
        token: Option<&str>,
        url: &str,
        body: &serde_json::Value,
        max_bytes: u64,
        allow: &dyn Fn(&str) -> bool,
    ) -> Result<serde_json::Value, FetchError> {
        let (target, loopback) = target_of(url)?;
        if !allow(&target) {
            return Err(FetchError::Denied(target));
        }
        let agent = if loopback {
            &self.direct
        } else {
            &self.proxied
        };
        tracing::debug!(%url, "post");
        let mut ask = agent.post(url).header("content-type", "application/json");
        if let Some(token) = token {
            ask = ask.header("authorization", format!("Bearer {token}"));
        }
        let resp = ask.send(body.to_string()).map_err(transport)?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(FetchError::Http {
                status,
                url: url.to_owned(),
            });
        }
        read_json(resp.into_body(), url.to_owned(), max_bytes)
    }

    /// Fetches a small text file (a published checksum, for instance).
    ///
    /// # Errors
    /// Network, permission or size failure.
    pub fn get_text(
        &self,
        url: &str,
        max_bytes: u64,
        allow: &dyn Fn(&str) -> bool,
    ) -> Result<String, FetchError> {
        let (body, url) = self.open(url, allow)?;
        let mut bytes = Vec::new();
        body.into_with_config()
            .limit(u64::MAX)
            .reader()
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| FetchError::Transport(e.to_string()))?;
        if bytes.len() as u64 > max_bytes {
            return Err(FetchError::TooLarge {
                what: url,
                limit: max_bytes,
            });
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Downloads `url` to `dest`, checking its SHA-256 (or SHA-512, told
    /// by its length) before `dest` appears. Returns the size in bytes. A failed or mismatching
    /// download leaves nothing behind.
    ///
    /// # Errors
    /// Network, permission, size, checksum or filesystem failure.
    pub fn download(
        &self,
        url: &str,
        dest: &Path,
        checksum: &str,
        max_bytes: u64,
        allow: &dyn Fn(&str) -> bool,
    ) -> Result<u64, FetchError> {
        self.download_watched(url, dest, checksum, max_bytes, allow, &|_| true)
    }

    /// As [`Self::download`]; `go_on` is told the bytes so far and ends the
    /// download by answering `false`.
    ///
    /// # Errors
    /// As [`Self::download`], and `Stopped`.
    pub fn download_watched(
        &self,
        url: &str,
        dest: &Path,
        checksum: &str,
        max_bytes: u64,
        allow: &dyn Fn(&str) -> bool,
        go_on: &dyn Fn(u64) -> bool,
    ) -> Result<u64, FetchError> {
        if !is_sha256(checksum) && !is_sha512(checksum) {
            return Err(FetchError::Checksum {
                expected: checksum.to_owned(),
                actual: "(no valid SHA-256 to check against)".to_owned(),
            });
        }
        let (body, final_url) = self.open(url, allow)?;
        if let Some(len) = body.content_length()
            && len > max_bytes
        {
            return Err(FetchError::TooLarge {
                what: final_url,
                limit: max_bytes,
            });
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut part = dest.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let result = (|| {
            let mut out = std::fs::File::create(&part)?;
            let mut reader = body.into_with_config().limit(u64::MAX).reader();
            let mut h = if is_sha512(checksum) {
                Digester::S512(Sha512::new())
            } else {
                Digester::S256(Sha256::new())
            };
            let mut buf = vec![0u8; 256 * 1024];
            let mut total: u64 = 0;
            loop {
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| FetchError::Transport(e.to_string()))?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if !go_on(total) {
                    return Err(FetchError::Stopped);
                }
                if total > max_bytes {
                    return Err(FetchError::TooLarge {
                        what: final_url.clone(),
                        limit: max_bytes,
                    });
                }
                let chunk = buf.get(..n).unwrap_or_default();
                h.update(chunk);
                out.write_all(chunk)?;
            }
            out.sync_all()?;
            let actual = h.done();
            if !actual.eq_ignore_ascii_case(checksum) {
                return Err(FetchError::Checksum {
                    expected: checksum.to_ascii_lowercase(),
                    actual,
                });
            }
            Ok(total)
        })();
        match result {
            Ok(total) => {
                std::fs::rename(&part, dest)?;
                tracing::info!(url = %final_url, bytes = total, "download verified");
                Ok(total)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn targets_and_schemes() {
        assert_eq!(
            target_of("https://api.example.com/v3/x").unwrap(),
            ("api.example.com:443".to_owned(), false)
        );
        assert_eq!(
            target_of("http://127.0.0.1:8080/a").unwrap(),
            ("127.0.0.1:8080".to_owned(), true)
        );
        assert!(target_of("http://localhost/a").unwrap().1);
        assert!(matches!(
            target_of("http://example.com/a"),
            Err(FetchError::Insecure(_))
        ));
        assert!(matches!(target_of("ftp://x/y"), Err(FetchError::Url(_))));
        assert!(matches!(target_of("not a url"), Err(FetchError::Url(_))));
    }

    #[test]
    fn redirect_locations_resolve() {
        let b = "https://a.example/x/y/file.tgz?q=1";
        assert_eq!(
            resolve(b, "https://b.example/z").unwrap(),
            "https://b.example/z"
        );
        assert_eq!(resolve(b, "/top").unwrap(), "https://a.example/top");
        assert_eq!(resolve(b, "//c.example/p").unwrap(), "https://c.example/p");
        assert_eq!(resolve(b, "other").unwrap(), "https://a.example/x/y/other");
    }

    #[test]
    fn hashes() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_sha256(&sha256_bytes(b"")));
        assert!(!is_sha256("abc"));
    }
}
