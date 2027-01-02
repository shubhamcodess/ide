//! Copilot's program over a connection of one's own (ADR-0148): what it is
//! started with, and what of its answers is ours to put right.
//!
//! It reads its providers once, as it starts, and from then on sends the same
//! word to all of them. A word is for one session, so each session has a
//! program of its own; the small questions of the app share one that only
//! reads.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use plugin_sdk::{ModuleContext, PluginError};
use serde_json::{Value, json};

use crate::own::{self, Connection, Model, Rules};
use crate::peer::{Command, fail, lock};
use crate::providers::Provider;
use crate::relay::{self, Pass, Relay, Ticket, Turn};
use crate::session::{Store, own_dir, put_own};

/// The file that tells it of its providers.
const TELLS: &str = "COPILOT_PROVIDERS_CONFIG";
/// How that file is called; the rest is by chance.
const FILE: &str = "own-";
/// What it would take from the shell instead: other providers, a sign-in at
/// GitHub, and keys that are nobody's business in this session.
const BLANK: [&str; 27] = [
    "COPILOT_PROVIDER_TYPE",
    "COPILOT_PROVIDER_BASE_URL",
    "COPILOT_PROVIDER_API_KEY",
    "COPILOT_PROVIDER_BEARER_TOKEN",
    "COPILOT_PROVIDER_WIRE_API",
    "COPILOT_PROVIDER_TRANSPORT",
    "COPILOT_PROVIDER_MODEL_ID",
    "COPILOT_PROVIDER_WIRE_MODEL",
    "COPILOT_PROVIDER_MAX_PROMPT_TOKENS",
    "COPILOT_PROVIDER_MAX_OUTPUT_TOKENS",
    "COPILOT_PROVIDER_AZURE_API_VERSION",
    "COPILOT_MODEL",
    "COPILOT_ALLOW_ALL",
    "COPILOT_GITHUB_TOKEN",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "AZURE_OPENAI_API_KEY",
    "OPENROUTER_API_KEY",
    "OLLAMA_API_KEY",
    "LM_API_TOKEN",
    "LMSTUDIO_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "MISTRAL_API_KEY",
];

/// What a program is to be started for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct For<'a> {
    /// A session; none for the small questions of the app.
    pub(crate) chat: Option<&'a str>,
    /// Where it works.
    pub(crate) roots: &'a [PathBuf],
    /// The model it wants, if any.
    pub(crate) model: Option<&'a Value>,
}

impl<'a> For<'a> {
    pub(crate) fn app(roots: &'a [PathBuf]) -> Self {
        Self {
            chat: None,
            roots,
            model: None,
        }
    }
}

/// A connection as it may be used now, for one program.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub(crate) connection: Connection,
    models: Vec<Model>,
    chat: Option<String>,
    stay: bool,
    /// All that the program knows of it; with another one it starts anew.
    print: String,
}

impl Plan {
    pub(crate) fn of(
        ctx: &ModuleContext,
        connection: &str,
        of: For<'_>,
        stay: bool,
    ) -> Result<Self, PluginError> {
        let (connection, rules) = own::usable(ctx, connection).map_err(fail)?;
        Self::with(connection, &rules, of, stay).map_err(fail)
    }

    fn with(
        connection: Connection,
        rules: &Rules,
        of: For<'_>,
        stay: bool,
    ) -> Result<Self, String> {
        let models: Vec<Model> = own::models(&connection, rules, stay)
            .into_iter()
            .cloned()
            .collect();
        if models.is_empty() {
            return Err(if connection.models.is_empty() {
                format!(
                    "{} has no model yet. Tick one in Settings, Agents.",
                    connection.name
                )
            } else {
                format!(
                    "None of the models of {} may be used here: your organisation or this project does not allow them.",
                    connection.name
                )
            });
        }
        let refs: Vec<&Model> = models.iter().collect();
        let mut print = connection.file(&refs, 0, "").to_string();
        print.push_str(&format!("\n{}\n{stay}", connection.address));
        Ok(Self {
            connection,
            models,
            chat: of.chat.map(str::to_owned),
            stay,
            print,
        })
    }

    /// Under which a program is known.
    pub(crate) fn place(&self, account: &str) -> String {
        match (&self.chat, self.stay) {
            (Some(c), _) => format!("{account}/{c}"),
            (None, true) => format!("{account}/here"),
            (None, false) => account.to_owned(),
        }
    }

