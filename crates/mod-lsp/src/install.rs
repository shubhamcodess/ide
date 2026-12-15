//! Installing language servers per user (ADR-0017).
//!
//! JDT LS has a pinned release whose SHA-256 is compiled in, so the
//! download is checked against a value we chose, not one the server
//! sends. A company can point `lsp.java.download` at its own mirror or a
//! newer release, with its own checksum. kotlin-lsp has no pinned release
//! yet: it installs only from `lsp.kotlin.download`.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::servers::Language;

/// Where installed servers live under the toolchains directory.
#[must_use]
pub fn lsp_dir(toolchains: &Path) -> PathBuf {
    toolchains.join("lsp")
}

/// The pinned JDT LS release.
pub const JDTLS_VERSION: &str = "1.40.0";
/// Its archive.
pub const JDTLS_URL: &str = "https://download.eclipse.org/jdtls/milestones/1.40.0/jdt-language-server-1.40.0-202409261450.tar.gz";
/// Its SHA-256, as published next to it by the Eclipse Foundation.
pub const JDTLS_SHA256: &str = "7416fc62befa450e32f06ec2b503f2eec5f22f0b1cc12f7b8ee5112bf671cf11";

/// Largest server archive accepted.
pub const MAX_SERVER_BYTES: u64 = 512 * 1024 * 1024;

/// What to download for a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Download {
    /// Version, used in the install directory name.
    pub version: String,
    /// Archive URL (`.tar.gz` or `.zip`).
    pub url: String,
    /// Expected SHA-256 of the archive.
    pub sha256: String,
}

/// The directory-name prefix for a language's server.
#[must_use]
pub fn prefix(lang: Language) -> &'static str {
    match lang {
        Language::Java => "jdtls",
        Language::Kotlin => "kotlin",
    }
}

/// The setting that overrides a language's download.
#[must_use]
pub fn setting_key(lang: Language) -> &'static str {
    match lang {
        Language::Java => "lsp.java.download",
        Language::Kotlin => "lsp.kotlin.download",
    }
}

/// The built-in download, when there is one.
#[must_use]
pub fn pinned(lang: Language) -> Option<Download> {
    match lang {
        Language::Java => Some(Download {
            version: JDTLS_VERSION.to_owned(),
            url: JDTLS_URL.to_owned(),
            sha256: JDTLS_SHA256.to_owned(),
        }),
        Language::Kotlin => None,
    }
}

/// Reads a `{version, url, sha256}` setting.
///
/// # Errors
/// A missing or malformed field.
pub fn from_setting(key: &str, v: &Value) -> Result<Download, String> {
    let field = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("`{key}` needs a `{k}`"))
    };
    let d = Download {
        version: field("version")?,
        url: field("url")?,
        sha256: field("sha256")?.to_ascii_lowercase(),
    };
    if !d
        .version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err(format!(
            "`{key}.version` may hold letters, digits and . - _ + only"
        ));
    }
    if !core_fetch::is_sha256(&d.sha256) {
        return Err(format!("`{key}.sha256` must be a 64-digit hex SHA-256"));
    }
    archive_name(&d.url).ok_or_else(|| format!("`{key}.url` must end in .tar.gz, .tgz or .zip"))?;
    Ok(d)
}

/// The archive's file name from its URL, when it is a known format.
#[must_use]
pub fn archive_name(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let name = path.rsplit('/').next()?;
    core_fetch::Format::of(name)?;
    (!name.contains(['\\', ':'])).then(|| name.to_owned())
}

/// Where a version installs.
#[must_use]
pub fn dest(toolchains: &Path, lang: Language, version: &str) -> PathBuf {
    lsp_dir(toolchains).join(format!("{}-{version}", prefix(lang)))
}

/// Whether `dir` holds a usable server for `lang`.
#[must_use]
pub fn usable(lang: Language, dir: &Path) -> bool {
    match lang {
        Language::Java => crate::servers::read_jdtls(dir).is_some(),
        Language::Kotlin => crate::servers::kotlin_launcher(dir).is_some(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use serde_json::json;

    #[test]
    fn pinned_jdtls_is_well_formed() {
        let d = pinned(Language::Java).unwrap();
        assert!(core_fetch::is_sha256(&d.sha256));
        assert_eq!(
            archive_name(&d.url).as_deref(),
            Some("jdt-language-server-1.40.0-202409261450.tar.gz")
        );
        assert!(pinned(Language::Kotlin).is_none());
    }

    #[test]
    fn settings_are_checked() {
        let ok = json!({"version": "0.253.10629", "url": "https://m.example/k/kotlin-0.253.10629.zip?x=1", "sha256": "A".repeat(64)});
        let d = from_setting("lsp.kotlin.download", &ok).unwrap();
        assert_eq!(d.sha256, "a".repeat(64));
        for bad in [
            json!({"version": "1", "url": "https://m/k.zip"}),
            json!({"version": "../x", "url": "https://m/k.zip", "sha256": "a".repeat(64)}),
            json!({"version": "1", "url": "https://m/k.exe", "sha256": "a".repeat(64)}),
            json!({"version": "1", "url": "https://m/k.zip", "sha256": "abc"}),
        ] {
            assert!(from_setting("k", &bad).is_err(), "{bad}");
        }
        assert_eq!(
            dest(Path::new("/t"), Language::Java, "1.40.0"),
            Path::new("/t/lsp/jdtls-1.40.0")
        );
    }
}
