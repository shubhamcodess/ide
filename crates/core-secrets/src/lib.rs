//! Secrets (northstar §17.1, rule C6): tokens, passwords and keys live only
//! in the OS keychain. Config files and the ledger hold *references* (secret
//! keys such as `github/work`), never values. [`Secret`] never prints its
//! value in `Debug` or `Display`, so it cannot leak into logs by accident.

pub mod looks;

use std::collections::BTreeMap;
use std::sync::Mutex;

/// A secret value. Redacted in `Debug` and `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a value.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The raw value. Call only at the point of use (process env injection,
    /// an HTTP header), never to log or persist.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl std::fmt::Display for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// Errors raised by secret stores.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    /// Key is malformed.
    #[error("invalid secret key `{0}`: use lower-case [a-z0-9._-] segments separated by `/`")]
    InvalidKey(String),
    /// The keychain is unavailable or refused the operation.
    #[error("keychain error for `{key}`: {reason}")]
    Backend {
        /// Key.
        key: String,
        /// Backend message (never contains the secret).
        reason: String,
    },
}

/// What a look without asking the person finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Peek {
    /// The secret.
    Here(Secret),
    /// There is none.
    Absent,
    /// There is one, but the system would ask the person before giving it.
    Locked,
}

/// Storage for secrets, addressed by namespaced keys like `github/work`.
pub trait SecretStore: Send + Sync + std::fmt::Debug {
    /// Reads a secret; `Ok(None)` if absent.
    ///
    /// # Errors
    /// Invalid key or backend failure.
    fn get(&self, key: &str) -> Result<Option<Secret>, SecretError>;
    /// Reads a secret without ever stopping to ask the person.
    ///
    /// # Errors
    /// Invalid key or backend failure.
    fn peek(&self, key: &str) -> Result<Peek, SecretError> {
        Ok(self.get(key)?.map_or(Peek::Absent, Peek::Here))
    }
    /// Writes or replaces a secret.
    ///
    /// # Errors
    /// Invalid key or backend failure.
    fn set(&self, key: &str, value: &Secret) -> Result<(), SecretError>;
    /// Deletes a secret; deleting an absent one is not an error.
    ///
    /// # Errors
    /// Invalid key or backend failure.
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// Validates a secret key.
///
/// # Errors
/// [`SecretError::InvalidKey`].
pub fn validate_key(key: &str) -> Result<(), SecretError> {
    let ok = !key.is_empty()
        && key.len() <= 128
        && key.split('/').all(|seg| {
            !seg.is_empty()
                && !seg.starts_with('.')
                && seg.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
                })
        });
    if ok {
        Ok(())
    } else {
        Err(SecretError::InvalidKey(key.to_owned()))
    }
}

/// In-memory store for tests and for running without a keychain.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<BTreeMap<String, Secret>>);

impl SecretStore for MemoryStore {
    fn get(&self, key: &str) -> Result<Option<Secret>, SecretError> {
        validate_key(key)?;
        Ok(self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned())
    }

    fn set(&self, key: &str, value: &Secret) -> Result<(), SecretError> {
        validate_key(key)?;
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_owned(), value.clone());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        validate_key(key)?;
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key);
        Ok(())
    }
}

/// The OS keychain. Entries are stored under the product's keychain
/// service name (from `core-product`) with the secret key as account.
///
/// What was read once is kept in memory: macOS asks the person at every read
/// of an entry that another build of this program made, and once is enough.
#[cfg(feature = "os-keychain")]
#[derive(Debug, Clone)]
pub struct KeychainStore {
    service: String,
    read: std::sync::Arc<Mutex<BTreeMap<String, Secret>>>,
}

#[cfg(feature = "os-keychain")]
impl Default for KeychainStore {
    fn default() -> Self {
        Self {
            service: core_product::keychain_service(),
            read: std::sync::Arc::default(),
        }
    }
}

