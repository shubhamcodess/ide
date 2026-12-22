//! What a remote URL says about where a repository lives. Credentials in it are dropped.

/// `owner/name`, `owner` and `host` of a remote URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteParts {
    /// Lower case, without user or port.
    pub host: Option<String>,
    /// Organisation, or groups joined with `/`.
    pub owner: Option<String>,
    /// Without `.git`.
    pub name: Option<String>,
}

impl RemoteParts {
    /// `owner/name`.
    #[must_use]
    pub fn full(&self) -> Option<String> {
        match (&self.owner, &self.name) {
            (Some(o), Some(n)) => Some(format!("{o}/{n}")),
            _ => None,
        }
    }
}

/// Splits https, ssh (`git@host:owner/name.git`), `ssh://` and file URLs.
#[must_use]
pub fn remote_parts(url: &str) -> RemoteParts {
    let url = url.trim();
    let (host, path) = if let Some(rest) = url.split_once("://").map(|(_, r)| r) {
        if url.starts_with("file://") {
            (None, rest.to_owned())
        } else {
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority.rsplit('@').next().unwrap_or(authority);
            let host = host.split(':').next().unwrap_or(host);
            (Some(host.to_ascii_lowercase()), path.to_owned())
        }
    } else if let Some((left, path)) = url.split_once(':').filter(|(l, _)| l.len() > 1) {
        let host = left.rsplit('@').next().unwrap_or(left);
        (Some(host.to_ascii_lowercase()), path.to_owned())
    } else {
        (None, url.to_owned())
    };
    let path = path.trim_matches('/').replace('\\', "/");
    let path = path.strip_suffix(".git").unwrap_or(&path);
    let mut segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let name = segs.pop().map(str::to_owned);
    let owner = if host.is_some() && !segs.is_empty() {
        Some(segs.join("/"))
    } else {
        segs.last().map(|s| (*s).to_owned())
    };
    RemoteParts { host, owner, name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_urls() {
        let p = remote_parts("https://github.com/acme/payments.git");
        assert_eq!(p.host.as_deref(), Some("github.com"));
        assert_eq!(p.full().as_deref(), Some("acme/payments"));
        let p = remote_parts("git@gitlab.corp.example:platform/kafka/orders.git");
        assert_eq!(p.host.as_deref(), Some("gitlab.corp.example"));
        assert_eq!(p.owner.as_deref(), Some("platform/kafka"));
        assert_eq!(p.name.as_deref(), Some("orders"));
        let p = remote_parts("ssh://git@host.example:7999/team/svc.git");
        assert_eq!(p.host.as_deref(), Some("host.example"));
        assert_eq!(p.full().as_deref(), Some("team/svc"));
        let p = remote_parts("https://user:tok@github.com/a/b");
        assert_eq!(p.host.as_deref(), Some("github.com"));
        assert_eq!(p.full().as_deref(), Some("a/b"));
        let p = remote_parts("file:///tmp/remotes/acme/svc.git");
        assert_eq!(p.host, None);
        assert_eq!(p.full().as_deref(), Some("acme/svc"));
    }
}