    pub(crate) fn chat(&self) -> Option<&str> {
        self.chat.as_deref()
    }

    /// Nothing of its work may leave this computer.
    pub(crate) fn stays(&self) -> bool {
        self.stay || self.connection.here_only
    }

    /// A short sign of all that it is.
    pub(crate) fn mark(&self) -> String {
        let sum = core_fetch::sha256_bytes(self.print.as_bytes());
        sum.chars().take(16).collect()
    }

    /// The name a model has for the program.
    fn whole(&self, model: &str) -> String {
        format!("{}/{model}", self.connection.id)
    }

    /// The model that is meant, as the program calls it, or why there is none:
    /// another is never taken in its place.
    pub(crate) fn meant(&self, said: &str) -> Result<String, String> {
        let bare = said
            .strip_prefix(&self.connection.id)
            .and_then(|r| r.strip_prefix('/'))
            .unwrap_or(said);
        // A name may begin with the name of its connection, too.
        [said, bare]
            .into_iter()
            .find(|n| self.models.iter().any(|m| m.id == *n))
            .map(|n| self.whole(n))
            .ok_or_else(|| {
                format!(
                    "{bare} is not among the models of {} that may be used here. Choose another model for this session.",
                    self.connection.name
                )
            })
    }

    /// The model to start with.
    pub(crate) fn begins_with(&self, provider: &Provider, of: For<'_>) -> Result<String, String> {
        if let Some(m) = of.model.and_then(Value::as_str) {
            return self.meant(m);
        }
        let usual = provider.options.get("model").and_then(Value::as_str);
        match usual.map(|m| self.meant(m)) {
            Some(Ok(m)) => Ok(m),
            // A session is not begun with another one than is set; the list of
            // models has to be seen to set it right.
            Some(Err(why)) if of.chat.is_some() => Err(why),
            _ => {
                let may: Vec<&Model> = self.models.iter().collect();
                self.connection
                    .first(&may)
                    .map(|m| self.whole(&m.id))
                    .ok_or_else(|| "There is no model.".to_owned())
            }
        }
    }
}

/// What a running program has of a connection.
#[derive(Debug)]
pub(crate) struct Own {
    pub(crate) plan: Plan,
    /// What it would have been started with, were there no connection.
    base: Command,
    ticket: Ticket,
    file: Mutex<Option<PathBuf>>,
}

impl Own {
    /// A word for it, and the command that tells it of the relay.
    pub(crate) async fn ready(
        ctx: &ModuleContext,
        relay: &Relay,
        store: &Arc<Store>,
        plan: Plan,
        model: String,
        base: Command,
        home: &Path,
    ) -> Result<(Self, Command), PluginError> {
        let id = &plan.connection.id;
        let (ticket, word) = relay
            .ticket(ctx, store, id, plan.chat.as_deref(), plan.stay)
            .await?;
        let models: Vec<&Model> = plan.models.iter().collect();
        let tells = plan
            .connection
            .file(&models, ticket.port, &word)
            .to_string();
        // By chance, and not the word.
        let name = relay::word()?;
        let file = home.join(format!("{FILE}{}.json", &name[..16]));
        own_dir(home)
            .and_then(|()| put_own(&file, tells.as_bytes()))
            .map_err(|e| fail(format!("{}: {e}", file.display())))?;
        let own = Self {
            plan,
            base: base.clone(),
            ticket,
            file: Mutex::new(Some(file.clone())),
        };
        let key = ctx.peek_secret(&own::key_name(&own.plan.connection.id));
        let key = match &key {
            Ok(core_secrets::Peek::Here(k)) => relay::key_in(k).map(|(k, _)| k),
            _ => None,
        };
        let mut command = base;
        command.args.extend(["--model".to_owned(), model]);
        environment(
            &mut command.env,
            std::env::vars().collect(),
            &file,
            key.as_deref(),
        );
        Ok((own, command))
    }

    /// Whether the program was started with just this.
    pub(crate) fn same(&self, base: &Command, plan: &Plan) -> bool {
        &self.base == base && self.plan.print == plan.print
    }

    /// It has read its file, which is not needed any more.
    pub(crate) fn opened(&self) {
        if let Some(f) = lock(&self.file).take()
            && let Err(e) = std::fs::remove_file(&f)
        {
            tracing::warn!(kind = ?e.kind(), "the file of an agent was not removed");
        }
    }

