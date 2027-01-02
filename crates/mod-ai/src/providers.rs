//! The provider abstraction (northstar §15.1, §15.2).
//!
//! Two kinds, so a new AI tool plugs in without redesign:
//!
//! - a **completion provider** gives inline ghost text for a position in a
//!   document ([`Kind::Completion`]); today GitHub Copilot through its
//!   language server;
//! - an **agent provider** holds chat sessions with tool use
//!   ([`Kind::Agent`]); any process that speaks the Agent Client Protocol,
//!   GitHub Copilot's CLI first.
//!
//! An agent provider is an account (ADR-0093): `claude`, `codex` and
//! `copilot` are there from the start, more are added in `ai.agents` under an
//! id of the user's. Org policy `ai.providers.allowed` (lockable, like any
//! setting) lists the ids and vendors that may run; when it is unset every
//! provider may.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use plugin_sdk::{ModuleContext, PluginError};
use serde::Serialize;
use serde_json::{Value, json};

use crate::kinds::{self, Vendor};
use crate::peer::{Command, fail};

/// Setting: vendors allowed to run (org policy).
pub const ALLOWED: &str = "ai.providers.allowed";
/// Setting: the completion command line.
pub const COPILOT_COMMAND: &str = "ai.copilot.command";
/// Setting: extra environment for the language server, for example
/// `NODE_EXTRA_CA_CERTS` behind a corporate proxy.
pub const COPILOT_ENV: &str = "ai.copilot.env";
/// Setting: agents and accounts, `{ "<id>": { "kind", "name", "own_sign_in",
/// "only_in": [...], "options": {...}, "command": [...], "env": {...}, "off" } }`.
pub const AGENTS: &str = "ai.agents";

/// In [`ALLOWED`]: accounts that ask a connection of one's own.
pub const OWN: &str = "own";

/// The vendor id of GitHub Copilot.
pub const COPILOT: &str = "copilot";

/// The kind of provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Inline completions.
    Completion,
    /// Chat and tool use.
    Agent,
}

/// A provider the module knows how to start.
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    /// Account id.
    pub id: String,
    /// Kind.
    pub kind: Kind,
    /// Whose it is.
    pub vendor: Vendor,
    /// What the person calls it.
    pub name: String,
    /// It has a sign-in of its own, not the one of this computer.
    pub own_sign_in: bool,
    /// Organisations and folders it may be used for; none means all.
    pub only_in: Vec<String>,
    /// The connection of one's own that it asks instead of its maker's server
    /// (ADR-0148).
    pub connection: Option<String>,
    /// Choices for new sessions, by id or category (`model`, `mode`).
    pub options: BTreeMap<String, Value>,
    /// The command of the settings, if any.
    pub(crate) command: Option<Command>,
    pub(crate) env: BTreeMap<String, String>,
}

impl Provider {
    fn new(id: &str, kind: Kind, vendor: Vendor) -> Self {
        Self {
            id: id.to_owned(),
            kind,
            vendor,
            name: if vendor == Vendor::Other {
                id.to_owned()
            } else {
                vendor.title().to_owned()
            },
            own_sign_in: false,
            only_in: Vec::new(),
            connection: None,
            options: BTreeMap::new(),
            command: None,
            env: BTreeMap::new(),
        }
    }

