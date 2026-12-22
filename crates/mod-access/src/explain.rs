//! A refusal in words, with what repairs it.

use host_github::HostError;
use serde_json::{Value, json};

/// Why access was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// No key was sent.
    SignIn,
    /// The key was not accepted.
    Expired,
    /// The organisation wants single sign-on for the key.
    Sso,
    /// The key may not do this.
    Right,
    /// Changing workflow files needs a right of its own.
    Workflow,
    /// Not found, or not visible to this account: GitHub does not say which.
    Unseen,
    /// The server does not know the SSH key.
    Ssh,
    /// This computer has never talked to the server over SSH, or it changed.
    Server,
}

impl Why {
    fn name(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::Expired => "expired",
            Self::Sso => "sso",
            Self::Right => "right",
            Self::Workflow => "workflow",
            Self::Unseen => "unseen",
            Self::Ssh => "ssh",
            Self::Server => "server",
        }
    }
}

/// Reads git's (or ssh's) words. `None`: the failure is not about access.
#[must_use]
pub fn read(text: &str, has_key: bool) -> Option<Why> {
    let t = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    Some(
        if has(&[
            "host key verification failed",
            "remote host identification has changed",
        ]) {
            Why::Server
        } else if has(&[
            "permission denied (publickey",
            "no supported authentication methods",
        ]) {
            Why::Ssh
        } else if has(&["saml sso", "enforced saml", "enabled or enforced saml"]) {
            Why::Sso
        } else if t.contains("refusing to allow") && t.contains("workflow") {
            Why::Workflow
        } else if has(&[
            "write access to repository not granted",
            "resource not accessible by",
        ]) || t.contains("permission to ") && t.contains(" denied to ")
        {
            Why::Right
        } else if has(&[
            "could not read username",
            "could not read password",
            "authentication failed",
            "invalid username or password",
            "invalid username or token",
            "bad credentials",
            "terminal prompts disabled",
        ]) {
            if has_key { Why::Expired } else { Why::SignIn }
        } else if t.contains("repository not found")
            || t.contains("repository '") && t.contains("' not found")
        {
            Why::Unseen
        } else if t.contains("the requested url returned error: 403") {
            Why::Right
        } else {
            return None;
        },
    )
}

/// The first web address in git's words, such as a push names it.
pub fn address(text: &str) -> Option<String> {
    text.split(['\'', '"', ' ', '\n', '\t'])
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| w.trim_end_matches(['.', ',', ':', ')', '/']).to_owned())
}

/// The address GitHub gives for single sign-on, inside its own words.
fn sso_url(text: &str, server: &str) -> Option<String> {
    let start = format!("https://{server}/");
    text.split_whitespace()
        .find(|w| w.starts_with(&start) && w.contains("/sso"))
        .map(|w| w.trim_end_matches(['.', ',', ')']).to_owned())
}

/// What is known where the refusal happened.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// Server.
    pub server: String,
    /// `owner/name`.
    pub repo: Option<String>,
    /// Name of the key that was used.
    pub key: Option<String>,
    /// Its id.
    pub key_id: Option<String>,
    /// Its kind.
    pub kind: Option<String>,
    /// Whether other keys of this server exist.
    pub others: bool,
    /// Over SSH.
    pub ssh: bool,
    /// The right that was missing, in GitHub's words.
    pub accepted: Option<String>,
    /// Where single sign-on is given.
    pub sso: Option<String>,
}

fn repair(id: &str, label: &str) -> Value {
    json!({ "id": id, "label": label })
}

fn page(label: &str, url: &str) -> Value {
    json!({ "id": "page", "label": label, "url": url })
}