    /// A question begins, unless the limit of the day is reached.
    pub(crate) fn begin(&self, ctx: &ModuleContext) -> Result<Turn, PluginError> {
        if let Some(why) = self.ticket.over(ctx) {
            return Err(fail(why));
        }
        Ok(self.ticket.pass.turn())
    }

    /// One goes on, whatever the limit says.
    pub(crate) fn goes_on(&self) -> Turn {
        self.ticket.pass.turn()
    }

    /// What listens to what the program says.
    pub(crate) fn ears(&self) -> Ears {
        Ears {
            start: format!("{}/", self.plan.connection.id),
            pass: Arc::clone(&self.ticket.pass),
            gave_up: Mutex::default(),
        }
    }

    /// The server that is waited for.
    pub(crate) fn address(&self) -> Option<crate::reach::Address> {
        crate::reach::Address::of(&self.plan.connection.address)
    }
}

/// Puts right what the program tells of a model that is not GitHub's.
#[derive(Debug)]
pub(crate) struct Ears {
    /// How the names of our models begin.
    start: String,
    pass: Arc<Pass>,
    /// Sessions whose last question came to nothing.
    gave_up: Mutex<HashSet<String>>,
}

impl Ears {
    /// Whether a piece of an answer is the model's. What the program writes in
    /// its place, in a piece of its own, speaks of tokens and addresses that the
    /// person never saw; they are told ours instead.
    pub(crate) fn is_said(&self, chat: &str, text: &str) -> bool {
        let text = text.trim_start();
        if text.starts_with("Error: ") && self.pass.trouble().is_some() {
            lock(&self.gave_up).insert(chat.to_owned());
            return false;
        }
        !(text.starts_with("Info: Request failed due to")
            || text.starts_with("Warning: No token count multiplier"))
    }

    /// A question begins.
    pub(crate) fn begins(&self, chat: &str) {
        lock(&self.gave_up).remove(chat);
    }

    /// Why the last question was not answered, if it was not.
    pub(crate) fn trouble(&self, chat: &str, nothing: bool) -> Option<String> {
        let gave_up = lock(&self.gave_up).remove(chat);
        self.pass
            .trouble()
            .filter(|_| gave_up || nothing)
            .map(|t| t.text)
    }

    /// The choices, without models that lead to GitHub.
    pub(crate) fn only(&self, mut options: Vec<Value>) -> Vec<Value> {
        for o in &mut options {
            if o["category"] != "model" && o["id"] != "model" {
                continue;
            }
            if let Some(list) = o["options"].as_array_mut() {
                let ours = |v: &Value| {
                    v["value"]
                        .as_str()
                        .is_some_and(|v| v.starts_with(&self.start))
                };
                list.retain_mut(
                    |v| match v.get_mut("options").and_then(Value::as_array_mut) {
                        Some(group) => {
                            group.retain(ours);
                            !group.is_empty()
                        }
                        None => ours(v),
                    },
                );
            }
        }
        options
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        self.opened();
    }
}

/// The environment of a program that is to know the relay and nothing else.
fn environment(
    env: &mut BTreeMap<String, String>,
    around: Vec<(String, String)>,
    file: &Path,
    key: Option<&str>,
) {
    for k in BLANK {
        env.insert(k.to_owned(), String::new());
    }
    // An empty one counts as none.
    let given: Vec<(String, String)> = env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .chain(around.iter().cloned())
        .collect();
    for (k, v) in &given {
        let its = k.to_ascii_uppercase().starts_with("COPILOT_PROVIDER");
        if its || key.is_some_and(|key| !key.is_empty() && v.contains(key)) {
            env.insert(k.clone(), String::new());
        }
    }
    // The relay is never asked through a proxy.
    for k in ["NO_PROXY", "no_proxy"] {
        let mut list: Vec<String> = given
            .iter()
            .find(|(g, v)| g == k && !v.is_empty())
            .map(|(_, v)| v.split(',').map(|s| s.trim().to_owned()).collect())
            .unwrap_or_default();
        if !list.iter().any(|h| h == "127.0.0.1") {
            list.push("127.0.0.1".to_owned());
        }
        env.insert(k.to_owned(), list.join(","));
    }
    for (k, v) in [
        ("COPILOT_OFFLINE", "true".to_owned()),
        ("COPILOT_AUTO_UPDATE", "false".to_owned()),
        (TELLS, file.to_string_lossy().into_owned()),
    ] {
        env.insert(k.to_owned(), v);
    }
}

