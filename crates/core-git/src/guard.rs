//! Keeps a folder from elsewhere from starting programs through git
//! (ADR-0147). Git reads the settings and the hooks that lie in a folder, and
//! some of them name programs: a mere look at the status then runs them. What
//! the person set for all folders is theirs and stays as it is.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use crate::GitError;

/// How far submodules in submodules are followed.
const DEEPEST: usize = 8;

/// How much a folder may start by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Care {
    /// Nothing of its own: git refuses instead.
    #[default]
    Refuse,
    /// Nothing either, but its filters are left out, so reading goes on.
    Mute,
    /// The person trusts it.
    Trust,
}

/// What a folder would have git start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Found {
    /// A setting that names a program, for the message.
    program: Option<String>,
    /// One that reading a missing object could start.
    on_read: bool,
    /// Names of its filters.
    filters: Vec<String>,
    /// It has hooks of its own that git would run.
    hooks: bool,
    monitor: bool,
}

impl Found {
    fn add(&mut self, other: Self) {
        self.program = self.program.take().or(other.program);
        self.on_read |= other.on_read;
        self.filters.extend(other.filters);
        self.hooks |= other.hooks;
        self.monitor |= other.monitor;
    }
}

/// A file's time and size; `None` when it is not there.
type Stamp = Option<(SystemTime, u64)>;

struct Kept {
    files: Vec<(PathBuf, Stamp)>,
    found: Found,
}

fn kept() -> &'static Mutex<HashMap<PathBuf, Kept>> {
    static KEPT: OnceLock<Mutex<HashMap<PathBuf, Kept>>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
}

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The arguments before the command's own that make git safe in `dir`.
pub(crate) fn before(
    program: &Path,
    care: Care,
    dir: &Path,
    args: &[OsString],
) -> Result<Vec<OsString>, GitError> {
    if care == Care::Trust {
        return Ok(Vec::new());
    }
    let (command, rest, no_hooks) = split(args);
    if plain(&command, rest) {
        // Needs no more than the place of the folder.
        return Ok(Vec::new());
    }
    let found = look(program, dir, 0)?;
    let mut out: Vec<OsString> = Vec::new();
    let mut set = |v: String| {
        out.push("-c".into());
        out.push(v.into());
    };
    if found.monitor {
        set("core.fsmonitor=false".to_owned());
    }
    if found.hooks && !no_hooks {
        if runs_hooks(&command, rest) {
            return Err(GitError::Untrusted(format!(
                "`{}` has Git hooks of its own, which are programs",
                dir.display()
            )));
        }
        set("core.hooksPath=/dev/null".to_owned());
    }
    if care == Care::Mute {
        for f in &found.filters {
            for part in ["clean=", "smudge=", "process=", "required=false"] {
                set(format!("filter.{f}.{part}"));
            }
        }
    }
    let filters = care == Care::Refuse && !found.filters.is_empty();
    if let Some(name) = found.program.or_else(|| {
        let first = found.filters.first().filter(|_| filters)?;
        Some(format!("filter.{first}"))
    }) && !(harmless(&command, rest, filters) && !found.on_read)
    {
        return Err(GitError::Untrusted(format!(
            "the Git settings of `{}` start a program ({name})",
            dir.display()
        )));
    }
    Ok(out)
}

/// The command, what follows it, and whether its caller left hooks out.
fn split(args: &[OsString]) -> (String, &[OsString], bool) {
    let mut no_hooks = false;
    let mut i = 0;
    while let Some(a) = args.get(i) {
        let a = a.to_string_lossy();
        if a == "-c" || a == "-C" {
            no_hooks |= args
                .get(i + 1)
                .is_some_and(|v| v == "core.hooksPath=/dev/null");
            i += 2;
        } else if a.starts_with('-') {
            i += 1;
        } else {
            return (
                a.into_owned(),
                args.get(i + 1..).unwrap_or_default(),
                no_hooks,
            );
        }
    }
    (String::new(), &[], no_hooks)
}

fn has(rest: &[OsString], any: &[&str]) -> bool {
    rest.iter().any(|a| any.iter().any(|x| a == OsStr::new(x)))
}

/// Starts nothing, whatever a folder says: no object, index or file is read.
fn plain(command: &str, rest: &[OsString]) -> bool {
    match command {
        "config" => !has(rest, &["-e", "--edit", "edit"]),
        "rev-parse" => rest.iter().all(|a| a.to_string_lossy().starts_with("--")),
        _ => false,
    }
}

/// Reads only what git keeps itself, so no filter, driver or editor is asked.
fn harmless(command: &str, rest: &[OsString], filters: bool) -> bool {
    match command {
        "rev-parse" | "for-each-ref" | "show-ref" | "symbolic-ref" | "merge-base" | "rev-list"
        | "check-ignore" => true,
        "cat-file" => !rest.iter().any(|a| {
            let a = a.to_string_lossy();
            a.starts_with("--textconv") || a.starts_with("--filters")
        }),
        // Comparing with the files on the disk asks the filters.
        "ls-files" => !filters || !has(rest, &["-m", "--modified"]),
        _ => false,
    }
}

/// Commands whose hooks the person counts on: they are never left out in
/// silence, as a company's check may be among them.
fn runs_hooks(command: &str, rest: &[OsString]) -> bool {
    match command {
        "worktree" => rest.first().is_some_and(|a| a == "add"),
        c => matches!(
            c,
            "commit"
                | "merge"
                | "rebase"
                | "cherry-pick"
                | "revert"
                | "am"
                | "push"
                | "pull"
                | "checkout"
                | "switch"
        ),
    }
}

