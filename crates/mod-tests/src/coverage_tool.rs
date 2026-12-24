//! The coverage tool: JaCoCo's agent and report jars, downloaded once
//! against a checksum we chose, and a small helper of ours that the JDK
//! compiles from the sources in `java/` (ADR-0066).

use std::path::{Path, PathBuf};

use plugin_sdk::{JobSpec, ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::Value;

/// The pinned release (EPL-2.0).
pub const VERSION: &str = "0.8.16";
const AGENT_URL: &str = "https://repo1.maven.org/maven2/org/jacoco/org.jacoco.agent/0.8.16/org.jacoco.agent-0.8.16-runtime.jar";
/// Computed from jars whose SHA-1 is the one Maven Central publishes.
const AGENT_SHA256: &str = "37ae2f374ad77e85c59c6e5b46565226c3ac3cb460ac19de0bcb844ac2f43e33";
const CLI_URL: &str = "https://repo1.maven.org/maven2/org/jacoco/org.jacoco.cli/0.8.16/org.jacoco.cli-0.8.16-nodeps.jar";
const CLI_SHA256: &str = "1f2a806225623fbd9f53d1ee0e42a6975323de0adebe01c12fc464ed147d756a";
/// Size of both, for the question before the download.
pub const BYTES: u64 = 314_470 + 618_646;
const MAX_JAR_BYTES: u64 = 16 * 1024 * 1024;
/// Hosts the pinned files come from.
pub const HOSTS: &[&str] = &["repo1.maven.org:443"];
/// `{version, agent: {url, sha256}, cli: {url, sha256}}`, for a mirror or a
/// newer release.
pub const SETTING: &str = "tests.coverage.download";

const HOOK: &str = include_str!("../java/coverage/Hook.java");
const LISTENER: &str = include_str!("../java/coverage/Listener.java");
const LINES: &str = include_str!("../java/coverage/Lines.java");
/// The few JUnit Platform types the listener names, only to compile it.
const STUBS: &[(&str, &str)] = &[
    (
        "org/junit/platform/engine/TestSource.java",
        include_str!("../java/stubs/org/junit/platform/engine/TestSource.java"),
    ),
    (
        "org/junit/platform/engine/TestExecutionResult.java",
        include_str!("../java/stubs/org/junit/platform/engine/TestExecutionResult.java"),
    ),
    (
        "org/junit/platform/engine/support/descriptor/MethodSource.java",
        include_str!(
            "../java/stubs/org/junit/platform/engine/support/descriptor/MethodSource.java"
        ),
    ),
    (
        "org/junit/platform/engine/support/descriptor/ClassSource.java",
        include_str!("../java/stubs/org/junit/platform/engine/support/descriptor/ClassSource.java"),
    ),
    (
        "org/junit/platform/launcher/TestIdentifier.java",
        include_str!("../java/stubs/org/junit/platform/launcher/TestIdentifier.java"),
    ),
    (
        "org/junit/platform/launcher/TestExecutionListener.java",
        include_str!("../java/stubs/org/junit/platform/launcher/TestExecutionListener.java"),
    ),
];

/// One file to download.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Jar {
    pub url: String,
    pub sha256: String,
}

/// The release to use.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub version: String,
    pub agent: Jar,
    pub cli: Jar,
}

/// The release the setting names, else the pinned one.
///
/// # Errors
/// A malformed setting.
pub fn release(setting: Option<Value>) -> Result<Release, String> {
    let Some(v) = setting.filter(|v| !v.is_null()) else {
        return Ok(Release {
            version: VERSION.to_owned(),
            agent: Jar {
                url: AGENT_URL.to_owned(),
                sha256: AGENT_SHA256.to_owned(),
            },
            cli: Jar {
                url: CLI_URL.to_owned(),
                sha256: CLI_SHA256.to_owned(),
            },
        });
    };
    let r: Release = serde_json::from_value(v).map_err(|e| format!("`{SETTING}`: {e}"))?;
    let named = !r.version.is_empty()
        && !r.version.starts_with('.')
        && r.version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !named {
        return Err(format!(
            "`{SETTING}.version` may hold letters, digits and . - _ only"
        ));
    }
    if ![&r.agent.sha256, &r.cli.sha256]
        .iter()
        .all(|s| core_fetch::is_sha256(s))
    {
        return Err(format!(
            "`{SETTING}` needs a 64-digit hex sha256 for each file"
        ));
    }
    Ok(r)
}

/// Where the parts are on this computer.
#[derive(Debug, Clone)]
pub struct Kit {
    dir: PathBuf,
}

