//! Per-user JDK downloads from Eclipse Temurin (northstar §10.2, ADR-0017).
//!
//! The Adoptium API names each build, where to download it and its
//! SHA-256. The archive is downloaded, checked against that SHA-256 and
//! unpacked into `<toolchains>/jdk/temurin-<version>`, which detection
//! scans. No admin rights, no installer, nothing system-wide.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

/// The public Adoptium API.
pub const DEFAULT_API: &str = "https://api.adoptium.net";

/// Where installed JDKs live under the toolchains directory.
#[must_use]
pub fn jdk_dir(toolchains: &Path) -> PathBuf {
    toolchains.join("jdk")
}

/// Where archives wait while they download.
#[must_use]
pub fn downloads_dir(toolchains: &Path) -> PathBuf {
    toolchains.join(".downloads")
}

/// The Adoptium names for this machine's OS and CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Platform {
    /// `linux`, `alpine-linux`, `mac` or `windows`.
    pub os: &'static str,
    /// `x64` or `aarch64`.
    pub arch: &'static str,
}

impl Platform {
    /// This machine, or `None` when Temurin has no build for it.
    #[must_use]
    pub fn current() -> Option<Self> {
        Self::of(
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg!(target_env = "musl"),
        )
    }

    /// The platform for Rust's OS and architecture names.
    #[must_use]
    pub fn of(os: &str, arch: &str, musl: bool) -> Option<Self> {
        let os = match os {
            "linux" if musl => "alpine-linux",
            "linux" => "linux",
            "macos" => "mac",
            "windows" => "windows",
            _ => return None,
        };
        let arch = match arch {
            "x86_64" => "x64",
            "aarch64" => "aarch64",
            _ => return None,
        };
        Some(Self { os, arch })
    }
}

/// One downloadable JDK build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asset {
    /// `jdk-21.0.5+11`.
    pub release: String,
    /// `21.0.5+11-LTS`.
    pub version: String,
    /// Feature version.
    pub major: u32,
    /// Archive file name.
    pub name: String,
    /// Download URL.
    pub link: String,
    /// Lower-case hex SHA-256 of the archive.
    pub sha256: String,
    /// Size in bytes.
    pub size: u64,
}

impl Asset {
    /// The directory name under `<toolchains>/jdk`: `temurin-21.0.5+11`.
    #[must_use]
    pub fn dir_name(&self) -> String {
        let v = self
            .release
            .trim_start_matches("jdk-")
            .trim_start_matches("jdk");
        let clean: String = v
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        format!("temurin-{clean}")
    }
}

/// The URL that lists the newest build of `feature` for `platform`.
#[must_use]
pub fn assets_url(api: &str, feature: u32, platform: Platform) -> String {
    format!(
        "{}/v3/assets/latest/{feature}/hotspot?architecture={}&image_type=jdk&os={}&vendor=eclipse",
        api.trim_end_matches('/'),
        platform.arch,
        platform.os
    )
}

/// The URL that lists available feature versions.
#[must_use]
pub fn releases_url(api: &str) -> String {
    format!("{}/v3/info/available_releases", api.trim_end_matches('/'))
}

/// Picks the archive (not an installer) for `platform` from an
/// `assets/latest` answer.
#[must_use]
pub fn pick(answer: &Value, platform: Platform) -> Option<Asset> {
    answer.as_array()?.iter().find_map(|item| {
        let bin = item.get("binary")?;
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        if s(bin, "os")? != platform.os
            || s(bin, "architecture")? != platform.arch
            || s(bin, "image_type")? != "jdk"
        {
            return None;
        }
        let pkg = bin.get("package")?;
        let name = s(pkg, "name")?;
        core_fetch::Format::of(&name)?;
        let sha256 = s(pkg, "checksum")?.to_ascii_lowercase();
        if !core_fetch::is_sha256(&sha256) {
            return None;
        }
        let version = item.get("version")?;
        Some(Asset {
            release: s(item, "release_name")?,
            version: s(version, "openjdk_version")
                .or_else(|| s(version, "semver"))
                .unwrap_or_default(),
            major: u32::try_from(version.get("major")?.as_u64()?).ok()?,
            name,
            link: s(pkg, "link")?,
            sha256,
            size: pkg.get("size").and_then(Value::as_u64).unwrap_or_default(),
        })
    })
}

