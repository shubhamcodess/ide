//! JDKs that Windows installers record in the registry (northstar §10.2).
//!
//! MSI installers from Oracle, Eclipse Adoptium, Microsoft, Azul, BellSoft
//! and others write the install directory under `HKLM` (all users) or
//! `HKCU` (one user), often in places the directory scan does not cover.
//! Reading is all this does; nothing is executed. The walk is written
//! against the small [`Registry`] trait so it is tested on every OS with
//! a fake registry; only [`WindowsRegistry`] touches the real one.

use std::path::PathBuf;

/// Read access to a registry. Keys are written `HKLM\SOFTWARE\...` or
/// `HKCU\SOFTWARE\...`.
pub trait Registry {
    /// Names of the direct subkeys of `key` (empty when it does not exist).
    fn subkeys(&self, key: &str) -> Vec<String>;
    /// A string value of `key`.
    fn value(&self, key: &str, name: &str) -> Option<String>;
}

/// Vendor keys under `SOFTWARE` that installers write JDK paths below.
pub const VENDOR_KEYS: &[&str] = &[
    r"JavaSoft\JDK",
    r"JavaSoft\Java Development Kit",
    r"JavaSoft\JRE",
    r"JavaSoft\Java Runtime Environment",
    "Eclipse Adoptium",
    "Eclipse Foundation",
    "AdoptOpenJDK",
    "Microsoft\\JDK",
    r"Azul Systems\Zulu",
    "BellSoft",
    "Amazon Corretto",
    "Semeru",
    "IBM Semeru",
    "SAP\\SapMachine",
];

/// Value names that hold an install directory.
pub const PATH_VALUES: &[&str] = &["JavaHome", "Path", "InstallationPath", "InstallPath"];

/// How deep below a vendor key to look (`Eclipse Adoptium\JDK\21.0.5.11\hotspot\MSI`).
const MAX_DEPTH: usize = 5;

/// Install directories named in the registry, each once, in walk order.
#[must_use]
pub fn homes(reg: &dyn Registry) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for hive in ["HKLM", "HKCU"] {
        for software in ["SOFTWARE", r"SOFTWARE\WOW6432Node"] {
            for vendor in VENDOR_KEYS {
                let mut stack = vec![(format!(r"{hive}\{software}\{vendor}"), 0usize)];
                while let Some((key, depth)) = stack.pop() {
                    for name in PATH_VALUES {
                        if let Some(v) = reg.value(&key, name) {
                            let p = PathBuf::from(v.trim().trim_end_matches(['\\', '/']));
                            if !p.as_os_str().is_empty() && !out.contains(&p) {
                                out.push(p);
                            }
                        }
                    }
                    if depth < MAX_DEPTH {
                        let mut subs = reg.subkeys(&key);
                        subs.sort();
                        for s in subs.into_iter().rev() {
                            stack.push((format!(r"{key}\{s}"), depth + 1));
                        }
                    }
                }
            }
        }
    }
    out
}

/// The real Windows registry.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsRegistry;

#[cfg(windows)]
impl WindowsRegistry {
    fn open(key: &str) -> Option<winreg::RegKey> {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
        let (hive, rest) = key.split_once('\\')?;
        let root = match hive {
            "HKLM" => winreg::RegKey::predef(HKEY_LOCAL_MACHINE),
            "HKCU" => winreg::RegKey::predef(HKEY_CURRENT_USER),
            _ => return None,
        };
        root.open_subkey_with_flags(rest, KEY_READ).ok()
    }
}

#[cfg(windows)]
impl Registry for WindowsRegistry {
    fn subkeys(&self, key: &str) -> Vec<String> {
        Self::open(key)
            .map(|k| k.enum_keys().filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    fn value(&self, key: &str, name: &str) -> Option<String> {
        Self::open(key)?.get_value::<String, _>(name).ok()
    }
}

/// Install directories from this machine's registry (empty off Windows).
#[must_use]
pub fn installed_homes() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        homes(&WindowsRegistry)
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// A registry in memory, for tests on any OS.
#[derive(Debug, Default, Clone)]
pub struct FakeRegistry {
    /// `(key, value name, data)`; keys are created implicitly.
    pub values: Vec<(String, String, String)>,
}

impl FakeRegistry {
    /// Adds a string value.
    #[must_use]
    pub fn with(mut self, key: &str, name: &str, data: &str) -> Self {
        self.values
            .push((key.to_owned(), name.to_owned(), data.to_owned()));
        self
    }
}

impl Registry for FakeRegistry {
    fn subkeys(&self, key: &str) -> Vec<String> {
        let prefix = format!("{}\\", key.to_ascii_lowercase());
        let mut out: Vec<String> = Vec::new();
        for (k, _, _) in &self.values {
            if k.to_ascii_lowercase().starts_with(&prefix) {
                let rest = k.get(prefix.len()..).unwrap_or_default();
                let first = rest.split('\\').next().unwrap_or_default().to_owned();
                if !first.is_empty() && !out.contains(&first) {
                    out.push(first);
                }
            }
        }
        out
    }

    fn value(&self, key: &str, name: &str) -> Option<String> {
        self.values
            .iter()
            .find(|(k, n, _)| k.eq_ignore_ascii_case(key) && n.eq_ignore_ascii_case(name))
            .map(|(_, _, d)| d.clone())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn finds_paths_of_every_known_layout() {
        let reg = FakeRegistry::default()
            .with(
                r"HKLM\SOFTWARE\JavaSoft\JDK\17",
                "JavaHome",
                r"C:\Program Files\Java\jdk-17",
            )
            .with(r"HKLM\SOFTWARE\JavaSoft\JDK", "CurrentVersion", "17")
            .with(
                r"HKLM\SOFTWARE\Eclipse Adoptium\JDK\21.0.5.11\hotspot\MSI",
                "Path",
                r"C:\Program Files\Eclipse Adoptium\jdk-21.0.5.11-hotspot\",
            )
            .with(
                r"HKLM\SOFTWARE\Azul Systems\Zulu\zulu-11",
                "InstallationPath",
                r"D:\Zulu\zulu-11\",
            )
            .with(
                r"HKCU\SOFTWARE\Microsoft\JDK\17.0.13.11\hotspot\MSI",
                "Path",
                r"C:\Users\a\AppData\Local\Programs\Microsoft\jdk-17.0.13.11-hotspot\",
            )
            .with(
                r"HKLM\SOFTWARE\WOW6432Node\JavaSoft\Java Runtime Environment\1.8",
                "JavaHome",
                r"C:\Program Files (x86)\Java\jre1.8.0_421",
            )
            // Same directory twice: reported once.
            .with(
                r"HKLM\SOFTWARE\JavaSoft\JDK\17.0.2",
                "JavaHome",
                r"C:\Program Files\Java\jdk-17",
            )
            // Unrelated vendor key: ignored.
            .with(r"HKLM\SOFTWARE\Other\Thing", "Path", r"C:\nope");
        let got: Vec<String> = homes(&reg)
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            got,
            [
                r"C:\Program Files\Java\jdk-17",
                r"C:\Program Files\Eclipse Adoptium\jdk-21.0.5.11-hotspot",
                r"D:\Zulu\zulu-11",
                r"C:\Program Files (x86)\Java\jre1.8.0_421",
                r"C:\Users\a\AppData\Local\Programs\Microsoft\jdk-17.0.13.11-hotspot",
            ]
        );
        assert!(!got.iter().any(|g| g.contains("nope")));
    }

    #[test]
    fn empty_registry_finds_nothing() {
        assert!(homes(&FakeRegistry::default()).is_empty());
    }
}
