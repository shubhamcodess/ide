//! Run configurations that other IDEs keep for a repository, read as run
//! profiles: IntelliJ's (`.idea/workspace.xml`, `.idea/runConfigurations`,
//! `.run`) and VS Code's (`.vscode/launch.json`). Nothing there is changed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::profile::{Kind, Launch, PortSpec, Profile};

/// A file larger than this is not read.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Neighbouring folders looked at: a project of several repositories keeps
/// its configurations in the first one that was opened.
const MAX_NEIGHBOURS: usize = 200;

/// One configuration found.
#[derive(Debug, Clone)]
pub struct Found {
    pub from: &'static str,
    /// The file it was read from.
    pub file: PathBuf,
    /// Its name there.
    pub title: String,
    pub profile: Profile,
}

/// Where a variable's value is in the keychain: small letters only, as every
/// key there.
#[must_use]
pub fn secret_key(run: &str, name: &str) -> String {
    let clean = |s: &str| -> String {
        s.to_lowercase()
            .chars()
            .map(|c| match c {
                'a'..='z' | '0'..='9' | '.' | '_' | '-' => c,
                _ => '_',
            })
            .collect()
    };
    format!("run/{}/{}", clean(run), clean(name))
}

/// Splits a command line the way a shell would, with both kinds of quotes.
#[must_use]
pub fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut open = false;
    let mut quote = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None | Some('"'), '\\') if chars.peek().is_some_and(|n| matches!(n, '"' | '\\')) => {
                if let Some(n) = chars.next() {
                    word.push(n);
                    open = true;
                }
            }
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                open = true;
            }
            (None, c) if c.is_whitespace() => {
                if open {
                    out.push(std::mem::take(&mut word));
                    open = false;
                }
            }
            (None, c) => {
                word.push(c);
                open = true;
            }
        }
    }
    if open {
        out.push(word);
    }
    out
}

/// Whether a name says that its value is a secret.
#[must_use]
pub fn secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase().replace(['-', '.'], "_");
    [
        "password",
        "passwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "private_key",
        "credential",
        "access_key",
        "accesskey",
        "connection_string",
        "connectionstring",
    ]
    .iter()
    .any(|w| n.contains(w))
}

/// A profile name made of the characters that are allowed.
#[must_use]
pub fn name_of(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let s: String = out.trim_matches(['-', '.']).chars().take(60).collect();
    if s.is_empty() { "run".to_owned() } else { s }
}

fn read(path: &Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    (m.is_file() && m.len() <= MAX_BYTES)
        .then(|| std::fs::read_to_string(path).ok())
        .flatten()
}

fn blank(name: &str, root: &Path) -> Profile {
    Profile {
        name: name_of(name),
        root: root.to_string_lossy().into_owned(),
        dev_profile: true,
        framework_tuning: false,
        compile: true,
        launch: Launch::Direct,
        ..Profile::default()
    }
}

fn spring(p: &mut Profile, profiles: Option<&str>) {
    p.kind = Kind::SpringBoot;
    p.ports = vec![PortSpec::own("http")];
    if let Some(a) = profiles.map(str::trim).filter(|a| !a.is_empty()) {
        p.props
            .insert("spring.profiles.active".to_owned(), a.to_owned());
    }
}

