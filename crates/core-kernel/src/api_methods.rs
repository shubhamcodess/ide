//! JSON-RPC methods served by the kernel. Thin adapters over the services;
//! every user-visible action that changes something goes through the ledger.

use core_api::{Router, RpcError, params};
use core_ledger::{Actor, EventDraft};
use core_state::rusqlite::params as sql;
use core_supervisor::SupervisorError;
use plugin_sdk::PluginError;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{KernelError, KernelHandle};

/// Namespaces only the kernel itself may write.
const RESERVED_MODULES: &[&str] = &["kernel", "process", "plugin"];

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::internal(e.to_string())
}

fn kernel_err(e: KernelError) -> RpcError {
    match e {
        KernelError::Ledger(core_ledger::LedgerError::InvalidEvent(m)) => {
            RpcError::invalid_params(m)
        }
        other => internal(other),
    }
}

fn sup_err(e: SupervisorError) -> RpcError {
    match e {
        SupervisorError::NotFound(_) => RpcError::new(RpcError::NOT_FOUND, e.to_string()),
        SupervisorError::InvalidSpec(_) | SupervisorError::AlreadyRunning(_) => {
            RpcError::invalid_params(e.to_string())
        }
        other => internal(other),
    }
}

fn plugin_err(e: PluginError) -> RpcError {
    match e {
        PluginError::UnknownCommand(_) => RpcError::new(RpcError::METHOD_NOT_FOUND, e.to_string()),
        PluginError::PermissionDenied { .. } => RpcError::new(RpcError::FORBIDDEN, e.to_string()),
        other => internal(other),
    }
}

/// When this program was built, in seconds since 1970: the time of its file.
fn built() -> Option<u64> {
    let at = std::fs::metadata(std::env::current_exe().ok()?)
        .ok()?
        .modified()
        .ok()?;
    let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_secs())
}

macro_rules! method {
    ($router:ident, $name:literal, $k:ident, $p:ident, $body:expr) => {{
        let handle = $k.clone();
        $router.register($name, move |$p: Value| {
            let $k = handle.clone();
            async move { $body }
        });
    }};
}

#[derive(Deserialize)]
struct RecordParams {
    module: String,
    #[serde(rename = "type")]
    event_type: String,
    #[serde(default)]
    data: Value,
    #[serde(default)]
    ws: Option<String>,
    #[serde(default)]
    corr: Option<String>,
}

#[derive(Deserialize)]
struct QueryParams {
    #[serde(default)]
    after: u64,
    #[serde(default = "default_limit")]
    limit: u32,
    #[serde(default)]
    module: Option<String>,
    #[serde(default)]
    ws: Option<String>,
}

