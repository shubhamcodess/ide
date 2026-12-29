//! Run profiles: how to run one service, and the layers its environment and
//! properties come from (§12.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What kind of program a profile runs; it decides the framework defaults.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A plain `main` class.
    #[default]
    Main,
    /// A Spring Boot application.
    SpringBoot,
    /// A Kafka Streams application (plain or Spring).
    KafkaStreams,
    /// Tests, run by the test module through the build: `main` is the class
    /// (none for a whole module) and `method` the method.
    Tests,
    /// Phases, goals or tasks of Maven or Gradle: `goals`, and done when they are.
    Build,
}

/// How the process is started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Launch {
    /// `java -cp <cached classpath> <main>`: no build tool kept alive.
    #[default]
    Direct,
    /// The build tool's run task (`spring-boot:run`, `bootRun`, `run`).
    BuildTool,
}

/// A port the run manager picks a free number for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortSpec {
    /// Name shown in the process list (`http`, `management`, ...).
    pub name: String,
    /// System property that receives it (`server.port`).
    #[serde(default)]
    pub property: Option<String>,
    /// Environment variable that receives it.
    #[serde(default)]
    pub env: Option<String>,
    /// A fixed number instead of a free one.
    #[serde(default)]
    pub fixed: Option<u16>,
    /// The application chooses it by its own settings; it is read from what
    /// the application says when it starts.
    #[serde(default)]
    pub own: bool,
}

impl PortSpec {
    /// A port the application chooses itself.
    #[must_use]
    pub fn own(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            property: None,
            env: None,
            fixed: None,
            own: true,
        }
    }
}

/// When a started service counts as ready (for groups and dependencies).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// Name of a port in `ports` that accepts connections when ready.
    #[serde(default)]
    pub port: Option<String>,
    /// Text that appears in the log when ready.
    #[serde(default)]
    pub log: Option<String>,
    /// How long to wait.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// Kafka settings applied per developer (§12.1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KafkaSpec {
    /// Bootstrap servers.
    #[serde(default)]
    pub bootstrap: Option<String>,
    /// Property that receives them (default `spring.kafka.bootstrap-servers`).
    #[serde(default)]
    pub bootstrap_property: Option<String>,
    /// Properties holding consumer group ids or Streams application ids;
    /// each gets the developer's suffix so two people never share a group.
    #[serde(default)]
    pub group_properties: Vec<String>,
    /// Property for the Kafka Streams state directory; it gets a directory
    /// of its own per run.
    #[serde(default)]
    pub state_dir_property: Option<String>,
}

fn yes() -> bool {
    true
}

