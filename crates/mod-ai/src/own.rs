//! Connections to models of one's own (ADR-0148): a provider with one's own
//! key, or a server one runs oneself. A connection is a thing of its own,
//! `ai.connections.<id>`; an account of Copilot names one, and others can
//! later. Here is what a connection is, where it may lead and what the rules
//! of an organisation say of it. The key is never part of it: it lies in the
//! keychain under [`key_name`].

use std::path::Path;

use plugin_sdk::{ModuleContext, glob_match};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::own_use::Uses;
use crate::providers::{fits, valid_id};

/// Setting: the connections, by id.
pub(crate) const CONNECTIONS: &str = "ai.connections";
/// Setting (organisation): whether people may bring connections of their own.
/// Those that the organisation locks go on.
pub(crate) const ALLOWED: &str = "ai.own.allowed";
/// Setting (organisation): kinds of connections, by their ids.
pub(crate) const KINDS: &str = "ai.own.kinds";
/// Setting (organisation): servers, as `host` or `host:port`, with `*`.
pub(crate) const ADDRESSES: &str = "ai.own.addresses";
/// Setting (organisation): models by their names, with `*`.
pub(crate) const MODELS: &str = "ai.own.models";
/// Setting: tokens that all connections to servers elsewhere may use in a day
/// together. Each has a limit of its own besides.
pub(crate) const A_DAY: &str = "ai.own.tokens_a_day";
/// Setting: `true`, or folders and owners whose work goes to models on this
/// computer only.
pub(crate) const HERE_ONLY: &str = "ai.here_only";

/// Less than this is little for an agent.
pub(crate) const ENOUGH: u64 = 64_000;
/// What Copilot takes for a model whose length it is not told.
const UNKNOWN_LENGTH: u64 = 128_000;
/// Models of one connection; the list goes into each session.
const MOST_MODELS: usize = 60;
const MOST_NAME: usize = 200;

/// What answers at an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Openai,
    Anthropic,
    Azure,
    Ollama,
    Lmstudio,
    Openrouter,
    Other,
}

/// In whose way it is spoken to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wire {
    Openai,
    Anthropic,
    Azure,
}

impl Kind {
    pub(crate) const ALL: [Self; 7] = [
        Self::Openai,
        Self::Anthropic,
        Self::Azure,
        Self::Openrouter,
        Self::Ollama,
        Self::Lmstudio,
        Self::Other,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Anthropic => "anthropic",
            Self::Azure => "azure",
            Self::Ollama => "ollama",
            Self::Lmstudio => "lmstudio",
            Self::Openrouter => "openrouter",
            Self::Other => "other",
        }
    }

    pub(crate) fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Openai => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Azure => "Azure OpenAI",
            Self::Ollama => "Ollama",
            Self::Lmstudio => "LM Studio",
            Self::Openrouter => "OpenRouter",
            Self::Other => "Another address that speaks as OpenAI does",
        }
    }

    /// The usual address; Azure has one for each resource.
    pub(crate) fn address(self) -> &'static str {
        match self {
            Self::Openai => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Openrouter => "https://openrouter.ai/api/v1",
            Self::Ollama => "http://localhost:11434/v1",
            Self::Lmstudio => "http://localhost:1234/v1",
            Self::Azure | Self::Other => "",
        }
    }

    pub(crate) fn wire(self) -> Wire {
        match self {
            Self::Anthropic => Wire::Anthropic,
            Self::Azure => Wire::Azure,
            _ => Wire::Openai,
        }
    }

    /// It does nothing without a key.
    pub(crate) fn needs_key(self) -> bool {
        matches!(
            self,
            Self::Openai | Self::Anthropic | Self::Azure | Self::Openrouter
        )
    }

    /// What the window asks for.
    pub(crate) fn describe(self) -> Value {
        json!({
            "id": self.id(), "title": self.title(), "address": self.address(),
            "needs_key": self.needs_key(), "lists": self != Self::Azure,
        })
    }
}