    /// What a listing shows.
    #[must_use]
    pub fn describe(&self, allowed: bool) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "vendor": self.vendor,
            "name": self.name,
            "command": self.command.as_ref().map(|c| std::iter::once(&c.program)
                .chain(c.args.iter())
                .collect::<Vec<_>>()),
            "allowed": allowed,
        })
    }

    /// Whether the organisation lets it run.
    #[must_use]
    pub fn allowed(&self, setting: Option<Value>) -> bool {
        if self.connection.is_none() {
            return allowed(setting, &self.id, self.vendor);
        }
        // Who allows Copilot means GitHub's, not any server behind its program.
        let Some(Value::Array(list)) = setting else {
            return true;
        };
        let named = Vendor::named(&self.id).is_none();
        list.iter()
            .filter_map(Value::as_str)
            .any(|v| v == OWN || (named && v == self.id))
    }

    /// Refuses one that the organisation has not allowed.
    ///
    /// # Errors
    /// The provider is not on the allowed list.
    pub fn check(&self, ctx: &ModuleContext) -> Result<(), PluginError> {
        if self.allowed(ctx.setting(ALLOWED)) {
            Ok(())
        } else {
            Err(refused(ctx, &self.id))
        }
    }

    /// The folder of an account with a sign-in of its own.
    pub(crate) fn home(&self, agents: Option<&Path>) -> Option<(&'static str, PathBuf)> {
        let own = self.own_sign_in || self.connection.is_some();
        let var = self.vendor.home().filter(|_| own)?;
        Some((var, agents?.join("accounts").join(&self.id)))
    }

    /// What this account adds to the environment of its programs.
    pub(crate) fn environment(
        &self,
        agents: Option<&Path>,
        programs: &[&Path],
    ) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        env.insert("PATH".to_owned(), kinds::path_with(programs));
        if let Some((var, dir)) = self.home(agents) {
            env.insert(var.to_owned(), dir.to_string_lossy().into_owned());
        }
        env.extend(self.env.clone());
        env
    }

    /// The program that speaks ACP, where it is.
    pub(crate) fn program(&self, toolchains: Option<&Path>) -> Option<PathBuf> {
        if let Some(c) = &self.command {
            let given = Path::new(&c.program);
            return if given.components().count() > 1 {
                given.is_file().then(|| given.to_path_buf())
            } else {
                kinds::find(&c.program)
            };
        }
        toolchains
            .and_then(|t| kinds::got(t, self.vendor))
            .or_else(|| kinds::find(self.vendor.speaks()?).filter(|p| self.vendor.is_its(p)))
    }

    /// The vendor's own program, which signs in.
    pub(crate) fn tool(&self, toolchains: Option<&Path>) -> Option<PathBuf> {
        let name = self.vendor.tool()?;
        if self.vendor.speaks() == Some(name) {
            return self.program(toolchains);
        }
        kinds::find(name)
    }

    /// The whole command, ready to start.
    pub(crate) fn start(
        &self,
        agents: Option<&Path>,
        toolchains: Option<&Path>,
    ) -> Result<Command, PluginError> {
        let program = self.program(toolchains).ok_or_else(|| {
            fail(format!(
                "{} is not on this computer; get it in Settings, Agents",
                self.name
            ))
        })?;
        let tool = self.tool(toolchains);
        let mut programs = vec![program.as_path()];
        programs.extend(tool.as_deref());
        let mut env = self.environment(agents, &programs);
        if self.vendor == Vendor::Codex
            && let Some(own) = &tool
            && !with_codex(&program)
        {
            env.entry("CODEX_PATH".to_owned())
                .or_insert_with(|| own.to_string_lossy().into_owned());
        }
        let args = match &self.command {
            Some(c) => c.args.clone(),
            None if self.vendor == Vendor::Copilot => vec![
                "--acp".into(),
                "--stdio".into(),
                // Our tools ask the person themselves (ADR-0101).
                format!("--allow-tool={}", crate::serve::SERVER),
            ],
            None if self.vendor == Vendor::Bob => vec!["acp".into()],
            None => Vec::new(),
        };
        Ok(Command {
            program: program.to_string_lossy().into_owned(),
            args,
            env,
        })
    }
}

/// Whether the adapter brought a Codex of its own.
fn with_codex(adapter: &Path) -> bool {
    adapter
        .ancestors()
        .map(|a| a.join("@openai"))
        .chain(
            adapter
                .ancestors()
                .map(|a| a.join("node_modules").join("@openai")),
        )
        .find_map(|d| std::fs::read_dir(d).ok())
        .is_some_and(|mut d| {
            d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().starts_with("codex-")))
        })
}

/// Whether an id is a usable provider id.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The default Copilot language server command (npm
/// `@github/copilot-language-server`).
fn copilot_ls() -> Command {
    Command {
        program: "copilot-language-server".into(),
        args: vec!["--stdio".into()],
        env: std::collections::BTreeMap::new(),
    }
}