/// How to run one service.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Unique within its workspace.
    pub name: String,
    /// Workspace, or none for a profile shared by every workspace.
    #[serde(default)]
    pub ws: Option<String>,
    /// The worktree it runs from.
    pub root: String,
    /// Build module (Maven artifact or Gradle project) holding the main.
    #[serde(default)]
    pub module: Option<String>,
    #[serde(default)]
    pub kind: Kind,
    /// Main class.
    #[serde(default)]
    pub main: Option<String>,
    /// The test method, for tests.
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub launch: Launch,
    /// For a build: what the tool is told, one word each.
    #[serde(default)]
    pub goals: Vec<String>,
    /// Program arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// JVM options; they come after the dev profile, so they win.
    #[serde(default)]
    pub vm_args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// System properties (`-D`).
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    /// Environment variables filled from the keychain at launch: name → key.
    #[serde(default)]
    pub secret_env: BTreeMap<String, String>,
    /// System properties filled from the keychain at launch: name → key.
    #[serde(default)]
    pub secret_props: BTreeMap<String, String>,
    /// Maximum heap in MB (dev profile default otherwise).
    #[serde(default)]
    pub heap_mb: Option<u32>,
    /// Apply the dev JVM profile (§12.3).
    #[serde(default = "yes")]
    pub dev_profile: bool,
    /// Apply the framework overrides (Spring, Kafka).
    #[serde(default = "yes")]
    pub framework_tuning: bool,
    /// Spring only: `false` turns the web server off (pure Kafka workers).
    #[serde(default)]
    pub web: Option<bool>,
    /// `newest` (default: a JDK 25+ when installed), `repo`, or a major
    /// version such as `21`.
    #[serde(default)]
    pub runtime: Option<String>,
    #[serde(default)]
    pub ports: Vec<PortSpec>,
    /// Profiles to start first (in the same workspace).
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub ready: Option<Ready>,
    #[serde(default)]
    pub kafka: Option<KafkaSpec>,
    /// Explicit classpath; otherwise the cached one from the build module.
    #[serde(default)]
    pub classpath: Vec<String>,
    /// Compile through the build tool before a direct launch.
    #[serde(default = "yes")]
    pub compile: bool,
    /// Working directory relative to the root (default: the module's directory).
    #[serde(default)]
    pub cwd: Option<String>,
    /// Service group it belongs to, for group-level layers and starts.
    #[serde(default)]
    pub group: Option<String>,
    /// Folder it is shown in, in the list of run settings.
    #[serde(default)]
    pub folder: Option<String>,
    /// Goals or tasks run one after the other before it is built and started.
    #[serde(default)]
    pub before: Vec<Vec<String>>,
    /// Test classes and what they need are on the class path, too.
    #[serde(default)]
    pub test_classpath: bool,
    /// So are libraries that only the compiler sees ("provided", `compileOnly`).
    #[serde(default)]
    pub provided: bool,
    /// The run window stays as it is when this starts.
    #[serde(default)]
    pub quiet: bool,
    /// For tests with coverage: only these packages or classes (`com.shop.*`).
    #[serde(default)]
    pub cover: Vec<String>,
}

/// A name that is safe as a file name and a process name.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !name.starts_with('.')
}

/// The name of a setting: also with blanks and letters of any language, as people write
/// them. Not what separates it from its workspace, nor what a file cannot be called.
#[must_use]
pub fn valid_title(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 64
        && name.trim() == name
        && !name.starts_with('.')
        && !name.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | ','
                )
        })
}

impl Profile {
    /// With the places filled in that differ from computer to computer.
    #[must_use]
    pub fn filled(&self, root: &std::path::Path, module: Option<&str>) -> Self {
        let dir = module.map_or_else(|| root.to_path_buf(), |m| root.join(m));
        let home = std::env::home_dir().unwrap_or_default();
        let at = [
            ("$PROJECT_DIR$", root.to_string_lossy()),
            ("$MODULE_DIR$", dir.to_string_lossy()),
            ("$USER_HOME$", home.to_string_lossy()),
        ];
        let fill = |s: &mut String| {
            if s.contains('$') {
                for (name, value) in &at {
                    *s = s.replace(name, value);
                }
            }
        };
        let mut p = self.clone();
        p.args.iter_mut().for_each(fill);
        p.vm_args.iter_mut().for_each(fill);
        p.env.values_mut().for_each(fill);
        p.props.values_mut().for_each(fill);
        p.cwd.iter_mut().for_each(fill);
        p
    }