/// Removes what programs left that ended without a word.
pub(crate) fn sweep(agents: &Path) {
    let accounts = std::fs::read_dir(agents.join("accounts"));
    for home in accounts.into_iter().flatten().flatten() {
        for f in std::fs::read_dir(home.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = f.file_name();
            let name = name.to_string_lossy();
            let ending = Path::new(&*name).extension();
            if name.starts_with(FILE) && ending.is_some_and(|e| e == "json" || e == "new") {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

/// What the window is told of an account's connection.
pub(crate) fn describe(ctx: &ModuleContext, id: &str) -> Value {
    match own::usable(ctx, id) {
        Ok((c, _)) => {
            let mut v = c.describe();
            v["why"] = Value::Null;
            v
        }
        Err(why) => json!({ "id": id, "why": why }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(models: Value, stay: bool) -> Result<Plan, String> {
        let c = Connection::read("work", &json!({ "kind": "ollama", "models": models })).unwrap();
        Plan::with(c, &Rules::default(), For::app(&[]), stay)
    }

    #[test]
    fn a_model_is_never_another_one() {
        let p = plan(json!(["qwen", "work/x", "lib/gemma:12b"]), false).unwrap();
        assert_eq!(p.meant("qwen").unwrap(), "work/qwen");
        assert_eq!(p.meant("work/qwen").unwrap(), "work/qwen");
        assert_eq!(p.meant("work/x").unwrap(), "work/work/x");
        assert_eq!(p.meant("work/work/x").unwrap(), "work/work/x");
        assert_eq!(p.meant("lib/gemma:12b").unwrap(), "work/lib/gemma:12b");
        for gone in ["auto", "gpt-5", "workqwen", ""] {
            assert!(p.meant(gone).is_err(), "{gone}");
        }
        let account = |model: &str| Provider {
            options: [("model".to_owned(), json!(model))].into(),
            ..crate::providers::agents(|_| None).remove(2)
        };
        let chat = For {
            chat: Some("chat-1"),
            ..For::app(&[])
        };
        assert!(p.begins_with(&account("gone"), chat).is_err());
        assert_eq!(
            p.begins_with(&account("gone"), For::app(&[])).unwrap(),
            "work/qwen"
        );
        assert_eq!(
            p.begins_with(&account("work/x"), chat).unwrap(),
            "work/work/x"
        );
        assert_eq!(p.place("a"), "a");
    }

    #[test]
    fn what_stays_here_knows_no_model_elsewhere() {
        let models = json!(["a", { "id": "b:cloud", "elsewhere": true }]);
        assert!(
            plan(models.clone(), false)
                .unwrap()
                .meant("b:cloud")
                .is_ok()
        );
        let here = plan(models, true).unwrap();
        assert!(here.meant("b:cloud").is_err());
        assert_eq!(here.place("a"), "a/here");
        assert!(plan(json!([{ "id": "b:cloud", "elsewhere": true }]), true).is_err());
        assert!(plan(json!([]), false).is_err());
    }

    #[test]
    fn nothing_of_the_shell_is_taken_instead() {
        let mut env: BTreeMap<String, String> = [
            ("A", "1"),
            ("COPILOT_PROVIDER_NEW", "x"),
            ("COPILOT_OFFLINE", "false"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        let around = [
            ("no_proxy", "corp.test, .x"),
            ("MY_KEY", "pre-sk-made-up"),
            ("Copilot_Provider_Odd", "y"),
            ("HOME", "/h"),
        ];
        let around = around.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec();
        environment(&mut env, around, Path::new("/f"), Some("sk-made-up"));
        for k in [
            "GH_TOKEN",
            "OPENAI_API_KEY",
            "COPILOT_PROVIDER_NEW",
            "MY_KEY",
            "Copilot_Provider_Odd",
        ] {
            assert_eq!(env[k], "", "{k}");
        }
        assert!(!env.contains_key("HOME") && env["A"] == "1");
        assert_eq!(env["no_proxy"], "corp.test,.x,127.0.0.1");
        assert_eq!(env["NO_PROXY"], "127.0.0.1");
        assert_eq!(
            (env["COPILOT_OFFLINE"].as_str(), env[TELLS].as_str()),
            ("true", "/f")
        );
    }
}