impl Kit {
    #[must_use]
    pub fn new(toolchains: &Path, version: &str) -> Self {
        Self {
            dir: toolchains
                .join("coverage")
                .join(format!("jacoco-{version}")),
        }
    }
    #[must_use]
    pub fn agent(&self) -> PathBuf {
        self.dir.join("agent.jar")
    }
    #[must_use]
    pub fn cli(&self) -> PathBuf {
        self.dir.join("cli.jar")
    }
    #[must_use]
    pub fn ready(&self) -> bool {
        self.agent().is_file() && self.cli().is_file()
    }
    fn helper(&self) -> PathBuf {
        let all = [HOOK, LISTENER, LINES].concat();
        let sum = core_fetch::sha256_bytes(all.as_bytes());
        self.dir
            .join(format!("helper-{}", sum.get(..12).unwrap_or(&sum)))
    }

    /// Options for the JVM of the tests. `helped` says the helper is there.
    #[must_use]
    pub fn vm_args(&self, exec: &Path, includes: &[String], helped: bool) -> Vec<String> {
        let mut agent = format!(
            "-javaagent:{}=destfile={},append=true",
            self.agent().display(),
            exec.display()
        );
        if !includes.is_empty() {
            agent.push_str(",includes=");
            agent.push_str(&includes.join(":"));
        }
        let mut out = vec![agent];
        if helped {
            let h = self.helper();
            out.push(format!(
                "-javaagent:{}={}",
                h.join("hook.jar").display(),
                h.join("listener.jar").display()
            ));
        }
        out
    }

    /// Compiles the helper once per release of it.
    ///
    /// # Errors
    /// The JDK cannot compile it.
    pub async fn help(&self, ctx: &ModuleContext, jdk: &Path) -> Result<(), PluginError> {
        let dest = self.helper();
        if dest.join("listener.jar").is_file() {
            return Ok(());
        }
        let fail = |e: std::io::Error| PluginError::Failed(format!("the coverage helper: {e}"));
        let tmp = self.dir.join("helper.tmp");
        if tmp.exists() {
            std::fs::remove_dir_all(&tmp).map_err(fail)?;
        }
        let mut files = Vec::new();
        for (path, text) in STUBS.iter().copied().chain([
            ("coverage/Hook.java", HOOK),
            ("coverage/Listener.java", LISTENER),
            ("coverage/Lines.java", LINES),
        ]) {
            let f = tmp.join("src").join(path);
            if let Some(d) = f.parent() {
                std::fs::create_dir_all(d).map_err(fail)?;
            }
            std::fs::write(&f, text).map_err(fail)?;
            files.push(f.to_string_lossy().into_owned());
        }
        let service = "META-INF/services/org.junit.platform.launcher.TestExecutionListener";
        std::fs::create_dir_all(tmp.join("META-INF/services")).map_err(fail)?;
        std::fs::write(tmp.join(service), "coverage.Listener\n").map_err(fail)?;
        std::fs::write(tmp.join("hook.mf"), "Premain-Class: coverage.Hook\n").map_err(fail)?;
        let run = async |tool: &str, args: Vec<String>| {
            let r = ctx
                .run_job(job(
                    "coverage-helper",
                    tool_of(jdk, tool),
                    args,
                    &tmp,
                    60_000,
                ))
                .await?;
            if r.success() {
                Ok(())
            } else {
                Err(PluginError::Failed(format!(
                    "the coverage helper could not be built: {}",
                    r.output.join("\n")
                )))
            }
        };
        let words = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let mut compile = words(&[
            "-Xlint:-options",
            "-nowarn",
            "-encoding",
            "UTF-8",
            "--release",
        ]);
        compile.push("8".to_owned());
        compile.extend(words(&["-d", "."]));
        compile.push("-cp".to_owned());
        compile.push(class_path(&[&self.agent(), &self.cli()]));
        compile.extend(files);
        if run("javac", compile.clone()).await.is_err() {
            // A JDK that no longer writes class files for Java 8.
            if let Some(r) = compile.iter_mut().find(|a| *a == "8") {
                "11".clone_into(r);
            }
            run("javac", compile).await?;
        }
        run(
            "jar",
            words(&["cfm", "hook.jar", "hook.mf", "coverage/Hook.class"]),
        )
        .await?;
        run(
            "jar",
            words(&["cf", "listener.jar", "coverage/Listener.class", service]),
        )
        .await?;
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(fail)?;
        }
        std::fs::rename(&tmp, &dest).map_err(fail)
    }

    /// The job that writes a report from what is kept.
    #[must_use]
    pub fn report(
        &self,
        jdk: &Path,
        store: &crate::coverage::Store,
        name: &str,
        extra: Vec<String>,
    ) -> JobSpec {
        let mut args = vec![
            "-Xmx1g".to_owned(),
            "-Dfile.encoding=UTF-8".to_owned(),
            "-jar".to_owned(),
            self.cli().to_string_lossy().into_owned(),
            "report".to_owned(),
            store.exec().to_string_lossy().into_owned(),
            "--classfiles".to_owned(),
            store.classes().to_string_lossy().into_owned(),
            "--name".to_owned(),
            name.to_owned(),
        ];
        args.extend(extra);
        job(
            "coverage-report",
            tool_of(jdk, "java"),
            args,
            &store.0,
            300_000,
        )
    }

    /// The job that says which test ran which line of one source.
    #[must_use]
    pub fn lines(
        &self,
        jdk: &Path,
        store: &crate::coverage::Store,
        package: &str,
        file: &str,
        classes: &[PathBuf],
    ) -> JobSpec {
        let mut args = vec![
            "-Xmx1g".to_owned(),
            "-cp".to_owned(),
            class_path(&[&self.helper(), &self.cli()]),
            "coverage.Lines".to_owned(),
            store.exec().to_string_lossy().into_owned(),
            package.to_owned(),
            file.to_owned(),
        ];
        args.extend(classes.iter().map(|c| c.to_string_lossy().into_owned()));
        let mut j = job(
            "coverage-lines",
            tool_of(jdk, "java"),
            args,
            &store.0,
            60_000,
        );
        j.tail_lines = 20_000;
        j
    }
}