fn intellij(text: &str, file: &Path, project_dir: &Path, root: &Path, out: &mut Vec<Found>) {
    let Ok(doc) = roxmltree::Document::parse(text) else {
        return;
    };
    let dir = project_dir.to_string_lossy().into_owned();
    let expand = |s: &str| {
        s.replace("$PROJECT_DIR$", &dir)
            .replace("$MODULE_WORKING_DIR$", &root.to_string_lossy())
            .replace("$MODULE_DIR$", &root.to_string_lossy())
            .replace(
                "$USER_HOME$",
                &std::env::var("HOME")
                    .or_else(|_| std::env::var("USERPROFILE"))
                    .unwrap_or_default(),
            )
    };
    for c in doc
        .descendants()
        .filter(|n| n.has_tag_name("configuration"))
        .filter(|n| n.attribute("default") != Some("true"))
    {
        let kind = c.attribute("type").unwrap_or_default();
        if !matches!(
            kind,
            "Application" | "SpringBootApplicationConfigurationType" | "JetRunConfigurationType"
        ) {
            continue;
        }
        let option = |name: &str| {
            c.children()
                .find(|n| n.has_tag_name("option") && n.attribute("name") == Some(name))
                .and_then(|n| n.attribute("value"))
        };
        let Some(main) = option("SPRING_BOOT_MAIN_CLASS").or_else(|| option("MAIN_CLASS_NAME"))
        else {
            continue;
        };
        let title = c.attribute("name").unwrap_or(main);
        let mut p = blank(title, root);
        p.main = Some(main.to_owned());
        p.args = words(&expand(option("PROGRAM_PARAMETERS").unwrap_or_default()));
        p.vm_args = words(&expand(option("VM_PARAMETERS").unwrap_or_default()));
        p.cwd = option("WORKING_DIRECTORY")
            .map(expand)
            .filter(|d| !d.is_empty() && !d.contains('$'));
        for e in c.descendants().filter(|n| n.has_tag_name("env")) {
            if let (Some(k), Some(v)) = (e.attribute("name"), e.attribute("value")) {
                p.env.insert(k.to_owned(), expand(v));
            }
        }
        if kind.starts_with("SpringBoot") {
            spring(&mut p, option("ACTIVE_PROFILES"));
        }
        out.push(Found {
            from: "IntelliJ",
            file: file.to_path_buf(),
            title: title.to_owned(),
            profile: p,
        });
    }
}

/// JSON with comments and trailing commas, as VS Code writes it.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut inside = false;
    while let Some(c) = chars.next() {
        if inside {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == '"' {
                inside = false;
            }
            continue;
        }
        match c {
            '"' => {
                inside = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|n| *n != '\n') {
                    chars.next();
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for n in chars.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
            }
            '}' | ']' => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                }
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

fn vscode(text: &str, file: &Path, project_dir: &Path, root: &Path, out: &mut Vec<Found>) {
    let Ok(v) = serde_json::from_str::<Value>(&plain_json(text)) else {
        return;
    };
    let dir = project_dir.to_string_lossy().into_owned();
    let expand = |s: &str| {
        s.replace("${workspaceFolder}", &dir)
            .replace("${workspaceRoot}", &dir)
    };
    let list = |v: Option<&Value>| match v {
        Some(Value::String(s)) => words(&expand(s)),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(expand).collect(),
        _ => Vec::new(),
    };
    for c in v
        .get("configurations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let text = |k: &str| c.get(k).and_then(Value::as_str);
        if text("type") != Some("java") || text("request") != Some("launch") {
            continue;
        }
        let Some(main) = text("mainClass").filter(|m| !m.contains(['$', '/'])) else {
            continue;
        };
        let title = text("name").unwrap_or(main);
        let mut p = blank(title, root);
        p.main = Some(main.to_owned());
        p.args = list(c.get("args"));
        p.vm_args = list(c.get("vmArgs"));
        p.cwd = text("cwd").map(expand).filter(|d| !d.contains('$'));
        if let Some(env) = c.get("env").and_then(Value::as_object) {
            p.env = env
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), expand(v.as_str()?))))
                .collect::<BTreeMap<_, _>>();
        }
        out.push(Found {
            from: "VS Code",
            file: file.to_path_buf(),
            title: title.to_owned(),
            profile: p,
        });
    }
}

/// The configurations that start one of `mains` (class, module, Spring Boot)
/// of the repository at `root`.
#[must_use]
pub fn find(root: &Path, mains: &[(String, Option<String>, Kind)]) -> Vec<Found> {
    let mut dirs = vec![root.to_path_buf()];
    if let Some(up) = root.parent() {
        dirs.push(up.to_path_buf());
        let mut beside: Vec<PathBuf> = std::fs::read_dir(up)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p != root && (p.join(".idea").is_dir() || p.join(".vscode").is_dir()))
            .take(MAX_NEIGHBOURS)
            .collect();
        beside.sort();
        dirs.extend(beside);
    }
    let mut all = Vec::new();
    for d in &dirs {
        let mut files = vec![d.join(".idea").join("workspace.xml")];
        for sub in [d.join(".idea").join("runConfigurations"), d.join(".run")] {
            files.extend(
                std::fs::read_dir(sub)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|e| e == "xml")),
            );
        }
        for f in files {
            if let Some(t) = read(&f) {
                intellij(&t, &f, d, root, &mut all);
            }
        }
        let f = d.join(".vscode").join("launch.json");
        if let Some(t) = read(&f) {
            vscode(&t, &f, d, root, &mut all);
        }
    }
    let mut seen = BTreeSet::new();
    let mut out = shared(root);
    for mut f in all {
        let main = f.profile.main.clone().unwrap_or_default();
        let Some((_, module, kind)) = mains.iter().find(|(m, _, _)| *m == main) else {
            continue;
        };
        if !seen.insert((f.title.clone(), main)) {
            continue;
        }
        f.profile.module.clone_from(module);
        if *kind == Kind::SpringBoot && f.profile.kind != Kind::SpringBoot {
            spring(&mut f.profile, None);
        }
        out.push(f);
    }
    out
}

