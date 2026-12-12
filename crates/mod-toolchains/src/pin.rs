//! What JDK a repository asks for, read from its files.

use std::path::Path;

use regex::Regex;
use serde::Serialize;

use crate::jdk::{major_of, vendor_of};

/// How strictly a requirement binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Strictness {
    /// A pin (`.sdkmanrc`, `.java-version`, `.tool-versions`) or a Gradle
    /// toolchain: this feature version.
    Exact,
    /// A compile level (Maven release or source, Gradle
    /// `sourceCompatibility`, `java.version`): this version or newer.
    Minimum,
}

/// One requirement found in a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Requirement {
    /// Feature version.
    pub major: u32,
    /// The full version when a pin gives one (`17.0.9`).
    pub version: Option<String>,
    /// Vendor key when the pin names one.
    pub vendor: Option<&'static str>,
    /// Exact or minimum.
    pub strictness: Strictness,
    /// The file it came from, relative to the repository.
    pub file: String,
    /// The text that set it.
    pub raw: String,
}

fn read(root: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(root.join(name)).ok()
}

/// `temurin-17.0.9`, `17.0.9-tem`, `corretto64-17`, `17` → version and vendor.
fn spec(raw: &str, file: &str, strictness: Strictness) -> Option<Requirement> {
    let raw = raw.trim();
    // A number that starts a word: `corretto64-21` is 21, not 64.
    let num = Regex::new(r"(?:^|[^A-Za-z0-9])((?:1\.)?\d+(?:\.\d+)*(?:[._+]\d+)?)").ok()?;
    let m = num.captures(raw)?.get(1)?;
    let version = m.as_str().to_owned();
    let major = major_of(&version)?;
    let rest = format!(
        "{} {}",
        raw.get(..m.start()).unwrap_or(""),
        raw.get(m.end()..).unwrap_or("")
    );
    Some(Requirement {
        major,
        version: version.contains('.').then_some(version),
        vendor: vendor_of(&rest),
        strictness,
        file: file.to_owned(),
        raw: raw.to_owned(),
    })
}

fn first(re: &str, text: &str) -> Option<String> {
    Regex::new(re)
        .ok()?
        .captures(text)?
        .get(1)
        .map(|m| m.as_str().to_owned())
}

/// Every requirement the repository states, strongest first. The first is
/// the one that decides.
#[must_use]
pub fn requirements(root: &Path) -> Vec<Requirement> {
    let mut out = Vec::new();
    if let Some(t) = read(root, ".sdkmanrc")
        && let Some(v) = t
            .lines()
            .find_map(|l| l.trim().strip_prefix("java=").map(str::to_owned))
        && let Some(r) = spec(&v, ".sdkmanrc", Strictness::Exact)
    {
        out.push(r);
    }
    if let Some(t) = read(root, ".java-version")
        && let Some(line) = t
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
        && let Some(r) = spec(line, ".java-version", Strictness::Exact)
    {
        out.push(r);
    }
    if let Some(t) = read(root, ".tool-versions")
        && let Some(v) = t
            .lines()
            .find_map(|l| l.trim().strip_prefix("java ").map(str::to_owned))
        && let Some(r) = spec(&v, ".tool-versions", Strictness::Exact)
    {
        out.push(r);
    }
    for file in ["build.gradle.kts", "build.gradle"] {
        let Some(t) = read(root, file) else { continue };
        let vendor = first(r"JvmVendorSpec\.([A-Z_]+)", &t)
            .as_deref()
            .and_then(vendor_of);
        if let Some(v) = first(r"JavaLanguageVersion\.of\(\s*(\d+)\s*\)", &t)
            .or_else(|| first(r"jvmToolchain\(\s*(\d+)\s*\)", &t))
            && let Some(mut r) = spec(&v, file, Strictness::Exact)
        {
            r.vendor = vendor;
            out.push(r);
        }
        if let Some(v) = first(
            r#"(?:source|target)Compatibility\s*=?\s*(?:JavaVersion\.VERSION_)?['"]?([0-9._]+)"#,
            &t,
        ) && let Some(r) = spec(&v.replace('_', "."), file, Strictness::Minimum)
        {
            out.push(r);
        }
    }
    if let Some(t) = read(root, "pom.xml") {
        for tag in [
            "maven.compiler.release",
            "release",
            "maven.compiler.source",
            "source",
            "java.version",
        ] {
            let re = format!(
                r"<{}>\s*([0-9.]+)\s*</{}>",
                regex::escape(tag),
                regex::escape(tag)
            );
            if let Some(v) = first(&re, &t)
                && let Some(r) = spec(&v, "pom.xml", Strictness::Minimum)
            {
                out.push(r);
                break;
            }
        }
    }
    out
}
