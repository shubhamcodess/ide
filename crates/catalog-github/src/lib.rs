//! Lists the repositories a GitHub credential can see, for the catalog
//! (northstar §8.2). Works with GitHub.com and GitHub Enterprise Server
//! (configurable API base URL).
//!
//! Refresh is incremental: every page is cached with its `ETag` and asked
//! for again with `If-None-Match`, so an unchanged catalog costs only
//! `304 Not Modified` responses, which do not count against the rate limit.
//! The cache is disposable (rule L5): deleting it means one full refresh.
//!
//! TLS goes through the operating system (`native-tls`) so corporate
//! certificate authorities and trust stores work without configuration.

use std::path::{Path, PathBuf};
use std::time::Duration;

use core_secrets::Secret;
use serde::{Deserialize, Serialize};

/// API base for GitHub.com.
pub const GITHUB_COM_API: &str = "https://api.github.com";

/// Errors while syncing.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    /// Network or HTTP failure.
    #[error("request to {url} failed: {message}")]
    Http {
        /// URL without credentials.
        url: String,
        /// Status or transport error.
        message: String,
    },
    /// Token missing or rejected.
    #[error("GitHub rejected the token (status {0})")]
    Unauthorized(u16),
    /// Rate limit reached; retry after the reset time (Unix seconds).
    #[error("GitHub rate limit reached; resets at {reset}")]
    RateLimited {
        /// Unix time of the reset.
        reset: u64,
    },
    /// Response body was not what GitHub documents.
    #[error("unexpected response from {url}: {message}")]
    Decode {
        /// URL.
        url: String,
        /// Detail.
        message: String,
    },
    /// Cache file problem.
    #[error("catalog cache error at {path}: {message}")]
    Cache {
        /// Path.
        path: PathBuf,
        /// Detail.
        message: String,
    },
}

/// One repository as the catalog shows it. Metadata only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogRepo {
    /// `owner/name`.
    pub full_name: String,
    /// Owner login (user or org).
    pub owner: String,
    /// Repository name.
    pub name: String,
    /// Default branch.
    pub default_branch: String,
    /// Topics.
    pub topics: Vec<String>,
    /// Archived on the host.
    pub archived: bool,
    /// Last push (RFC 3339), if any.
    pub pushed_at: Option<String>,
    /// Size reported by the host, in KiB.
    pub size_kb: u64,
    /// Primary language.
    pub language: Option<String>,
    /// HTTPS clone URL.
    pub clone_url: String,
    /// SSH clone URL.
    pub ssh_url: Option<String>,
    /// Private repository.
    pub private: bool,
    /// Fork of another repository.
    pub fork: bool,
    /// Description.
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiOwner {
    login: String,
}

#[derive(Debug, Deserialize)]
struct ApiRepo {
    full_name: String,
    name: String,
    owner: ApiOwner,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    pushed_at: Option<String>,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    language: Option<String>,
    clone_url: String,
    #[serde(default)]
    ssh_url: Option<String>,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    fork: bool,
    #[serde(default)]
    description: Option<String>,
}

/// A page of repositories: a list for a person, wrapped for an App.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ApiPage {
    Person(Vec<ApiRepo>),
    App { repositories: Vec<ApiRepo> },
}

