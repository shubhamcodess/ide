//! The commands a shell knows: programs, its own ones, aliases and functions.
//! With them the terminal tells a command from plain words (ADR-0109). The
//! shell is asked once, in a terminal of its own that nobody sees; it reads
//! the person's settings as every new terminal does, and none of its files
//! are changed.

use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::Path;
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

/// Around the names, apart from what the person's settings print. The shell
/// puts it together itself, so that the question does not hold it.
const MARK: &str = "=names-of-commands=";
const MOST_BYTES: usize = 4 * 1024 * 1024;
/// A shell that takes longer has settings that wait for something.
const PATIENCE: Duration = Duration::from_secs(12);

/// The shell a new terminal starts.
pub(crate) fn shell() -> String {
    CommandBuilder::new_default_prog().get_shell()
}

/// `zsh` for `/bin/zsh`, `pwsh` for `C:\…\pwsh.exe`.
pub(crate) fn kind(shell: &str) -> String {
    let name = shell.rsplit(['/', '\\']).next().unwrap_or(shell);
    let name = name.to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

/// What makes a shell list its commands; `None` for one that cannot.
fn question(kind: &str) -> Option<Vec<String>> {
    let (flags, ask): (&[&str], &str) = match kind {
        "zsh" => (
            &["-i", "-c"],
            "m='=names-of'; print -r -- \"$m-commands=\"; print -rl -- ${(k)commands} ${(k)aliases} ${(k)functions} ${(k)builtins} $reswords; print -r -- \"$m-commands=\"",
        ),
        "bash" => (
            &["-i", "-c"],
            "m='=names-of'; echo \"$m-commands=\"; compgen -A command; echo \"$m-commands=\"",
        ),
        "fish" => (
            &["-i", "-c"],
            "set m '=names-of'; echo \"$m-commands=\"; complete -C ''; builtin -n; echo \"$m-commands=\"",
        ),
        "pwsh" | "powershell" => (
            &["-NoLogo", "-Command"],
            "$m='=names-of'; \"$m-commands=\"; (Get-Command -CommandType Alias,Function,Cmdlet,Application).Name; \"$m-commands=\"",
        ),
        _ => return None,
    };
    Some(
        flags
            .iter()
            .chain([&ask])
            .map(|s| (*s).to_owned())
            .collect(),
    )
}

/// The names between the marks; `None` when they did not all come.
fn between(raw: &str) -> Option<BTreeSet<String>> {
    let mut parts = raw.split(MARK);
    let _before = parts.next()?;
    let names = parts.next()?;
    parts.next()?;
    Some(
        names
            .lines()
            // fish says what each is, after a tab.
            .filter_map(|l| l.split('\t').next())
            .map(str::trim)
            .filter(|n| !n.is_empty() && n.len() < 80 && !n.contains([' ', '\u{1b}']))
            // Inner functions of a shell's completions: nobody types them.
            .filter(|n| !n.starts_with('_'))
            .map(|n| bare(n).to_owned())
            .collect(),
    )
}

/// Without the ending that Windows does not ask for.
fn bare(name: &str) -> &str {
    let at = name.len().saturating_sub(4);
    match name.get(at..).map(str::to_lowercase).as_deref() {
        Some(".exe" | ".cmd" | ".bat" | ".com") if at > 0 => name.get(..at).unwrap_or(name),
        _ => name,
    }
}

/// What the shell itself says. Blocks, at most [`PATIENCE`].
fn asked(shell: &str, args: &[String], cwd: &Path) -> Option<BTreeSet<String>> {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 50,
            cols: 200,
            pixel_width: 0,
            pixel_height: 0,
        })
        .ok()?;
    let mut cmd = CommandBuilder::new(shell);
    cmd.args(args);
    cmd.cwd(cwd);
    cmd.env("TERM", "xterm-256color");
    let mut child = pair.slave.spawn_command(cmd).ok()?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().ok()?;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    // Ends with the terminal, which goes when this function does.
    std::thread::Builder::new()
        .name("shell-names".to_owned())
        .spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                if tx.send(buf.get(..n).unwrap_or_default().to_vec()).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    let until = Instant::now() + PATIENCE;
    let mut raw = Vec::new();
    let mut found = None;
    while raw.len() < MOST_BYTES {
        let left = until.saturating_duration_since(Instant::now());
        let Ok(more) = rx.recv_timeout(left) else {
            break;
        };
        raw.extend_from_slice(&more);
        // Only the last bytes can hold the end.
        let tail = raw.len().saturating_sub(more.len() + MARK.len());
        if String::from_utf8_lossy(raw.get(tail..).unwrap_or_default()).contains(MARK) {
            found = between(&String::from_utf8_lossy(&raw));
            if found.is_some() {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    found
}

/// The programs on this process's path: what is left for other shells.
fn on_path() -> BTreeSet<String> {
    let mut out: BTreeSet<String> = [
        "cd", "echo", "exit", "export", "set", "if", "for", "while", "test", "type", "dir", "copy",
        "del", "move", "cls", "start", "call",
    ]
    .map(str::to_owned)
    .into();
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            out.insert(bare(&e.file_name().to_string_lossy()).to_owned());
        }
    }
    out
}

/// All names of commands of this shell. Blocks.
pub(crate) fn of(shell: &str, cwd: &Path) -> BTreeSet<String> {
    question(&kind(shell))
        .and_then(|args| asked(shell, &args, cwd))
        .unwrap_or_else(on_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stand_between_the_marks() {
        let raw = format!(
            "Welcome back!\r\n{MARK}\r\nls\r\ngs\tgit status\r\n_inner\r\nmvn.CMD\r\na b\r\n{MARK}\r\nbye"
        );
        let names: Vec<String> = between(&raw).unwrap_or_default().into_iter().collect();
        assert_eq!(names, ["gs", "ls", "mvn"]);
        assert_eq!(between(&format!("{MARK}\nls\n")), None);
        for k in ["zsh", "bash", "fish", "pwsh"] {
            let q = question(k).unwrap_or_default().concat();
            assert!(!q.is_empty() && !q.contains(MARK));
        }
    }

    #[test]
    fn a_shell_has_a_short_name() {
        assert_eq!(kind("/bin/zsh"), "zsh");
        assert_eq!(kind(r"C:\Program Files\PowerShell\7\pwsh.exe"), "pwsh");
        assert!(on_path().contains("cd"));
    }
}
