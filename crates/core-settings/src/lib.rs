//! Layered settings (northstar §17.4).
//!
//! Effective value of a key, lowest to highest precedence:
//!
//! 1. built-in defaults registered by kernel services and modules;
//! 2. organisation policy values that are **not** locked (org defaults);
//! 3. the user's own settings (`settings/user.toml`);
//! 4. organisation policy values that **are** locked — users cannot
//!    override these and [`Settings::set_user`] refuses to.
//!
//! Workspace overrides slot in between 3 and 4 once workspaces exist
//! (Phase 1). Keys are dotted paths such as `supervisor.idle_tick_ms`.

mod keep;
mod paths;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub use keep::before_update;
pub use paths::{NoDataDir, Paths};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// File name of the user layer inside the settings directory.
pub const USER_FILE: &str = "user.toml";
/// File name of the org policy inside the settings directory.
pub const POLICY_FILE: &str = "policy.toml";

/// Errors raised by settings.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// File-system failure.
    #[error("settings I/O error at {path}: {source}")]
    Io {
        /// Path.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A settings file is not valid TOML.
    #[error("settings file {path} is invalid: {reason}")]
    Parse {
        /// Path.
        path: PathBuf,
        /// Parser message.
        reason: String,
    },
    /// The key is locked by organisation policy.
    #[error("setting `{0}` is locked by organisation policy")]
    Locked(String),
    /// The key is malformed.
    #[error("invalid setting key `{0}`")]
    InvalidKey(String),
    /// A value has the wrong shape.
    #[error("setting `{key}` has an invalid value: {reason}")]
    InvalidValue {
        /// Key.
        key: String,
        /// Reason.
        reason: String,
    },
}

/// Loaded settings layers.
#[derive(Debug, Clone)]
pub struct Settings {
    dir: PathBuf,
    defaults: Value,
    policy: Value,
    locked: BTreeSet<String>,
    user: Value,
}

impl Settings {
    /// Loads the user and policy layers from `dir` with the given defaults.
    /// A policy file path may also be supplied by IT through the
    /// `<ENV_PREFIX>_POLICY_FILE` environment variable.
    ///
    /// # Errors
    /// Unreadable or invalid files. Missing files are fine.
    pub fn load(dir: impl Into<PathBuf>, defaults: Value) -> Result<Self, SettingsError> {
        let dir = dir.into();
        let user = read_toml(&dir.join(USER_FILE))?;
        let policy_path = std::env::var_os(core_product::env_var("POLICY_FILE"))
            .map_or_else(|| dir.join(POLICY_FILE), PathBuf::from);
        let mut policy = read_toml(&policy_path)?;
        let locked = match policy.as_object_mut().and_then(|o| o.remove("locked")) {
            Some(Value::Array(keys)) => keys
                .into_iter()
                .filter_map(|k| k.as_str().map(str::to_owned))
                .collect(),
            Some(_) => {
                return Err(SettingsError::Parse {
                    path: policy_path,
                    reason: "`locked` must be a list".to_owned(),
                });
            }
            None => BTreeSet::new(),
        };
        let policy = policy
            .as_object_mut()
            .and_then(|o| o.remove("settings"))
            .unwrap_or(Value::Object(Map::new()));
        Ok(Self {
            dir,
            defaults,
            policy,
            locked,
            user,
        })
    }

    /// Adds defaults for a namespace (modules call this when they load).
    /// Existing defaults for other keys are kept.
    pub fn register_defaults(&mut self, defaults: Value) {
        merge(&mut self.defaults, defaults);
    }

