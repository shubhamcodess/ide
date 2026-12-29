//! Finding installed JDKs. Nothing is executed: a JDK is a directory with
//! `bin/java` and a `release` file, which names its version and vendor.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// An installed JDK (or JRE).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Jdk {
    /// The JDK home (the directory that holds `bin` and `release`).
    pub home: PathBuf,
    /// `JAVA_VERSION` from the release file, e.g. `17.0.9` or `1.8.0_392`.
    pub version: String,
    /// Feature (major) version, e.g. 17 or 8.
    pub major: u32,
    /// `IMPLEMENTOR`, e.g. `Eclipse Adoptium`.
    pub implementor: Option<String>,
    /// Short vendor key when known (`temurin`, `corretto`, `zulu`, ...).
    pub vendor: Option<&'static str>,
    /// `IMAGE_TYPE` is `JRE`: it cannot compile.
    pub jre_only: bool,
    /// Where it was found (`JAVA_HOME`, `PATH`, `sdkman`, a directory).
    pub sources: Vec<String>,
}

/// Where to look. [`Probe::from_env`] reads the real environment; tests
/// build one by hand.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    /// `JAVA_HOME`.
    pub java_home: Option<PathBuf>,
    /// Directories on `PATH`.
    pub path: Vec<PathBuf>,
    /// Directories whose children are JDK homes, with a label.
    pub roots: Vec<(String, PathBuf)>,
    /// JDK homes named in the Windows registry.
    pub registry: Vec<PathBuf>,
    /// JDK homes a person named.
    pub own: Vec<PathBuf>,
}

impl Probe {
    /// The current machine's environment and the usual install places.
    #[must_use]
    pub fn from_env() -> Self {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = var("HOME").or_else(|| var("USERPROFILE"));
        let mut roots: Vec<(String, PathBuf)> = Vec::new();
        let mut add = |label: &str, p: PathBuf| roots.push((label.to_owned(), p));
        if let Some(h) = &home {
            add(
                "sdkman",
                var("SDKMAN_DIR")
                    .unwrap_or_else(|| h.join(".sdkman"))
                    .join("candidates/java"),
            );
            add("ide-downloads", h.join(".jdks"));
            add("gradle", h.join(".gradle/jdks"));
            add("asdf", h.join(".asdf/installs/java"));
            add("jabba", h.join(".jabba/jdk"));
            if cfg!(target_os = "macos") {
                add("user", h.join("Library/Java/JavaVirtualMachines"));
            }
        }
        if cfg!(windows) {
            for pf in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
                if let Some(p) = var(pf) {
                    for v in [
                        "Java",
                        "Eclipse Adoptium",
                        "Microsoft",
                        "Zulu",
                        "Amazon Corretto",
                        "BellSoft",
                        "OpenJDK",
                        "Semeru",
                    ] {
                        add("system", p.join(v));
                    }
                }
            }
        } else if cfg!(target_os = "macos") {
            add("system", PathBuf::from("/Library/Java/JavaVirtualMachines"));
            add("homebrew", PathBuf::from("/opt/homebrew/opt"));
        } else {
            for d in [
                "/usr/lib/jvm",
                "/usr/java",
                "/usr/local/java",
                "/opt/java",
                "/opt/jdk",
                "/opt",
            ] {
                add("system", PathBuf::from(d));
            }
        }
        Self {
            java_home: var("JAVA_HOME"),
            path: var("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default(),
            roots,
            registry: crate::registry::installed_homes(),
            own: Vec::new(),
        }
    }

    /// Adds the per-user install directory (`<toolchains>/jdk`) that
    /// `jdk.install` writes to.
    #[must_use]
    pub fn with_managed(mut self, toolchains: &Path) -> Self {
        let dir = crate::install::jdk_dir(toolchains);
        if !self.roots.iter().any(|(_, r)| *r == dir) {
            self.roots.insert(0, ("managed".to_owned(), dir));
        }
        self
    }
}

fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => p,
    }
}

fn java_exe(home: &Path) -> PathBuf {
    home.join("bin")
        .join(if cfg!(windows) { "java.exe" } else { "java" })
}

