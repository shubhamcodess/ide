//! SSH keys on this computer. Only names and the public half are looked at; a
//! private key is never read or copied, git's own ssh uses it from its place.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

/// A key found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// The private key's file.
    pub path: String,
    /// Servers that `~/.ssh/config` uses it for.
    pub hosts: Vec<String>,
    /// Whether the public half lies beside it.
    pub public: bool,
}

/// The person's home folder.
pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The keys of `<home>/.ssh`: those its config names, then every other file
/// with a public half.
#[must_use]
pub fn found(home: &Path) -> Vec<Found> {
    let dir = home.join(".ssh");
    let mut out: Vec<Found> = Vec::new();
    let mut add = |path: PathBuf, hosts: &[String]| {
        if !path.is_file() {
            return;
        }
        let text = path.to_string_lossy().into_owned();
        if let Some(f) = out.iter_mut().find(|f| f.path == text) {
            f.hosts.extend(hosts.iter().cloned());
            f.hosts.sort();
            f.hosts.dedup();
        } else {
            out.push(Found {
                public: path.with_file_name(public_name(&path)).is_file(),
                path: text,
                hosts: hosts.to_vec(),
            });
        }
    };
    let config = std::fs::read_to_string(dir.join("config")).unwrap_or_default();
    let mut hosts: Vec<String> = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        let Some((word, rest)) = line.split_once(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        let rest = rest.trim().trim_start_matches('=').trim();
        match word.to_ascii_lowercase().as_str() {
            "host" => {
                hosts = rest
                    .split_whitespace()
                    .filter(|h| !h.contains(['*', '?', '!']))
                    .map(str::to_owned)
                    .collect();
            }
            "hostname" => hosts.push(rest.to_ascii_lowercase()),
            "identityfile" => {
                let p = rest.trim_matches('"');
                let p = p
                    .strip_prefix("~/")
                    .or_else(|| p.strip_prefix("%d/"))
                    .map_or_else(|| PathBuf::from(p), |r| home.join(r));
                add(p, &hosts);
            }
            _ => {}
        }
    }
    let mut rest: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "pub"))
        .map(|p| p.with_extension(""))
        .collect();
    rest.sort();
    for p in rest {
        add(p, &[]);
    }
    out
}

/// `<key>.pub`.
pub(crate) fn public_name(key: &Path) -> String {
    format!(
        "{}.pub",
        key.file_name().unwrap_or_default().to_string_lossy()
    )
}

/// Whether the server knows the key: its login there, or ssh's words.
pub(crate) fn greet(path: &str, server: &str) -> Result<String, String> {
    if !host_github::cli::is_server(server) {
        return Err(format!("`{server}` is not a server name"));
    }
    let out = Command::new("ssh")
        .args(["-T", "-i", path])
        .args([
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
        ])
        .arg(format!("git@{server}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run ssh: {e}"))?;
    let said =
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    login(&said).ok_or_else(|| said.trim().to_owned())
}

fn login(said: &str) -> Option<String> {
    let rest = said.split_once("Hi ")?.1;
    Some(rest.split_once('!')?.0.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_from_the_config_and_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join(".ssh");
        std::fs::create_dir(&d).unwrap();
        for f in [
            "work",
            "work.pub",
            "id_ed25519",
            "id_ed25519.pub",
            "known_hosts",
            "lonely",
        ] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        std::fs::write(
            d.join("config"),
            "Host *\n  IdentityFile ~/.ssh/lonely\nHost gh-work\n  HostName GitHub.com\n  IdentityFile = \"~/.ssh/work\"\n  IdentityFile ~/.ssh/missing\n",
        )
        .unwrap();
        let got: Vec<_> = found(t.path())
            .into_iter()
            .map(|f| {
                (
                    Path::new(&f.path)
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    f.hosts.join(" "),
                    f.public,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("lonely".to_owned(), String::new(), false),
                ("work".to_owned(), "gh-work github.com".to_owned(), true),
                ("id_ed25519".to_owned(), String::new(), true),
            ]
        );
        assert_eq!(
            login("Hi ann! You've successfully authenticated").as_deref(),
            Some("ann")
        );
        assert_eq!(login("git@h: Permission denied (publickey)."), None);
    }
}
