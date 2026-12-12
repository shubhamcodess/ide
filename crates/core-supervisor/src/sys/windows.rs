//! Windows: every child is assigned to its own Job Object with
//! "kill on job close", so the whole tree dies when the job handle closes —
//! including when the daemon itself crashes (northstar §7.1).
//!
//! NOTE: written against the `win32job` API but not yet exercised on a
//! Windows machine (see ADR-0005).

use crate::spec::{ExitInfo, ProcessSpec};

#[derive(Debug, Default)]
pub(crate) struct PlatformHandle {
    job: Option<win32job::Job>,
}

pub(crate) const FREEZE_SUPPORTED: bool = false;

pub(crate) fn configure(_cmd: &mut tokio::process::Command, _spec: &ProcessSpec) {}

pub(crate) fn attach(
    child: &tokio::process::Child,
    spec: &ProcessSpec,
) -> std::io::Result<PlatformHandle> {
    let mut info = win32job::ExtendedLimitInfo::new();
    info.limit_kill_on_job_close();
    if let Some(bytes) = spec.limits.memory_bytes {
        // `win32job` exposes no hard per-job memory limit
        // (JOB_OBJECT_LIMIT_JOB_MEMORY); until a direct Win32 backend lands
        // the cap is recorded but enforced by the resource governor (ADR-0005).
        tracing::warn!(id = %spec.id, bytes, "memory cap not enforced on Windows yet");
    }
    let job = win32job::Job::create_with_limit_info(&info).map_err(std::io::Error::other)?;
    let Some(handle) = child.raw_handle() else {
        return Err(std::io::Error::other("child has no process handle"));
    };
    job.assign_process(handle as isize)
        .map_err(std::io::Error::other)?;
    Ok(PlatformHandle { job: Some(job) })
}

pub(crate) fn terminate_group(_pgid: u32, handle: &mut PlatformHandle) {
    // No portable polite signal for arbitrary console trees yet: closing the
    // job kills the tree. A graceful CTRL_BREAK path is future work.
    handle.job = None;
}

pub(crate) fn kill_group(_pgid: u32, handle: &mut PlatformHandle) {
    handle.job = None;
}

pub(crate) fn freeze_group(_pgid: u32) -> bool {
    false
}

pub(crate) fn resume_group(_pgid: u32) -> bool {
    false
}

pub(crate) fn exit_info(status: std::process::ExitStatus) -> ExitInfo {
    ExitInfo {
        code: status.code(),
        signal: None,
    }
}

pub(crate) fn start_marker(_pid: u32) -> Option<u64> {
    None
}

/// After a daemon crash the job handle was closed by the OS, which already
/// killed the tree; nothing is left to reap.
pub(crate) fn reap_group(_pgid: u32, _leader_marker: Option<u64>) -> bool {
    false
}