    /// Checks the fields that would make a launch fail late.
    ///
    /// # Errors
    /// What is wrong, in words.
    pub fn validate(&self) -> Result<(), String> {
        if !valid_title(&self.name) {
            return Err(format!(
                "profile name `{}`: up to 64 characters, none of / \\ : * ? \" < > | ,",
                self.name
            ));
        }
        if self.root.trim().is_empty() {
            return Err("a profile needs the worktree `root` it runs from".into());
        }
        if self.kind == Kind::Build {
            if self.goals.iter().all(|g| g.trim().is_empty()) {
                return Err("a build needs at least one goal or task".into());
            }
        } else if self.kind != Kind::Tests
            && self.launch == Launch::Direct
            && self.main.as_deref().is_none_or(str::is_empty)
        {
            return Err("a direct launch needs the `main` class".into());
        }
        if let Some(main) = &self.main
            && !main
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '$'))
        {
            return Err(format!("`{main}` is not a class name"));
        }
        if let Some(h) = self.heap_mb
            && !(16..=65_536).contains(&h)
        {
            return Err(format!("heap_mb {h} is out of range (16 to 65536)"));
        }
        let mut seen = Vec::new();
        for p in &self.ports {
            if !valid_name(&p.name) || seen.contains(&p.name) {
                return Err(format!("port name `{}` is not valid or not unique", p.name));
            }
            seen.push(p.name.clone());
        }
        if let Some(r) = &self.ready
            && let Some(port) = &r.port
            && !self.ports.iter().any(|p| &p.name == port)
        {
            return Err(format!(
                "ready.port `{port}` is not one of the profile's ports"
            ));
        }
        if self
            .before
            .iter()
            .any(|s| s.len() == 1 && s.first().is_some_and(|w| w == crate::plain::PROGRAM))
        {
            return Err("a step that starts with `$` needs the program after it".into());
        }
        if self.depends_on.iter().any(|d| d == &self.name) {
            return Err("a profile cannot depend on itself".into());
        }
        for (k, v) in self.secret_env.iter().chain(&self.secret_props) {
            if !secret_key_ok(v) {
                return Err(format!("{k}: secret key `{v}` must start with `run/`"));
            }
        }
        Ok(())
    }

    /// JVM options, with every `-Dname=value` among them taken out as a
    /// property: only so it counts more than a default, and is seen.
    #[must_use]
    pub fn options(&self) -> (Vec<String>, BTreeMap<String, String>) {
        let mut rest = Vec::new();
        let mut props = BTreeMap::new();
        for a in &self.vm_args {
            match a.strip_prefix("-D").filter(|d| !d.is_empty()) {
                Some(d) => {
                    let (k, v) = d.split_once('=').unwrap_or((d, ""));
                    props.insert(k.to_owned(), v.to_owned());
                }
                None => rest.push(a.clone()),
            }
        }
        props.extend(self.props.clone());
        (rest, props)
    }

    /// The profile as TOML, for sharing as a file.
    ///
    /// # Errors
    /// Serialisation failed.
    pub fn to_toml(&self) -> Result<String, String> {
        let mut p = self.clone();
        p.ws = None;
        toml::to_string_pretty(&p).map_err(|e| e.to_string())
    }

    /// A profile from TOML.
    ///
    /// # Errors
    /// The text is not a valid profile.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let p: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        p.validate()?;
        Ok(p)
    }
}

/// Secrets for runs live under `run/` in the keychain.
#[must_use]
pub fn secret_key_ok(key: &str) -> bool {
    key.strip_prefix("run/")
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(".."))
}

/// Where a value came from, the weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// Dev profile and framework overrides.
    Defaults,
    /// Shared by everything in a folder.
    Folder,
    /// The profile itself.
    Profile,
    /// The workspace's layer.
    Workspace,
    /// The service group's layer.
    Group,
    /// Set by the run manager (ports, Kafka isolation).
    Managed,
    /// Given for this run only.
    Instance,
    /// Program arguments that Spring Boot reads as properties.
    Arguments,
}

/// A value and where it was set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// For a secret its key, until it is read for a launch.
    pub value: String,
    pub layer: Layer,
    /// Which folder, workspace or group.
    pub from: Option<String>,
    pub secret: bool,
    /// What it took the place of, oldest first.
    pub overrides: Vec<Entry>,
}

impl Entry {
    fn shown(&self) -> Value {
        let mut v = json!({ "layer": self.layer });
        if let Some(f) = &self.from {
            v["from"] = json!(f);
        }
        if self.secret {
            v["secret"] = json!(true);
        } else {
            v["value"] = json!(self.value);
        }
        if !self.overrides.is_empty() {
            v["overrides"] = self.overrides.iter().map(Self::shown).collect();
        }
        v
    }
}

