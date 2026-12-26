//! Signing in to a server: OAuth 2.1 in the person's own browser, with PKCE.
//! What comes back is kept in the keychain and goes to that server only.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::server::{parts, target};
use crate::wire::http_agent;

const ASK: Duration = Duration::from_secs(20);
/// How long the person may take.
const PERSON: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Token {
    access: String,
    #[serde(default)]
    refresh: String,
    /// Seconds since 1970; 0 when the server does not say.
    #[serde(default)]
    until: u64,
    /// The address of the server it is for.
    pub(crate) url: String,
    token_url: String,
    client_id: String,
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    basic: bool,
    resource: String,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Token {
    pub(crate) fn old(&self) -> bool {
        self.until != 0 && self.until < now() + 60
    }
    pub(crate) fn bearer(&self) -> String {
        self.access.clone()
    }
    pub(crate) fn can_refresh(&self) -> bool {
        !self.refresh.is_empty()
    }

    /// Gets a new one for one that is over. Blocks.
    pub(crate) fn refreshed(&self, plain: bool) -> Result<Self, String> {
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", &self.refresh),
            ("resource", &self.resource),
        ];
        let v = token(self, &form, plain)?;
        let mut next = self.clone();
        next.take(&v)?;
        Ok(next)
    }

    fn take(&mut self, v: &Value) -> Result<(), String> {
        let access = v["access_token"].as_str().filter(|t| !t.is_empty());
        access
            .ok_or("the sign-in gave no token")?
            .clone_into(&mut self.access);
        if !v["token_type"]
            .as_str()
            .unwrap_or("bearer")
            .eq_ignore_ascii_case("bearer")
        {
            return Err("the sign-in gave a token of a kind that is not known here".to_owned());
        }
        if let Some(r) = v["refresh_token"].as_str() {
            r.clone_into(&mut self.refresh);
        }
        self.until = v["expires_in"].as_u64().map_or(0, |s| now() + s);
        Ok(())
    }
}

