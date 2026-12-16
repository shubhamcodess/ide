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

/// The pinned Java debugger: Microsoft's java-debug plugin for JDT LS
/// (ADR-0025). It is a JDT LS bundle, loaded through the `bundles`
/// initialization option, so debugging needs no second Java process.
pub const JAVA_DEBUG_VERSION: &str = "0.53.1";
/// Its jar on Maven Central.
pub const JAVA_DEBUG_URL: &str = "https://repo1.maven.org/maven2/com/microsoft/java/com.microsoft.java.debug.plugin/0.53.1/com.microsoft.java.debug.plugin-0.53.1.jar";
/// Its SHA-256, computed from the jar whose SHA-1 matches the one Maven
/// Central publishes next to it.
pub const JAVA_DEBUG_SHA256: &str =
    "4f4778d452a6a0665536f43ce4e32403a24be6593336b80dc85a322912859e24";
/// The setting naming a debugger jar to use instead (a company build, or a
/// newer release the user installed).
pub const JAVA_DEBUG_SETTING: &str = "lsp.java.debug_bundle";
/// The setting that overrides the debugger download (`{version, url,
/// sha256}`, a `.jar` URL), for a mirror or a newer release.
pub const JAVA_DEBUG_DOWNLOAD: &str = "lsp.java.debug_download";
/// Largest debugger jar accepted.
pub const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;

/// The debugger to download: the setting, else the pinned jar.
///
/// # Errors
/// A malformed setting.
pub fn debug_download(setting: Option<&Value>) -> Result<Download, String> {
    let Some(v) = setting.filter(|v| !v.is_null()) else {
        return Ok(Download {
            version: JAVA_DEBUG_VERSION.to_owned(),
            url: JAVA_DEBUG_URL.to_owned(),
            sha256: JAVA_DEBUG_SHA256.to_owned(),
        });
    };
    let key = JAVA_DEBUG_DOWNLOAD;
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
    let path = d.url.split(['?', '#']).next().unwrap_or_default();
    if !path.ends_with(".jar") {
        return Err(format!("`{key}.url` must name a .jar"));
    }
    Ok(d)
}

/// Where a debugger version installs.
#[must_use]
pub fn debug_dest(toolchains: &Path, version: &str) -> PathBuf {
    lsp_dir(toolchains)
        .join(format!("java-debug-{version}"))
        .join("java-debug.jar")
}

/// The debugger jar to load into JDT LS: the bundle setting when it names a
/// file, else the installed jar of `version`.
#[must_use]
pub fn debug_bundle(
    toolchains: Option<&Path>,
    setting: Option<&Path>,
    version: &str,
) -> Option<PathBuf> {
    if let Some(p) = setting {
        return p.is_file().then(|| p.to_path_buf());
    }
    toolchains
        .map(|t| debug_dest(t, version))
        .filter(|p| looks_like_jar(p))
}

/// Whether a file starts like a zip archive.
#[must_use]
pub fn looks_like_jar(p: &Path) -> bool {
    use std::io::Read;
    let mut head = [0_u8; 4];
    std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && head == *b"PK\x03\x04"
}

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
        assert!(core_fetch::is_sha256(JAVA_DEBUG_SHA256));
        assert!(JAVA_DEBUG_URL.ends_with(".jar") && JAVA_DEBUG_URL.contains(JAVA_DEBUG_VERSION));
    }

    #[test]
    fn debug_bundle_lookup() {
        let t = tempfile::tempdir().unwrap();
        let v = JAVA_DEBUG_VERSION;
        assert_eq!(debug_bundle(Some(t.path()), None, v), None);
        let dest = debug_dest(t.path(), v);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, b"not a jar").unwrap();
        assert_eq!(debug_bundle(Some(t.path()), None, v), None);
        std::fs::write(&dest, b"PK\x03\x04rest").unwrap();
        assert_eq!(debug_bundle(Some(t.path()), None, v), Some(dest.clone()));
        assert_eq!(debug_bundle(Some(t.path()), None, "9.9"), None);
        let other = t.path().join("mine.jar");
        assert_eq!(debug_bundle(Some(t.path()), Some(&other), v), None);
        std::fs::write(&other, b"x").unwrap();
        assert_eq!(debug_bundle(Some(t.path()), Some(&other), v), Some(other));
    }

    #[test]
    fn debug_download_settings() {
        assert_eq!(debug_download(None).unwrap().sha256, JAVA_DEBUG_SHA256);
        let ok = json!({ "version": "0.60.0", "url": "https://m.example/d.jar?t=1", "sha256": "B".repeat(64) });
        assert_eq!(debug_download(Some(&ok)).unwrap().sha256, "b".repeat(64));
        for bad in [
            json!({ "version": "1", "url": "https://m/d.zip", "sha256": "a".repeat(64) }),
            json!({ "version": "../1", "url": "https://m/d.jar", "sha256": "a".repeat(64) }),
            json!({ "version": "1", "url": "https://m/d.jar" }),
        ] {
            assert!(debug_download(Some(&bad)).is_err(), "{bad}");
        }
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
