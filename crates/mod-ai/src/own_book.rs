//! What the window asks of connections (ADR-0148): which there are, whether
//! one is right, its key, its models, a test, and what was used of it. The
//! window writes the setting itself; a key goes in here and never out again.

use core_secrets::{Peek, Secret};
use plugin_sdk::{ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::module::Inner;
use crate::own::{self, CONNECTIONS, Connection, Kind, Rules};
use crate::own_look;
use crate::own_words;
use crate::peer::fail;
use crate::providers;
use crate::relay::{kept_key, key_of, over};
use crate::session::now;

/// The setting of Ollama's own program that says where it listens.
const OLLAMA_HOST: &str = "OLLAMA_HOST";
/// Longer than any key.
const MOST_KEY: usize = 2000;
/// Days that are shown.
const DAYS: usize = 31;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct All {
    /// Where the day of the person begins.
    #[serde(default)]
    utc_offset_minutes: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct One {
    id: String,
    /// As the form has it, before it is saved; else as it is set.
    #[serde(default)]
    connection: Option<Value>,
    /// What was typed in just now; else the one that is kept.
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

/// Without the key, should anybody ever print it.
fn one(p: Value) -> Result<One, PluginError> {
    serde_json::from_value(p).map_err(|e| fail(format!("invalid parameters: {e}")))
}

/// A key as it was typed in.
fn typed(key: &str) -> Result<Secret, PluginError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(fail("The key is empty."));
    }
    if key.len() > MOST_KEY || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(fail(
            "This is no key: it has spaces or other signs that no key has. Copy it again.",
        ));
    }
    Ok(Secret::new(key))
}

/// Whether there is a key; none where the system would ask the person first.
pub(crate) async fn has_key(ctx: &ModuleContext, id: String) -> Option<bool> {
    let ctx = ctx.clone();
    let peek = tokio::task::spawn_blocking(move || ctx.peek_secret(&own::key_name(&id))).await;
    match peek {
        Ok(Ok(Peek::Here(_) | Peek::Locked)) => Some(true),
        Ok(Ok(Peek::Absent)) => Some(false),
        _ => None,
    }
}

fn rules(ctx: &ModuleContext) -> Rules {
    Rules::of(|k| ctx.setting(k))
}

/// The connection of a form, or of the settings, where the rules let it be.
fn meant(ctx: &ModuleContext, q: &One) -> Result<(Connection, Rules), PluginError> {
    let Some(v) = &q.connection else {
        return own::usable(ctx, &q.id).map_err(fail);
    };
    let c = Connection::read(&q.id, v).map_err(fail)?;
    let rules = rules(ctx);
    let given = ctx.setting_locked(&format!("{CONNECTIONS}.{}", q.id));
    match rules.refuses(&c, given) {
        Some(why) => Err(fail(why)),
        None => Ok((c, rules)),
    }
}

async fn key(ctx: &ModuleContext, q: &One, c: &Connection) -> Result<Option<Secret>, PluginError> {
    match q.key.as_deref().filter(|k| !k.trim().is_empty()) {
        Some(k) => typed(k).map(Some),
        None => key_of(ctx, c).await.map_err(fail),
    }
}

impl Inner {
    pub(crate) async fn connections(
        &self,
        ctx: &ModuleContext,
        q: All,
    ) -> Result<Value, PluginError> {
        let uses = &self.relay.uses;
        if let Some(m) = q.utc_offset_minutes {
            uses.clock(m);
        }
        let rules = rules(ctx);
        let mut list = Vec::new();
        for (id, c) in own::all(|k| ctx.setting(k)) {
            let locked = ctx.setting_locked(&format!("{CONNECTIONS}.{id}"));
            let mut v = match &c {
                Ok(c) => {
                    let mut v = c.describe();
                    for m in v["models"].as_array_mut().into_iter().flatten() {
                        let may = m["id"].as_str().is_some_and(|m| rules.lets(m));
                        m["allowed"] = json!(may);
                    }
                    v["why"] = json!(rules.refuses(c, locked));
                    v["limit"] = json!(c.a_day);
                    v["over"] = json!(over(uses, c, &rules));
                    v
                }
                Err(why) => json!({ "id": id, "name": id, "why": why }),
            };
            v["locked"] = json!(locked);
            v["has_key"] = json!(has_key(ctx, id.clone()).await);
            v["today"] = json!(uses.today(&id));
            list.push(v);
        }
        let mut told = rules.describe();
        told["today"] = json!(rules.today(uses));
        let locked = |k: &str| ctx.setting_locked(k);
        told["locked"] = json!({
            "tokens_a_day": locked(own::A_DAY), "here_only": locked(own::HERE_ONLY),
        });
        told["here_only"] = json!(ctx.setting(own::HERE_ONLY));
        told["refused"] = json!(!providers::own_allowed(ctx.setting(providers::ALLOWED)));
        Ok(json!({
            "connections": list,
            "kinds": Kind::ALL.map(|k| {
                let mut v = k.describe();
                v["allowed"] = json!(rules.lets_kind(k));
                v
            }),
            "rules": told,
            "enough": own::ENOUGH,
        }))
    }