fn ask(program: &Path, dir: &Path, args: &[&str]) -> Result<String, GitError> {
    let out = Command::new(program)
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(GitError::Spawn)?;
    if !out.status.success() {
        return Err(GitError::Failed {
            command: args.join(" "),
            code: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Looks through the settings and hooks of a folder, and of the submodules in
/// it, as git visits those by itself. Kept until one of the files changes.
fn look(program: &Path, dir: &Path, depth: usize) -> Result<Found, GitError> {
    {
        let known = kept().lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(k) = known.get(dir)
            && k.files.iter().all(|(p, s)| stamp(p) == *s)
        {
            return Ok(k.found.clone());
        }
    }
    let at = match ask(
        program,
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ],
    ) {
        Ok(t) => t,
        // Not a repository: git says so itself.
        Err(GitError::Failed { .. }) => return Ok(Found::default()),
        Err(e) => return Err(e),
    };
    let mut at = at.lines().map(PathBuf::from);
    let (Some(own), Some(common)) = (at.next(), at.next()) else {
        return Err(GitError::Parse("no place of the repository".to_owned()));
    };
    // Taken before reading, so a change in between is seen next time.
    let files: Vec<(PathBuf, Stamp)> = [
        dir.join(".git"),
        own.join("index"),
        own.join("config.worktree"),
        common.join("config"),
        common.join("hooks"),
    ]
    .into_iter()
    .map(|p| {
        let s = stamp(&p);
        (p, s)
    })
    .collect();

    let ((mut found, global), mut lasting) = settings(&ask(
        program,
        dir,
        &["config", "--list", "--show-scope", "-z"],
    )?);
    if !global && own_hooks(&common.join("hooks")) {
        found.hooks = true;
    }
    if depth < DEEPEST {
        let list = ask(program, dir, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
        let top = PathBuf::from(list.trim());
        if top.is_absolute() {
            // Without the settings that could fetch a part of the list.
            let list = if found.on_read {
                String::new()
            } else {
                ask(program, &top, &["ls-files", "-s", "-z"])?
            };
            for sub in list
                .split('\0')
                .filter(|r| r.starts_with("160000 "))
                .filter_map(|r| r.split_once('\t'))
                .map(|(_, p)| top.join(p))
                .filter(|p| p.join(".git").exists())
            {
                lasting = false;
                found.add(look(program, &sub, depth + 1)?);
            }
        }
    }
    if lasting {
        let mut known = kept().lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() > 500 {
            known.clear();
        }
        known.insert(
            dir.to_path_buf(),
            Kept {
                files,
                found: found.clone(),
            },
        );
    }
    Ok(found)
}

fn own_hooks(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|d| {
        d.flatten()
            .any(|f| !f.file_name().to_string_lossy().ends_with(".sample") && f.path().is_file())
    })
}

/// What the folder's own settings start, whether the person's own settings
/// say where hooks are, and whether the answer may be kept.
fn settings(list: &str) -> ((Found, bool), bool) {
    let (mut found, mut global, mut lasting) = (Found::default(), false, true);
    let (mut promised, mut over_the_net) = (false, false);
    let mut parts = list.split('\0');
    while let (Some(scope), Some(entry)) = (parts.next(), parts.next()) {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
        let low = key.to_ascii_lowercase();
        if !matches!(scope, "local" | "worktree") {
            global |= low == "core.hookspath" && !value.is_empty();
            continue;
        }
        let section = low.split('.').next().unwrap_or_default();
        let last = low.rsplit('.').next().unwrap_or_default();
        match (section, last) {
            ("core", "fsmonitor") => found.monitor = true,
            ("core", "hookspath") => found.hooks = true,
            ("include" | "includeif", _) => lasting = false,
            ("extensions", "partialclone") | ("remote", "promisor") => promised = true,
            ("filter", "clean" | "smudge" | "process") if !value.is_empty() => {
                let name = &key["filter.".len()..key.len() - last.len() - 1];
                if !found.filters.iter().any(|f| f == name) {
                    found.filters.push(name.to_owned());
                }
            }
            _ if starts_program(section, last, value) => {
                over_the_net |= matches!(section, "core" | "credential" | "remote" | "protocol");
                found.program.get_or_insert(low);
            }
            _ => {}
        }
    }
    found.on_read = promised && over_the_net;
    ((found, global), lasting)
}

/// Whether a setting names a program that git starts.
fn starts_program(section: &str, last: &str, value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    match section {
        "core" => matches!(
            last,
            "sshcommand" | "gitproxy" | "askpass" | "editor" | "alternaterefscommand"
        ),
        "credential" => last == "helper",
        "diff" => matches!(last, "external" | "command" | "textconv"),
        "merge" => last == "driver",
        "mergetool" | "difftool" => matches!(last, "cmd" | "path"),
        "gpg" => matches!(last, "program" | "defaultkeycommand"),
        "sequence" => last == "editor",
        "interactive" => last == "difffilter",
        "remote" => matches!(last, "uploadpack" | "receivepack" | "vcs"),
        // Lets an address be a command.
        "protocol" => true,
        "trailer" => matches!(last, "command" | "cmd"),
        "hook" => last == "command",
        // What the large file add-on of the person starts.
        "lfs" => matches!(
            last,
            "path" | "clean" | "smudge" | "standalonetransferagent"
        ),
        "submodule" => last == "update" && value.trim_start().starts_with('!'),
        _ => false,
    }
}