/// Which of OpenAI's two ways of asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Api {
    Completions,
    Responses,
}

impl Api {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Completions => "completions",
            Self::Responses => "responses",
        }
    }
}

/// A model the person ticked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Model {
    /// Its name at the provider; with Azure that of the deployment.
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) name: String,
    /// Tokens it can read at once, its answer included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reads: Option<u64>,
    /// Tokens it can write at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) writes: Option<u64>,
    /// Whether it calls tools; none when nobody knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) tools: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) pictures: bool,
    /// A model that Copilot knows and that this one is, where the name does
    /// not say it, such as a deployment of Azure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) known: Option<String>,
    /// It runs elsewhere, though the server that is asked is here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) elsewhere: bool,
}

impl Model {
    pub(crate) fn title(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
}

/// What a million tokens cost, as the person typed it in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Price {
    pub(crate) input: f64,
    pub(crate) output: f64,
    pub(crate) currency: String,
}

/// A connection as the settings have it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Connection {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    /// Without a `/` at the end.
    pub(crate) address: String,
    pub(crate) api: Api,
    /// The version of Azure's older way; none for the one of today.
    pub(crate) version: Option<String>,
    pub(crate) models: Vec<Model>,
    /// The model of a new session.
    pub(crate) usual: Option<String>,
    pub(crate) only_in: Vec<String>,
    pub(crate) here_only: bool,
    pub(crate) a_day: Option<u64>,
    pub(crate) price: Option<Price>,
}

/// Whether an address is one of this computer.
pub(crate) fn is_here(address: &str) -> bool {
    host_of(address).is_some_and(|(h, _)| core_fetch::is_loopback(&h))
}

/// Host and port of an address that was made right.
pub(crate) fn host_of(address: &str) -> Option<(String, u16)> {
    crate::reach::split(address)
}

/// An address as it is kept, or why it cannot be used.
pub(crate) fn address(kind: Kind, said: &str) -> Result<String, String> {
    let said = said.trim();
    if said.is_empty() {
        return Err("The address is missing.".to_owned());
    }
    if said.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("There is a space in the address.".to_owned());
    }
    let (scheme, rest) = said
        .split_once("://")
        .ok_or("The address begins with https://, or with http:// for this computer.")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(
            "The address begins with https://, or with http:// for this computer.".to_owned(),
        );
    }
    if rest.contains(['?', '#']) {
        return Err("Leave out what stands behind ? or # in the address.".to_owned());
    }
    let (place, path) = rest.split_once('/').unwrap_or((rest, ""));
    if place.contains('@') {
        return Err(
            "A name or password does not belong into the address; the key has its own field."
                .to_owned(),
        );
    }
    let place = place.to_ascii_lowercase();
    let (host, _) = host_of(&format!("{scheme}://{place}"))
        .filter(|(h, _)| {
            h.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
        })
        .ok_or("This address names no server.")?;
    if scheme == "http" && !core_fetch::is_loopback(&host) {
        return Err(format!(
            "http:// would send your code and your key to {host} where others can read them. Use https://."
        ));
    }
    if path.split('/').any(|p| p == "..") {
        return Err("The address may not hold “..”.".to_owned());
    }
    let mut path = path.trim_matches('/').to_owned();
    match kind.wire() {
        // What people copy from the makers' pages, in one form.
        Wire::Anthropic => cut_end(&mut path, &["v1/messages", "v1"]),
        Wire::Azure => cut_end(&mut path, &["openai/v1", "openai"]),
        Wire::Openai => {
            cut_end(&mut path, &["chat/completions", "responses"]);
            if path.is_empty() && kind != Kind::Other {
                path = if kind == Kind::Openrouter {
                    "api/v1".to_owned()
                } else {
                    "v1".to_owned()
                };
            }
        }
    }
    let base = format!("{scheme}://{place}");
    Ok(if path.is_empty() {
        base
    } else {
        format!("{base}/{path}")
    })
}

