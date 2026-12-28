//! Sessions that nobody uses are put to rest one by one (ADR-0127).
//!
//! Some agents run a program for each session, so one session at work would
//! keep the programs of all others. What was said is kept by us and by the
//! agent; the next words open the session again. A session in which a command
//! still runs in the background is left alone: such a command is a shell below
//! the program that has the session's id among its arguments.

use std::path::Path;

/// A running program: its own number, that of its parent, and its command.
type Row = (u32, u32, String);

const SHELLS: &[&str] = &["sh", "bash", "zsh", "fish", "dash", "ksh"];

/// The programs that run now; none where that cannot be told.
pub(crate) async fn programs() -> Option<Vec<Row>> {
    if !cfg!(unix) {
        return None;
    }
    let out = tokio::process::Command::new("ps")
        .args(["-A", "-ww", "-o", "pid=,ppid=,command="])
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(std::time::Duration::from_secs(5), out)
        .await
        .ok()?
        .ok()?;
    out.status
        .success()
        .then(|| read(&String::from_utf8_lossy(&out.stdout)))
}

fn read(text: &str) -> Vec<Row> {
    text.lines()
        .filter_map(|l| {
            let (pid, rest) = l.trim_start().split_once(char::is_whitespace)?;
            let (parent, command) = rest.trim_start().split_once(char::is_whitespace)?;
            Some((
                pid.parse().ok()?,
                parent.parse().ok()?,
                command.trim().to_owned(),
            ))
        })
        .collect()
}

/// Whether a command that the session began still runs, below the agent `top`.
pub(crate) fn works(all: &[Row], top: u32, session: &str) -> bool {
    let below = |of: u32| all.iter().filter(move |r| r.1 == of);
    let shell = |r: &Row| {
        let program = r.2.split_whitespace().next().unwrap_or_default();
        let name = Path::new(program.trim_start_matches('-')).file_name();
        name.and_then(|n| n.to_str())
            .is_some_and(|n| SHELLS.contains(&n))
    };
    // A wrapper may stand between the agent and the program of the session.
    below(top)
        .flat_map(|r| std::iter::once(r).chain(below(r.0)))
        .filter(|r| !session.is_empty() && !shell(r) && r.2.contains(session))
        .any(|r| below(r.0).any(shell))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_shell_below_the_program_of_a_session_is_work() {
        let all = read(
            "   10     1 /opt/agent acp\n   11    10 /opt/tool --session-id=aaa\n   \
             12    10 /opt/tool --resume bbb\n   13    11 /bin/zsh -c npm run dev\n   \
             14    12 /opt/ide bridge\n   15     1 /bin/sh -c aaa\n",
        );
        assert_eq!(all.len(), 6);
        assert!(works(&all, 10, "aaa"));
        assert!(!works(&all, 10, "bbb"), "a server of tools is no command");
        assert!(!works(&all, 10, "ccc"));
        assert!(!works(&all, 10, ""));
        assert!(!works(&all, 1, "ccc"));
    }
}
