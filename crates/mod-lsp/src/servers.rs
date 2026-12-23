//! Finding language servers and building their command lines.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// A language with a server.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Java, served by Eclipse JDT LS.
    Java,
    /// Kotlin, served by JetBrains kotlin-lsp.
    Kotlin,
}

impl Language {
    /// The language of a file, by extension.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension().and_then(|e| e.to_str()) {
            Some("java") => Some(Self::Java),
            Some("kt" | "kts") => Some(Self::Kotlin),
            _ => None,
        }
    }

    /// LSP `languageId`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Java => "java",
            Self::Kotlin => "kotlin",
        }
    }

    /// The setting that holds a server command of the person's own.
    #[must_use]
    pub fn command_key(self) -> &'static str {
        match self {
            Self::Java => "lsp.java.command",
            Self::Kotlin => "lsp.kotlin.command",
        }
    }
}

/// An Eclipse JDT LS installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JdtLs {
    /// Installation directory (holds `plugins/` and `config_*`).
    pub home: PathBuf,
    /// The Equinox launcher jar.
    pub launcher: PathBuf,
    /// The platform configuration directory.
    pub config: PathBuf,
}

/// The configuration directory name for this platform.
#[must_use]
pub fn config_dir_name(os: &str, arch: &str) -> &'static str {
    let arm = arch == "aarch64";
    match (os, arm) {
        ("macos", true) => "config_mac_arm",
        ("macos", false) => "config_mac",
        ("windows", _) => "config_win",
        (_, true) => "config_linux_arm",
        _ => "config_linux",
    }
}

/// Reads a JDT LS installation at `home`, if it is one.
#[must_use]
pub fn read_jdtls(home: &Path) -> Option<JdtLs> {
    let plugins = home.join("plugins");
    let mut launchers: Vec<PathBuf> = std::fs::read_dir(&plugins)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with("org.eclipse.equinox.launcher_") && n.ends_with(".jar")
            })
        })
        .collect();
    launchers.sort();
    let launcher = launchers.pop()?;
    let wanted = config_dir_name(std::env::consts::OS, std::env::consts::ARCH);
    let config = [wanted, wanted.trim_end_matches("_arm")]
        .iter()
        .map(|n| home.join(n))
        .find(|p| p.is_dir())?;
    Some(JdtLs {
        home: home.to_path_buf(),
        launcher,
        config,
    })
}

/// Where to look for servers. [`Probe::from_env`] reads the machine;
/// tests build one by hand.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    /// `JDTLS_HOME`.
    pub jdtls_home: Option<PathBuf>,
    /// `KOTLIN_LSP`: the kotlin-lsp launcher.
    pub kotlin_lsp: Option<PathBuf>,
    /// `PATH` entries.
    pub path: Vec<PathBuf>,
    /// Usual install directories to try for JDT LS.
    pub jdtls_dirs: Vec<PathBuf>,
    /// Where `lsp.install` puts servers (`<toolchains>/lsp`).
    pub managed: Option<PathBuf>,
}

impl Probe {
    /// The real environment.
    #[must_use]
    pub fn from_env() -> Self {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let path = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        let mut jdtls_dirs = Vec::new();
        if let Some(home) = var("HOME").or_else(|| var("USERPROFILE")) {
            jdtls_dirs.push(home.join(".local/share/jdtls"));
            jdtls_dirs.push(home.join("jdtls"));
        }
        if let Some(app) = var("LOCALAPPDATA") {
            jdtls_dirs.push(app.join("jdtls"));
        }
        for d in [
            "/opt/jdtls",
            "/usr/share/java/jdtls",
            "/usr/local/share/jdtls",
            "/opt/homebrew/opt/jdtls/libexec",
            "/usr/local/opt/jdtls/libexec",
        ] {
            jdtls_dirs.push(PathBuf::from(d));
        }
        Self {
            jdtls_home: var("JDTLS_HOME"),
            kotlin_lsp: var("KOTLIN_LSP"),
            path,
            jdtls_dirs,
            managed: None,
        }
    }

    /// Adds the directory `lsp.install` writes to.
    #[must_use]
    pub fn with_managed(mut self, toolchains: &Path) -> Self {
        self.managed = Some(crate::install::lsp_dir(toolchains));
        self
    }

    /// Installed copies of a server (`<prefix>-<version>`), newest first.
    fn installed(&self, prefix: &str) -> Vec<PathBuf> {
        let Some(dir) = &self.managed else {
            return Vec::new();
        };
        let lead = format!("{prefix}-");
        let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let version = name.strip_prefix(&lead)?;
                Some((mod_toolchains::jdk::version_parts(version), e.path()))
            })
            .collect();
        found.sort_by(|a, b| b.cmp(a));
        found.into_iter().map(|(_, p)| p).collect()
    }

    fn on_path(&self, names: &[&str]) -> Option<PathBuf> {
        self.path
            .iter()
            .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
            .find(|p| p.is_file())
    }

    /// Finds JDT LS: the setting, `JDTLS_HOME`, a copy `lsp.install` put in
    /// place, a `jdtls` launcher on `PATH` (its installation), then the
    /// usual directories.
    #[must_use]
    pub fn find_jdtls(&self, setting: Option<&Path>) -> Option<JdtLs> {
        let from_path = self
            .on_path(&["jdtls", "jdtls.bat", "jdtls.cmd"])
            .and_then(|p| p.canonicalize().ok())
            .and_then(|p| p.parent().and_then(Path::parent).map(Path::to_path_buf));
        setting
            .map(Path::to_path_buf)
            .into_iter()
            .chain(self.jdtls_home.clone())
            .chain(self.installed("jdtls"))
            .chain(from_path)
            .chain(self.jdtls_dirs.iter().cloned())
            .find_map(|home| read_jdtls(&home))
    }

    /// Finds the kotlin-lsp launcher: the setting, `KOTLIN_LSP`, a copy
    /// `lsp.install` put in place, then `PATH`.
    #[must_use]
    pub fn find_kotlin(&self, setting: Option<&Path>) -> Option<PathBuf> {
        setting
            .map(Path::to_path_buf)
            .into_iter()
            .chain(self.kotlin_lsp.clone())
            .chain(
                self.installed("kotlin")
                    .into_iter()
                    .filter_map(|d| kotlin_launcher(&d)),
            )
            .find(|p| p.is_file())
            .or_else(|| {
                self.on_path(&[
                    "kotlin-lsp",
                    "kotlin-lsp.sh",
                    "kotlin-lsp.cmd",
                    "kotlin-lsp.bat",
                ])
            })
    }
}