    /// Effective value of `key`. A table is joined over the layers as in
    /// [`Settings::effective`]: an entry of the person does not hide those of
    /// the organisation, and a locked entry stays what the policy says.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Value> {
        if self.is_locked(key)
            && let Some(v) = lookup(&self.policy, key)
        {
            return Some(v.clone());
        }
        let mut out: Option<Value> = None;
        for layer in [&self.defaults, &self.policy, &self.user] {
            if let Some(v) = lookup(layer, key) {
                merge(out.get_or_insert(Value::Null), v.clone());
            }
        }
        for locked in &self.locked {
            if let Some(rest) = locked
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('.'))
                && let Some(v) = lookup(&self.policy, locked)
            {
                insert(out.get_or_insert(Value::Null), rest, v.clone());
            }
        }
        out
    }

    /// Effective value, deserialised.
    ///
    /// # Errors
    /// Missing key or wrong type.
    pub fn get_as<T: DeserializeOwned>(&self, key: &str) -> Result<T, SettingsError> {
        let value = self.get(key).ok_or_else(|| SettingsError::InvalidValue {
            key: key.to_owned(),
            reason: "not set and no default".to_owned(),
        })?;
        serde_json::from_value(value).map_err(|e| SettingsError::InvalidValue {
            key: key.to_owned(),
            reason: e.to_string(),
        })
    }

    /// Whether the org policy locks `key` (or a parent of it).
    #[must_use]
    pub fn is_locked(&self, key: &str) -> bool {
        self.locked.iter().any(|l| {
            key == l
                || key
                    .strip_prefix(l.as_str())
                    .is_some_and(|rest| rest.starts_with('.'))
        })
    }

    /// Sets a user setting and saves `user.toml` atomically.
    ///
    /// # Errors
    /// Locked or invalid key, or a write failure.
    pub fn set_user(&mut self, key: &str, value: Value) -> Result<(), SettingsError> {
        validate_key(key)?;
        if self.is_locked(key) {
            return Err(SettingsError::Locked(key.to_owned()));
        }
        if value.is_null() {
            return Err(SettingsError::InvalidValue {
                key: key.to_owned(),
                reason: "null is not storable".to_owned(),
            });
        }
        let mut next = self.user.clone();
        insert(&mut next, key, value);
        self.save_user(&next)?;
        self.user = next;
        tracing::info!(key, "user setting changed");
        Ok(())
    }

    /// Removes a user setting, falling back to lower layers.
    ///
    /// # Errors
    /// Write failures.
    pub fn reset_user(&mut self, key: &str) -> Result<(), SettingsError> {
        validate_key(key)?;
        let mut next = self.user.clone();
        remove(&mut next, key);
        self.save_user(&next)?;
        self.user = next;
        Ok(())
    }

    /// The fully merged view (for display), with locked keys listed.
    #[must_use]
    pub fn effective(&self) -> Value {
        let mut out = self.defaults.clone();
        merge(&mut out, self.policy.clone());
        merge(&mut out, self.user.clone());
        for key in &self.locked {
            if let Some(v) = lookup(&self.policy, key) {
                insert(&mut out, key, v.clone());
            }
        }
        out
    }

    /// Keys locked by policy.
    #[must_use]
    pub fn locked_keys(&self) -> Vec<String> {
        self.locked.iter().cloned().collect()
    }

    fn save_user(&self, value: &Value) -> Result<(), SettingsError> {
        let path = self.dir.join(USER_FILE);
        let text = toml::to_string_pretty(value).map_err(|e| SettingsError::InvalidValue {
            key: "*".to_owned(),
            reason: e.to_string(),
        })?;
        fs::create_dir_all(&self.dir).map_err(|source| SettingsError::Io {
            path: self.dir.clone(),
            source,
        })?;
        let tmp = self.dir.join(format!(".{USER_FILE}.tmp"));
        fs::write(&tmp, text)
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|source| SettingsError::Io { path, source })
    }
}

fn read_toml(path: &Path) -> Result<Value, SettingsError> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let table: toml::Table =
                text.parse()
                    .map_err(|e: toml::de::Error| SettingsError::Parse {
                        path: path.to_path_buf(),
                        reason: e.to_string(),
                    })?;
            serde_json::to_value(table).map_err(|e| SettingsError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Map::new())),
        Err(source) => Err(SettingsError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn validate_key(key: &str) -> Result<(), SettingsError> {
    let ok = !key.is_empty()
        && key.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        });
    if ok {
        Ok(())
    } else {
        Err(SettingsError::InvalidKey(key.to_owned()))
    }
}

fn lookup<'a>(root: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(root, |v, part| v.get(part))
}