fn cut_end(path: &mut String, ends: &[&str]) {
    for end in ends {
        if let Some(rest) = path.strip_suffix(end)
            && (rest.is_empty() || rest.ends_with('/'))
        {
            *path = rest.trim_end_matches('/').to_owned();
            return;
        }
    }
}

/// The name of a key in the keychain.
pub(crate) fn key_name(id: &str) -> String {
    format!("ai-key/{id}")
}

fn words(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().trim().to_owned()
}

fn list(v: &Value) -> Vec<String> {
    let one = v.as_str().map(|s| vec![s]);
    let all = v
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect());
    one.or(all)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

impl Connection {
    /// Reads one, or says what is wrong with it.
    pub(crate) fn read(id: &str, v: &Value) -> Result<Self, String> {
        if !valid_id(id) {
            return Err("Its id may have small letters, digits, - and _ only.".to_owned());
        }
        let kind = Kind::named(&words(v, "kind")).ok_or("Its kind is not known.")?;
        let given = words(v, "address");
        let address = address(
            kind,
            if given.is_empty() {
                kind.address()
            } else {
                &given
            },
        )?;
        let version = Some(words(v, "version")).filter(|s| !s.is_empty() && kind == Kind::Azure);
        if let Some(said) = &version
            && !said
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        {
            return Err("This is no version of Azure's API, such as 2024-10-21.".to_owned());
        }
        let api = match words(v, "api").as_str() {
            // The older way of Azure knows only this one.
            _ if version.is_some() => Api::Completions,
            "completions" => Api::Completions,
            "responses" => Api::Responses,
            // GPT-5 and later want this one for tools.
            _ if matches!(kind, Kind::Openai | Kind::Azure) => Api::Responses,
            _ => Api::Completions,
        };
        let mut models: Vec<Model> = Vec::new();
        for m in v["models"].as_array().into_iter().flatten() {
            let m: Model = match m.as_str() {
                Some(id) => serde_json::from_value(json!({ "id": id })),
                None => serde_json::from_value(m.clone()),
            }
            .map_err(|e| format!("A model cannot be read: {e}"))?;
            if m.id.trim().is_empty()
                || m.id.len() > MOST_NAME
                || m.id.chars().any(char::is_control)
            {
                return Err("A model has no name.".to_owned());
            }
            if !models.iter().any(|o| o.id == m.id) {
                models.push(m);
            }
        }
        if models.len() > MOST_MODELS {
            return Err(format!("At most {MOST_MODELS} models in one connection."));
        }
        let usual = Some(words(v, "usual")).filter(|u| models.iter().any(|m| &m.id == u));
        let name = words(v, "name");
        let p = &v["price"];
        let cost = |k: &str| p[k].as_f64().filter(|n| n.is_finite() && *n >= 0.0);
        Ok(Self {
            id: id.to_owned(),
            name: if name.is_empty() {
                kind.title().to_owned()
            } else {
                name
            },
            kind,
            address,
            api,
            version,
            models,
            usual,
            only_in: list(&v["only_in"]),
            here_only: v["here_only"] == true,
            a_day: v["tokens_a_day"].as_u64().filter(|n| *n > 0),
            price: match (cost("input"), cost("output")) {
                (Some(input), Some(output)) => Some(Price {
                    input,
                    output,
                    currency: words(p, "currency").chars().take(8).collect(),
                }),
                _ => None,
            },
        })
    }

    /// It leads to a server on this computer.
    pub(crate) fn here(&self) -> bool {
        is_here(&self.address)
    }

    /// Nothing of it leaves this computer, whichever of its models is asked.
    pub(crate) fn stays(&self) -> bool {
        self.here() && !self.models.iter().any(|m| m.elsewhere)
    }

    /// The server as people know it: `api.openai.com`, `localhost:11434`.
    pub(crate) fn host(&self) -> String {
        let (_, rest) = self.address.split_once("://").unwrap_or_default();
        rest.split('/').next().unwrap_or_default().to_owned()
    }