/// Settings the team keeps with the code, as `run.profile.export` writes them.
fn shared(root: &Path) -> Vec<Found> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(".run"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".run.toml"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|file| {
            let mut profile = Profile::from_toml(&read(&file)?).ok()?;
            profile.root = root.to_string_lossy().into_owned();
            Some(Found {
                from: "the repository",
                title: profile.name.clone(),
                file,
                profile,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn command_lines_and_names() {
        assert_eq!(
            words(r#"-Da=1 "-Db=x y" 'c d'e "" "q\"r""#),
            ["-Da=1", "-Db=x y", "c de", "", "q\"r"]
        );
        assert_eq!(name_of("Orders App (dev)"), "Orders-App-dev");
        assert!(secret_name("DB_PASSWORD") && secret_name("api-key") && !secret_name("DB_URL"));
    }

    #[test]
    fn configurations_of_both_ides() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        std::fs::create_dir_all(a.join(".vscode")).unwrap();
        std::fs::create_dir_all(b.join(".idea")).unwrap();
        std::fs::write(
            b.join(".idea/workspace.xml"),
            r#"<project><component name="RunManager">
<configuration default="true" type="Application"><option name="MAIN_CLASS_NAME" value="x.App"/></configuration>
<configuration name="App" type="Application"><envs><env name="K" value="v"/></envs>
<option name="MAIN_CLASS_NAME" value="x.App"/><option name="VM_PARAMETERS" value="-Duser.timezone=UTC"/>
<option name="WORKING_DIRECTORY" value="$PROJECT_DIR$/../a"/></configuration>
<configuration name="Other" type="Application"><option name="MAIN_CLASS_NAME" value="y.Other"/></configuration>
<configuration name="T" type="JUnit"><option name="MAIN_CLASS_NAME" value="x.App"/></configuration>
</component></project>"#,
        )
        .unwrap();
        std::fs::write(
            a.join(".vscode/launch.json"),
            r#"{ // mine
 "configurations": [{"type":"java","request":"launch","name":"Local app","mainClass":"x.App",
 "vmArgs":"-Xmx1g","args":["--u=http://x"],"env":{"A":"1"},"cwd":"${workspaceFolder}",},],}"#,
        )
        .unwrap();
        let mains = [("x.App".to_owned(), Some("m".to_owned()), Kind::SpringBoot)];
        let f = find(&a, &mains);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].from, "VS Code");
        assert_eq!(f[0].profile.args, ["--u=http://x"]);
        assert_eq!(f[0].profile.name, "Local-app");
        assert_eq!(f[1].profile.vm_args, ["-Duser.timezone=UTC"]);
        assert_eq!(f[1].profile.env["K"], "v");
        assert_eq!(f[1].profile.module.as_deref(), Some("m"));
        assert_eq!(f[1].profile.kind, Kind::SpringBoot);
        for x in &f {
            x.profile.validate().unwrap();
        }
    }

    #[test]
    fn a_key_of_the_keychain_has_small_letters() {
        assert_eq!(
            secret_key("Orders", "DB_PASS word"),
            "run/orders/db_pass_word"
        );
        assert!(crate::profile::secret_key_ok(&secret_key("a", "B")));
    }

    #[test]
    fn finds_what_the_team_shares() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".run")).unwrap();
        std::fs::write(
            tmp.path().join(".run/orders.run.toml"),
            "name = \"orders\"\nroot = \".\"\nmain = \"com.acme.Orders\"\n",
        )
        .unwrap();
        let found = find(tmp.path(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].profile.root, tmp.path().to_string_lossy());
    }
}