fn insert(root: &mut Value, key: &str, value: Value) {
    let mut parts: Vec<&str> = key.split('.').collect();
    let Some(last) = parts.pop() else { return };
    let mut cur = root;
    for part in parts {
        if !cur.is_object() {
            *cur = Value::Object(Map::new());
        }
        let Some(obj) = cur.as_object_mut() else {
            return;
        };
        cur = obj
            .entry(part.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
    }
    if !cur.is_object() {
        *cur = Value::Object(Map::new());
    }
    if let Some(obj) = cur.as_object_mut() {
        obj.insert(last.to_owned(), value);
    }
}

fn remove(root: &mut Value, key: &str) {
    let mut parts: Vec<&str> = key.split('.').collect();
    let Some(last) = parts.pop() else { return };
    let mut cur = root;
    for part in parts {
        match cur.get_mut(part) {
            Some(next) => cur = next,
            None => return,
        }
    }
    if let Some(obj) = cur.as_object_mut() {
        obj.remove(last);
    }
}

fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                merge(b.entry(k).or_insert(Value::Null), v);
            }
        }
        (b, o) => *b = o,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn defaults() -> Value {
        json!({ "editor": { "keymap": "intellij", "tab_size": 4 }, "api": { "port": 0 } })
    }

    #[test]
    fn tables_are_joined_and_a_locked_entry_stays() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(POLICY_FILE),
            "locked = [\"ai.agents.work\"]\n[settings.ai.agents.work]\nname = \"Work\"\n\
             [settings.ai.agents.free]\nname = \"Free\"\nhost = \"a\"\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(USER_FILE),
            "[ai.agents.work]\nname = \"Mine\"\n[ai.agents.free]\nname = \"Changed\"\n[ai.agents.own]\nname = \"Own\"\n",
        )
        .unwrap();
        let s = Settings::load(dir.path(), defaults()).unwrap();
        let all = json!({
            "work": { "name": "Work" },
            "free": { "name": "Changed", "host": "a" },
            "own": { "name": "Own" },
        });
        assert_eq!(s.get("ai.agents"), Some(all.clone()));
        assert_eq!(s.effective()["ai"]["agents"], all, "both views agree");
        assert_eq!(s.get("ai.nothing"), None);
    }

    #[test]
    fn layers_resolve_in_order_and_locks_win() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(POLICY_FILE),
            "locked = [\"ai\"]\n[settings.editor]\ntab_size = 2\n[settings.ai]\nproviders = [\"copilot\"]\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(USER_FILE),
            "[editor]\ntab_size = 8\n[ai]\nproviders = [\"other\"]\n",
        )
        .unwrap();
        let mut s = Settings::load(dir.path(), defaults()).unwrap();

        assert_eq!(s.get("editor.keymap"), Some(json!("intellij")), "default");
        assert_eq!(
            s.get("editor.tab_size"),
            Some(json!(8)),
            "user beats unlocked policy"
        );
        assert_eq!(
            s.get("ai.providers"),
            Some(json!(["copilot"])),
            "locked policy beats user"
        );
        assert!(s.is_locked("ai.providers"));
        assert!(matches!(
            s.set_user("ai.providers", json!([])),
            Err(SettingsError::Locked(_))
        ));

        s.set_user("editor.keymap", json!("vscode")).unwrap();
        let reloaded = Settings::load(dir.path(), defaults()).unwrap();
        assert_eq!(
            reloaded.get_as::<String>("editor.keymap").unwrap(),
            "vscode"
        );

        s.reset_user("editor.tab_size").unwrap();
        assert_eq!(
            s.get("editor.tab_size"),
            Some(json!(2)),
            "falls back to org default"
        );
        assert_eq!(s.effective()["ai"]["providers"], json!(["copilot"]));
        assert!(s.set_user("Bad Key", json!(1)).is_err());
    }

    #[test]
    fn paths_derive_from_product_identity() {
        let p = Paths::under("/tmp/x");
        assert_eq!(p.state_db, PathBuf::from("/tmp/x/state.db"));
        assert_eq!(p.worktrees, PathBuf::from("/tmp/x/ws"));
        let dir = tempfile::tempdir().unwrap();
        let p = Paths::under(dir.path().join("root"));
        p.create_all().unwrap();
        assert!(p.cache.is_dir() && p.run.is_dir());
    }
}
