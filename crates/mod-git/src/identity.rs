//! Commit identities (northstar §9.2): stored identities, rules that pick
//! one by repository, service group, organisation or host, per-worktree
//! application through `extensions.worktreeConfig` (never the global
//! config), and the guard that blocks a commit or push made as the wrong
//! person.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::repo::Repo;
use crate::{R, fail};
use core_git::remote_parts;

/// A stored identity. Secrets are never stored here: `credential` names a
/// secret in the host's store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identity {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) label: Option<String>,
    pub(crate) name: String,
    pub(crate) email: String,
    /// `ssh`, `openpgp` or `x509`.
    #[serde(default)]
    pub(crate) signing_format: Option<String>,
    /// Key id, or for SSH the public key file or literal key.
    #[serde(default)]
    pub(crate) signing_key: Option<String>,
    /// Name of a secret holding an HTTPS token for this identity.
    #[serde(default)]
    pub(crate) credential: Option<String>,
}

impl Identity {
    pub(crate) fn validate(&self) -> R<()> {
        let bad = |s: &str| s.contains(['\n', '\r', '\0', '<', '>']);
        if self.id.is_empty()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return Err(fail("an identity id uses letters, digits, `-`, `_` or `.`"));
        }
        if self.name.trim().is_empty() || bad(&self.name) {
            return Err(fail("an identity needs a name without line breaks or `<>`"));
        }
        let email = self.email.trim();
        if email.is_empty() || bad(email) || !email.contains('@') || email.contains(' ') {
            return Err(fail(format!("`{email}` is not an email address")));
        }
        match self.signing_format.as_deref() {
            None => {}
            Some("ssh" | "openpgp" | "x509") => {
                if self
                    .signing_key
                    .as_deref()
                    .is_none_or(|k| k.trim().is_empty())
                {
                    return Err(fail("signing needs a key"));
                }
            }
            Some(other) => {
                return Err(fail(format!(
                    "unknown signing format `{other}` (ssh, openpgp or x509)"
                )));
            }
        }
        if let Some(k) = &self.signing_key
            && bad(k)
        {
            return Err(fail("the signing key must be one line"));
        }
        Ok(())
    }

    pub(crate) fn brief(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "email": self.email, "label": self.label })
    }
}

/// Picks an identity for a scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Rule {
    /// `repo`, `group`, `org` or `host`.
    pub(crate) scope: String,
    /// Repository (`owner/name` or `name`), group name, organisation
    /// (`owner` or `host/owner`) or host (`*` for any).
    pub(crate) value: String,
    pub(crate) identity: String,
}

pub(crate) const SCOPES: [&str; 4] = ["repo", "group", "org", "host"];

/// What is known about a worktree when picking a rule.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    pub(crate) repo: Option<String>,
    pub(crate) owner: Option<String>,
    pub(crate) host: Option<String>,
    pub(crate) groups: Vec<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The winning rule: repository, then service group, then organisation,
/// then host, then the `*` host default.
pub(crate) fn resolve<'a>(rules: &'a [Rule], f: &Facts) -> Option<&'a Rule> {
    let of = |scope: &'static str| rules.iter().filter(move |r| r.scope == scope);
    let repo_name = f.repo.as_deref().and_then(|r| r.rsplit('/').next());
    of("repo")
        .find(|r| {
            f.repo.as_deref().is_some_and(|x| same(x, &r.value))
                || (!r.value.contains('/') && repo_name.is_some_and(|n| same(n, &r.value)))
        })
        .or_else(|| of("group").find(|r| f.groups.iter().any(|g| same(g, &r.value))))
        .or_else(|| {
            of("org").find(|r| {
                let owner = f.owner.as_deref().unwrap_or("");
                !owner.is_empty()
                    && (same(owner, &r.value)
                        || f.host
                            .as_deref()
                            .is_some_and(|h| same(&format!("{h}/{owner}"), &r.value)))
            })
        })
        .or_else(|| of("host").find(|r| f.host.as_deref().is_some_and(|h| same(h, &r.value))))
        .or_else(|| of("host").find(|r| r.value == "*"))
}

/// Host and owner from the `origin` remote, plus a repository name when
/// the workspace did not provide one.
pub(crate) fn remote_facts(repo: &Repo) -> R<Facts> {
    let parts = repo
        .remote_url("origin")?
        .map(|u| remote_parts(&u))
        .unwrap_or_default();
    let dir_name = repo
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    Ok(Facts {
        repo: parts.full().or(parts.name.clone()).or(dir_name),
        owner: parts.owner,
        host: parts.host,
        groups: Vec::new(),
    })
}

/// The identity git would use in this worktree now.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct Effective {
    pub(crate) name: Option<String>,
    pub(crate) email: Option<String>,
    /// Where the email comes from: `worktree`, `local`, `global`, `system`.
    pub(crate) scope: Option<String>,
    pub(crate) signs: bool,
    pub(crate) signing_key: Option<String>,
}