impl From<ApiRepo> for CatalogRepo {
    fn from(r: ApiRepo) -> Self {
        Self {
            full_name: r.full_name,
            owner: r.owner.login,
            name: r.name,
            default_branch: r.default_branch.unwrap_or_else(|| "main".to_owned()),
            topics: r.topics,
            archived: r.archived,
            pushed_at: r.pushed_at,
            size_kb: r.size,
            language: r.language,
            clone_url: r.clone_url,
            ssh_url: r.ssh_url,
            private: r.private,
            fork: r.fork,
            description: r.description,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedPage {
    etag: Option<String>,
    has_next: bool,
    repos: Vec<CatalogRepo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CacheFile {
    api_base: String,
    pages: Vec<CachedPage>,
}

/// Outcome of a sync.
#[derive(Debug, Clone, Serialize)]
pub struct SyncReport {
    /// Repositories in the catalog after the sync.
    pub repos: usize,
    /// Pages requested.
    pub pages: usize,
    /// Pages answered with 304 Not Modified.
    pub not_modified: usize,
    /// Remaining requests in the current rate-limit window, if reported.
    pub rate_remaining: Option<u64>,
}

/// A configured GitHub host.
#[derive(Debug, Clone)]
pub struct GitHubSource {
    api_base: String,
    cache_path: PathBuf,
    agent: ureq::Agent,
}

fn next_link(link: Option<&str>) -> bool {
    link.is_some_and(|l| l.split(',').any(|part| part.contains("rel=\"next\"")))
}

impl GitHubSource {
    /// A source with an API base (`https://api.github.com` or
    /// `https://ghe.example.com/api/v3`) and a cache file location.
    #[must_use]
    pub fn new(api_base: &str, cache_path: impl Into<PathBuf>) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(concat!("catalog-github/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Self {
            api_base: api_base.trim_end_matches('/').to_owned(),
            cache_path: cache_path.into(),
            agent,
        }
    }

    /// API base URL.
    #[must_use]
    pub fn api_base(&self) -> &str {
        &self.api_base
    }

    fn load_cache(&self) -> CacheFile {
        std::fs::read(&self.cache_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<CacheFile>(&b).ok())
            .filter(|c| c.api_base == self.api_base)
            .unwrap_or_default()
    }

    fn save_cache(&self, cache: &CacheFile) -> Result<(), CatalogError> {
        let err = |e: &dyn std::fmt::Display| CatalogError::Cache {
            path: self.cache_path.clone(),
            message: e.to_string(),
        };
        if let Some(dir) = self.cache_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| err(&e))?;
        }
        let tmp = self.cache_path.with_extension("tmp");
        let bytes = serde_json::to_vec(cache).map_err(|e| err(&e))?;
        std::fs::write(&tmp, bytes).map_err(|e| err(&e))?;
        std::fs::rename(&tmp, &self.cache_path).map_err(|e| err(&e))
    }

    /// Repositories from the last sync, without network.
    #[must_use]
    pub fn cached(&self) -> Vec<CatalogRepo> {
        self.load_cache()
            .pages
            .into_iter()
            .flat_map(|p| p.repos)
            .collect()
    }

    /// Refreshes the catalog page by page with conditional requests.
    ///
    /// # Errors
    /// HTTP, auth, rate-limit or decode failure. The cache keeps its last
    /// good contents on failure.
    pub fn sync(&self, token: &Secret) -> Result<(Vec<CatalogRepo>, SyncReport), CatalogError> {
        let old = self.load_cache();
        let mut fresh = CacheFile {
            api_base: self.api_base.clone(),
            pages: Vec::new(),
        };
        let mut report = SyncReport {
            repos: 0,
            pages: 0,
            not_modified: 0,
            rate_remaining: None,
        };
        let mut page_no = 1_usize;
        // A GitHub App's token stands for an installation, not for a person.
        let path = if token.expose().starts_with("ghs_") {
            "installation/repositories?per_page=100"
        } else {
            "user/repos?per_page=100&sort=full_name&affiliation=owner,collaborator,organization_member"
        };
        loop {
            let url = format!("{}/{path}&page={page_no}", self.api_base);
            let cached = old.pages.get(page_no - 1);
            let mut req = self
                .agent
                .get(&url)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .header("Authorization", &format!("Bearer {}", token.expose()));
            if let Some(etag) = cached.and_then(|c| c.etag.as_deref()) {
                req = req.header("If-None-Match", etag);
            }
            let mut resp = req.call().map_err(|e| CatalogError::Http {
                url: url.clone(),
                message: e.to_string(),
            })?;
            report.pages += 1;
            let header = |name: &str| {
                resp.headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            let remaining = header("x-ratelimit-remaining").and_then(|v| v.parse::<u64>().ok());
            if remaining.is_some() {
                report.rate_remaining = remaining;
            }
            let status = resp.status().as_u16();
            let page = match status {
                304 => {
                    report.not_modified += 1;
                    cached.cloned().unwrap_or_default()
                }
                200 => {
                    let etag = header("etag");
                    let has_next = next_link(header("link").as_deref());
                    let decode = |message: String| CatalogError::Decode {
                        url: url.clone(),
                        message,
                    };
                    let bytes = resp
                        .body_mut()
                        .with_config()
                        .limit(32 * 1024 * 1024)
                        .read_to_vec()
                        .map_err(|e| decode(e.to_string()))?;
                    let body = match serde_json::from_slice::<ApiPage>(&bytes) {
                        Ok(ApiPage::Person(r) | ApiPage::App { repositories: r }) => r,
                        Err(e) => return Err(decode(e.to_string())),
                    };
                    CachedPage {
                        etag,
                        has_next,
                        repos: body.into_iter().map(CatalogRepo::from).collect(),
                    }
                }
                401 => return Err(CatalogError::Unauthorized(status)),
                403 | 429 if remaining == Some(0) => {
                    let reset = header("x-ratelimit-reset")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    return Err(CatalogError::RateLimited { reset });
                }
                403 => return Err(CatalogError::Unauthorized(status)),
                other => {
                    return Err(CatalogError::Http {
                        url,
                        message: format!("status {other}"),
                    });
                }
            };
            let has_next = page.has_next;
            fresh.pages.push(page);
            if !has_next || page_no >= 1000 {
                break;
            }
            page_no += 1;
        }
        self.save_cache(&fresh)?;
        let repos: Vec<CatalogRepo> = fresh.pages.into_iter().flat_map(|p| p.repos).collect();
        report.repos = repos.len();
        tracing::info!(api = %self.api_base, repos = report.repos, pages = report.pages, not_modified = report.not_modified, "catalog synced");
        Ok((repos, report))
    }
}

/// Catalog filter (northstar §8.2). Empty fields match everything.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Owner login (org or user), exact, case-insensitive.
    pub owner: Option<String>,
    /// Topic, exact.
    pub topic: Option<String>,
    /// Substring of `owner/name`, case-insensitive.
    pub name: Option<String>,
    /// Primary language, case-insensitive.
    pub language: Option<String>,
    /// Archived state; `None` = both.
    pub archived: Option<bool>,
}

impl Filter {
    /// Whether a repository passes the filter.
    #[must_use]
    pub fn matches(&self, r: &CatalogRepo) -> bool {
        let eq = |a: &Option<String>, b: &str| a.as_ref().is_none_or(|a| a.eq_ignore_ascii_case(b));
        eq(&self.owner, &r.owner)
            && self
                .topic
                .as_ref()
                .is_none_or(|t| r.topics.iter().any(|x| x == t))
            && self.name.as_ref().is_none_or(|n| {
                r.full_name
                    .to_ascii_lowercase()
                    .contains(&n.to_ascii_lowercase())
            })
            && self.language.as_ref().is_none_or(|l| {
                r.language
                    .as_ref()
                    .is_some_and(|x| x.eq_ignore_ascii_case(l))
            })
            && self.archived.is_none_or(|a| a == r.archived)
    }
}

/// Default cache file for a source id under a cache directory.
#[must_use]
pub fn cache_file(cache_dir: &Path, source_id: &str) -> PathBuf {
    cache_dir.join("catalog").join(format!("{source_id}.json"))
}