#[cfg(feature = "os-keychain")]
impl KeychainStore {
    fn entry(&self, key: &str) -> Result<keyring::Entry, SecretError> {
        validate_key(key)?;
        keyring::Entry::new(&self.service, key).map_err(|e| backend(key, &e))
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Secret>> {
        self.read
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(feature = "os-keychain")]
fn backend(key: &str, e: &keyring::Error) -> SecretError {
    SecretError::Backend {
        key: key.to_owned(),
        reason: e.to_string(),
    }
}

#[cfg(feature = "os-keychain")]
impl SecretStore for KeychainStore {
    fn get(&self, key: &str) -> Result<Option<Secret>, SecretError> {
        if let Some(s) = self.seen().get(key) {
            return Ok(Some(s.clone()));
        }
        match self.entry(key)?.get_password() {
            Ok(v) => {
                self.seen().insert(key.to_owned(), Secret(v.clone()));
                Ok(Some(Secret(v)))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(backend(key, &e)),
        }
    }

    #[cfg(target_os = "macos")]
    fn peek(&self, key: &str) -> Result<Peek, SecretError> {
        validate_key(key)?;
        if let Some(s) = self.seen().get(key) {
            return Ok(Peek::Here(s.clone()));
        }
        Ok(match macos::peek(&self.service, key)? {
            Peek::Here(s) => {
                self.seen().insert(key.to_owned(), s.clone());
                Peek::Here(s)
            }
            other => other,
        })
    }

    fn set(&self, key: &str, value: &Secret) -> Result<(), SecretError> {
        let entry = self.entry(key)?;
        // An entry of another build can be neither read nor changed without
        // the person's keychain password, so it makes room first.
        #[cfg(target_os = "macos")]
        macos::remove(&self.service, key)?;
        entry
            .set_password(value.expose())
            .map_err(|e| backend(key, &e))?;
        self.seen().insert(key.to_owned(), value.clone());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.seen().remove(key);
        #[cfg(target_os = "macos")]
        {
            validate_key(key)?;
            macos::remove(&self.service, key)
        }
        #[cfg(not(target_os = "macos"))]
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(backend(key, &e)),
        }
    }
}

/// The macOS keychain without its dialogs.
#[cfg(all(feature = "os-keychain", target_os = "macos"))]
mod macos {
    use std::sync::{Mutex, PoisonError};

    use security_framework::base::Error;
    use security_framework::item::{ItemClass, ItemSearchOptions};
    use security_framework::os::macos::keychain::SecKeychain;

    use super::{Peek, Secret, SecretError};

    /// Dialogs are switched off for the whole program: one at a time does it.
    static QUIET: Mutex<()> = Mutex::new(());
    /// `errSecItemNotFound`.
    const ABSENT: i32 = -25300;
    /// `errSecAuthFailed`, `errSecInteractionNotAllowed`,
    /// `errSecInteractionRequired`: the person would have been asked.
    const ASKS: [i32; 3] = [-25293, -25308, -25315];

    fn failed(key: &str, e: Error) -> SecretError {
        SecretError::Backend {
            key: key.to_owned(),
            reason: e.to_string(),
        }
    }

    pub fn peek(service: &str, key: &str) -> Result<Peek, SecretError> {
        let _one = QUIET.lock().unwrap_or_else(PoisonError::into_inner);
        let _quiet = SecKeychain::disable_user_interaction().map_err(|e| failed(key, e))?;
        let kc = SecKeychain::default().map_err(|e| failed(key, e))?;
        match kc.find_generic_password(service, key) {
            Ok((v, _)) => Ok(Peek::Here(Secret::new(String::from_utf8_lossy(v.as_ref())))),
            Err(e) if e.code() == ABSENT => Ok(Peek::Absent),
            Err(e) if ASKS.contains(&e.code()) => Ok(Peek::Locked),
            Err(e) => Err(failed(key, e)),
        }
    }

    /// Removes an entry of this program, also one that an earlier build made.
    /// That one macOS lets only its own tool remove.
    pub fn remove(service: &str, key: &str) -> Result<(), SecretError> {
        let got = {
            let _one = QUIET.lock().unwrap_or_else(PoisonError::into_inner);
            let _quiet = SecKeychain::disable_user_interaction().map_err(|e| failed(key, e))?;
            ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(service)
                .account(key)
                .delete()
        };
        match got {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ABSENT => Ok(()),
            Err(e) => {
                let done = std::process::Command::new("/usr/bin/security")
                    .args(["delete-generic-password", "-s", service, "-a", key])
                    .stdin(std::process::Stdio::null())
                    .output();
                if done.is_ok_and(|o| o.status.success()) {
                    Ok(())
                } else {
                    Err(failed(key, e))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print_their_value() {
        let s = Secret::new("hunter2");
        assert_eq!(format!("{s:?} {s}"), "Secret(***) ***");
        assert_eq!(s.expose(), "hunter2");
    }

    #[test]
    fn memory_store_round_trip_and_key_rules() {
        let store = MemoryStore::default();
        assert!(store.get("github/work").unwrap().is_none());
        store.set("github/work", &Secret::new("t0k")).unwrap();
        assert_eq!(store.get("github/work").unwrap().unwrap().expose(), "t0k");
        store.delete("github/work").unwrap();
        store.delete("github/work").unwrap();
        for bad in ["", "GitHub", "a//b", "../x", "a/.b", "with space"] {
            assert!(validate_key(bad).is_err(), "{bad}");
        }
    }
}
