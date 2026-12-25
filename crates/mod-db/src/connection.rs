//! What the person decided about a connection, and what may be written.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::url;

/// Kept for a connection that was written by hand, and for one that was
/// found when something about it was decided. Never a password.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// The address; for a found one the address it had when this was decided.
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// Class of the driver, when it has to be named.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub driver: String,
    /// A driver of one's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub jar: String,
    /// The project whose libraries have the driver.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub root: String,
    #[serde(default)]
    pub writes: bool,
    /// None: guessed from its names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub production: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Written by hand, not found.
#[must_use]
pub fn by_hand(id: &str) -> bool {
    id.starts_with("own|")
}

impl Saved {
    /// What is wrong with it, in a sentence.
    ///
    /// # Errors
    /// The id, the name or the address cannot be used.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("a connection needs an `id`".into());
        }
        if let Some(short) = self.id.strip_prefix("own|") {
            // It names the password in the keychain.
            if short.is_empty()
                || !short
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err(
                    "the id of an own connection is `own|` and small letters, digits and `-`"
                        .into(),
                );
            }
            if self.name.trim().is_empty() {
                return Err("a connection needs a name".into());
            }
            if !self.url.starts_with("jdbc:") {
                return Err(
                    "the address begins with `jdbc:`, as in the service's own settings".into(),
                );
            }
        }
        if url::shown(&self.url) != self.url {
            return Err("a password does not belong in the address; it has its own field and goes to the keychain".into());
        }
        if self.color.as_deref().is_some_and(|c| {
            !(c.len() == 7
                && c.starts_with('#')
                && c.chars().skip(1).all(|h| h.is_ascii_hexdigit()))
        }) {
            return Err("a colour is `#rrggbb`".into());
        }
        Ok(())
    }

    /// Whether what was decided still counts for a connection that now has
    /// `shown` as its address: leave to write on one database is none for
    /// another. A database here gets a new port with each start.
    #[must_use]
    pub fn counts_for(&self, shown: &str) -> bool {
        self.url == shown || (url::is_local(&self.url) && url::is_local(shown))
    }
}

/// Whether a name or an address speaks of production.
#[must_use]
pub fn sounds_like_production(texts: &[&str]) -> bool {
    texts.iter().any(|t| {
        t.to_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| matches!(w, "prod" | "production" | "prd" | "live"))
    })
}

/// What decides about writing.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub name: String,
    pub local: bool,
    pub writes: bool,
    pub production: bool,
}

impl Rules {
    /// Whether a change may run.
    ///
    /// # Errors
    /// What is missing for it.
    pub fn allow_write(&self, confirm: Option<&Value>) -> Result<(), String> {
        if !self.writes {
            return Err(format!(
                "`{}` is read only: allow writing for this connection first",
                self.name
            ));
        }
        let said = confirm.and_then(Value::as_str) == Some(self.name.as_str());
        if self.production {
            if !said {
                return Err(format!(
                    "`{}` is production: give its name to change something",
                    self.name
                ));
            }
        } else if !self.local && !said && confirm != Some(&Value::Bool(true)) {
            return Err(format!("confirm the change on `{}`", self.name));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writing_needs_leave_and_production_its_name() {
        let mut r = Rules {
            name: "orders".into(),
            local: true,
            ..Rules::default()
        };
        assert!(r.allow_write(Some(&json!(true))).is_err());
        r.writes = true;
        assert!(r.allow_write(None).is_ok());
        r.local = false;
        assert!(r.allow_write(None).is_err() && r.allow_write(Some(&json!(true))).is_ok());
        r.production = true;
        assert!(r.allow_write(Some(&json!(true))).is_err());
        assert!(r.allow_write(Some(&json!("order"))).is_err());
        assert!(r.allow_write(Some(&json!("orders"))).is_ok());
        r.local = true;
        assert!(r.allow_write(None).is_err());
    }

    #[test]
    fn leave_for_one_database_is_none_for_another() {
        let s = Saved {
            id: "file|a".into(),
            url: "jdbc:postgresql://localhost:32768/a".into(),
            ..Saved::default()
        };
        assert!(s.counts_for("jdbc:postgresql://localhost:40001/a"));
        assert!(!s.counts_for("jdbc:postgresql://db.example.org/a"));
    }

    #[test]
    fn a_password_never_gets_into_what_is_kept() {
        let mut s = Saved {
            id: "own|a".into(),
            name: "a".into(),
            url: "jdbc:mysql://h/a?password=x".into(),
            ..Saved::default()
        };
        assert!(s.validate().is_err());
        s.url = "jdbc:mysql://h/a".into();
        assert!(s.validate().is_ok());
        s.url = "mysql://h/a".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn production_is_heard_in_whole_words() {
        assert!(sounds_like_production(&[
            "jdbc:postgresql://db-prod.example.org/a"
        ]));
        assert!(!sounds_like_production(&[
            "products",
            "jdbc:postgresql://localhost/delivery"
        ]));
    }
}