    pub(crate) fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    /// The model of a new session: the one that is chosen, else the first.
    pub(crate) fn first<'a>(&'a self, may: &[&'a Model]) -> Option<&'a Model> {
        let usual = self.usual.as_deref();
        may.iter()
            .find(|m| Some(m.id.as_str()) == usual)
            .or_else(|| may.iter().find(|m| m.tools != Some(false)))
            .or_else(|| may.first())
            .copied()
    }

    /// The file that Copilot's program reads it from, with the address of the
    /// relay and a word in place of the key.
    pub(crate) fn file(&self, models: &[&Model], port: u16, word: &str) -> Value {
        let base = format!("http://127.0.0.1:{port}");
        let mut provider = json!({ "name": self.id, "apiKey": word });
        match self.kind.wire() {
            Wire::Openai => {
                provider["type"] = json!("openai");
                provider["baseUrl"] = json!(format!("{base}/v1"));
                provider["wireApi"] = json!(self.api.id());
            }
            Wire::Anthropic => {
                provider["type"] = json!("anthropic");
                provider["baseUrl"] = json!(base);
            }
            Wire::Azure => {
                provider["type"] = json!("azure");
                provider["baseUrl"] = json!(base);
                provider["wireApi"] = json!(self.api.id());
                if let Some(v) = &self.version {
                    provider["azure"] = json!({ "apiVersion": v });
                }
            }
        }
        let models: Vec<Value> = models
            .iter()
            .map(|m| {
                let reads = m.reads.unwrap_or(UNKNOWN_LENGTH);
                // Room for the answer.
                let answer = m.writes.unwrap_or(reads / 4).min(reads / 2);
                let mut v = json!({
                    "id": m.id, "provider": self.id, "wireModel": m.id,
                    "name": if m.tools == Some(false) {
                        format!("{} (for questions only)", m.title())
                    } else {
                        m.title().to_owned()
                    },
                    "maxContextWindowTokens": reads,
                    "maxPromptTokens": reads - answer.min(32_000),
                    "capabilities": { "supports": { "vision": m.pictures } },
                });
                if let Some(w) = m.writes {
                    v["maxOutputTokens"] = json!(w);
                }
                if let Some(k) = &m.known {
                    v["modelId"] = json!(k);
                }
                v
            })
            .collect();
        json!({ "providers": [provider], "models": models })
    }

    /// What the window is told of it. Never the key.
    pub(crate) fn describe(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "kind": self.kind, "kind_title": self.kind.title(),
            "address": self.address, "host": self.host(), "here": self.here(),
            "stays": self.stays(), "api": self.api, "version": self.version,
            "models": self.models, "usual": self.usual, "only_in": self.only_in,
            "here_only": self.here_only, "tokens_a_day": self.a_day, "price": self.price,
        })
    }
}

/// What the settings say of all connections.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Rules {
    /// People may not bring their own.
    closed: bool,
    kinds: Option<Vec<String>>,
    addresses: Option<Vec<String>>,
    models: Option<Vec<String>>,
    a_day: Option<u64>,
    /// Connections to this computer: their tokens cost nobody anything.
    here: Vec<String>,
}

impl Rules {
    pub(crate) fn of(setting: impl Fn(&str) -> Option<Value>) -> Self {
        // A rule that was written wrong lets through less, not more.
        let names = |k: &str| setting(k).filter(|v| !v.is_null()).map(|v| list(&v));
        Self {
            closed: setting(ALLOWED).is_some_and(|v| v != Value::Bool(true)),
            kinds: names(KINDS),
            addresses: names(ADDRESSES),
            models: names(MODELS),
            a_day: setting(A_DAY).and_then(|v| v.as_u64()).filter(|n| *n > 0),
            here: all(&setting)
                .into_iter()
                .filter(|(_, c)| c.as_ref().is_ok_and(Connection::stays))
                .map(|(id, _)| id)
                .collect(),
        }
    }

