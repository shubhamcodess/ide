//! The GitHub CLI, when it is installed: its sign-ins, reused when the person
//! says so (ADR-0042).

use std::path::PathBuf;
use std::process::{Command, Stdio};

use core_secrets::Secret;
use yaml_rust2::{Yaml, YamlLoader};

/// The program, also where a desktop app's short PATH does not look.
#[must_use]
pub fn find() -> Option<PathBuf> {
    let name = if cfg!(windows) { "gh.exe" } else { "gh" };
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from))
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// An account that the GitHub CLI is signed in with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Account {
    /// Server.
    pub server: String,
    /// Login.
    pub login: String,
    /// The one `gh` uses now.
    pub active: bool,
}

/// Whether a text can be a server's name (and is no option).
#[must_use]
pub fn is_server(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['-', '.'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
}

/// The accounts of `gh`, and when its list of them was last written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Accounts {
    /// Every account of every server.
    pub list: Vec<Account>,
    /// Milliseconds since 1970: a sign-in writes the list, also when the
    /// account was there before.
    pub changed: u64,
}

/// Where `gh` keeps its settings, by its own rules.
fn settings() -> Option<PathBuf> {
    let var = |n: &str| {
        std::env::var_os(n)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    var("GH_CONFIG_DIR")
        .or_else(|| var("XDG_CONFIG_HOME").map(|d| d.join("gh")))
        .or_else(|| {
            if cfg!(windows) {
                var("APPDATA").map(|d| d.join("GitHub CLI"))
            } else {
                var("HOME").map(|d| d.join(".config/gh"))
            }
        })
}

/// The accounts of `gh`, read from its own list. `gh auth status` would ask
/// every server first, which takes long and fails without a network.
#[must_use]
pub fn accounts() -> Accounts {
    let Some(file) = settings().map(|d| d.join("hosts.yml")) else {
        return Accounts::default();
    };
    let changed = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0));
    Accounts {
        list: std::fs::read_to_string(&file)
            .map(|t| read(&t))
            .unwrap_or_default(),
        changed,
    }
}

/// Only names are taken: a token that `gh` keeps in the file is passed over.
fn read(text: &str) -> Vec<Account> {
    let Ok(docs) = YamlLoader::load_from_str(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (server, at) in docs.first().and_then(Yaml::as_hash).into_iter().flatten() {
        let Some(server) = server.as_str().filter(|s| is_server(s)) else {
            continue;
        };
        let active = at["user"].as_str();
        let mut logins: Vec<&str> = at["users"]
            .as_hash()
            .into_iter()
            .flatten()
            .filter_map(|(k, _)| k.as_str())
            .collect();
        // Before it knew several accounts, `gh` named only one.
        if let Some(a) = active
            && !logins.contains(&a)
        {
            logins.push(a);
        }
        out.extend(logins.into_iter().map(|l| Account {
            server: server.to_owned(),
            login: l.to_owned(),
            active: active == Some(l),
        }));
    }
    out
}

/// The token of an account of `gh` (its active one when no login is given).
///
/// # Errors
/// In words: not installed, or not signed in there.
pub fn token(server: &str, login: Option<&str>) -> Result<Secret, String> {
    if !is_server(server) {
        return Err(format!("`{server}` is not a server name"));
    }
    let gh = find().ok_or("the GitHub CLI (gh) is not installed")?;
    let mut cmd = Command::new(gh);
    cmd.args(["auth", "token", "--hostname", server]);
    if let Some(l) = login {
        if l.starts_with('-') {
            return Err(format!("`{l}` is not an account"));
        }
        cmd.args(["--user", l]);
    }
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run the GitHub CLI: {e}"))?;
    let token = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || token.is_empty() {
        return Err(format!("the GitHub CLI is not signed in to {server}"));
    }
    Ok(Secret::new(token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_read_from_its_words() {
        let a = read(
            "github.com:\n    users:\n        ann:\n        ann-work:\n            oauth_token: x\n    git_protocol: https\n    user: ann\ngit.corp.example:\n    user: bo\n    oauth_token: x\n",
        );
        let got: Vec<_> = a
            .iter()
            .map(|a| (a.server.as_str(), a.login.as_str(), a.active))
            .collect();
        assert_eq!(
            got,
            [
                ("github.com", "ann", true),
                ("github.com", "ann-work", false),
                ("git.corp.example", "bo", true)
            ]
        );
        assert!(!is_server("--help") && is_server("git.corp.example"));
    }
}
