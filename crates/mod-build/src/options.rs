//! How the person wants Maven and Gradle to be called, wherever this program
//! calls them: reading libraries, compiling, tests and builds alike.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use plugin_sdk::ModuleContext;
use serde_json::Value;

use crate::model::Tool;

/// What is set for one project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The program to use in place of the wrapper and the one on the search path.
    pub program: Option<PathBuf>,
    /// Given with every call, before what the call is for.
    pub args: Vec<String>,
    /// Options of the tool's own JVM.
    pub vm: String,
}

/// Splits a line as a shell would, without anything a shell does besides.
#[must_use]
pub fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => (quote, any) = (Some(c), true),
            // On Windows a `\` is a part of a path.
            (q, '\\')
                if q != Some('\'')
                    && chars
                        .peek()
                        .is_some_and(|n| matches!(n, '"' | '\'' | '\\' | ' ')) =>
            {
                word.extend(chars.next());
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                any = false;
            }
            (_, c) => word.push(c),
        }
    }
    if any || !word.is_empty() {
        out.push(word);
    }
    out
}

impl Options {
    /// What the settings say for the build of `root`.
    #[must_use]
    pub fn of(ctx: &ModuleContext, root: &Path, tool: Tool) -> Self {
        Self::read(&|k| ctx.setting(k), root, tool)
    }

    fn read(setting: &dyn Fn(&str) -> Option<Value>, root: &Path, tool: Tool) -> Self {
        let name = match tool {
            Tool::Maven => "maven",
            Tool::Gradle => "gradle",
        };
        let get = |k: &str| setting(&format!("build.{name}.{k}"));
        let text = |k: &str| {
            get(k)
                .and_then(|v| v.as_str().map(|s| s.trim().to_owned()))
                .filter(|s| !s.is_empty())
        };
        let on = |k: &str| get(k).and_then(|v| v.as_bool()) == Some(true);
        let mut out = Self {
            vm: text("vm_options").unwrap_or_default(),
            ..Self::default()
        };
        let program = |home: &str| {
            let (dir, win) = (PathBuf::from(home).join("bin"), cfg!(windows));
            let names: &[&str] = match (tool, win) {
                (Tool::Maven, false) => &["mvn"],
                (Tool::Maven, true) => &["mvn.cmd", "mvn.bat"],
                (Tool::Gradle, false) => &["gradle"],
                (Tool::Gradle, true) => &["gradle.bat", "gradle.cmd"],
            };
            names.iter().map(|n| dir.join(n)).find(|p| p.is_file())
        };
        out.program = text("home").and_then(|h| program(&h));
        let mut add = |a: &[&str]| out.args.extend(a.iter().map(|s| (*s).to_owned()));
        if on("offline") {
            add(&["--offline"]);
        }
        match tool {
            Tool::Maven => {
                if let Some(f) = text("settings_file") {
                    add(&["-s", &f]);
                }
                if let Some(d) = text("local_repository") {
                    add(&[&format!("-Dmaven.repo.local={d}")]);
                }
                if let Some(t) = text("threads") {
                    add(&["-T", &t]);
                }
                if on("update_snapshots") {
                    add(&["-U"]);
                }
                let picked = setting("build.maven.profiles").unwrap_or_default();
                let picked: Vec<&str> = picked[root.to_string_lossy().as_ref()]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|p| !p.is_empty() && !p.contains([',', ' ']))
                    .collect();
                if !picked.is_empty() {
                    add(&["-P", &picked.join(",")]);
                }
            }
            Tool::Gradle => {
                if let Some(d) = text("user_home") {
                    add(&["--gradle-user-home", &d]);
                }
                if !out.vm.is_empty() {
                    let vm = format!("-Dorg.gradle.jvmargs={}", out.vm);
                    out.args.push(vm);
                }
            }
        }
        out.args
            .extend(text("arguments").map(|a| words(&a)).unwrap_or_default());
        out
    }

    /// The part that changes which libraries are found; `-T4` and the like do not.
    #[must_use]
    pub fn mark(&self) -> String {
        const SAME: [&str; 3] = ["--offline", "-U", "-T"];
        let mut out = Vec::new();
        let mut value = false;
        for a in &self.args {
            if !value && !SAME.contains(&a.as_str()) && !a.starts_with("-Dorg.gradle.jvmargs=") {
                out.push(a.as_str());
            }
            value = a == "-T";
        }
        out.join("\n")
    }

    /// What goes along beside the arguments.
    pub fn env(&self, tool: Tool, env: &mut BTreeMap<String, String>) {
        if tool == Tool::Maven && !self.vm.is_empty() {
            env.insert("MAVEN_OPTS".to_owned(), self.vm.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use serde_json::json;

    #[test]
    fn a_line_is_split_as_one_expects() {
        assert_eq!(
            words(r#"clean  install -Dname="a b" 'c d' x\ y C:\dir """#),
            [
                "clean",
                "install",
                "-Dname=a b",
                "c d",
                "x y",
                r"C:\dir",
                ""
            ]
        );
    }

    #[test]
    fn settings_become_arguments() {
        let all = json!({
            "build.maven.offline": true, "build.maven.settings_file": "/s.xml",
            "build.maven.arguments": "-Dx=1", "build.maven.vm_options": "-Xmx1g",
            "build.maven.profiles": {"/r": ["dev", "!slow"], "/other": ["x"]},
            "build.gradle.user_home": "/g", "build.gradle.vm_options": "-Xmx2g",
        });
        let get = |k: &str| all.get(k).cloned();
        let m = Options::read(&get, Path::new("/r"), Tool::Maven);
        assert_eq!(
            m.args,
            ["--offline", "-s", "/s.xml", "-P", "dev,!slow", "-Dx=1"]
        );
        assert_eq!(m.mark(), "-s\n/s.xml\n-P\ndev,!slow\n-Dx=1");
        let mut env = BTreeMap::new();
        m.env(Tool::Maven, &mut env);
        assert_eq!(env["MAVEN_OPTS"], "-Xmx1g");
        let g = Options::read(&get, Path::new("/r"), Tool::Gradle);
        assert_eq!(
            g.args,
            ["--gradle-user-home", "/g", "-Dorg.gradle.jvmargs=-Xmx2g"]
        );
    }
}