    /// Why a connection may not be used; `given` by the organisation itself.
    pub(crate) fn refuses(&self, c: &Connection, given: bool) -> Option<String> {
        if self.closed && !given {
            return Some("Your organisation allows no connections of one's own.".to_owned());
        }
        if let Some(k) = &self.kinds
            && !k.iter().any(|k| k == c.kind.id())
        {
            return Some(format!(
                "Your organisation does not allow {}.",
                c.kind.title()
            ));
        }
        if let Some(a) = &self.addresses {
            let (host, port) = host_of(&c.address).unwrap_or_default();
            let whole = format!("{host}:{port}");
            if !a.iter().any(|p| {
                let p = p.to_ascii_lowercase();
                glob_match(&p, &host) || glob_match(&p, &whole)
            }) {
                return Some(format!("Your organisation does not allow {host}."));
            }
        }
        None
    }

    /// Whether a model may be asked.
    pub(crate) fn lets(&self, model: &str) -> bool {
        self.models
            .as_ref()
            .is_none_or(|l| l.iter().any(|p| glob_match(p, model)))
    }

    pub(crate) fn lets_kind(&self, kind: Kind) -> bool {
        !self.closed
            && self
                .kinds
                .as_ref()
                .is_none_or(|l| l.iter().any(|k| k == kind.id()))
    }

    /// Tokens a day for all that leads elsewhere, together.
    pub(crate) fn a_day(&self) -> Option<u64> {
        self.a_day
    }

    /// What counts for that.
    pub(crate) fn today(&self, uses: &Uses) -> u64 {
        uses.today_but(&self.here)
    }

    pub(crate) fn describe(&self) -> Value {
        json!({
            "closed": self.closed, "kinds": self.kinds, "addresses": self.addresses,
            "models": self.models, "tokens_a_day": self.a_day,
        })
    }
}

/// Every connection, with why it cannot be read where that is so.
pub(crate) fn all(
    setting: impl Fn(&str) -> Option<Value>,
) -> Vec<(String, Result<Connection, String>)> {
    let Some(Value::Object(map)) = setting(CONNECTIONS) else {
        return Vec::new();
    };
    map.into_iter()
        // One that was taken out while the organisation has it, too.
        .filter(|(_, v)| v["off"] != true && v.as_object().is_some_and(|o| !o.is_empty()))
        .map(|(id, v)| {
            let c = Connection::read(&id, &v);
            (id, c)
        })
        .collect()
}

/// One connection, ready to be used, or in words why not.
pub(crate) fn usable(ctx: &ModuleContext, id: &str) -> Result<(Connection, Rules), String> {
    let v = ctx
        .setting(CONNECTIONS)
        .map(|all| all[id].clone())
        .filter(|v| v.is_object() && v["off"] != true)
        .ok_or_else(|| {
            format!("The connection `{id}` is not there any more. Choose another account, or add it again in Settings, Agents.")
        })?;
    let c = Connection::read(id, &v)?;
    let rules = Rules::of(|k| ctx.setting(k));
    let given = ctx.setting_locked(&format!("{CONNECTIONS}.{id}"));
    if let Some(why) = rules.refuses(&c, given) {
        return Err(why);
    }
    if c.here_only && !c.here() {
        return Err(format!(
            "{} is for this computer only, and {} is not on it.",
            c.name,
            c.host()
        ));
    }
    Ok((c, rules))
}

/// The models one may ask: those the organisation lets, and where all has to
/// stay here those that run here.
pub(crate) fn models<'a>(c: &'a Connection, rules: &Rules, stay: bool) -> Vec<&'a Model> {
    c.models
        .iter()
        .filter(|m| rules.lets(&m.id) && (!(stay || c.here_only) || !m.elsewhere))
        .collect()
}