/// The completion provider, from settings.
#[must_use]
pub fn completion(setting: impl Fn(&str) -> Option<Value>) -> Provider {
    let mut command = setting(COPILOT_COMMAND)
        .as_ref()
        .and_then(Command::from_value)
        .unwrap_or_else(copilot_ls);
    if let Some(env) = setting(COPILOT_ENV) {
        command.env = env_of(&env);
    }
    Provider {
        command: Some(command),
        ..Provider::new(COPILOT, Kind::Completion, Vendor::Copilot)
    }
}

fn env_of(v: &Value) -> std::collections::BTreeMap<String, String> {
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
        .collect()
}

/// The kind of an account, as `kind:…` names it; empty for one we do not know.
pub(crate) fn kind_of(ctx: &ModuleContext, id: &str) -> &'static str {
    agents(|k| ctx.setting(k))
        .iter()
        .find(|p| p.id == id)
        .map_or("", |p| p.vendor.id())
}

/// Agent providers: one of each known vendor, changed and joined by the
/// entries of `ai.agents`. Invalid entries are skipped with a warning.
#[must_use]
pub fn agents(setting: impl Fn(&str) -> Option<Value>) -> Vec<Provider> {
    let mut out: Vec<Provider> = [Vendor::Claude, Vendor::Codex, Vendor::Copilot, Vendor::Bob]
        .iter()
        .map(|v| Provider::new(v.id(), Kind::Agent, *v))
        .collect();
    let Some(Value::Object(map)) = setting(AGENTS) else {
        return out;
    };
    for (id, spec) in map {
        if !valid_id(&id) {
            tracing::warn!(agent = %id, "ignoring an agent with an invalid id");
            continue;
        }
        if spec.get("off") == Some(&Value::Bool(true)) {
            out.retain(|p| p.id != id);
            continue;
        }
        let command = spec.get("command").and_then(Command::from_value);
        let connection = spec
            .get("connection")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
            .map(str::to_owned);
        let vendor = spec
            .get("kind")
            .and_then(Value::as_str)
            .and_then(Vendor::named)
            .or_else(|| connection.as_ref().map(|_| Vendor::Copilot))
            .or_else(|| Vendor::named(&id))
            .unwrap_or(Vendor::Other);
        if connection.is_some() && vendor != Vendor::Copilot {
            // Without it, it would ask somebody else than the person thinks.
            tracing::warn!(agent = %id, "ignoring an agent that cannot use a connection");
            out.retain(|p| p.id != id);
            continue;
        }
        if vendor == Vendor::Other && command.is_none() {
            tracing::warn!(agent = %id, "ignoring an agent without a command");
            continue;
        }
        let mut p = Provider::new(&id, Kind::Agent, vendor);
        if let Some(n) = spec.get("name").and_then(Value::as_str)
            && !n.trim().is_empty()
        {
            n.trim().clone_into(&mut p.name);
        }
        p.own_sign_in = spec.get("own_sign_in") == Some(&Value::Bool(true));
        p.only_in = spec
            .get("only_in")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::trim))
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect();
        p.options = spec
            .get("options")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        p.env = spec.get("env").map(env_of).unwrap_or_default();
        p.command = command;
        p.connection = connection;
        match out.iter_mut().find(|o| o.id == id) {
            Some(o) => *o = p,
            None => out.push(p),
        }
    }
    out
}

/// Whether an account may be used in `root`, whose repository belongs to
/// `owner` (an organisation, or none known).
#[must_use]
pub fn fits(only_in: &[String], root: &Path, owner: Option<&str>) -> bool {
    only_in.is_empty()
        || only_in.iter().any(|o| {
            if Path::new(o).is_absolute() {
                let dir = Path::new(o);
                let dir = dir.canonicalize().map_or_else(
                    |_| dir.to_path_buf(),
                    |d| PathBuf::from(core_lsp::strip_verbatim(&d.to_string_lossy())),
                );
                root.starts_with(dir)
            } else {
                owner.is_some_and(|w| w.eq_ignore_ascii_case(o))
            }
        })
}