fn encoded(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decoded(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(c) = b.get(i) {
        let hex = (*c == b'%')
            .then(|| {
                text.get(i + 1..i + 3)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
            })
            .flatten();
        if let Some(h) = hex {
            out.push(h);
            i += 3;
        } else {
            out.push(if *c == b'+' { b' ' } else { *c });
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn random() -> Result<String, String> {
    let mut b = [0_u8; 32];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}

fn read(r: ureq::http::Response<ureq::Body>) -> (u16, Value) {
    let status = r.status().as_u16();
    let mut text = Vec::new();
    let _ = r
        .into_body()
        .into_reader()
        .take(1024 * 1024)
        .read_to_end(&mut text);
    (status, serde_json::from_slice(&text).unwrap_or_default())
}

/// A description at an address, if there is one.
fn described(url: &str, plain: bool) -> Option<Value> {
    target(url, plain).ok()?;
    let q = http_agent(url)
        .get(url)
        .config()
        .timeout_global(Some(ASK))
        .build()
        .header("Accept", "application/json")
        .header("MCP-Protocol-Version", "2025-11-25");
    let (status, v) = read(q.call().ok()?);
    (status == 200 && v.is_object()).then_some(v)
}

fn token(t: &Token, form: &[(&str, &str)], plain: bool) -> Result<Value, String> {
    target(&t.token_url, plain)?;
    let mut form: Vec<(&str, &str)> = form.to_vec();
    if !t.basic {
        form.push(("client_id", &t.client_id));
        if !t.client_secret.is_empty() {
            form.push(("client_secret", &t.client_secret));
        }
    }
    let body: Vec<String> = form
        .iter()
        .map(|(k, v)| format!("{k}={}", encoded(v)))
        .collect();
    let mut q = http_agent(&t.token_url)
        .post(&t.token_url)
        .config()
        .timeout_global(Some(ASK))
        .build()
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded");
    if t.basic {
        let who = format!("{}:{}", encoded(&t.client_id), encoded(&t.client_secret));
        q = q.header("Authorization", format!("Basic {}", STANDARD.encode(who)));
    }
    let r = q
        .send(body.join("&"))
        .map_err(|e| format!("the sign-in cannot be reached: {e}"))?;
    let (status, v) = read(r);
    if (200..300).contains(&status) {
        return Ok(v);
    }
    let why = v["error_description"]
        .as_str()
        .or_else(|| v["error"].as_str())
        .unwrap_or("it did not say why");
    Err(format!("the sign-in was refused (HTTP {status}): {why}"))
}

/// A word of a `WWW-Authenticate` header.
fn word(header: &str, name: &str) -> Option<String> {
    let mut from = 0;
    let at = loop {
        let at = from + header.get(from..)?.find(&format!("{name}="))?;
        // `scope=` is no part of `other_scope=`.
        if at == 0 || header[..at].ends_with([' ', ',']) {
            break at;
        }
        from = at + 1;
    };
    let rest = &header[at + name.len() + 1..];
    let v = match rest.strip_prefix('"') {
        Some(r) => r.split('"').next(),
        None => rest.split([',', ' ']).next(),
    };
    v.filter(|v| !v.is_empty()).map(str::to_owned)
}

fn origin(url: &str) -> Option<String> {
    parts(url).map(|(s, h, _)| format!("{s}://{h}"))
}

/// Where the description of `kind` lies for an address, the most exact first.
fn places(url: &str, kinds: &[&str]) -> Vec<String> {
    let Some((scheme, host, path)) = parts(url) else {
        return Vec::new();
    };
    let path = path
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    let mut out = Vec::new();
    for k in kinds {
        out.push(format!("{scheme}://{host}/.well-known/{k}{path}"));
    }
    if !path.is_empty() && kinds.contains(&"openid-configuration") {
        out.push(format!(
            "{scheme}://{host}{path}/.well-known/openid-configuration"
        ));
    }
    out
}

/// What is needed to begin.
#[derive(Debug, Clone)]
pub(crate) struct Want {
    pub(crate) url: String,
    /// What the server said when it refused.
    pub(crate) header: String,
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) scopes: String,
    pub(crate) port: Option<u16>,
    pub(crate) plain: bool,
}

/// A sign-in that waits for the person.
#[derive(Debug)]
pub(crate) struct Begun {
    /// For the browser.
    pub(crate) url: String,
    /// Whose page that is.
    pub(crate) host: String,
    listener: TcpListener,
    state: String,
    issuer: String,
    says_issuer: bool,
    verifier: String,
    back: String,
    token: Token,
    plain: bool,
    pub(crate) stop: Arc<AtomicBool>,
}

/// Asks where one signs in and makes the address for the browser. Blocks.
pub(crate) fn begin(w: &Want) -> Result<Begun, String> {
    let protected = word(&w.header, "resource_metadata")
        .and_then(|u| described(&u, w.plain))
        .or_else(|| {
            places(&w.url, &["oauth-protected-resource"])
                .iter()
                .find_map(|u| described(u, w.plain))
        })
        .or_else(|| {
            let root = origin(&w.url)?;
            described(
                &format!("{root}/.well-known/oauth-protected-resource"),
                w.plain,
            )
        });
    let base = w
        .url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut resource = base.clone();
    if let Some(r) = protected.as_ref().and_then(|p| p["resource"].as_str()) {
        // A description of another server is none of this one.
        let same = origin(r) == origin(&base) && base.starts_with(r.trim_end_matches('/'));
        if !same {
            return Err(format!(
                "the server describes a sign-in for another address, {r}"
            ));
        }
        r.clone_into(&mut resource);
    }
    let mut issuer = protected
        .as_ref()
        .and_then(|p| p["authorization_servers"][0].as_str())
        .map(str::to_owned)
        .or_else(|| origin(&w.url))
        .ok_or("its address cannot be read")?;
    let about = places(
        &issuer,
        &["oauth-authorization-server", "openid-configuration"],
    )
    .iter()
    .find_map(|u| described(u, w.plain));
    if let Some(told) = about.as_ref().and_then(|a| a["issuer"].as_str())
        && told.trim_end_matches('/') != issuer.trim_end_matches('/')
    {
        if protected.is_some() {
            return Err(format!("the sign-in says that it is {told}, not {issuer}"));
        }
        told.clone_into(&mut issuer);
    }
    // Servers before the descriptions have three known places.
    let place = |key: &str, usual: &str| match &about {
        Some(a) => a[key].as_str().map(str::to_owned),
        None => origin(&w.url).map(|o| format!("{o}{usual}")),
    };
    let authorize = place("authorization_endpoint", "/authorize")
        .ok_or("it does not say where one signs in")?;
    let token_url =
        place("token_endpoint", "/token").ok_or("it does not say where one gets a token")?;
    target(&authorize, w.plain)?;
    target(&token_url, w.plain)?;
    let told = about.clone().unwrap_or_default();
    if let Some(ways) = told["code_challenge_methods_supported"].as_array()
        && !ways.iter().any(|m| m == "S256")
    {
        return Err("its sign-in cannot protect the answer (PKCE), so it is not used".to_owned());
    }
    let listener = TcpListener::bind(("127.0.0.1", w.port.unwrap_or(0)))
        .map_err(|e| format!("no port for the answer of the browser: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let back = format!("http://127.0.0.1:{port}/callback");
    let (mut client_id, mut client_secret) = (w.client_id.clone(), w.client_secret.clone());
    if client_id.is_empty() {
        let at = place("registration_endpoint", "/register").ok_or(
            "this server knows its clients by name: ask its owner for a client id and put it in below",
        )?;
        target(&at, w.plain)?;
        let ask = json!({
            "client_name": core_product::DISPLAY_NAME, "redirect_uris": [back],
            "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
            "token_endpoint_auth_method": "none", "application_type": "native",
        });
        let r = http_agent(&at)
            .post(&at)
            .config()
            .timeout_global(Some(ASK))
            .build()
            .header("Content-Type", "application/json")
            .send(ask.to_string())
            .map_err(|e| format!("the sign-in cannot be reached: {e}"))?;
        let (status, v) = read(r);
        let id = v["client_id"]
            .as_str()
            .filter(|_| (200..300).contains(&status));
        id.ok_or_else(|| format!("the server does not take us by itself (HTTP {status}): ask its owner for a client id"))?
            .clone_into(&mut client_id);
        v["client_secret"]
            .as_str()
            .unwrap_or_default()
            .clone_into(&mut client_secret);
    }
    let ways = told["token_endpoint_auth_methods_supported"].as_array();
    let basic = !client_secret.is_empty()
        && ways.is_some_and(|a| {
            a.iter().any(|m| m == "client_secret_basic")
                && !a.iter().any(|m| m == "client_secret_post")
        });
    let scopes = if w.scopes.is_empty() {
        word(&w.header, "scope").unwrap_or_else(|| {
            let all = protected
                .as_ref()
                .and_then(|p| p["scopes_supported"].as_array());
            let all: Vec<&str> = all
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            all.join(" ")
        })
    } else {
        w.scopes.clone()
    };
    let (state, verifier) = (random()?, random()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut query = vec![
        ("response_type", "code"),
        ("client_id", &client_id),
        ("redirect_uri", &back),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("resource", &resource),
    ];
    if !scopes.is_empty() {
        query.push(("scope", &scopes));
    }
    let query: Vec<String> = query
        .iter()
        .map(|(k, v)| format!("{k}={}", encoded(v)))
        .collect();
    let by = if authorize.contains('?') { '&' } else { '?' };
    Ok(Begun {
        url: format!("{authorize}{by}{}", query.join("&")),
        host: parts(&authorize)
            .map(|(_, h, _)| h.to_owned())
            .unwrap_or_default(),
        listener,
        issuer,
        says_issuer: told["authorization_response_iss_parameter_supported"] == true,
        token: Token {
            access: String::new(),
            refresh: String::new(),
            until: 0,
            url: w.url.clone(),
            token_url,
            client_id,
            client_secret,
            basic,
            resource,
        },
        state,
        verifier,
        back,
        plain: w.plain,
        stop: Arc::default(),
    })
}

fn page(s: &mut TcpStream, status: &str, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Sign-in</title><body style=\"font:16px system-ui;margin:4em;color:#444\">{text}"
    );
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

impl Begun {
    /// Waits for the browser to come back, and gets the token. Blocks.
    pub(crate) fn finish(mut self) -> Result<Token, String> {
        self.listener
            .set_nonblocking(true)
            .map_err(|e| e.to_string())?;
        let end = Instant::now() + PERSON;
        let code = loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err("the sign-in was given up".to_owned());
            }
            if Instant::now() > end {
                return Err("nobody signed in within ten minutes".to_owned());
            }
            let Ok((mut s, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(150));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = Vec::new();
            let mut part = [0_u8; 4096];
            while !buf.contains(&b'\n') && buf.len() < 64 * 1024 {
                match s.read(&mut part) {
                    Ok(n) if n > 0 => buf.extend_from_slice(part.get(..n).unwrap_or_default()),
                    _ => break,
                }
            }
            let text = String::from_utf8_lossy(&buf).into_owned();
            let line = text.lines().next().unwrap_or_default();
            let path = line.split(' ').nth(1).unwrap_or_default();
            let Some(query) = path.strip_prefix("/callback?") else {
                page(&mut s, "404 Not Found", "Nothing is here.");
                continue;
            };
            match self.came(query) {
                // Not ours: whoever sent it does not end the wait.
                None => page(
                    &mut s,
                    "400 Bad Request",
                    "This does not belong to a sign-in that was begun here.",
                ),
                Some(Ok(code)) => {
                    page(
                        &mut s,
                        "200 OK",
                        "You are signed in. You can close this page and go back.",
                    );
                    break code;
                }
                Some(Err(e)) => {
                    page(
                        &mut s,
                        "200 OK",
                        "The sign-in did not work. Go back to see why.",
                    );
                    return Err(e);
                }
            }
        };
        let form = [
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &self.back),
            ("code_verifier", &self.verifier),
            ("resource", &self.token.resource),
        ];
        let v = token(&self.token, &form, self.plain)?;
        self.token.take(&v)?;
        Ok(self.token)
    }

    /// The answer of the browser. None when it is not for us.
    fn came(&self, query: &str) -> Option<Result<String, String>> {
        let get = |name: &str| {
            query.split('&').find_map(|p| {
                let (k, v) = p.split_once('=')?;
                (k == name).then(|| decoded(v))
            })
        };
        if get("state").as_deref() != Some(&self.state) {
            return None;
        }
        // An answer of another issuer is a mix-up.
        match get("iss") {
            Some(i) if i.trim_end_matches('/') != self.issuer.trim_end_matches('/') => {
                return Some(Err(
                    "the answer came from another sign-in than the one begun".to_owned(),
                ));
            }
            None if self.says_issuer => {
                return Some(Err(
                    "the answer does not say from which sign-in it is".to_owned()
                ));
            }
            _ => {}
        }
        if let Some(e) = get("error") {
            let why = get("error_description").unwrap_or(e);
            return Some(Err(format!("the sign-in was refused: {why}")));
        }
        Some(get("code").ok_or_else(|| "the sign-in gave no code".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_refusal_says_where_to_go() {
        let h = r#"Bearer error="invalid_token", resource_metadata="https://a.example/.well-known/x", other_scope="no", scope="read write""#;
        assert_eq!(
            word(h, "resource_metadata").unwrap(),
            "https://a.example/.well-known/x"
        );
        assert_eq!(word(h, "scope").unwrap(), "read write");
        assert_eq!(word("Bearer realm=x", "scope"), None);
        assert_eq!(
            places(
                "https://a.example/t/1/",
                &["oauth-authorization-server", "openid-configuration"]
            ),
            [
                "https://a.example/.well-known/oauth-authorization-server/t/1",
                "https://a.example/.well-known/openid-configuration/t/1",
                "https://a.example/t/1/.well-known/openid-configuration",
            ]
        );
    }

    #[test]
    fn text_goes_through_an_address() {
        let t = "a b&c=ü/";
        assert_eq!(decoded(&encoded(t)), t);
        assert_eq!(decoded("a+b%2"), "a b%2");
    }
}