/// Feature versions on offer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Available {
    /// Every feature version with builds.
    pub releases: Vec<u32>,
    /// The long-term-support ones.
    pub lts: Vec<u32>,
    /// The newest LTS: the sensible default.
    pub recommended: Option<u32>,
}

/// Reads an `info/available_releases` answer.
#[must_use]
pub fn available(answer: &Value) -> Available {
    let list = |k: &str| -> Vec<u32> {
        answer
            .get(k)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_u64)
                    .filter_map(|n| u32::try_from(n).ok())
                    .collect()
            })
            .unwrap_or_default()
    };
    Available {
        releases: list("available_releases"),
        lts: list("available_lts_releases"),
        recommended: answer
            .get("most_recent_lts")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use serde_json::json;

    #[test]
    fn platforms() {
        assert_eq!(
            Platform::of("linux", "x86_64", false),
            Some(Platform {
                os: "linux",
                arch: "x64"
            })
        );
        assert_eq!(
            Platform::of("linux", "x86_64", true).unwrap().os,
            "alpine-linux"
        );
        assert_eq!(Platform::of("macos", "aarch64", false).unwrap().os, "mac");
        assert_eq!(
            Platform::of("windows", "x86_64", false).unwrap().os,
            "windows"
        );
        assert!(Platform::of("freebsd", "x86_64", false).is_none());
        assert!(Platform::of("linux", "riscv64", false).is_none());
    }

    #[test]
    fn picks_the_archive_and_names_its_directory() {
        let p = Platform {
            os: "windows",
            arch: "x64",
        };
        let sha = "a".repeat(64);
        let answer = json!([
            { "binary": { "os": "windows", "architecture": "x64", "image_type": "jdk",
                "package": { "name": "OpenJDK21U-jdk_x64_windows_hotspot_21.0.5_11.msi",
                             "link": "https://x/msi", "checksum": sha, "size": 1 } },
              "release_name": "jdk-21.0.5+11", "version": { "major": 21, "openjdk_version": "21.0.5+11-LTS" } },
            { "binary": { "os": "windows", "architecture": "x64", "image_type": "jdk",
                "package": { "name": "OpenJDK21U-jdk_x64_windows_hotspot_21.0.5_11.zip",
                             "link": "https://x/zip", "checksum": sha.to_uppercase(), "size": 2 } },
              "release_name": "jdk-21.0.5+11", "version": { "major": 21, "openjdk_version": "21.0.5+11-LTS" } }
        ]);
        let a = pick(&answer, p).unwrap();
        assert_eq!(a.link, "https://x/zip");
        assert_eq!(a.sha256, sha);
        assert_eq!(a.dir_name(), "temurin-21.0.5+11");
        // No usable checksum: not offered.
        let bad = json!([{ "binary": { "os": "windows", "architecture": "x64", "image_type": "jdk",
            "package": { "name": "a.zip", "link": "https://x", "checksum": "nope" } },
            "release_name": "jdk-21", "version": { "major": 21 } }]);
        assert!(pick(&bad, p).is_none());
        assert!(pick(&json!({}), p).is_none());
        let eight = Asset {
            release: "jdk8u432-b06".into(),
            ..a
        };
        assert_eq!(eight.dir_name(), "temurin-8u432-b06");
    }

    #[test]
    fn reads_available_releases() {
        let a = available(&json!({
            "available_releases": [8, 11, 17, 21, 25],
            "available_lts_releases": [8, 11, 17, 21, 25],
            "most_recent_lts": 25
        }));
        assert_eq!(a.recommended, Some(25));
        assert_eq!(a.releases.len(), 5);
        assert_eq!(available(&json!({})), Available::default());
    }
}