    pub(crate) async fn connection(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            // Nobody is asked: only whether it can be read and is allowed.
            "ai.connection.check" => {
                let q = one(p)?;
                let (c, _) = meant(ctx, &q)?;
                Ok(c.describe())
            }
            "ai.connection.key" => {
                let q = one(p)?;
                let (c, _) = meant(ctx, &q)?;
                let name = own::key_name(&c.id);
                let kept = match &q.key {
                    Some(k) => Some(kept_key(&c, typed(k)?.expose())),
                    None => None,
                };
                let has = kept.is_some();
                let to = ctx.clone();
                tokio::task::spawn_blocking(move || match kept {
                    Some(k) => to.set_secret(&name, k),
                    None => to.delete_secret(&name),
                })
                .await
                .map_err(|e| fail(e.to_string()))??;
                changed(ctx, &c.id, if has { "key" } else { "no key" }).await?;
                Ok(json!({ "has_key": has }))
            }
            "ai.connection.look" => {
                let q = one(p)?;
                let (c, rules) = meant(ctx, &q)?;
                let key = key(ctx, &q, &c).await?;
                let found = tokio::task::spawn_blocking(move || own_look::models(&c, key.as_ref()))
                    .await
                    .map_err(|e| fail(e.to_string()))?;
                let list = found.map_err(|t| fail(t.text))?;
                let list: Vec<Value> = list
                    .into_iter()
                    .map(|m| {
                        let may = rules.lets(&m.id);
                        let mut v = json!(m);
                        v["allowed"] = json!(may);
                        v
                    })
                    .collect();
                Ok(json!({ "models": list }))
            }
            "ai.connection.test" => self.try_connection(ctx, one(p)?).await,
            "ai.connection.found" => {
                let host = std::env::var(OLLAMA_HOST).ok();
                let found = tokio::task::spawn_blocking(move || own_look::found(host.as_deref()))
                    .await
                    .map_err(|e| fail(e.to_string()))?;
                let rules = rules(ctx);
                let may = |v: &Value| {
                    Connection::read("found", v).is_ok_and(|c| rules.refuses(&c, false).is_none())
                };
                let found: Vec<Value> = found
                    .into_iter()
                    .filter(|f| may(&json!({ "kind": f["kind"], "address": f["address"] })))
                    .collect();
                Ok(json!({ "found": found }))
            }
            "ai.connection.used" => {
                let q = one(p)?;
                Ok(json!({ "days": self.relay.uses.days(&q.id, DAYS) }))
            }
            "ai.connection.forget" => {
                let q = one(p)?;
                if !providers::valid_id(&q.id) {
                    return Err(fail(format!("`{}` is no connection", q.id)));
                }
                for a in providers::agents(|k| ctx.setting(k)) {
                    if a.connection.as_deref() == Some(&q.id) {
                        self.drop_agent(ctx, &a.id).await;
                    }
                }
                let (to, name) = (ctx.clone(), own::key_name(&q.id));
                tokio::task::spawn_blocking(move || to.delete_secret(&name))
                    .await
                    .map_err(|e| fail(e.to_string()))??;
                self.relay.uses.forget(&q.id);
                changed(ctx, &q.id, "forgotten").await?;
                Ok(json!({ "forgotten": true }))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    /// Asks a model one or two short questions.
    async fn try_connection(&self, ctx: &ModuleContext, q: One) -> Result<Value, PluginError> {
        let (c, rules) = meant(ctx, &q)?;
        let name = q.model.clone().or_else(|| c.usual.clone());
        let model = match name {
            Some(n) => match c.model(&n) {
                Some(m) => m.clone(),
                None => own_look::bare(&n).ok_or_else(|| fail("The model has no name."))?,
            },
            None => c
                .models
                .first()
                .cloned()
                .ok_or_else(|| fail("Tick a model first, or type its name."))?,
        };
        if !rules.lets(&model.id) {
            return Err(fail(format!(
                "Your organisation does not allow the model {}.",
                own_words::plain(&model.id, None)
            )));
        }
        let uses = &self.relay.uses;
        if let Some(why) = over(uses, &c, &rules) {
            return Err(fail(why));
        }
        let key = key(ctx, &q, &c).await?;
        let id = c.id.clone();
        let (said, spent) =
            tokio::task::spawn_blocking(move || own_look::test(&c, key.as_ref(), &model))
                .await
                .map_err(|e| fail(e.to_string()))?;
        if spent.asked > 0 {
            uses.add(&id, spent);
        }
        Ok(said)
    }

    /// What was used of a connection, in the form of a plan of an account.
    pub(crate) fn own_usage(
        &self,
        ctx: &ModuleContext,
        agent: &str,
        connection: &str,
    ) -> Result<Value, PluginError> {
        let (c, rules) = own::usable(ctx, connection).map_err(fail)?;
        let uses = &self.relay.uses;
        let meter = |id: &str, label: &str, used: u64, limit: Option<u64>| {
            #[allow(clippy::cast_precision_loss)]
            let percent = limit.map(|l| used as f64 / l as f64 * 100.0);
            json!({
                "id": id, "label": label, "percent": percent, "used": used, "limit": limit,
                "resets": uses.tomorrow(),
            })
        };
        let today = uses.today(&c.id);
        let mut meters = vec![meter("today", "Tokens today", today.all(), c.a_day)];
        if let Some(most) = rules.a_day().filter(|_| !c.stays()) {
            meters.push(meter(
                "all",
                "All own keys today",
                rules.today(uses),
                Some(most),
            ));
        }
        Ok(json!({
            "agent": agent, "at": now(), "says": true, "own": true,
            "today": today, "price": c.price,
            "pools": [{ "id": "own", "label": c.name, "meters": meters }],
        }))
    }
}

/// Told to the window and kept in the ledger: that it changed, never the key.
async fn changed(ctx: &ModuleContext, id: &str, what: &str) -> Result<(), PluginError> {
    ctx.record(
        "ai.connection.changed",
        None,
        json!({ "connection": id, "what": what }),
    )
    .await
    .map(|_| ())
}
