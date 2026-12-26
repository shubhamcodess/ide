//! Programs that are on this computer already: where they are, and the search
//! path for scripts that look for the program that runs them.

use std::path::{Path, PathBuf};

/// A program in a folder, with the ending that the system wants.
#[must_use]
pub fn program_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let ends: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    ends.iter()
        .map(|e| dir.join(format!("{name}{e}")))
        .find(|p| p.is_file())
}

/// Where installers put programs that a window's search path does not know.
fn usual(home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = [
        ".local/bin",
        ".npm-global/bin",
        ".volta/bin",
        ".bun/bin",
        "Library/pnpm",
        ".local/share/pnpm",
        "AppData/Roaming/npm",
        "AppData/Local/Microsoft/WinGet/Links",
    ]
    .iter()
    .map(|p| home.join(p))
    .collect();
    out.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    // Of several versions of Node the newest first.
    let mut node: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    node.sort_by_key(|p| std::cmp::Reverse(version(&p.to_string_lossy())));
    out.extend(node.into_iter().map(|p| p.join("bin")));
    out
}

/// The last `a.b.c` in a text.
#[must_use]
pub fn version(text: &str) -> Option<(u32, u32, u32)> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|w| {
            let mut n = w.split('.').map(str::parse::<u32>);
            match (n.next(), n.next(), n.next()) {
                (Some(Ok(a)), Some(Ok(b)), Some(Ok(c))) => Some((a, b, c)),
                _ => None,
            }
        })
        .next_back()
}

/// Finds a program: the search path first, then the usual places.
#[must_use]
pub fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    std::env::split_paths(&path)
        .chain(home.iter().flat_map(|h| usual(Path::new(h))))
        .find_map(|d| program_in(&d, name))
}

/// The search path with the folders of these programs in front, for scripts
/// that look for the program that runs them (`node`).
#[must_use]
pub fn path_with(programs: &[&Path]) -> String {
    let now = std::env::var_os("PATH").unwrap_or_default();
    let all = programs
        .iter()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .chain(std::env::split_paths(&now));
    let mut out: Vec<PathBuf> = Vec::new();
    for p in all {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    std::env::join_paths(out).map_or_else(
        |_| now.to_string_lossy().into_owned(),
        |p| p.to_string_lossy().into_owned(),
    )
}