/// Reads a JDK home, or `None` when the directory is not one.
#[must_use]
pub fn read_home(home: &Path) -> Option<Jdk> {
    if !java_exe(home).is_file() {
        return None;
    }
    let text = std::fs::read_to_string(home.join("release")).ok()?;
    let field = |k: &str| {
        text.lines().find_map(|l| {
            let (key, v) = l.split_once('=')?;
            (key.trim() == k).then(|| v.trim().trim_matches('"').to_owned())
        })
    };
    let version = field("JAVA_VERSION")?;
    let major = major_of(&version)?;
    let implementor = field("IMPLEMENTOR").filter(|s| !s.is_empty());
    let vendor = implementor
        .as_deref()
        .and_then(vendor_of)
        .or_else(|| field("IMPLEMENTOR_VERSION").as_deref().and_then(vendor_of));
    Some(Jdk {
        home: home.to_path_buf(),
        version,
        major,
        implementor,
        vendor,
        jre_only: field("IMAGE_TYPE").is_some_and(|t| t.eq_ignore_ascii_case("JRE")),
        sources: Vec::new(),
    })
}

/// Version numbers of a Java version string; `1.8.0_392` becomes `[8, 0, 392]`.
#[must_use]
pub fn version_parts(v: &str) -> Vec<u32> {
    let mut parts: Vec<u32> = v
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map_while(|s| s.parse().ok())
        .collect();
    if parts.first() == Some(&1) && parts.len() > 1 {
        parts.remove(0);
    }
    parts
}

/// The feature version: `17.0.2` → 17, `1.8` → 8, `21` → 21.
#[must_use]
pub fn major_of(v: &str) -> Option<u32> {
    version_parts(v)
        .first()
        .copied()
        .filter(|m| (5..100).contains(m))
}

/// Short vendor keys and the words that name them (implementor strings,
/// SDKMAN suffixes, Gradle `JvmVendorSpec`, asdf and `.java-version` prefixes).
const VENDORS: &[(&str, &[&str])] = &[
    ("temurin", &["adoptium", "temurin", "adoptopenjdk", "tem"]),
    ("corretto", &["amazon", "corretto", "amzn"]),
    ("zulu", &["azul", "zulu"]),
    ("liberica", &["bellsoft", "liberica", "librca"]),
    ("microsoft", &["microsoft", "ms"]),
    ("graalvm", &["graalvm", "graal", "graalce"]),
    ("sapmachine", &["sap", "sapmachine", "sapmchn"]),
    ("semeru", &["ibm", "semeru", "sem"]),
    ("jetbrains", &["jetbrains", "jbr"]),
    ("oracle", &["oracle"]),
];

/// The vendor key a word or implementor string names.
#[must_use]
pub fn vendor_of(s: &str) -> Option<&'static str> {
    let lower = s.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    VENDORS.iter().find_map(|(key, names)| {
        names
            .iter()
            .any(|n| {
                words
                    .iter()
                    .any(|w| w == n || (n.len() > 3 && w.starts_with(n)))
            })
            .then_some(*key)
    })
}

/// Every JDK the probe can see, newest first, each home once.
#[must_use]
pub fn detect(probe: &Probe) -> Vec<Jdk> {
    let mut found: Vec<Jdk> = Vec::new();
    let mut keys: Vec<PathBuf> = Vec::new();
    let mut take = |dir: &Path, source: &str| {
        for home in [dir.to_path_buf(), dir.join("Contents/Home")] {
            let key = plain(home.canonicalize().unwrap_or_else(|_| home.clone()));
            if let Some(i) = keys.iter().position(|k| *k == key) {
                if let Some(j) = found.get_mut(i)
                    && !j.sources.iter().any(|s| s == source)
                {
                    j.sources.push(source.to_owned());
                }
                return;
            }
            if let Some(mut jdk) = read_home(&home) {
                jdk.sources.push(source.to_owned());
                keys.push(key);
                found.push(jdk);
                return;
            }
        }
    };
    if let Some(h) = &probe.java_home {
        take(h, "JAVA_HOME");
    }
    for dir in &probe.path {
        let exe = dir.join(if cfg!(windows) { "java.exe" } else { "java" });
        if let Ok(real) = exe.canonicalize()
            && let Some(home) = real.parent().and_then(Path::parent)
        {
            take(&plain(home.to_path_buf()), "PATH");
        }
    }
    for home in &probe.registry {
        take(&plain(home.clone()), "registry");
    }
    for home in &probe.own {
        take(&plain(home.clone()), "added by hand");
    }
    for (label, root) in &probe.roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            // SDKMAN keeps a `current` link to one of its own entries.
            if d.file_name().is_some_and(|n| n == "current") {
                continue;
            }
            take(&d, label);
        }
    }
    found.sort_by(|a, b| {
        version_parts(&b.version)
            .cmp(&version_parts(&a.version))
            .then_with(|| a.home.cmp(&b.home))
    });
    found
}