pub(crate) fn effective(repo: &Repo) -> R<Effective> {
    let get = |key: &str| -> R<Option<String>> {
        Ok(repo
            .try_run(["config", "--get", key])?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    };
    let scope = repo
        .try_run(["config", "--show-scope", "--get", "user.email"])?
        .and_then(|s| s.split('\t').next().map(str::to_owned));
    Ok(Effective {
        name: get("user.name")?,
        email: get("user.email")?,
        scope,
        signs: get("commit.gpgsign")?.as_deref() == Some("true"),
        signing_key: get("user.signingkey")?,
    })
}

/// Whether `e` matches `want`.
pub(crate) fn matches(e: &Effective, want: &Identity) -> bool {
    let email_ok = e.email.as_deref().is_some_and(|x| same(x, &want.email));
    let name_ok = e.name.as_deref() == Some(want.name.as_str());
    let sign_ok = match &want.signing_format {
        Some(_) => e.signs && e.signing_key.as_deref() == want.signing_key.as_deref(),
        None => !e.signs,
    };
    email_ok && name_ok && sign_ok
}

/// Turns on per-worktree config for the repository. As `git
/// sparse-checkout` does, `core.bare` and `core.worktree` move from the
/// shared config to the main worktree's own file first, so linked
/// worktrees of a bare store keep working.
pub(crate) fn enable_worktree_config(repo: &Repo) -> R<()> {
    let common = repo.common_dir()?;
    let shared = common.join("config");
    let shared_s = shared.to_string_lossy().into_owned();
    let get = |file: &str, key: &str| -> R<Option<String>> {
        Ok(repo
            .try_run(["config", "--file", file, "--get", key])?
            .map(|s| s.trim().to_owned()))
    };
    if get(&shared_s, "extensions.worktreeConfig")?.as_deref() == Some("true") {
        return Ok(());
    }
    let own = common.join("config.worktree");
    let own_s = own.to_string_lossy().into_owned();
    for key in ["core.bare", "core.worktree"] {
        if let Some(v) = get(&shared_s, key)? {
            repo.run(["config", "--file", &own_s, key, &v])?;
            repo.run(["config", "--file", &shared_s, "--unset", key])?;
        }
    }
    if get(&shared_s, "core.repositoryformatversion")?.as_deref() != Some("1") {
        repo.run([
            "config",
            "--file",
            &shared_s,
            "core.repositoryformatversion",
            "1",
        ])?;
    }
    repo.run([
        "config",
        "--file",
        &shared_s,
        "extensions.worktreeConfig",
        "true",
    ])?;
    Ok(())
}

/// Writes `id` into this worktree's own config.
pub(crate) fn apply(repo: &Repo, id: &Identity) -> R<()> {
    enable_worktree_config(repo)?;
    let set = |k: &str, v: &str| repo.run(["config", "--worktree", k, v]).map(|_| ());
    let unset = |k: &str| -> R<()> {
        // Exit 5 means the key was not set.
        repo.exec(["config", "--worktree", "--unset-all", k], &[], None)?;
        Ok(())
    };
    set("user.name", &id.name)?;
    set("user.email", id.email.trim())?;
    match (&id.signing_format, &id.signing_key) {
        (Some(format), Some(key)) => {
            set("gpg.format", format)?;
            set("user.signingkey", key)?;
            set("commit.gpgsign", "true")?;
            set("tag.gpgsign", "true")?;
        }
        _ => {
            for k in ["gpg.format", "user.signingkey", "tag.gpgsign"] {
                unset(k)?;
            }
            set("commit.gpgsign", "false")?;
        }
    }
    Ok(())
}

/// Emails that belong to the user: every stored identity and the global
/// git config.
pub(crate) fn own_emails(repo: &Repo, ids: &[Identity]) -> R<Vec<String>> {
    let mut v: Vec<String> = ids
        .iter()
        .map(|i| i.email.trim().to_ascii_lowercase())
        .collect();
    if let Some(g) = repo.try_run(["config", "--global", "--get", "user.email"])? {
        let g = g.trim().to_ascii_lowercase();
        if !g.is_empty() {
            v.push(g);
        }
    }
    v.sort();
    v.dedup();
    Ok(v)
}

/// The base of the commits a push would send: the upstream, else the
/// commits no remote has.
pub(crate) fn unpushed_range(repo: &Repo, branch: Option<&str>) -> R<Vec<String>> {
    let tip = branch.map_or_else(|| "HEAD".to_owned(), |b| format!("refs/heads/{b}"));
    Ok(match repo.upstream_of(branch)? {
        Some(u) => vec![format!("{u}..{tip}")],
        None => vec![tip, "--not".into(), "--remotes".into()],
    })
}

/// Commits about to be pushed that the user made under one of their other
/// identities. Commits by other people (cherry-picks, merges) pass. Without
/// a branch it is the current one.
pub(crate) fn foreign_authors(
    repo: &Repo,
    branch: Option<&str>,
    email: &str,
    own: &[String],
) -> R<Vec<Value>> {
    let mut args = vec!["log".to_owned(), "--format=%H%x00%ae%x00%s".to_owned()];
    args.extend(unpushed_range(repo, branch)?);
    let out = repo.try_run(&args)?.unwrap_or_default();
    Ok(out
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(3, '\0').collect();
            let theirs = f
                .get(1)
                .map(|e| e.trim().to_ascii_lowercase())
                .unwrap_or_default();
            (f.len() == 3 && !same(&theirs, email) && own.contains(&theirs))
                .then(|| json!({ "sha": f[0], "email": f[1], "subject": f[2] }))
        })
        .collect())
}

