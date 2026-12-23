//! Safe unpacking of `.tar.gz` and `.zip` archives into a fresh directory.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::FetchError;

/// Archive formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// gzip-compressed tar.
    TarGz,
    /// zip (deflate or stored).
    Zip,
}

impl Format {
    /// The format a file name implies.
    #[must_use]
    pub fn of(name: &str) -> Option<Self> {
        let n = name.to_ascii_lowercase();
        if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if n.ends_with(".zip") || n.ends_with(".sit") {
            // JetBrains names its zip archives for macOS `.sit`.
            Some(Self::Zip)
        } else {
            None
        }
    }
}

/// Caps on what an archive may unpack to.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Total bytes of file content.
    pub max_bytes: u64,
    /// Number of entries.
    pub max_entries: u64,
}

impl Default for Limits {
    /// 4 GiB and 200 000 entries: far above any JDK or language server.
    fn default() -> Self {
        Self {
            max_bytes: 4 * 1024 * 1024 * 1024,
            max_entries: 200_000,
        }
    }
}

fn bad(msg: impl Into<String>) -> FetchError {
    FetchError::Archive(msg.into())
}

/// A relative path with only normal components.
fn checked(path: &Path) -> Result<PathBuf, FetchError> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return Err(bad(format!("unsafe path `{}`", path.display()))),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(bad("empty path"));
    }
    Ok(out)
}

/// Whether `target`, taken relative to `base` (both inside the archive),
/// stays inside the archive.
fn stays_inside(base: &Path, target: &Path) -> bool {
    let mut depth: Vec<&std::ffi::OsStr> = Vec::new();
    for c in base.components().chain(target.components()) {
        match c {
            Component::Normal(p) => depth.push(p),
            Component::CurDir => {}
            Component::ParentDir => {
                if depth.pop().is_none() {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

struct Budget {
    limits: Limits,
    bytes: u64,
    entries: u64,
}

impl Budget {
    fn entry(&mut self) -> Result<(), FetchError> {
        self.entries += 1;
        if self.entries > self.limits.max_entries {
            return Err(FetchError::TooLarge {
                what: "the archive's entry count".to_owned(),
                limit: self.limits.max_entries,
            });
        }
        Ok(())
    }

    fn bytes(&mut self, n: u64) -> Result<(), FetchError> {
        self.bytes = self.bytes.saturating_add(n);
        if self.bytes > self.limits.max_bytes {
            return Err(FetchError::TooLarge {
                what: "the unpacked archive".to_owned(),
                limit: self.limits.max_bytes,
            });
        }
        Ok(())
    }
}

fn unpack_tar_gz(archive: &Path, into: &Path, budget: &mut Budget) -> Result<(), FetchError> {
    let file = std::fs::File::open(archive)?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(file)));
    ar.set_preserve_permissions(false);
    ar.set_unpack_xattrs(false);
    ar.set_overwrite(false);
    for entry in ar.entries()? {
        let mut e = entry?;
        budget.entry()?;
        let path = checked(&e.path()?)?;
        let kind = e.header().entry_type();
        if kind.is_symlink() || kind.is_hard_link() {
            let target = e
                .link_name()?
                .ok_or_else(|| bad(format!("link `{}` has no target", path.display())))?
                .into_owned();
            // A symbolic link is relative to its own directory; a hard link
            // names another entry of the archive.
            let base = if kind.is_symlink() {
                path.parent().map(Path::to_path_buf).unwrap_or_default()
            } else {
                PathBuf::new()
            };
            if !stays_inside(&base, &target) {
                return Err(bad(format!(
                    "link `{}` points outside the archive",
                    path.display()
                )));
            }
        } else if kind.is_file() || kind.is_contiguous() {
            budget.bytes(e.size())?;
        } else if !kind.is_dir() {
            // Devices, FIFOs and other special entries: never needed.
            continue;
        }
        if !e.unpack_in(into)? {
            return Err(bad(format!("unsafe path `{}`", path.display())));
        }
    }
    Ok(())
}

fn unpack_zip(archive: &Path, into: &Path, budget: &mut Budget) -> Result<(), FetchError> {
    let file = std::fs::File::open(archive)?;
    let mut z =
        zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| bad(e.to_string()))?;
    let mut links = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| bad(e.to_string()))?;
        budget.entry()?;
        let name = f.name().map(|n| n.into_owned()).unwrap_or_default();
        let rel = f
            .enclosed_name()
            .ok_or_else(|| bad(format!("unsafe path `{name}`")))
            .and_then(|p| checked(&p))?;
        if f.is_symlink() {
            let mut target = String::new();
            (&mut f).take(MAX_LINK_BYTES).read_to_string(&mut target)?;
            budget.bytes(target.len() as u64)?;
            let base = rel.parent().map(Path::to_path_buf).unwrap_or_default();
            if target.is_empty() || !stays_inside(&base, Path::new(&target)) {
                return Err(bad(format!("link `{name}` points outside the archive")));
            }
            links.push((rel, target));
            continue;
        }
        let out = into.join(&rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let room = budget.limits.max_bytes.saturating_sub(budget.bytes);
        let mut w = std::fs::File::create_new(&out)?;
        // Count what is actually written, not what the header claims.
        let n = std::io::copy(&mut (&mut f).take(room.saturating_add(1)), &mut w)?;
        budget.bytes(n)?;
        #[cfg(unix)]
        if let Some(mode) = f.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o755))?;
        }
    }
    // After every file, so that none is written through a link.
    make_links(into, &links)
}

/// Longest link target accepted in a zip archive.
const MAX_LINK_BYTES: u64 = 4096;

