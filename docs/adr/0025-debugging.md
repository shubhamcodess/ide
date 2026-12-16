# ADR-0025: Debugging through JDT LS

- Status: Accepted
- Date: 2026-12-16
- Principles: lean by default; no second JVM; checksum every download

## Context
§10.5 asks for Debug Adapter Protocol debugging: breakpoints (conditional,
logpoints), stepping, variables, watches, evaluate, and attach to a running
service over JDWP, integrated with the run manager. Phase 5's exit criterion
is a breakpoint hit in a running Kafka consumer.

## Decision
- **The debugger runs inside JDT LS.** Microsoft's java-debug plugin is a
  JDT LS bundle: loaded through the `bundles` initialization option, it adds
  the `vscode.java.startDebugSession` command, which opens a DAP port. It
  resolves source files to classes and compiles expressions with the same
  project model JDT LS already holds, so debugging costs no second JVM.
- **Pinned download.** `lsp.install` for Java also fetches
  `com.microsoft.java.debug.plugin` 0.53.1 from Maven Central, checked
  against a SHA-256 compiled in (Maven Central's own SHA-1 matched the file
  it was taken from). `lsp.java.debug_download` points at a mirror or a
  newer release (`{version, url, sha256}`), and `lsp.java.debug_bundle`
  at a jar on disk. A failed debugger download does not fail the language
  server install; the answer says what went wrong.
- **The commands live in the language-server module** (`debug.*` in
  `dev.core.lsp`), which owns JDT LS. No plugin API change was needed.
  `debug.attach` takes a worktree and a JDWP port, restarts a JDT LS that
  was started before the debugger was installed, sets the first
  breakpoints and exception filters, and answers with a session id. Then:
  `debug.breakpoints` (line, `condition`, `hit_condition`, `log_message`),
  `debug.exception_breakpoints`, `debug.continue`, `next`, `step_in`,
  `step_out`, `pause`, `threads`, `stack`, `scopes`, `variables`,
  `evaluate`, `events`, `disconnect`, `sessions`.
- **Events are buffered per session** (5,000 kept) and read with
  `debug.events {after, wait_ms, types}`, which waits for the next match,
  so a client needs no push channel. java-debug sends no `continued` event
  for a client's own resume, so the module remembers where it last resumed
  and only counts stops after that.
- **Local only.** Attach goes to loopback; a JVM in a container is reached
  through a port published on this machine (Phase 8).
- **A language server with a debug session is not idle**: the idle stop and
  the server cap skip it.

## Consequences
- Checked against the real JDT LS 1.40 on Linux with a running service
  started by `run.start {debug: true}`: attach and first breakpoint hit in
  about 4 s including JDT LS's cold start, stack and variables, evaluate,
  step over, a conditional breakpoint, a logpoint that logs without
  stopping, and detach with the service still running.
- Not checked yet: a real Kafka consumer (on the smoke-test list), Kotlin
  (java-debug works on JVM bytecode, but breakpoints in `.kt` files need
  kotlin-lsp's own support), launch-mode debugging (attach is the only
  mode), macOS and Windows.
