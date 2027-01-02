//! Why an agent is silent (ADR-0096).
//!
//! A vendor's program that cannot reach its server tries again by itself for
//! minutes and tells its client nothing. So while a turn is silent we look
//! ourselves whether the server can be reached: the name is looked up and a
//! connection is opened, nothing is sent. The address is the vendor's, or the
//! one the person or their organisation set for the program, which is also why
//! a fresh sign-in may change nothing: the file that sets it is named.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::kinds::Vendor;

/// The variable that sends Claude Code to another server.
const CLAUDE_URL: &str = "ANTHROPIC_BASE_URL";
/// With one of these its server is a cloud's, which only the program knows.
const CLAUDE_CLOUDS: [&str; 3] = [
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];
const PROXIES: [&str; 4] = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"];
const PATIENCE: Duration = Duration::from_secs(5);

/// Where a program sends its questions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Address {
    /// The server's name.
    pub host: String,
    #[serde(skip)]
    port: u16,
    /// The settings file that sends it there; none for the vendor's own.
    pub from: Option<PathBuf>,
}

impl Address {
    /// That of a connection of one's own; none where a proxy stands between.
    pub(crate) fn of(url: &str) -> Option<Self> {
        let (host, port) = split(url)?;
        let proxied = PROXIES
            .iter()
            .any(|k| std::env::var(k).is_ok_and(|v| !v.is_empty()));
        (!proxied || core_fetch::is_loopback(&host)).then_some(Self {
            host,
            port,
            from: None,
        })
    }
}

/// Host and port of `https://host:port/path`.
pub(crate) fn split(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let place = rest.split(['/', '?', '#']).next()?;
    // Never a name or password in front.
    let place = place.rsplit('@').next()?;
    let usual = if scheme.eq_ignore_ascii_case("http") {
        80
    } else {
        443
    };
    let (host, port) = if let Some(v6) = place.strip_prefix('[') {
        let (host, rest) = v6.split_once(']')?;
        (host, rest.strip_prefix(':').and_then(|p| p.parse().ok()))
    } else {
        match place.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().ok()),
            None => (place, None),
        }
    };
    (!host.is_empty()).then(|| (host.to_owned(), port.unwrap_or(usual)))
}

/// The settings files of Claude Code, the strongest first.
fn claude_files(home: Option<&Path>, root: Option<&Path>) -> Vec<PathBuf> {
    let managed = if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode/managed-settings.json"
    } else if cfg!(windows) {
        r"C:\Program Files\ClaudeCode\managed-settings.json"
    } else {
        "/etc/claude-code/managed-settings.json"
    };
    let mut out = vec![PathBuf::from(managed)];
    if let Some(r) = root {
        out.push(r.join(".claude/settings.local.json"));
        out.push(r.join(".claude/settings.json"));
    }
    out.extend(home.map(|h| h.join("settings.json")));
    out
}

pub(crate) fn user_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// The address a program uses for a folder, as far as it can be known from
/// outside. None when it goes through a proxy or to a server we cannot name.
#[must_use]
pub fn address(
    vendor: Vendor,
    env: &BTreeMap<String, String>,
    root: Option<&Path>,
) -> Option<Address> {
    let own = |k: &str| {
        env.get(k)
            .cloned()
            .or_else(|| std::env::var(k).ok())
            .filter(|v| !v.is_empty())
    };
    let host = match vendor {
        Vendor::Claude => "api.anthropic.com",
        Vendor::Copilot => "api.githubcopilot.com",
        // Codex takes its server from a file of its own; others are unknown.
        Vendor::Codex | Vendor::Bob | Vendor::Other => return None,
    };
    let mut found = Address {
        host: host.to_owned(),
        port: 443,
        from: None,
    };
    let mut proxied = PROXIES.iter().any(|k| own(k).is_some());
    if vendor == Vendor::Claude {
        let home = own("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| user_home().map(|h| h.join(".claude")));
        let mut url = None;
        let mut cloud = CLAUDE_CLOUDS.iter().any(|k| own(k).is_some());
        for file in claude_files(home.as_deref(), root) {
            let Some(said) = std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            else {
                continue;
            };
            let has = |k: &str| {
                said.pointer(&format!("/env/{k}"))
                    .and_then(Value::as_str)
                    .filter(|v| !v.is_empty())
            };
            cloud |= CLAUDE_CLOUDS.iter().any(|k| has(k).is_some());
            proxied |= PROXIES.iter().any(|k| has(k).is_some());
            if url.is_none() {
                url = has(CLAUDE_URL).map(|u| (u.to_owned(), Some(file.clone())));
            }
        }
        if cloud {
            return None;
        }
        if let Some((u, from)) = url.or_else(|| own(CLAUDE_URL).map(|u| (u, None))) {
            let (host, port) = split(&u)?;
            found = Address { host, port, from };
        }
    }
    (!proxied).then_some(found)
}

/// Why a server cannot be reached; none when it can.
pub async fn trouble(at: &Address) -> Option<&'static str> {
    let place = (at.host.as_str(), at.port);
    let found = tokio::time::timeout(PATIENCE, tokio::net::lookup_host(place)).await;
    if !matches!(found, Ok(Ok(_))) {
        return Some("unknown_name");
    }
    match tokio::time::timeout(PATIENCE, tokio::net::TcpStream::connect(place)).await {
        Ok(Ok(_)) => None,
        _ => Some("no_answer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_split() {
        assert_eq!(split("https://a.b/c"), Some(("a.b".into(), 443)));
        assert_eq!(split("http://u:p@a:81/x?y"), Some(("a".into(), 81)));
        assert_eq!(split("https://[::1]:9"), Some(("::1".into(), 9)));
        assert_eq!(split("nothing"), None);
    }

    #[test]
    fn a_settings_file_sends_it_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let env = BTreeMap::from([(
            "CLAUDE_CONFIG_DIR".to_owned(),
            dir.path().to_string_lossy().into_owned(),
        )]);
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            r#"{"env":{"ANTHROPIC_BASE_URL":"https://ai.example.test/v1"}}"#,
        )
        .unwrap();
        let root = dir.path().join("p");
        let said = address(Vendor::Claude, &env, Some(&root));
        // A proxy of the machine that runs this hides every address.
        if let Some(a) = said {
            assert_eq!(a.host, "ai.example.test");
            assert_eq!(a.from.as_deref(), Some(file.as_path()));
        }
        // The project's own file is stronger.
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        std::fs::write(
            root.join(".claude/settings.json"),
            r#"{"env":{"CLAUDE_CODE_USE_BEDROCK":"1"}}"#,
        )
        .unwrap();
        assert_eq!(address(Vendor::Claude, &env, Some(&root)), None);
        assert_eq!(address(Vendor::Other, &env, None), None);
    }

    #[tokio::test]
    async fn a_closed_door_is_told() {
        let open = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = open.local_addr().unwrap().port();
        let at = Address {
            host: "127.0.0.1".into(),
            port,
            from: None,
        };
        assert_eq!(trouble(&at).await, None);
        drop(open);
        assert_eq!(trouble(&at).await, Some("no_answer"));
    }
}
