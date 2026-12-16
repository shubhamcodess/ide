# ADR-0024: The run manager

- Status: Accepted
- Date: 2026-12-16
- Principles: lean by default; local first; the ledger is the memory;
  explain every number

## Context
§12 asks for run profiles with layered settings and secrets, a direct
`java -cp` launch with a build-tool fallback, a dev JVM profile with shared
class data, CRaC freeze with a fallback, a resource governor with admission
control, and a run panel (processes, logs, groups, hints). Phase 5's exit
criteria: a 6-service group within the memory budget, a typical service at
or under 200 MB, and the governor proposing a freeze instead of
overcommitting.

## Decision
- **A built-in module, `dev.core.run` (crate `mod-run`)**, on plugin API
  1.4 (stdio services and polite stops under the supervisor). Commands:
  `run.profile.*`, `run.layer.*`, `run.secret.set`, `run.detect`,
  `run.env`, `run.plan`, `run.start`, `run.stop`, `run.restart`,
  `run.freeze`, `run.thaw`, `run.list`, `run.logs`, `run.hints`,
  `run.group.start`, `run.group.stop`, `run.governor`.
- **Profiles and layers are ledger events** (`run.profile.saved/removed`,
  `run.layer.saved/removed`) projected into `run_profiles` and
  `run_layers`, so they survive a rebuild like everything else. Profiles
  are shared as TOML through `run.profile.export` and `run.profile.import`;
  unknown keys are refused so a typo is not silently ignored.
- **Layer order**, lowest first: framework defaults → profile → workspace →
  group → managed (allocated ports, per-developer Kafka group id and
  Streams `state.dir`) → run instance → secrets. `run.env` shows each value
  with the layer it came from and masks secrets. Secrets are keys under
  `run/` in the OS keychain, fetched only for a real start, passed to the
  process and never written to disk, the ledger or the logs. A missing
  secret fails the start and names it.
- **Launch.** Direct `java -cp` from the profile's classpath or the cached
  build classpath, with the repository's JDK. When that is not possible
  the build tool runs it (Maven `spring-boot:run` / `exec:java` with
  `MAVEN_OPTS`; Gradle `bootRun` / `run` with an init script passing the
  JVM flags). Compiling first goes through the build tool as a supervised
  job, outside the start lock so other starts are not held up.
- **Dev JVM profile** (overridable per profile): Serial GC, a heap sized
  from the profile or the machine, capped metaspace, code cache and stack,
  C1 only, heap give-back, compact object headers on JDK 25+, and framework
  defaults (Spring lazy init, JMX off, small Kafka buffers, RocksDB caps).
- **Class-data sharing**: one dynamic archive per runtime and classpath
  (JDK 19+, setting `run.cds`). The JVM refuses to archive classes loaded
  from a non-empty directory ("Cannot have non-empty directory in paths"),
  so a classpath with a module's own class directory gets no app archive
  and a note says why; the JDK's default archive still applies. Packing a
  module's classes into a jar for the archive is a follow-up.
- **Resource governor.** Budget: `resources.memory_budget_mb`, else 60% of
  physical memory (50% in economy mode). Used memory is the projected size
  of every run (heap + metaspace + code cache + overhead) plus the real
  memory of the IDE's other supervised processes (language servers, build
  daemons, and later the Copilot language server), measured as the
  daemon's process tree minus the runs. A start that would go over answers
  `admission: over_budget` with proposals to freeze the most idle runs,
  each a ready `run.freeze` command; `force: true` goes over on purpose.
- **Freeze.** On a CRaC JDK (setting `run.crac`) `jcmd <pid>
  JDK.checkpoint` saves the process to disk and `run.thaw` restores it.
  Elsewhere freeze is stop, and thaw starts again with the same ports and
  instance values, through admission.
- **Run panel data.** `run.list` gives status, pid, ports, RSS, CPU,
  uptime, idle time and the governor's view. `run.logs` searches and
  filters by level (plain and JSON logs) and links stack-trace frames to
  source files in the worktree's source roots (from the build model). `run.hints` reads the heap with
  `jstat` and suggests a smaller `-Xmx` when most of it is unused. Groups
  start in dependency order (cycles refused) and stop in reverse, stopping
  only the group's own runs.
- **Debugging hook.** A start with `debug: true` adds a JDWP agent on a
  free port and answers with the `debug.attach` command to use (ADR-0025).

## Consequences
- The 6-service exit check passes on Linux: 677 ms to start, 41 MB RSS per
  service (a small HTTP service), and a freeze proposal when the 7th would
  go over the budget.
- Not checked yet: a real Spring Boot or Kafka service at or under 200 MB
  (on the smoke-test list), CRaC (no CRaC JDK in the build environment),
  the build-tool launch path on real builds, macOS and Windows (on Windows
  the other-process measure is 0 for now).