type Pairs = BTreeMap<String, String>;

/// What one layer sets. Secrets are named by their keys in the keychain.
#[derive(Debug, Clone, Copy)]
pub struct Sets<'a> {
    pub env: &'a Pairs,
    pub props: &'a Pairs,
    pub secret_env: &'a Pairs,
    pub secret_props: &'a Pairs,
}

/// Effective environment and properties, each with where it came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effective {
    pub env: BTreeMap<String, Entry>,
    pub props: BTreeMap<String, Entry>,
}

impl Effective {
    /// Puts what a layer sets on top of what is there.
    pub fn layer(&mut self, layer: Layer, from: Option<&str>, sets: Sets<'_>) {
        for (env, src, secret) in [
            (true, sets.env, false),
            (false, sets.props, false),
            (true, sets.secret_env, true),
            (false, sets.secret_props, true),
        ] {
            let map = if env { &mut self.env } else { &mut self.props };
            for (k, v) in src {
                let overrides = map
                    .remove(k)
                    .map(|mut old| {
                        let mut all = std::mem::take(&mut old.overrides);
                        all.push(old);
                        all
                    })
                    .unwrap_or_default();
                map.insert(
                    k.clone(),
                    Entry {
                        value: v.clone(),
                        layer,
                        from: from.map(str::to_owned),
                        secret,
                        overrides,
                    },
                );
            }
        }
    }

    /// The same for one without secrets.
    pub fn plain(&mut self, layer: Layer, env: &Pairs, props: &Pairs) {
        let none = Pairs::new();
        self.layer(
            layer,
            None,
            Sets {
                env,
                props,
                secret_env: &none,
                secret_props: &none,
            },
        );
    }

    /// The keys of the secrets that count.
    pub fn secrets(&self) -> impl Iterator<Item = &str> {
        self.env
            .values()
            .chain(self.props.values())
            .filter(|e| e.secret)
            .map(|e| e.value.as_str())
    }

    /// For showing: a secret has no value there.
    #[must_use]
    pub fn shown(&self) -> Value {
        let show = |m: &BTreeMap<String, Entry>| -> Value {
            m.iter()
                .map(|(k, e)| (k.clone(), e.shown()))
                .collect::<serde_json::Map<_, _>>()
                .into()
        };
        json!({ "env": show(&self.env), "props": show(&self.props) })
    }
}

/// Values that several runs share.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerSpec {
    /// `folder`, `workspace` or `group`.
    pub scope: String,
    /// The path of the folder, or the name of the workspace or group.
    pub name: String,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    /// Name to its key in the keychain.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secret_env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secret_props: BTreeMap<String, String>,
}

