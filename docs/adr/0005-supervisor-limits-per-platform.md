# ADR-0005: Process supervisor and per-platform limits

- Status: Accepted
- Date: 2026-12-12
- Principles: 2 (lean, heavy on demand), 5 (weakest machine), 1 (never lose work)

## Context
Language servers, JVM services and build daemons are the biggest memory
cost. The supervisor must start them, cap them, stop whole process trees and
clean up after a crash of the daemon itself.

## Decision
- Each managed process gets its own process group (Unix) or Job Object
  (Windows). Stop sends a polite signal to the whole group, waits a grace
  period, then kills the group. Children that outlive their leader are
  killed too.
- Memory cap: Linux uses `RLIMIT_AS` set in the child before exec (the only
  `unsafe` block in the workspace, a single `pre_exec`). Windows uses a Job
  Object with kill-on-close for tree kill; a hard memory limit on the job
  (`JOB_OBJECT_LIMIT_JOB_MEMORY`) is not exposed by the `win32job` crate,
  so for now the cap is logged and left to the resource governor, with a
  direct Win32 call as the follow-up. macOS has no reliable
  per-process cap; the limit is recorded and enforced later by the resource
  governor (Phase 3) by watching RSS.
- Idle policies: keep, stop after N, or freeze after N (SIGSTOP/SIGCONT on
  Unix; on Windows freeze is not supported yet and falls back to keep).
- Logs: per-process ring buffer in memory plus a size-capped spill file
  with one rotation.
- Crash recovery: a PID file per running process with a start-time marker
  (Linux `/proc/<pid>/stat`) so a recycled pid is never killed by mistake.
  On start the kernel reaps orphaned groups left by a crashed daemon.
- Restart policy: never, or on failure with max restarts and backoff.

## Consequences
- **Windows behaviour (Job Objects, kill-on-close) compiles in CI but has
  not been run or tested.** The supervisor tests are Unix-only for now. The CI matrix includes Windows; the
  first green Windows run, plus a manual check on a real laptop, is
  required before this ADR's Windows part is considered verified.
- `RLIMIT_AS` caps virtual memory, which over-counts for the JVM; JVM
  launches should also pass `-Xmx`. A cgroups v2 backend (per-service
  memory.max, freezer) is the planned Linux upgrade.
- macOS pid-reuse protection is weaker (no start-time marker yet).
