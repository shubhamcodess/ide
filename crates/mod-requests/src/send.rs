//! Sends a request that is ready, and tells what came back.

use std::io::Read;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ureq::ResponseExt;

use crate::model::{Body, Pair, Request};

/// An answer larger than this is cut, and says so.
const ANSWER_KEPT: usize = 4 * 1024 * 1024;
/// Files of one form together.
const FILES_AT_MOST: u64 = 100 * 1024 * 1024;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c
            .iter()
            .chain([&0, &0])
            .take(3)
            .fold(0_u32, |a, b| (a << 8) | u32::from(*b));
        for i in 0..4 {
            if i <= c.len() {
                let at = usize::try_from((n >> (18 - 6 * i)) & 63).unwrap_or(0);
                out.push(char::from(B64[at]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A value of a form, where a space is a plus.
fn form(text: &str) -> String {
    crate::model::encoded(text, true).replace("%20", "+")
}

fn quoted(name: &str) -> String {
    name.replace('"', "%22").replace(['\r', '\n'], " ")
}

/// The bytes of a body and the type they are, if it has any.
fn body(b: &Body) -> Result<Option<(Vec<u8>, String)>, String> {
    let on = || b.fields.iter().filter(|p| p.on && !p.name.is_empty());
    let text =
        |kind: &str| (!b.text.is_empty()).then(|| (b.text.clone().into_bytes(), kind.to_owned()));
    Ok(match b.kind.as_str() {
        "json" => text("application/json"),
        "xml" => text("application/xml"),
        "text" => text("text/plain; charset=utf-8"),
        "form" => {
            let all: Vec<String> = on()
                .map(|p| format!("{}={}", form(&p.name), form(&p.value)))
                .collect();
            Some((
                all.join("&").into_bytes(),
                "application/x-www-form-urlencoded".to_owned(),
            ))
        }
        "files" => {
            let mark = format!(
                "----part{:x}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            );
            let mut out = Vec::new();
            for p in on() {
                part(&mut out, &mark, p)?;
            }
            out.extend_from_slice(format!("--{mark}--\r\n").as_bytes());
            Some((out, format!("multipart/form-data; boundary={mark}")))
        }
        "file" if !b.text.is_empty() => {
            let path = std::path::Path::new(&b.text);
            let said = |e: std::io::Error| format!("The file {} cannot be read: {e}", b.text);
            if std::fs::metadata(path).map_err(said)?.len() > FILES_AT_MOST {
                return Err("The file is larger than 100 MB.".to_owned());
            }
            let kind = match path.extension().and_then(|e| e.to_str()) {
                Some("json") => "application/json",
                Some("xml") => "application/xml",
                Some("txt") => "text/plain; charset=utf-8",
                _ => "application/octet-stream",
            };
            Some((std::fs::read(path).map_err(said)?, kind.to_owned()))
        }
        _ => None,
    })
}

fn part(out: &mut Vec<u8>, mark: &str, p: &Pair) -> Result<(), String> {
    let name = quoted(&p.name);
    if p.kind.contains(['\r', '\n']) {
        return Err(format!(
            "The type of {name} has characters that cannot be sent."
        ));
    }
    let head = format!("--{mark}\r\nContent-Disposition: form-data; name=\"{name}\"");
    if p.file {
        let path = std::path::Path::new(&p.value);
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let shown = file.clone().unwrap_or_else(|| p.value.clone());
        let size = std::fs::metadata(path)
            .map_err(|e| format!("The file {shown} cannot be read: {e}"))?
            .len();
        let now = u64::try_from(out.len()).unwrap_or(u64::MAX);
        if size.saturating_add(now) > FILES_AT_MOST {
            return Err("The files are larger than 100 MB together.".to_owned());
        }
        let bytes =
            std::fs::read(path).map_err(|e| format!("The file {shown} cannot be read: {e}"))?;
        out.extend_from_slice(
            format!(
                "{head}; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
                quoted(&shown),
                if p.kind.is_empty() {
                    "application/octet-stream"
                } else {
                    &p.kind
                }
            )
            .as_bytes(),
        );
        out.extend_from_slice(&bytes);
    } else {
        let kind = if p.kind.is_empty() {
            String::new()
        } else {
            format!("\r\nContent-Type: {}", p.kind)
        };
        out.extend_from_slice(format!("{head}{kind}\r\n\r\n{}", p.value).as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    Ok(())
}

/// Host and port of an address.
///
/// # Errors
/// An address that is none.
pub fn target(url: &str) -> Result<(String, u16), String> {
    let u: ureq::http::Uri = url
        .parse()
        .map_err(|_| format!("This is no address: {url}"))?;
    let secure = match u.scheme_str() {
        Some("http") => false,
        Some("https") => true,
        _ => return Err("The address begins with http:// or https://.".to_owned()),
    };
    let host = u.host().filter(|h| !h.is_empty());
    let host = host.ok_or_else(|| format!("This address names no server: {url}"))?;
    let port = u.port_u16().unwrap_or(if secure { 443 } else { 80 });
    Ok((host.to_owned(), port))
}

fn words(e: ureq::Error, host: &str, port: u16) -> String {
    use std::io::ErrorKind;
    match e {
        ureq::Error::Io(e) if e.kind() == ErrorKind::ConnectionRefused => {
            format!("Nothing answers at {host}:{port}.")
        }
        ureq::Error::Io(e) if e.kind() == ErrorKind::ConnectionReset => {
            format!("{host}:{port} closed the connection without an answer.")
        }
        ureq::Error::HostNotFound => format!("No server is called {host}."),
        ureq::Error::Timeout(_) => format!("{host}:{port} could not be reached in time."),
        ureq::Error::TooManyRedirects => {
            "It is sent on from address to address without end.".to_owned()
        }
        e => e.to_string(),
    }
}

/// To reach a server takes this long at most, however long its answer may take.
const REACHED_WITHIN: Duration = Duration::from_secs(30);

/// What sends a request; shutting it down ends the request at once. It has no
/// limit for the answer: who asks knows how long that may take.
///
/// # Errors
/// An address that is none.
pub fn agent(r: &Request) -> Result<ureq::Agent, String> {
    let (host, _) = target(&r.url)?;
    let here = matches!(
        host.as_str(),
        "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]"
    );
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    Ok(ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(if here {
            None
        } else {
            ureq::Proxy::try_from_env()
        })
        .http_status_as_error(false)
        .max_redirects(if r.follow { 10 } else { 0 })
        .allow_non_standard_methods(true)
        .timeout_resolve(Some(REACHED_WITHIN))
        .timeout_connect(Some(REACHED_WITHIN))
        .build()
        .new_agent())
}

/// Sends it and waits for the answer. Blocks.
///
/// # Errors
/// Why there is no answer, in words.
pub fn send(r: &Request, agent: &ureq::Agent) -> Result<Value, String> {
    let (host, port) = target(&r.url)?;
    let has = |n: &str| {
        r.headers
            .iter()
            .any(|p| p.on && p.name.eq_ignore_ascii_case(n))
    };
    let mut url = r.url.clone();
    let mut headers: Vec<(String, String)> = r
        .headers
        .iter()
        .filter(|p| p.on && !p.name.is_empty())
        .map(|p| (p.name.clone(), p.value.trim().to_owned()))
        .collect();
    let a = &r.auth;
    match a.kind.as_str() {
        "bearer" if !a.secret.is_empty() && !has("Authorization") => {
            headers.push(("Authorization".to_owned(), format!("Bearer {}", a.secret)));
        }
        "basic" if !has("Authorization") => {
            let both = base64(format!("{}:{}", a.user, a.secret).as_bytes());
            headers.push(("Authorization".to_owned(), format!("Basic {both}")));
        }
        "key" if !a.name.is_empty() && a.query => {
            let own = url.split('#').next().unwrap_or_default();
            url = format!(
                "{own}{}{}={}",
                if own.contains('?') { '&' } else { '?' },
                crate::model::encoded(&a.name, true),
                crate::model::encoded(&a.secret, true)
            );
        }
        "key" if !a.name.is_empty() => headers.push((a.name.clone(), a.secret.clone())),
        _ => {}
    }
    let with = body(&r.body)?;
    if let Some((_, kind)) = &with
        && !has("Content-Type")
    {
        headers.push(("Content-Type".to_owned(), kind.clone()));
    }
    let mut b = ureq::http::Request::builder()
        .method(r.method.trim().to_uppercase().as_str())
        .uri(&url);
    for (k, v) in &headers {
        if ureq::http::HeaderName::from_bytes(k.as_bytes()).is_err() {
            return Err(format!("“{k}” cannot be the name of a header."));
        }
        if ureq::http::HeaderValue::from_str(v).is_err() {
            return Err(format!(
                "The value of the header {k} has characters that cannot be sent."
            ));
        }
        b = b.header(k, v);
    }
    let began = Instant::now();
    let answer = match with {
        Some((bytes, _)) => agent.run(b.body(bytes).map_err(|e| e.to_string())?),
        None => agent.run(b.body(()).map_err(|e| e.to_string())?),
    }
    .map_err(|e| words(e, &host, port))?;
    let status = answer.status();
    let first_ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    // Where it was sent on to, if it was.
    let asked: Option<ureq::http::Uri> = url.parse().ok();
    let went = Some(answer.get_uri())
        .filter(|u| asked.as_ref() != Some(*u))
        .map(ToString::to_string);
    let got: Vec<Value> = answer
        .headers()
        .iter()
        .map(|(k, v)| json!([k.as_str(), String::from_utf8_lossy(v.as_bytes())]))
        .collect();
    let mut bytes = Vec::new();
    let most = u64::try_from(ANSWER_KEPT).unwrap_or(u64::MAX) + 1;
    answer
        .into_body()
        .into_reader()
        .take(most)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("The answer broke off: {e}"))?;
    let cut = bytes.len() > ANSWER_KEPT;
    bytes.truncate(ANSWER_KEPT);
    let size = bytes.len();
    let text = match String::from_utf8(bytes) {
        Ok(t) => Some(t),
        // Cut in the middle of a letter, it is still text.
        Err(e) if cut && e.utf8_error().valid_up_to() + 4 > size => {
            Some(String::from_utf8_lossy(e.as_bytes()).into_owned())
        }
        Err(_) => None,
    };
    Ok(json!({
        "status": status.as_u16(), "reason": status.canonical_reason(),
        "headers": got, "went": went, "cut": cut, "binary": text.is_none(),
        "bytes": size, "body": text.unwrap_or_default(),
        "ms": u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
        "first_ms": first_ms,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn base64_as_it_is_written() {
        for (a, b) in [
            ("", ""),
            ("a", "YQ=="),
            ("ab", "YWI="),
            ("abc", "YWJj"),
            ("me:s3c", "bWU6czNj"),
        ] {
            assert_eq!(base64(a.as_bytes()), b);
        }
    }
    #[test]
    fn addresses_name_a_server() {
        assert_eq!(target("https://a.b/x").unwrap(), ("a.b".to_owned(), 443));
        assert_eq!(target("http://localhost:81").unwrap().1, 81);
        assert!(target("ftp://a").is_err() && target("http://").is_err());
    }
}