fn tool_of(jdk: &Path, name: &str) -> PathBuf {
    jdk.join("bin").join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    })
}

fn class_path(parts: &[&Path]) -> String {
    parts
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(if cfg!(windows) { ";" } else { ":" })
}

fn job(name: &str, program: PathBuf, args: Vec<String>, cwd: &Path, timeout_ms: u64) -> JobSpec {
    JobSpec {
        name: name.to_owned(),
        program,
        args,
        cwd: Some(cwd.to_path_buf()),
        env: std::collections::BTreeMap::new(),
        timeout_ms,
        memory_bytes: None,
        tail_lines: 200,
    }
}

/// Gets the two files when they are not here yet.
///
/// # Errors
/// Downloads are off, or one failed.
pub async fn install(ctx: &ModuleContext, kit: &Kit, r: Release) -> Result<bool, PluginError> {
    if kit.ready() {
        return Ok(false);
    }
    mod_toolchains::downloads_allowed(ctx)?;
    for (jar, dest) in [(r.agent, kit.agent()), (r.cli, kit.cli())] {
        if dest.is_file() {
            continue;
        }
        let allow = mod_toolchains::network_allow(ctx, &jar.url);
        mod_toolchains::blocking(move || {
            core_fetch::Fetcher::new(&mod_toolchains::user_agent()).download(
                &jar.url,
                &dest,
                &jar.sha256.to_ascii_lowercase(),
                MAX_JAR_BYTES,
                &allow,
            )
        })
        .await?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use serde_json::json;

    #[test]
    fn the_pinned_files_are_on_a_declared_host() {
        let r = release(None).unwrap();
        for j in [&r.agent, &r.cli] {
            assert!(core_fetch::is_sha256(&j.sha256) && j.url.contains(VERSION));
            let host = format!("{}:443", j.url.split('/').nth(2).unwrap());
            assert!(HOSTS.contains(&host.as_str()));
        }
    }

    #[test]
    fn a_mirror_needs_a_version_and_checksums() {
        let jar = |s: &str| json!({ "url": "https://m/x.jar", "sha256": s });
        let ok = "a".repeat(64);
        let set = |v: &str, s: &str| json!({ "version": v, "agent": jar(s), "cli": jar(s) });
        assert_eq!(release(Some(set("0.9.0", &ok))).unwrap().version, "0.9.0");
        for bad in [set("../x", &ok), set("1", "abc"), json!({ "version": "1" })] {
            assert!(release(Some(bad)).is_err());
        }
    }

    #[test]
    fn the_agent_is_told_what_to_look_at() {
        let k = Kit::new(Path::new("/t"), "1");
        let a = k.vm_args(Path::new("/c/x.exec"), &["a.*".into(), "b.*".into()], true);
        assert_eq!(
            a[0],
            "-javaagent:/t/coverage/jacoco-1/agent.jar=destfile=/c/x.exec,append=true,includes=a.*:b.*"
        );
        assert!(a[1].contains("hook.jar=") && a[1].ends_with("listener.jar"));
        assert_eq!(k.vm_args(Path::new("/x"), &[], false).len(), 1);
    }
}