/// Whether org policy lets an account, or its vendor, run.
#[must_use]
pub fn allowed(setting: Option<Value>, id: &str, vendor: Vendor) -> bool {
    match setting {
        Some(Value::Array(list)) => list.iter().any(|v| {
            v.as_str()
                .is_some_and(|v| v == id || (vendor != Vendor::Other && v == vendor.id()))
        }),
        _ => true,
    }
}

/// Whether the organisation lets accounts with a connection of one's own be
/// added: one under an id of the person's.
pub(crate) fn own_allowed(setting: Option<Value>) -> bool {
    match setting {
        Some(Value::Array(list)) => list.iter().any(|v| v == OWN),
        _ => true,
    }
}

/// Refuses a provider the org has not allowed.
///
/// # Errors
/// The provider is not on the allowed list.
pub fn check(ctx: &ModuleContext, id: &str, vendor: Vendor) -> Result<(), PluginError> {
    if allowed(ctx.setting(ALLOWED), id, vendor) {
        Ok(())
    } else {
        Err(refused(ctx, id))
    }
}

fn refused(ctx: &ModuleContext, id: &str) -> PluginError {
    PluginError::PermissionDenied {
        id: ctx.manifest().id.clone(),
        capability: format!("AI provider `{id}` (not in organisation policy `{ALLOWED}`)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_merge_settings_and_policy_filters() {
        let settings = json!({
            "claude": { "command": ["claude-code-acp"], "env": { "A": "1" } },
            "work": { "kind": "claude", "name": "Work", "own_sign_in": true, "only_in": ["acme", " "], "options": { "model": "big" } },
            "copilot": { "off": true },
            "Bad Id": { "command": ["x"] },
            "nocmd": {},
        });
        let list = agents(|k| (k == AGENTS).then(|| settings.clone()));
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["claude", "codex", "bob", "work"]);
        assert_eq!(list[0].command.as_ref().unwrap().program, "claude-code-acp");
        assert_eq!(list[0].env.get("A").map(String::as_str), Some("1"));
        let work = &list[3];
        assert_eq!((work.vendor, work.name.as_str()), (Vendor::Claude, "Work"));
        assert_eq!(work.only_in, ["acme"]);
        let env = work.environment(Some(Path::new("/d")), &[]);
        assert!(env["CLAUDE_CONFIG_DIR"].ends_with("work"));
        assert!(list[0].home(Some(Path::new("/d"))).is_none());

        let v = Vendor::Claude;
        assert!(allowed(None, "anything", v));
        assert!(allowed(Some(json!(["claude"])), "work", v));
        assert!(allowed(Some(json!(["work"])), "work", v));
        assert!(!allowed(Some(json!(["work"])), "claude", v));
        assert_eq!(completion(|_| None).command.unwrap().args, ["--stdio"]);
    }

    #[test]
    fn a_connection_is_no_account_at_github() {
        let settings = json!({
            "mine": { "connection": "work" },
            "copilot": { "connection": "work" },
            "odd": { "kind": "claude", "connection": "work" },
            "codex": { "connection": "work", "kind": "codex" },
        });
        let list = agents(|k| (k == AGENTS).then(|| settings.clone()));
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["claude", "copilot", "bob", "mine"]);
        let (theirs, mine) = (&list[1], &list[3]);
        assert_eq!(mine.vendor, Vendor::Copilot);
        assert!(mine.home(Some(Path::new("/d"))).is_some());
        let may = |p: &Provider, l: Value| p.allowed(Some(l));
        assert!(mine.allowed(None) && may(mine, json!(["own"])) && may(mine, json!(["mine"])));
        assert!(!may(mine, json!(["copilot"])) && !may(mine, json!([])));
        // Its name does not make it GitHub's.
        assert!(!may(theirs, json!(["copilot"])) && may(theirs, json!(["own"])));
    }

    #[test]
    fn accounts_belong_somewhere() {
        let only = |s: &str| vec![s.to_owned()];
        let root = Path::new("/w/acme/shop");
        assert!(fits(&[], root, None));
        assert!(fits(&only("Acme"), root, Some("acme")));
        assert!(!fits(&only("acme"), root, None));
        #[cfg(unix)]
        {
            assert!(fits(&only("/w/acme"), root, None));
            assert!(!fits(&only("/w/acm"), root, None));
        }
    }
}