/// Whether the work in a folder has to stay on this computer.
pub(crate) fn must_stay(setting: Option<&Value>, root: &Path, owner: Option<&str>) -> bool {
    match setting {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(v @ (Value::Array(_) | Value::String(_))) => {
            let places = list(v);
            !places.is_empty() && fits(&places, root, owner)
        }
        // `true`, or something nobody understands.
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(v: Value) -> Connection {
        Connection::read("x", &v).unwrap()
    }

    #[test]
    fn addresses_are_made_right() {
        for (kind, said, is) in [
            (
                Kind::Ollama,
                "http://localhost:11434",
                "http://localhost:11434/v1",
            ),
            (
                Kind::Ollama,
                "http://LOCALHOST:11434/v1/",
                "http://localhost:11434/v1",
            ),
            (
                Kind::Openai,
                " https://api.openai.com ",
                "https://api.openai.com/v1",
            ),
            (
                Kind::Openai,
                "https://api.openai.com/v1/chat/completions",
                "https://api.openai.com/v1",
            ),
            (
                Kind::Openrouter,
                "https://openrouter.ai",
                "https://openrouter.ai/api/v1",
            ),
            (
                Kind::Anthropic,
                "https://api.anthropic.com/v1/messages",
                "https://api.anthropic.com",
            ),
            (
                Kind::Anthropic,
                "https://gate.acme.test/claude/v1",
                "https://gate.acme.test/claude",
            ),
            (
                Kind::Azure,
                "https://me.openai.azure.com/openai/v1/",
                "https://me.openai.azure.com",
            ),
            (
                Kind::Other,
                "https://llm.acme.test",
                "https://llm.acme.test",
            ),
            (
                Kind::Other,
                "https://llm.acme.test/some/Way",
                "https://llm.acme.test/some/Way",
            ),
            (Kind::Other, "http://[::1]:8000/v1", "http://[::1]:8000/v1"),
        ] {
            assert_eq!(address(kind, said).unwrap(), is, "{said}");
        }
        for bad in [
            "",
            "api.openai.com",
            "ftp://x/v1",
            "http://10.0.0.5:11434",
            "http://example.com",
            "https://me:pw@host/v1",
            "https://host/v1?key=1",
            "https://host/../x",
            "https:///v1",
            "https://ho st",
            "http://localhost.evil.test",
            "http://127.0.0.1@evil.test/",
        ] {
            assert!(address(Kind::Other, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_connection_is_read_and_says_what_is_wrong() {
        let c = read(
            json!({ "kind": "openai", "models": ["gpt-x", "gpt-x", { "id": "b", "reads": 9000 }], "usual": "b" }),
        );
        assert_eq!(
            (c.models.len(), c.api, c.name.as_str()),
            (2, Api::Responses, "OpenAI")
        );
        assert!(!c.here() && !c.stays());
        let a = read(
            json!({ "kind": "azure", "address": "https://me.openai.azure.com", "version": "2024-10-21", "models": ["d"] }),
        );
        assert_eq!(a.api, Api::Completions);
        let o = read(json!({ "kind": "ollama", "models": [{ "id": "a" }] }));
        assert!(o.stays());
        let cloud = read(
            json!({ "kind": "ollama", "models": [{ "id": "a" }, { "id": "b:cloud", "elsewhere": true }] }),
        );
        assert!(cloud.here() && !cloud.stays());
        for bad in [
            json!({}),
            json!({ "kind": "azure" }),
            json!({ "kind": "openai", "models": [{ "id": "" }] }),
            json!({ "kind": "azure", "address": "https://a.b", "version": "1&x=2" }),
            json!({ "kind": "openai", "models": (0..61).map(|n| n.to_string()).collect::<Vec<_>>() }),
        ] {
            assert!(Connection::read("x", &bad).is_err(), "{bad}");
        }
        assert!(Connection::read("Not OK", &json!({ "kind": "ollama" })).is_err());
        let most = json!({ "kind": "openai", "models": (0..60).map(|n| n.to_string()).collect::<Vec<_>>() });
        assert!(Connection::read("x", &most).is_ok());
    }

    #[test]
    fn the_file_holds_the_word_and_the_relay_only() {
        let c = read(
            json!({ "kind": "anthropic", "models": [{ "id": "claude-x", "reads": 200_000, "writes": 64_000 }, { "id": "tiny", "tools": false, "reads": 8000 }] }),
        );
        let all: Vec<&Model> = c.models.iter().collect();
        let f = c.file(&all, 4711, "word");
        assert_eq!(f["providers"][0]["baseUrl"], "http://127.0.0.1:4711");
        assert_eq!(f["providers"][0]["type"], "anthropic");
        assert!(!f.to_string().contains("anthropic.com"));
        assert_eq!(f["models"][0]["maxOutputTokens"], 64_000);
        assert_eq!(f["models"][0]["maxPromptTokens"], 168_000);
        assert_eq!(f["models"][1]["maxPromptTokens"], 6000);
        assert!(
            f["models"][1]["name"]
                .as_str()
                .unwrap()
                .contains("questions")
        );
        assert_eq!(c.first(&all).unwrap().id, "claude-x");
    }

    #[test]
    fn an_organisation_has_the_last_word() {
        let c = read(json!({ "kind": "openai", "models": ["gpt-5", "o9"], "tokens_a_day": 500 }));
        let rules = |v: Value| Rules::of(move |k| v.get(k).cloned());
        assert_eq!(rules(json!({})).refuses(&c, false), None);
        let shut = rules(json!({ ALLOWED: false }));
        assert!(shut.refuses(&c, false).is_some() && shut.refuses(&c, true).is_none());
        // Written wrong, it is shut.
        assert!(
            rules(json!({ ALLOWED: "yes" }))
                .refuses(&c, false)
                .is_some()
        );
        assert!(
            rules(json!({ KINDS: ["ollama"] }))
                .refuses(&c, true)
                .is_some()
        );
        assert!(rules(json!({ KINDS: 3 })).refuses(&c, true).is_some());
        assert!(
            rules(json!({ KINDS: "openai" }))
                .refuses(&c, false)
                .is_none()
        );
        for (a, yes) in [
            ("api.openai.com", true),
            ("*.openai.com", true),
            ("API.openai.com:443", true),
            ("openai.com", false),
            ("*.acme.test", false),
        ] {
            assert_eq!(
                rules(json!({ ADDRESSES: [a] }))
                    .refuses(&c, false)
                    .is_none(),
                yes,
                "{a}"
            );
        }
        let some = rules(json!({ MODELS: ["gpt-*"], A_DAY: 100 }));
        assert_eq!(models(&c, &some, false).len(), 1);
        assert_eq!((some.a_day(), c.a_day), (Some(100), Some(500)));
        assert!(some.lets_kind(Kind::Azure) && !shut.lets_kind(Kind::Azure));
        // What leads to this computer costs nothing.
        let mixed = rules(json!({ CONNECTIONS: {
            "home": { "kind": "ollama", "models": ["a"] }, "work": { "kind": "openai" },
            "cloud": { "kind": "ollama", "models": [{ "id": "b", "elsewhere": true }] },
        } }));
        let uses = Uses::default();
        for id in ["home", "work", "cloud", "gone"] {
            uses.add(
                id,
                crate::own_use::Spent {
                    input: 10,
                    asked: 1,
                    ..Default::default()
                },
            );
        }
        assert_eq!(mixed.today(&uses), 30);
    }

    #[test]
    fn work_that_stays_here() {
        let root = Path::new("/w/acme/shop");
        let stay = |v: Value, o| must_stay(Some(&v), root, o);
        assert!(
            !must_stay(None, root, None) && !stay(json!(false), None) && !stay(json!([]), None)
        );
        assert!(stay(json!(true), None) && stay(json!({ "odd": 1 }), None));
        assert!(stay(json!(["acme"]), Some("acme")) && !stay(json!(["acme"]), Some("me")));
        let c = read(
            json!({ "kind": "ollama", "models": [{ "id": "a" }, { "id": "b", "elsewhere": true }] }),
        );
        assert_eq!(models(&c, &Rules::default(), true).len(), 1);
        assert_eq!(models(&c, &Rules::default(), false).len(), 2);
    }
}
