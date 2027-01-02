//! Product identity: the **only** place in the codebase that knows what the
//! product is called (northstar rule N1, ADR-0002).
//!
//! Everything else — crates, data directories, environment variables, the
//! keychain service name, log file names — derives from these constants.
//! Renaming the product means editing this file (and the bundle metadata of
//! the desktop shell, once it exists). Nothing else.
//!
//! The values below are deliberately neutral placeholders until the product
//! name is chosen.

/// Human-readable product name shown in UI, window titles and messages.
pub const DISPLAY_NAME: &str = "IDE";

/// Machine identifier: lower-case, ASCII, no spaces. Used for the data
/// directory name, the keychain service name and log file names.
/// Keep it short (rule D6: Windows path limits).
pub const ID: &str = "ide";

/// Reverse-DNS application identifier (desktop bundles, OS integration).
pub const BUNDLE_ID: &str = "dev.local.ide";

/// Prefix for every environment variable the product reads, without the
/// trailing underscore. `env_var("HOME")` gives `IDE_HOME`.
pub const ENV_PREFIX: &str = "IDE";

/// The website, where every version can be had by hand. Empty until there is one.
pub const WEBSITE: &str = "";

/// Where the lists of versions are (`stable.json`, `beta.json`), without a
/// slash at the end. Empty: this build looks for no updates.
pub const UPDATE_ADDRESS: &str = "";

/// The public key updates must be signed with, as `tauri signer generate`
/// writes it. Its private half is the product owner's and never in here.
pub const UPDATE_KEY: &str = "";

/// A second public key that counts too, for the day the first has to change.
pub const UPDATE_KEY_SPARE: &str = "";

/// Product version, taken from the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Builds a product-scoped environment variable name, for example
/// `env_var("LOG")` → `"IDE_LOG"`.
#[must_use]
pub fn env_var(suffix: &str) -> String {
    format!("{ENV_PREFIX}_{suffix}")
}

/// Name of the keychain "service" under which secrets are stored.
#[must_use]
pub fn keychain_service() -> String {
    ID.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_path_and_env_safe() {
        assert!(
            ID.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        );
        assert!(
            !ID.is_empty() && ID.len() <= 16,
            "keep the data dir name short (D6)"
        );
        assert!(
            ENV_PREFIX
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        );
        assert_eq!(env_var("HOME"), format!("{ENV_PREFIX}_HOME"));
    }
}