fn make_links(into: &Path, links: &[(PathBuf, String)]) -> Result<(), FetchError> {
    if links.is_empty() {
        return Ok(());
    }
    let root = into.canonicalize()?;
    for (rel, target) in links {
        let out = into.join(rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
            // An earlier link must not lead a later one out.
            if !parent.canonicalize()?.starts_with(&root) {
                return Err(bad(format!(
                    "link `{}` points outside the archive",
                    rel.display()
                )));
            }
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &out)?;
        #[cfg(not(unix))]
        return Err(bad(format!(
            "`{}` is a symbolic link to `{target}`; links are not supported on this system",
            out.display()
        )));
    }
    Ok(())
}

/// After unpacking, every link must resolve inside the staging directory.
fn check_links(root: &Path) -> Result<(), FetchError> {
    let canon_root = root.canonicalize()?;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            let path = entry.path();
            if ft.is_symlink() {
                // A dangling link points nowhere and cannot be followed.
                if let Ok(real) = path.canonicalize()
                    && !real.starts_with(&canon_root)
                {
                    return Err(bad(format!(
                        "link `{}` points outside the archive",
                        path.strip_prefix(root).unwrap_or(&path).display()
                    )));
                }
            } else if ft.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok(())
}

fn staging_dir(dest: &Path) -> Result<PathBuf, FetchError> {
    let parent = dest
        .parent()
        .ok_or_else(|| bad(format!("{} has no parent directory", dest.display())))?;
    std::fs::create_dir_all(parent)?;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or_default();
    let dir = parent.join(format!(".{name}.staging-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir)?;
    Ok(dir)
}

/// The directory that holds the archive's content: its single top-level
/// directory when it has exactly one entry and that entry is a directory.
fn content_root(staging: &Path) -> Result<PathBuf, FetchError> {
    let mut entries = std::fs::read_dir(staging)?.collect::<Result<Vec<_>, _>>()?;
    if entries.len() == 1
        && let Some(only) = entries.pop()
        && only.file_type()?.is_dir()
    {
        return Ok(only.path());
    }
    Ok(staging.to_path_buf())
}

/// Unpacks `archive` so that its content appears at `dest`, all at once. A
/// single top-level directory in the archive is dropped (JDK archives have
/// one, the JDT LS archive does not). `dest` must not exist; on failure
/// nothing is left behind.
///
/// # Errors
/// `Exists`, an unsafe or malformed archive, a limit, or a filesystem error.
pub fn install(
    archive: &Path,
    format: Format,
    dest: &Path,
    limits: Limits,
) -> Result<(), FetchError> {
    if dest.exists() {
        return Err(FetchError::Exists(dest.to_path_buf()));
    }
    let staging = staging_dir(dest)?;
    let result = (|| {
        let mut budget = Budget {
            limits,
            bytes: 0,
            entries: 0,
        };
        match format {
            Format::TarGz => unpack_tar_gz(archive, &staging, &mut budget)?,
            Format::Zip => unpack_zip(archive, &staging, &mut budget)?,
        }
        check_links(&staging)?;
        let root = content_root(&staging)?;
        if dest.exists() {
            return Err(FetchError::Exists(dest.to_path_buf()));
        }
        std::fs::rename(&root, dest)?;
        tracing::info!(dest = %dest.display(), files = budget.entries, bytes = budget.bytes, "archive installed");
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(Format::of("a.tar.gz"), Some(Format::TarGz));
        assert_eq!(Format::of("A.TGZ"), Some(Format::TarGz));
        assert_eq!(Format::of("b.zip"), Some(Format::Zip));
        assert_eq!(Format::of("b.sit"), Some(Format::Zip));
        assert_eq!(Format::of("c.msi"), None);
    }

    #[test]
    fn link_targets() {
        assert!(stays_inside(
            Path::new("legal/java.sql"),
            Path::new("../java.base/X")
        ));
        assert!(!stays_inside(
            Path::new("legal"),
            Path::new("../../etc/passwd")
        ));
        assert!(!stays_inside(Path::new(""), Path::new("/etc/passwd")));
        assert!(stays_inside(Path::new("a"), Path::new("b/../c")));
    }

    #[test]
    fn checked_paths() {
        assert!(checked(Path::new("a/./b")).is_ok());
        assert!(checked(Path::new("../a")).is_err());
        assert!(checked(Path::new("/a")).is_err());
        assert!(checked(Path::new(".")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_in_a_zip_are_made_when_they_stay_inside() {
        use std::io::Write;
        let t = tempfile::tempdir().unwrap();
        let made = |name: &str, links: &[(&str, &str)]| {
            let archive = t.path().join(format!("{name}.zip"));
            let mut z = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("top/base/LICENSE", o).unwrap();
            z.write_all(b"text").unwrap();
            for (at, to) in links {
                z.add_symlink(*at, *to, o).unwrap();
            }
            z.finish().unwrap();
            let dest = t.path().join(name);
            install(&archive, Format::Zip, &dest, Limits::default()).map(|()| dest)
        };
        let ok = made("ok", &[("top/sql/LICENSE", "../base/LICENSE")]).unwrap();
        assert_eq!(
            std::fs::read_to_string(ok.join("sql/LICENSE")).unwrap(),
            "text"
        );
        for (name, links) in [
            ("up", &[("top/x", "../../etc")][..]),
            ("absolute", &[("top/x", "/etc")][..]),
            // `b` is the folder itself, so `b/..` leaves it though it does not look so.
            ("chain", &[("b", "."), ("a", "b/.."), ("a/evil", "b")][..]),
        ] {
            assert!(made(name, links).is_err(), "{name}");
            assert!(!t.path().join(name).exists() && !t.path().join("evil").exists());
        }
    }
}
