//! A copy of the settings before a new version of the app touches them
//! (northstar §17.7). The ledger needs none: it is only ever added to.

use std::path::{Path, PathBuf};

use crate::Paths;

/// How many copies are kept.
const KEPT: usize = 3;
/// Notes which version ran last.
const VERSION_FILE: &str = "version";
const PREFIX: &str = "settings-before-";

/// Copies the settings when `version` runs here for the first time after
/// another one, and gives the folder of the copy.
///
/// # Errors
/// The copy or the note could not be written.
pub fn before_update(paths: &Paths, version: &str) -> std::io::Result<Option<PathBuf>> {
    let note = paths.root.join(VERSION_FILE);
    let last = match std::fs::read_to_string(&note) {
        Ok(v) => Some(v.trim().to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if last.as_deref() == Some(version) {
        return Ok(None);
    }
    let copy = if last.is_some() {
        let all = paths.root.join("backups");
        let to = all.join(format!("{PREFIX}{version}"));
        // Written aside first, so that half a copy never looks like a whole one.
        let aside = all.join("new");
        let _ = std::fs::remove_dir_all(&aside);
        copy_dir(&paths.settings, &aside)?;
        let _ = std::fs::remove_dir_all(&to);
        std::fs::rename(&aside, &to)?;
        drop_old(&all)?;
        Some(to)
    } else {
        None
    };
    std::fs::write(&note, version)?;
    Ok(copy)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, at) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy_dir(&entry.path(), &at)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), at)?;
        }
    }
    Ok(())
}

fn drop_old(all: &Path) -> std::io::Result<()> {
    let mut copies: Vec<_> = std::fs::read_dir(all)?
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(PREFIX))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    copies.sort();
    let over = copies.len().saturating_sub(KEPT);
    for (_, old) in copies.into_iter().take(over) {
        std::fs::remove_dir_all(old)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_new_version_finds_the_settings_of_the_last_one_kept() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        paths.create_all().unwrap();
        let file = paths.settings.join("settings.toml");
        std::fs::write(&file, "a = 1").unwrap();
        std::fs::create_dir(paths.settings.join("more")).unwrap();
        std::fs::write(paths.settings.join("more/x"), "x").unwrap();
        assert_eq!(before_update(&paths, "1.0.0").unwrap(), None);
        assert_eq!(before_update(&paths, "1.0.0").unwrap(), None);
        let copy = before_update(&paths, "1.1.0").unwrap().unwrap();
        std::fs::write(&file, "a = 2").unwrap();
        assert_eq!(
            std::fs::read_to_string(copy.join("settings.toml")).unwrap(),
            "a = 1"
        );
        assert_eq!(std::fs::read_to_string(copy.join("more/x")).unwrap(), "x");
        for v in ["1.2.0", "1.3.0", "1.4.0", "1.5.0"] {
            std::thread::sleep(std::time::Duration::from_millis(15));
            before_update(&paths, v).unwrap().unwrap();
        }
        assert!(!copy.exists());
        assert_eq!(
            std::fs::read_dir(dir.path().join("backups"))
                .unwrap()
                .count(),
            KEPT
        );
    }
}