/// `{blocked: "access", reason, message, repairs, …}`.
#[must_use]
pub fn answer(why: Why, s: &Scene, text: &str) -> Value {
    let repo = s.repo.as_deref().unwrap_or("this repository");
    let owner = s.repo.as_deref().and_then(|r| r.split('/').next());
    let key = s.key.as_deref().unwrap_or("your own git sign-in");
    let server = &s.server;
    let settings = match s.kind.as_deref() {
        Some("app") => format!("https://{server}/settings/installations"),
        _ => format!("https://{server}/settings/tokens"),
    };
    let mut repairs = Vec::new();
    let message = match why {
        Why::SignIn => {
            repairs.push(repair("sign_in", "Sign in"));
            format!("{server} asks who you are, and no key is set for {repo}.")
        }
        Why::Expired => {
            if s.key.is_some() {
                repairs.push(repair("renew", "Renew the key"));
                format!("{server} no longer accepts {key}: it ended or was taken back.")
            } else {
                format!("{server} does not accept this key: mistyped, ended or taken back.")
            }
        }
        Why::Sso => {
            if let Some(url) = s.sso.clone().or_else(|| sso_url(text, server)) {
                repairs.push(page("Authorise", &url));
            } else {
                repairs.push(page("Open its settings", &settings));
            }
            format!(
                "{} wants single sign-on for {key}. Authorise it on GitHub, then try again.",
                owner.unwrap_or("The organisation")
            )
        }
        Why::Right => {
            repairs.push(page("Open its settings", &settings));
            let need = s.accepted.as_deref().map_or_else(
                || "write access to its contents".to_owned(),
                |a| format!("`{a}`"),
            );
            format!("{key} may not do this in {repo}. It needs {need}.")
        }
        Why::Workflow => {
            repairs.push(page("Open its settings", &settings));
            format!("{key} may not change workflow files. It needs the right `workflow`.")
        }
        Why::Unseen => {
            if s.key.is_none() && !s.ssh {
                repairs.push(repair("sign_in", "Sign in"));
            }
            format!("{repo} was not found on {server}, or {key} may not see it.")
        }
        Why::Ssh => {
            if s.kind.as_deref() == Some("ssh") {
                repairs.push(repair("ssh_add", "Add this key to GitHub"));
            }
            repairs.push(repair("https", "Use HTTPS"));
            match &s.key {
                Some(k) => format!("{server} does not know the SSH key {k}."),
                None => format!("{server} does not know the SSH keys of this computer."),
            }
        }
        Why::Server => {
            repairs.push(json!({ "id": "terminal", "label": "Look in the terminal", "run": format!("ssh -T git@{server}") }));
            format!(
                "ssh does not trust {server} yet, or its key changed. Connect once in the terminal and compare the fingerprint."
            )
        }
    };
    if !s.others && !s.ssh && s.key.is_some() && matches!(why, Why::Right | Why::Unseen) {
        repairs.push(repair("sign_in", "Add another key"));
    }
    if s.others && why != Why::Server {
        repairs.insert(
            usize::from(why != Why::Right && why != Why::Unseen).min(repairs.len()),
            repair("choose", "Use another key"),
        );
    }
    json!({
        "blocked": "access", "reason": why.name(), "message": message, "repairs": repairs,
        "server": server, "repo": s.repo, "key": s.key_id,
    })
}

/// The same for an answer of the API. `None`: not about access.
#[must_use]
pub fn api(e: &HostError, mut s: Scene) -> Option<Value> {
    let HostError::Refused {
        status,
        message,
        sso,
        accepted,
    } = e
    else {
        return None;
    };
    s.sso.clone_from(sso);
    s.accepted.clone_from(accepted);
    let why = match status {
        401 => Why::Expired,
        403 if sso.is_some() => Why::Sso,
        403 => Why::Right,
        404 => Why::Unseen,
        _ => return None,
    };
    Some(answer(why, &s, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_words_are_told_apart() {
        for (text, has_key, want) in [
            (
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
                false,
                Some(Why::SignIn),
            ),
            (
                "remote: Invalid username or token.\nfatal: Authentication failed for 'https://github.com/a/b/'",
                true,
                Some(Why::Expired),
            ),
            (
                "remote: Permission to a/b.git denied to ann.\nfatal: unable to access 'https://github.com/a/b/': The requested URL returned error: 403",
                true,
                Some(Why::Right),
            ),
            (
                "remote: The 'acme' organization has enabled or enforced SAML SSO.\nfatal: … error: 403",
                true,
                Some(Why::Sso),
            ),
            (
                "! [remote rejected] main -> main (refusing to allow an OAuth App to create or update workflow `.github/workflows/a.yml` without `workflow` scope)",
                true,
                Some(Why::Workflow),
            ),
            (
                "remote: Repository not found.\nfatal: repository 'https://github.com/a/b/' not found",
                true,
                Some(Why::Unseen),
            ),
            (
                "git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.",
                false,
                Some(Why::Ssh),
            ),
            ("Host key verification failed.", false, Some(Why::Server)),
            (
                "fatal: unable to access 'https://h/': Could not resolve host: h",
                true,
                None,
            ),
            ("! [rejected] main -> main (non-fast-forward)", true, None),
            (
                "remote: error: GH006: Protected branch update failed for refs/heads/main.",
                true,
                None,
            ),
        ] {
            assert_eq!(read(text, has_key), want, "{text}");
        }
    }

    #[test]
    fn repairs_fit_the_reason() {
        let s = Scene {
            server: "github.com".into(),
            repo: Some("acme/pay".into()),
            key: Some("ann".into()),
            kind: Some("token".into()),
            others: true,
            ..Scene::default()
        };
        let ids = |v: &Value| {
            v["repairs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r["id"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let sso = answer(
            Why::Sso,
            &s,
            "visit https://github.com/orgs/acme/sso?authorization_request=x and retry",
        );
        assert_eq!(
            sso["repairs"][0]["url"],
            "https://github.com/orgs/acme/sso?authorization_request=x"
        );
        assert_eq!(ids(&answer(Why::Right, &s, "")), ["choose", "page"]);
        assert_eq!(ids(&answer(Why::Expired, &s, "")), ["renew", "choose"]);
        let alone = Scene {
            others: false,
            ..s.clone()
        };
        assert_eq!(ids(&answer(Why::Right, &alone, "")), ["page", "sign_in"]);
        assert_eq!(
            address("fatal: Authentication failed for 'https://github.com/acme/pay.git/'")
                .as_deref(),
            Some("https://github.com/acme/pay.git")
        );
        // A page of another server is never offered.
        let trick = answer(Why::Sso, &s, "https://evil.example/orgs/acme/sso");
        assert_eq!(
            trick["repairs"][0]["url"],
            "https://github.com/settings/tokens"
        );
    }
}
