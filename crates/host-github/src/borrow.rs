//! Sign-ins of the GitHub CLI, borrowed when they are needed and never copied
//! (ADR-0061). `gh` keeps them itself and reads them without asking, so the
//! person sees no keychain dialog, and a sign-in renewed there is renewed here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use core_secrets::{Peek, Secret, SecretError, SecretStore};

use crate::cli;

/// `gh` is asked again after this long, or when a server refused the token.
const FOR: Duration = Duration::from_secs(600);

/// The name of a sign-in of `gh` in the secret store.
#[must_use]
pub fn name(server: &str, login: &str) -> String {
    format!("gh/{server}/{login}").to_ascii_lowercase()
}

type Ask = fn(&str, &str) -> Option<Secret>;

/// A secret store in which `gh/<server>/<login>` is what `gh` says.
#[derive(Debug)]
pub struct Borrowing {
    inner: Arc<dyn SecretStore>,
    ask: Ask,
    lent: Mutex<HashMap<String, (Instant, Secret)>>,
}

/// Names are kept in lower case, and `gh` wants its own spelling and port.
fn from_cli(server: &str, login: &str) -> Option<Secret> {
    let a = cli::accounts().list.into_iter().find(|a| {
        a.login.eq_ignore_ascii_case(login)
            && a.server
                .split(':')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(server))
    })?;
    cli::token(&a.server, Some(&a.login)).ok()
}

impl Borrowing {
    /// Over the store for everything else.
    #[must_use]
    pub fn new(inner: Arc<dyn SecretStore>) -> Self {
        Self {
            inner,
            ask: from_cli,
            lent: Mutex::default(),
        }
    }

    fn lent(&self) -> MutexGuard<'_, HashMap<String, (Instant, Secret)>> {
        self.lent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn borrow(&self, key: &str, at: &str) -> Option<Secret> {
        if let Some((when, s)) = self.lent().get(key)
            && when.elapsed() < FOR
        {
            return Some(s.clone());
        }
        let (server, login) = at.split_once('/')?;
        let s = (self.ask)(server, login)?;
        self.lent()
            .insert(key.to_owned(), (Instant::now(), s.clone()));
        Some(s)
    }
}

impl SecretStore for Borrowing {
    fn get(&self, key: &str) -> Result<Option<Secret>, SecretError> {
        match key.strip_prefix("gh/") {
            Some(at) => Ok(self.borrow(key, at)),
            None => self.inner.get(key),
        }
    }

    fn peek(&self, key: &str) -> Result<Peek, SecretError> {
        match key.strip_prefix("gh/") {
            Some(at) => Ok(self.borrow(key, at).map_or(Peek::Absent, Peek::Here)),
            None => self.inner.peek(key),
        }
    }

    fn set(&self, key: &str, value: &Secret) -> Result<(), SecretError> {
        if key.starts_with("gh/") {
            return Err(SecretError::Backend {
                key: key.to_owned(),
                reason: "the GitHub CLI keeps its sign-ins itself".to_owned(),
            });
        }
        self.inner.set(key, value)
    }

    /// A borrowed one is given back: `gh` is asked again next time.
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        if key.starts_with("gh/") {
            self.lent().remove(key);
            return Ok(());
        }
        self.inner.delete(key)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::atomic::{AtomicU32, Ordering};

    use core_secrets::MemoryStore;

    use super::*;

    static ASKED: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn a_sign_in_of_gh_is_lent_and_never_stored() {
        let inner = Arc::new(MemoryStore::default());
        let s = Borrowing {
            inner: inner.clone(),
            ask: |server, login| {
                let n = ASKED.fetch_add(1, Ordering::SeqCst);
                (login == "ann").then(|| Secret::new(format!("{server}-{n}")))
            },
            lent: Mutex::default(),
        };
        let key = name("Git.Corp", "Ann");
        assert_eq!(key, "gh/git.corp/ann");
        assert_eq!(s.get(&key).unwrap().unwrap().expose(), "git.corp-0");
        // Kept for a while, and asked for anew once it was given back.
        assert_eq!(s.peek(&key).unwrap(), Peek::Here(Secret::new("git.corp-0")));
        s.delete(&key).unwrap();
        assert_eq!(s.get(&key).unwrap().unwrap().expose(), "git.corp-1");
        assert_eq!(s.peek("gh/git.corp/bo").unwrap(), Peek::Absent);
        assert!(s.set(&key, &Secret::new("x")).is_err());
        assert!(inner.get(&key).unwrap().is_none());
        s.set("catalog/a", &Secret::new("y")).unwrap();
        assert_eq!(inner.get("catalog/a").unwrap().unwrap().expose(), "y");
    }
}
