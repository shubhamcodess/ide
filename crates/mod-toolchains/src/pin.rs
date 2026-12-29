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
        // Spring Boot's parent says a level too, in a file of its own.
        if out.is_empty()
            && let Some(v) = first(
                r"<artifactId>\s*spring-boot-starter-parent\s*</artifactId>\s*<version>\s*(\d+)\.",
                &t,
            )
        {
            let level = if v.parse::<u32>().is_ok_and(|v| v >= 3) {
                "17"
            } else {
                "8"
            };
            out.extend(spec(level, "pom.xml", Strictness::Minimum));
        }
    }
    if out.is_empty() {
        out.extend(in_scripts(root));
    }
    out
}

/// The highest version the scripts below the root ask for: those of modules,
/// and the shared ones in `buildSrc` and `build-logic`.
fn in_scripts(root: &Path) -> Option<Requirement> {
    const MOST: usize = 60;
    if !["settings.gradle.kts", "settings.gradle"]
        .iter()
        .any(|f| root.join(f).is_file())
    {
        return None;
    }
    let mut found: Vec<Requirement> = Vec::new();
    let (mut todo, mut read_so_far) = (vec![(root.to_path_buf(), 0)], 0);
    while let Some((dir, depth)) = todo.pop() {
        let shared = dir
            .strip_prefix(root)
            .is_ok_and(|r| r.starts_with("buildSrc") || r.starts_with("build-logic"));
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                let skip = name.starts_with('.')
                    || matches!(name.as_str(), "build" | "out" | "node_modules")
                    || (name == "src" && !shared);
                if !skip && depth < if shared { 6 } else { 3 } {
                    todo.push((path, depth + 1));
                }
                continue;
            }
            let script = name.ends_with(".gradle") || name.ends_with(".gradle.kts");
            if !(script || (shared && name.ends_with(".kt"))) || read_so_far >= MOST {
                continue;
            }
            read_so_far += 1;
            let Ok(t) = std::fs::read_to_string(&path) else {
                continue;
            };
            let file = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let exact = first(r"JavaLanguageVersion\.of\(\s*(\d+)\s*\)", &t)
                .or_else(|| first(r"jvmToolchain\(\s*(\d+)\s*\)", &t));
            let least = first(
                r#"(?:source|target)Compatibility\s*=?\s*(?:JavaVersion\.VERSION_)?['"]?([0-9._]+)"#,
                &t,
            );
            found.extend(match (exact, least) {
                (Some(v), _) => spec(&v, &file, Strictness::Exact),
                (None, Some(v)) => spec(&v.replace('_', "."), &file, Strictness::Minimum),
                _ => None,
            });
        }
    }
    found.into_iter().max_by_key(|r| r.major)
}

/// The oldest and the newest Java the Gradle of the repository's wrapper runs
/// with. `None` without a wrapper, or for one that is not known.
#[must_use]
pub fn gradle_runs_with(root: &Path) -> Option<(u32, u32)> {
    // From Gradle's compatibility matrix: since which version it runs with which Java.
    const SINCE: [((u32, u32), u32); 16] = [
        ((9, 4), 26),
        ((9, 1), 25),
        ((8, 14), 24),
        ((8, 10), 23),
        ((8, 8), 22),
        ((8, 5), 21),
        ((8, 3), 20),
        ((7, 6), 19),
        ((7, 5), 18),
        ((7, 3), 17),
        ((7, 0), 16),
        ((6, 7), 15),
        ((6, 3), 14),
        ((6, 0), 13),
        ((5, 4), 12),
        ((5, 0), 11),
    ];
    let t = read(root, "gradle/wrapper/gradle-wrapper.properties")?;
    let v = first(r"gradle-(\d+\.\d+)", &t)?;
    let (major, minor) = v.split_once('.')?;
    let have: (u32, u32) = (major.parse().ok()?, minor.parse().ok()?);
    let newest = SINCE.iter().find(|(since, _)| have >= *since)?.1;
    // One that is newer than this table may run with more than it says.
    let newest = if have > (9, 4) { u32::MAX } else { newest };
    Some((if major == "9" || have.0 > 9 { 17 } else { 8 }, newest))
}