/// The answer when an operation is blocked: what was expected, what git
/// would use, and the one command that fixes it.
pub(crate) fn mismatch(root: &Path, want: &Identity, rule: &Rule, e: &Effective) -> Value {
    json!({
        "blocked": "identity_mismatch",
        "message": format!(
            "this worktree would commit as {} <{}>, but {} `{}` uses {} <{}>",
            e.name.as_deref().unwrap_or("(no name)"),
            e.email.as_deref().unwrap_or("(no email)"),
            rule.scope, rule.value, want.name, want.email
        ),
        "expected": want.brief(),
        "actual": e,
        "rule": rule,
        "fix": { "command": "git.identity.apply", "params": { "root": root.to_string_lossy(), "identity": want.id } },
    })
}

pub(crate) fn missing(root: &Path) -> Value {
    json!({
        "blocked": "identity_missing",
        "message": "no identity is set for this worktree and no rule picks one",
        "fix": { "command": "git.identity.apply", "params": { "root": root.to_string_lossy() }, "needs": "identity" },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(scope: &str, value: &str, id: &str) -> Rule {
        Rule {
            scope: scope.into(),
            value: value.into(),
            identity: id.into(),
        }
    }

    #[test]
    fn precedence_repo_group_org_host() {
        let rules = vec![
            rule("host", "*", "default"),
            rule("host", "github.com", "gh"),
            rule("org", "acme", "acme"),
            rule("group", "payments", "pay"),
            rule("repo", "acme/ledger", "ledger"),
        ];
        let mut f = Facts {
            repo: Some("acme/ledger".into()),
            owner: Some("acme".into()),
            host: Some("github.com".into()),
            groups: vec!["Payments".into()],
        };
        assert_eq!(
            resolve(&rules, &f).map(|r| r.identity.as_str()),
            Some("ledger")
        );
        f.repo = Some("acme/orders".into());
        assert_eq!(
            resolve(&rules, &f).map(|r| r.identity.as_str()),
            Some("pay")
        );
        f.groups.clear();
        assert_eq!(
            resolve(&rules, &f).map(|r| r.identity.as_str()),
            Some("acme")
        );
        f.owner = Some("other".into());
        assert_eq!(resolve(&rules, &f).map(|r| r.identity.as_str()), Some("gh"));
        f.host = Some("gitlab.example".into());
        assert_eq!(
            resolve(&rules, &f).map(|r| r.identity.as_str()),
            Some("default")
        );
        assert!(resolve(&rules[1..], &f).is_none());
        // A bare repository name and a host-qualified organisation.
        let rules = vec![
            rule("repo", "ledger", "l"),
            rule("org", "github.com/acme", "a"),
        ];
        let f = Facts {
            repo: Some("acme/ledger".into()),
            ..Facts::default()
        };
        assert_eq!(resolve(&rules, &f).map(|r| r.identity.as_str()), Some("l"));
        let f = Facts {
            owner: Some("acme".into()),
            host: Some("github.com".into()),
            ..Facts::default()
        };
        assert_eq!(resolve(&rules, &f).map(|r| r.identity.as_str()), Some("a"));
    }

    #[test]
    fn identities_are_checked() {
        let mut id = Identity {
            id: "work".into(),
            label: None,
            name: "Ann".into(),
            email: "ann@example.com".into(),
            signing_format: None,
            signing_key: None,
            credential: None,
        };
        assert!(id.validate().is_ok());
        id.email = "not-an-email".into();
        assert!(id.validate().is_err());
        id.email = "ann@example.com".into();
        id.signing_format = Some("ssh".into());
        assert!(id.validate().is_err());
        id.signing_key = Some("~/.ssh/id_ed25519.pub".into());
        assert!(id.validate().is_ok());
        id.id = "bad id".into();
        assert!(id.validate().is_err());
    }
}
