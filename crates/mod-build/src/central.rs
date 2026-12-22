//! Maven Central, asked only when the person searches there: what they typed, or the name
//! of the library they chose, and nothing else.

use core_fetch::{FetchError, Fetcher};
use serde::Serialize;
use serde_json::Value;

/// Hosts this may ask.
pub const HOSTS: [&str; 2] = ["search.maven.org:443", "repo1.maven.org:443"];

const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// A library Maven Central has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hit {
    /// `groupId`.
    pub group: String,
    /// `artifactId`.
    pub artifact: String,
    /// The newest version its search knows.
    pub version: String,
    /// How many versions there are: copies under foreign names have few.
    pub versions: u64,
}

/// Where the search goes.
#[must_use]
pub fn search_url(words: &str) -> String {
    let words = words.trim().replace(':', " ");
    let mut q = String::new();
    for b in words.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_') {
            q.push(char::from(b));
        } else {
            q.push_str(&format!("%{b:02X}"));
        }
    }
    format!("https://search.maven.org/solrsearch/select?q={q}&rows=60&wt=json")
}

/// Publishers many builds use; copies of their libraries under other groups are common.
const PUBLISHERS: &[&str] = &[
    "ch.qos.logback",
    "com.fasterxml",
    "com.github.ben-manes",
    "com.google",
    "com.h2database",
    "com.mysql",
    "com.oracle",
    "com.squareup",
    "com.zaxxer",
    "commons-",
    "io.confluent",
    "io.github.resilience4j",
    "io.grpc",
    "io.jsonwebtoken",
    "io.micrometer",
    "io.netty",
    "io.opentelemetry",
    "io.projectreactor",
    "io.quarkus",
    "io.rest-assured",
    "io.swagger",
    "jakarta.",
    "javax.",
    "junit",
    "org.apache.",
    "org.aspectj",
    "org.assertj",
    "org.eclipse.",
    "org.flywaydb",
    "org.hibernate",
    "org.jetbrains",
    "org.junit",
    "org.liquibase",
    "org.mapstruct",
    "org.mockito",
    "org.mongodb",
    "org.postgresql",
    "org.projectlombok",
    "org.slf4j",
    "org.springdoc",
    "org.springframework",
    "org.testcontainers",
    "redis.clients",
    "software.amazon.awssdk",
];

/// The answer, the likely ones first. Central lists copies of known libraries under other
/// groups before the real one: groups this computer uses and known publishers come first,
/// so nobody takes a copy by mistake.
#[must_use]
pub fn hits(answer: &Value, words: &str, used: &dyn Fn(&str) -> bool) -> Vec<Hit> {
    let s = |d: &Value, k: &str| d.get(k).and_then(Value::as_str).map(str::to_owned);
    let mut out: Vec<Hit> = answer
        .pointer("/response/docs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| {
            Some(Hit {
                group: s(d, "g")?,
                artifact: s(d, "a")?,
                version: s(d, "latestVersion").unwrap_or_default(),
                versions: d.get("versionCount").and_then(Value::as_u64).unwrap_or(0),
            })
        })
        .collect();
    let low = words.trim().to_lowercase();
    let last = low.rsplit([':', ' ']).next().unwrap_or_default().to_owned();
    out.sort_by_key(|h| {
        let known = used(&h.group) || PUBLISHERS.iter().any(|p| h.group.starts_with(p));
        (h.artifact != last, !known, std::cmp::Reverse(h.versions))
    });
    out
}

/// Where the versions of a library are listed; `None` for names that are none.
#[must_use]
pub fn versions_url(group: &str, artifact: &str) -> Option<String> {
    let safe = |s: &str| {
        !s.is_empty()
            && !s.contains("..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    };
    (safe(group) && safe(artifact)).then(|| {
        format!(
            "https://repo1.maven.org/maven2/{}/{artifact}/maven-metadata.xml",
            group.replace('.', "/")
        )
    })
}

/// Versions of a `maven-metadata.xml`, the newest first.
#[must_use]
pub fn versions(metadata: &str) -> Vec<String> {
    let t = crate::xml::tree(metadata);
    let mut out: Vec<String> = t
        .root()
        .and_then(|r| t.path(r, &["versioning", "versions"]))
        .into_iter()
        .flat_map(|v| t.children(v))
        .map(|v| t.value(v).0.to_owned())
        .collect();
    out.sort_by(|a, b| crate::local::newer(a, b));
    out
}

/// Asks for libraries.
///
/// # Errors
/// Central cannot be reached or answers with an error.
pub fn search(
    f: &Fetcher,
    words: &str,
    used: &dyn Fn(&str) -> bool,
    allow: &dyn Fn(&str) -> bool,
) -> Result<Vec<Hit>, FetchError> {
    let v = f.get_json(&search_url(words), MAX_BYTES, allow)?;
    Ok(hits(&v, words, used))
}

/// Asks for the versions of a library.
///
/// # Errors
/// Central cannot be reached or does not have it.
pub fn list(
    f: &Fetcher,
    group: &str,
    artifact: &str,
    allow: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, FetchError> {
    let url = versions_url(group, artifact).ok_or_else(|| FetchError::Url(artifact.to_owned()))?;
    Ok(versions(&f.get_text(&url, MAX_BYTES, allow)?))
}