fn default_limit() -> u32 {
    100
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Logs {
    id: String,
    #[serde(default = "default_limit")]
    tail: u32,
}

#[derive(Deserialize)]
struct KeyParam {
    #[serde(default)]
    key: Option<String>,
}

#[derive(Deserialize)]
struct SetParam {
    key: String,
    value: Value,
}

#[derive(Deserialize)]
struct ResetParam {
    key: String,
}

#[derive(Deserialize)]
struct Invoke {
    command: String,
    #[serde(default)]
    params: Value,
}

#[derive(Deserialize)]
struct Trigger {
    trigger: String,
}

/// Who may talk to the daemon is not said by who talks to it (ADR-0148).
fn not_the_api(key: &str) -> Result<(), RpcError> {
    if key == "api" || key.starts_with("api.") {
        return Err(RpcError::new(
            RpcError::FORBIDDEN,
            format!("`{key}` is changed in the settings file only"),
        ));
    }
    Ok(())
}

pub(crate) fn router(k: KernelHandle) -> Router {
    let mut r = Router::new();

    method!(r, "kernel.info", k, _p, {
        Ok(json!({
            "name": core_product::DISPLAY_NAME,
            "version": core_product::VERSION,
            "api": plugin_sdk::API_VERSION.to_string(),
            "pid": std::process::id(),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "built": built(),
            "services": ["settings", "secrets", "ledger", "state", "events", "supervisor", "plugins", "api"],
            "modules": k.plugins().list().await,
        }))
    });

    // Ends everything in order: programs, terminals and agents too.
    method!(r, "kernel.stop", k, _p, {
        k.ask_to_stop();
        Ok(json!({ "stopping": true }))
    });

    method!(r, "ledger.record", k, p, {
        let p: RecordParams = params(p)?;
        if RESERVED_MODULES.contains(&p.module.as_str()) {
            return Err(RpcError::new(
                RpcError::FORBIDDEN,
                format!("module `{}` is reserved", p.module),
            ));
        }
        // Event types owned by a module are written only by that module.
        let owned = k.plugins().list().await.into_iter().any(|m| {
            m.ledger_events
                .iter()
                .any(|pat| plugin_sdk::glob_match(pat, &p.event_type))
        });
        if owned {
            return Err(RpcError::new(
                RpcError::FORBIDDEN,
                format!("event type `{}` belongs to a module", p.event_type),
            ));
        }
        let mut draft = EventDraft::new(Actor::user(), &p.module, &p.event_type, p.data);
        draft.ws = p.ws;
        draft.corr = p.corr;
        let ev = k.record(draft).await.map_err(kernel_err)?;
        Ok(json!({ "seq": ev.seq, "ts": ev.ts }))
    });

    method!(r, "ledger.query", k, p, {
        let p: QueryParams = params(p)?;
        let limit = p.limit.clamp(1, 1000);
        let after = i64::try_from(p.after).unwrap_or(i64::MAX);
        k.query(move |s| {
            let mut stmt = s.conn().prepare(
                "SELECT seq, ts, ws, actor, module, type, corr FROM core_events
                 WHERE seq > ?1 AND (?2 IS NULL OR module = ?2) AND (?3 IS NULL OR ws = ?3)
                 ORDER BY seq LIMIT ?4",
            )?;
            let rows = stmt
                .query_map(sql![after, p.module, p.ws, limit], |r| {
                    Ok(json!({
                        "seq": r.get::<_, i64>(0)?, "ts": r.get::<_, String>(1)?, "ws": r.get::<_, Option<String>>(2)?,
                        "actor": r.get::<_, String>(3)?, "module": r.get::<_, String>(4)?,
                        "type": r.get::<_, String>(5)?, "corr": r.get::<_, Option<String>>(6)?,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!(rows))
        })
        .await
        .map_err(kernel_err)
    });

    method!(r, "ledger.verify", k, _p, {
        let count = k.verify_ledger().await.map_err(kernel_err)?;
        Ok(json!({ "events": count, "ok": true }))
    });

    method!(r, "settings.get", k, p, {
        let p: KeyParam = params(p)?;
        let s = k.settings().read().map_err(internal)?;
        Ok(match p.key {
            Some(key) => json!({ "key": key, "value": s.get(&key), "locked": s.is_locked(&key) }),
            None => json!({ "effective": s.effective(), "locked": s.locked_keys() }),
        })
    });

    method!(r, "settings.set", k, p, {
        let p: SetParam = params(p)?;
        not_the_api(&p.key)?;
        {
            let mut s = k.settings().write().map_err(internal)?;
            s.set_user(&p.key, p.value).map_err(|e| match e {
                core_settings::SettingsError::Locked(_) => {
                    RpcError::new(RpcError::FORBIDDEN, e.to_string())
                }
                other => RpcError::invalid_params(other.to_string()),
            })?;
        }
        k.record(EventDraft::new(
            Actor::user(),
            "settings",
            "settings.changed",
            json!({ "key": p.key }),
        ))
        .await
        .map_err(kernel_err)?;
        Ok(json!({ "ok": true }))
    });

    method!(r, "settings.reset", k, p, {
        let p: ResetParam = params(p)?;
        not_the_api(&p.key)?;
        {
            let mut s = k.settings().write().map_err(internal)?;
            s.reset_user(&p.key)
                .map_err(|e| RpcError::invalid_params(e.to_string()))?;
        }
        k.record(EventDraft::new(
            Actor::user(),
            "settings",
            "settings.changed",
            json!({ "key": p.key }),
        ))
        .await
        .map_err(kernel_err)?;
        Ok(json!({ "ok": true }))
    });

    method!(r, "process.stop", k, p, {
        let p: Id = params(p)?;
        Ok(json!(k.supervisor().stop(&p.id).await.map_err(sup_err)?))
    });
    method!(r, "process.list", k, _p, Ok(json!(k.supervisor().list())));
    method!(r, "process.touch", k, p, {
        let p: Id = params(p)?;
        Ok(json!(k.supervisor().touch(&p.id).map_err(sup_err)?))
    });
    method!(r, "process.logs", k, p, {
        let p: Logs = params(p)?;
        Ok(json!(
            k.supervisor()
                .logs(&p.id, p.tail as usize)
                .map_err(sup_err)?
        ))
    });

    method!(r, "plugin.list", k, _p, Ok(json!(k.plugins().list().await)));
    method!(r, "plugin.invoke", k, p, {
        let p: Invoke = params(p)?;
        k.plugins()
            .invoke(&p.command, p.params)
            .await
            .map_err(plugin_err)
    });
    method!(r, "plugin.fire", k, p, {
        let p: Trigger = params(p)?;
        Ok(json!({ "activated": k.plugins().fire(&p.trigger).await }))
    });

    r
}