impl LayerSpec {
    /// What is wrong with it, in a sentence.
    ///
    /// # Errors
    /// The scope, the name or a secret's key cannot be used.
    pub fn validate(&self) -> Result<(), String> {
        let named = !self.name.trim().is_empty();
        match self.scope.as_str() {
            "folder" if !std::path::Path::new(&self.name).is_absolute() => {
                return Err("shared values of a folder need its whole path as `name`".into());
            }
            "folder" => {}
            "workspace" | "group" if named => {}
            "workspace" | "group" => {
                return Err("a layer needs the workspace or group `name`".into());
            }
            _ => return Err("a layer's scope is `folder`, `workspace` or `group`".into()),
        }
        for (k, v) in self.secret_env.iter().chain(&self.secret_props) {
            if !secret_key_ok(v) {
                return Err(format!("{k}: secret key `{v}` must start with `run/`"));
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn sets(&self) -> Sets<'_> {
        Sets {
            env: &self.env,
            props: &self.props,
            secret_env: &self.secret_env,
            secret_props: &self.secret_props,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn base() -> Profile {
        Profile {
            name: "pay".into(),
            root: "/w/pay".into(),
            main: Some("com.acme.Pay".into()),
            dev_profile: true,
            framework_tuning: true,
            compile: true,
            ..Profile::default()
        }
    }

    #[test]
    fn validates() {
        assert!(base().validate().is_ok());
        let mut p = base();
        p.name = "a/b".into();
        assert!(p.validate().is_err());
        let mut p = base();
        p.main = None;
        assert!(p.validate().is_err());
        p.launch = Launch::BuildTool;
        assert!(p.validate().is_ok());
        let mut p = base();
        p.secret_env
            .insert("DB_PASSWORD".into(), "catalog/github".into());
        assert!(p.validate().unwrap_err().contains("run/"));
        let mut p = base();
        p.ready = Some(Ready {
            port: Some("http".into()),
            ..Ready::default()
        });
        assert!(p.validate().is_err());
    }

    #[test]
    fn toml_round_trip_drops_the_workspace() {
        let mut p = base();
        p.ws = Some("payments".into());
        p.props.insert("server.port".into(), "0".into());
        let text = p.to_toml().unwrap();
        assert!(!text.contains("payments"));
        let back = Profile::from_toml(&text).unwrap();
        assert_eq!(back.props, p.props);
        assert!(back.dev_profile && back.compile);
        assert!(
            Profile::from_toml("name = \"x\"\nroot = \"/r\"\nmain = \"A\"\nbogus = 1\n").is_err()
        );
    }

    #[test]
    fn layers_keep_their_history() {
        let mut e = Effective::default();
        let m = |k: &str, v: &str| BTreeMap::from([(k.to_owned(), v.to_owned())]);
        let none = BTreeMap::new();
        e.plain(Layer::Profile, &m("A", "1"), &m("p", "x"));
        e.layer(
            Layer::Folder,
            Some("/w"),
            Sets {
                env: &none,
                props: &none,
                secret_env: &m("A", "run/a"),
                secret_props: &none,
            },
        );
        assert_eq!(e.secrets().collect::<Vec<_>>(), ["run/a"]);
        assert_eq!(
            e.shown()["env"]["A"],
            json!({
                "layer": "folder", "from": "/w", "secret": true,
                "overrides": [{ "layer": "profile", "value": "1" }],
            })
        );
        // Another value over it: the secret is not needed any more.
        e.plain(Layer::Group, &m("A", "3"), &none);
        assert_eq!(e.secrets().count(), 0);
        assert_eq!(
            e.shown()["env"]["A"]["overrides"].as_array().unwrap().len(),
            2
        );
        assert_eq!(e.props["p"].layer, Layer::Profile);
    }

    #[test]
    fn properties_among_the_options_are_properties() {
        let mut p = base();
        p.vm_args = ["-Xmx1g", "-Da=1", "-Durl=x=y", "-Dflag", "-Da=2"]
            .map(String::from)
            .to_vec();
        p.props.insert("flag".into(), "on".into());
        let (rest, props) = p.options();
        assert_eq!(rest, ["-Xmx1g"]);
        assert_eq!(props["a"], "2");
        assert_eq!(props["url"], "x=y");
        assert_eq!(props["flag"], "on");
    }

    #[test]
    fn places_are_filled_in() {
        let p = Profile {
            args: vec!["--conf=$MODULE_DIR$/a.yml".into(), "$5".into()],
            cwd: Some("$PROJECT_DIR$".into()),
            ..Profile::default()
        };
        let f = p.filled(std::path::Path::new("/w/shop"), Some("app"));
        assert_eq!(f.args, ["--conf=/w/shop/app/a.yml", "$5"]);
        assert_eq!(f.cwd.as_deref(), Some("/w/shop"));
    }

    #[test]
    fn steps_before_survive_the_shared_file() {
        let p = Profile {
            name: "a".into(),
            root: ".".into(),
            main: Some("x.A".into()),
            before: vec![vec!["generate-sources".into(), "-Pdev".into()]],
            env: [("K".to_owned(), "v".to_owned())].into(),
            ..Profile::default()
        };
        assert_eq!(Profile::from_toml(&p.to_toml().unwrap()).unwrap(), p);
    }
}
