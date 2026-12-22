//! The GitHub CLI, when it is installed: its sign-ins, reused when the person
//! says so (ADR-0042).

use std::path::PathBuf;
use std::process::{Command, Stdio};

use core_secrets::Secret;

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

/// The accounts of `gh`; none when it is not installed.
#[must_use]
pub fn accounts() -> Vec<Account> {
    let Some(gh) = find() else { return Vec::new() };
    Command::new(gh)
        .args(["auth", "status"])
        .stdin(Stdio::null())
        .output()
        .map(|o| {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            read(&text)
        })
        .unwrap_or_default()
}

fn read(text: &str) -> Vec<Account> {
    let mut out: Vec<Account> = Vec::new();
    for l in text.lines() {
        if let Some((_, rest)) = l.split_once("Logged in to ") {
            // "github.com account NAME (keyring)"; older: "github.com as NAME (…)".
            let mut w = rest.split_whitespace();
            if let (Some(server), Some("account" | "as"), Some(login)) =
                (w.next(), w.next(), w.next())
            {
                out.push(Account {
                    server: server.to_owned(),
                    login: login.to_owned(),
                    active: true,
                });
            }
        } else if l.contains("Active account: false")
            && let Some(a) = out.last_mut()
        {
            a.active = false;
        }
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
            "github.com\n  ✓ Logged in to github.com account ann (keyring)\n  - Active account: true\n\n  ✓ Logged in to github.com account ann-work (keyring)\n  - Active account: false\ngit.corp.example\n  ✓ Logged in to git.corp.example as bo (oauth_token)\n",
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
