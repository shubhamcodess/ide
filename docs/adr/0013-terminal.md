# ADR-0013: Terminals in the daemon, created on demand

- Status: Accepted
- Date: 2026-12-12
- Principles: lazy by default; nothing lost on reconnect; small surface

## Context
The integrated terminal (northstar §12) must start fast in any worktree,
behave like a real terminal (colours, resize, full-screen programs), keep
output when the client reconnects, and never leave shells behind. The
first plan was a separate pty-host process under the supervisor.

## Decision
- A built-in module (`dev.core.terminal`) with no work until the first
  `terminal.open`. Each terminal is a pseudo-terminal from `portable-pty`
  (openpty on Unix, ConPTY on Windows), opened inside the daemon.
- `TERM=xterm-256color`, `COLORTERM=truecolor`; the user's shell unless a
  program is given; the working directory must exist.
- Output goes to a 1 MiB buffer with absolute byte offsets. Clients call
  `terminal.read {since, wait_ms}` (long-poll, at most 10 s) and get
  text cut at a UTF-8 boundary, the next offset, whether older output was
  dropped, and the exit code once the program ends. A client that
  reconnects reads from its last offset and loses nothing still buffered.
- The client is the terminal emulator: it answers terminal queries such
  as the cursor-position request ConPTY sends at start (`ESC[6n`).
- `terminal.close`, module deactivation and daemon shutdown kill the
  program; closing the pseudo-terminal hangs up its whole session. At most
  64 terminals at once.

## Why not a pty-host process now
A pseudo-terminal in the daemon is one dependency and no extra protocol.
The cost: terminals do not survive a daemon restart, and their CPU and
memory are not yet accounted under the supervisor's limits. Moving them to
a supervised pty-host later changes no command, because clients only see
the module's commands.

## Consequences
- Left for later: supervised pty-host with per-terminal limits, terminals
  that survive a daemon restart, a push stream over `events.subscribe`
  instead of long-poll, shell integration (prompt marks, cwd tracking).
- The kernel test runs a real shell on each CI platform
  (`mod-terminal/tests/terminal.rs`).
