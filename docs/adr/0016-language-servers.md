# ADR-0016: Language servers as supervised stdio services, JDT LS fed by our classpath

- Status: Accepted
- Date: 2026-12-14
- Principles: snappy over complete; lean; honest over clever; cross-repo first

## Context
Tier 1 intelligence for Java and Kotlin comes from Eclipse JDT LS and
JetBrains kotlin-lsp. Each is a JVM that costs hundreds of megabytes and
seconds to start. Left alone, JDT LS also imports Maven or Gradle itself
(m2e / Buildship), which runs the build tool a second time, takes minutes on
large services, and writes `.project`, `.classpath` and `.settings` into the
repository. We already resolve classpaths once, as a supervised job, and
cache them (ADR-0015).

## Decision
1. **Plugin API 1.3: stdio services.** `ModuleContext::spawn_service` starts
   a long-lived process whose stdin/stdout the module drives; the supervisor
   still owns it (process tree, memory cap, stderr in the log ring, orphan
   clean-up, ledger events). Services never restart on their own: the
   module decides. `stop_service` waits for the process to exit by itself,
   then stops the tree. The supervisor gains `StdioMode::Attached` and
   `start_attached`.
2. **`core-lsp`**: a small LSP client on plain JSON values: framing,
   request ids, timeouts with `$/cancelRequest`, notifications, and default
   answers to the requests servers send while starting
   (`workspace/configuration`, `client/registerCapability`, ...). No
   `lsp-types`; the module maps the few shapes it needs.
3. **`mod-lsp` (`dev.core.lsp`)**: one server per (worktree, language),
   started by the first `lsp.open` (or any request on a file), stopped
   gracefully (`shutdown` + `exit`) after `lsp.idle_minutes` (default 30),
   at most `lsp.max_servers` at once (default 4; the least recently used is
   stopped first; economy mode is `1`). A server that died is started again
   on the next request.
4. **JDT LS never imports the build.** We write an Eclipse project into the
   cache (`cache/lsp/java/<worktree key>/project`) with every source root
   linked and every jar from the cached classpath (test-only jars marked
   as test, `-sources.jar` attached when present, class folders of sibling
   modules skipped because their sources are linked). Maven and Gradle
   import are switched off. Nothing is written into the repository. The
   compiler level comes from the repository's JDK requirement; the JDK the
   repository asks for (ADR-0014) is the project's runtime; JDT LS itself
   runs on the oldest installed JDK it supports (21+), newest update, or
   `lsp.java.runtime`. CI showed JDT LS 1.40 failing to start on a newer
   JVM than it was released for, so "newest" is the wrong default.
5. **Warm restart**: the JDT LS workspace (`-data`) lives in the cache per
   worktree, so its index survives a stop. Its OSGi configuration is a
   writable area cascaded over the install, so read-only installs work.
6. **Kotlin**: same lifecycle with kotlin-lsp (`--stdio`) when installed;
   it imports the build itself for now (no classpath hand-off exists).
7. **Finding servers**: `lsp.java.home`, `JDTLS_HOME`, a `jdtls` launcher
   on `PATH`, then usual folders; `lsp.kotlin.command`, `KOTLIN_LSP`,
   `PATH`. `lsp.servers` says what is missing. `lsp.java.command` /
   `lsp.kotlin.command` replace the command line entirely (custom
   launchers; the lifecycle tests use a tiny stdio server).

## Consequences
- No second build import, no files in the repository, one JVM per worktree
  and language, and memory is given back when the user stops working.
- With no cached classpath the server still starts (sources only, jars
  unresolved) and `detail.classpath` says `none` or `stale`; running
  `build.classpath` with `resolve: true` fixes it. A changed classpath is
  picked up at the next server start (not live yet).
- One Eclipse project per worktree means two modules with a class of the
  same name collide. Per-module projects are a later refinement.
- Measured in a dev container (JDT LS 1.40, Maven reactor of two modules):
  server ready in 2.5 s, first diagnostics in 4.7 s cold, 3.8 s after a
  warm restart. Large services will be slower; the Ref-A target is not yet
  verified.
- Installing JDT LS or kotlin-lsp for the user, per-module projects, live
  classpath reload and the editing features of §10.3 beyond diagnostics,
  definition, references, hover and completion are not in this step.