/// The Kotlin server's launcher inside an unpacked release.
#[must_use]
pub fn kotlin_launcher(dir: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["bin/intellij-server.exe"]
    } else {
        &["bin/intellij-server"]
    };
    names.iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// The Java executable of a JDK home.
#[must_use]
pub fn java_bin(java_home: &Path) -> PathBuf {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    java_home.join("bin").join(exe)
}

/// The Kotlin server's folder, from its launcher in `bin`.
#[must_use]
pub fn kotlin_home(launcher: &Path) -> Option<PathBuf> {
    Some(launcher.parent()?.parent()?.to_path_buf())
}

/// The Java inside the Kotlin server's own folder: what its sources are read
/// against on a machine with no JDK, where even `String` would be unknown.
#[must_use]
pub fn bundled_java(launcher: &Path) -> Option<PathBuf> {
    let jbr = launcher.parent()?.parent()?.join("jbr");
    [jbr.join("Contents/Home"), jbr]
        .into_iter()
        .find(|h| h.join("lib/modules").is_file())
}

/// The Kotlin server's options: over standard input and output, with its
/// settings and logs in `dir`, and nothing sent to its maker.
#[must_use]
pub fn kotlin_args(dir: &Path) -> Vec<String> {
    vec![
        "--stdio".to_owned(),
        format!("--system-path={}", dir.join("system").display()),
        "--data-sharing=none".to_owned(),
    ]
}

/// JDT LS command line (after the `java` executable). The installation's
/// configuration is used read-only; `config_area` is a writable copy-on-write
/// area, so a read-only install (`/opt`, a package manager) works.
#[must_use]
pub fn jdtls_args(
    ls: &JdtLs,
    config_area: &Path,
    data: &Path,
    heap_mb: u32,
    class_cache: Option<&Path>,
    lombok: Option<&Path>,
) -> Vec<String> {
    let mut args = vec![
        "-Declipse.application=org.eclipse.jdt.ls.core.id1".to_owned(),
        "-Dosgi.bundles.defaultStartLevel=4".to_owned(),
        "-Declipse.product=org.eclipse.jdt.ls.core.product".to_owned(),
        "-Dosgi.checkConfiguration=true".to_owned(),
        format!(
            "-Dosgi.sharedConfiguration.area={}",
            ls.config.to_string_lossy()
        ),
        "-Dosgi.sharedConfiguration.area.readOnly=true".to_owned(),
        "-Dosgi.configuration.cascaded=true".to_owned(),
        "-Dsun.zip.disableMemoryMapping=true".to_owned(),
        "-XX:+UseParallelGC".to_owned(),
        "-XX:GCTimeRatio=4".to_owned(),
        "-XX:AdaptiveSizePolicyWeight=90".to_owned(),
        "-Xms64m".to_owned(),
        format!("-Xmx{heap_mb}m"),
        "--add-modules=ALL-SYSTEM".to_owned(),
        "--add-opens".to_owned(),
        "java.base/java.util=ALL-UNNAMED".to_owned(),
        "--add-opens".to_owned(),
        "java.base/java.lang=ALL-UNNAMED".to_owned(),
        "-jar".to_owned(),
        ls.launcher.to_string_lossy().into_owned(),
        "-configuration".to_owned(),
        config_area.to_string_lossy().into_owned(),
        "-data".to_owned(),
        data.to_string_lossy().into_owned(),
    ];
    // A class-data archive the JVM writes on the first exit and maps on
    // later starts (Java 19+; JDT LS needs 21), so restarts skip most class
    // loading. It goes before `-jar`. Not with Lombok: the JVM refuses to write
    // an archive while a Java agent changes classes.
    if let Some(jar) = lombok {
        let at = args.iter().position(|a| a == "-jar").unwrap_or(0);
        args.insert(at, format!("-javaagent:{}", jar.to_string_lossy()));
    } else if let Some(cache) = class_cache {
        let at = args.iter().position(|a| a == "-jar").unwrap_or(0);
        args.splice(
            at..at,
            [
                "-XX:+AutoCreateSharedArchive".to_owned(),
                format!("-XX:SharedArchiveFile={}", cache.to_string_lossy()),
            ],
        );
    }
    args
}

/// JDT LS 1.40 and later need Java 21 to run (not to compile the code it
/// serves, which can target any version).
pub const JDTLS_MIN_JAVA: u32 = 21;
