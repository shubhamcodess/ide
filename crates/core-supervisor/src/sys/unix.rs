use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

use crate::spec::{ExitInfo, ProcessSpec};

/// Unix has no OS object to keep alive per process.
#[derive(Debug, Default)]
pub(crate) struct PlatformHandle;

pub(crate) const FREEZE_SUPPORTED: bool = true;

/// Descriptors looked at beyond the standard ones.
const MOST_OPEN: u64 = 65_536;

/// Marks everything but stdin, stdout and stderr to be closed by `exec`.
///
/// macOS cannot make a pipe that is closed on `exec` in one step. A process
/// started by another thread in between gets a copy, and whoever reads that
/// pipe waits until this one ends: for a service, for ever.
#[allow(unsafe_code)]
fn keep_to_itself(most: i32) {
    use nix::fcntl::{FcntlArg, FdFlag, fcntl};
    for fd in 3..most {
        // SAFETY: the number is only given to `fcntl`, which answers
        // `EBADF` when nothing is open there.
        let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
        let _ = fcntl(fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC));
    }
}

/// Puts the child in its own process group (so the whole tree can be
/// signalled at once) and applies limits before `exec`.
#[allow(unsafe_code)]
pub(crate) fn configure(cmd: &mut tokio::process::Command, spec: &ProcessSpec) {
    cmd.process_group(0);
    let open = rlimit::Resource::NOFILE.get_soft().unwrap_or(MOST_OPEN);
    let most = i32::try_from(open.min(MOST_OPEN)).unwrap_or(i32::MAX);
    // SAFETY: `pre_exec` runs in the forked child before `exec`. The closure
    // only calls `fcntl`, which is async-signal-safe, does not allocate and
    // touches no shared state.
    unsafe {
        cmd.pre_exec(move || {
            keep_to_itself(most);
            Ok(())
        });
    }
    #[cfg(target_os = "linux")]
    if let Some(bytes) = spec.limits.memory_bytes {
        // SAFETY: `pre_exec` runs in the forked child before `exec`. The
        // closure only calls `setrlimit`, which is async-signal-safe, does
        // not allocate and touches no shared state. Errors are returned to
        // the parent as a spawn failure.
        unsafe {
            cmd.pre_exec(move || rlimit::setrlimit(rlimit::Resource::AS, bytes, bytes));
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = spec; // macOS: no enforceable per-process memory cap; JVM flags apply (ADR-0005).
}

/// Called after spawn. Nothing to attach on Unix.
pub(crate) fn attach(
    _child: &tokio::process::Child,
    _spec: &ProcessSpec,
) -> std::io::Result<PlatformHandle> {
    Ok(PlatformHandle)
}

fn signal_group(pgid: u32, signal: Signal) -> Result<(), Errno> {
    let raw = i32::try_from(pgid).map_err(|_| Errno::EINVAL)?;
    if raw <= 1 {
        return Err(Errno::EINVAL); // never signal init or "all processes"
    }
    match killpg(Pid::from_raw(raw), signal) {
        Ok(()) | Err(Errno::ESRCH) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Polite stop for the whole tree.
pub(crate) fn terminate_group(pgid: u32, _handle: &mut PlatformHandle) {
    if let Err(e) = signal_group(pgid, Signal::SIGTERM) {
        tracing::warn!(pgid, error = %e, "SIGTERM to process group failed");
    }
}

/// Forced kill of the whole tree.
pub(crate) fn kill_group(pgid: u32, _handle: &mut PlatformHandle) {
    if let Err(e) = signal_group(pgid, Signal::SIGKILL) {
        tracing::warn!(pgid, error = %e, "SIGKILL to process group failed");
    }
}

pub(crate) fn freeze_group(pgid: u32) -> bool {
    signal_group(pgid, Signal::SIGSTOP).is_ok()
}

pub(crate) fn resume_group(pgid: u32) -> bool {
    signal_group(pgid, Signal::SIGCONT).is_ok()
}

pub(crate) fn exit_info(status: std::process::ExitStatus) -> ExitInfo {
    use std::os::unix::process::ExitStatusExt;
    ExitInfo {
        code: status.code(),
        signal: status.signal(),
    }
}

/// Whether any live (non-zombie) process remains in the group.
#[must_use]
pub fn process_group_alive(pgid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(dir) = std::fs::read_dir("/proc") else {
            return killpg_probe(pgid);
        };
        for entry in dir.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            if let Some((state, pgrp)) = proc_state_and_pgrp(pid)
                && pgrp == pgid
                && state != 'Z'
                && state != 'X'
            {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        killpg_probe(pgid)
    }
}

fn killpg_probe(pgid: u32) -> bool {
    i32::try_from(pgid)
        .ok()
        .filter(|p| *p > 1)
        .is_some_and(|p| killpg(Pid::from_raw(p), None).is_ok())
}

/// `(state, pgrp)` from `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn proc_state_and_pgrp(pid: u32) -> Option<(char, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 2..];
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let _ppid = fields.next()?;
    let pgrp = fields.next()?.parse().ok()?;
    Some((state, pgrp))
}

/// Process start time in clock ticks since boot (Linux), used to detect pid
/// reuse before killing a remembered orphan.
#[must_use]
pub(crate) fn start_marker(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rest = &stat[stat.rfind(')')? + 2..];
        // Field 22 overall; `rest` starts at field 3.
        rest.split_whitespace().nth(19)?.parse().ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

/// Kills a group left behind by a previous, crashed daemon.
pub(crate) fn reap_group(pgid: u32, leader_marker: Option<u64>) -> bool {
    if let Some(expected) = leader_marker
        && let Some(actual) = start_marker(pgid)
        && actual != expected
    {
        tracing::warn!(pgid, "pid was reused by another process; not killing");
        return false;
    }
    if !process_group_alive(pgid) {
        return false;
    }
    let _ = signal_group(pgid, Signal::SIGKILL);
    true
}
