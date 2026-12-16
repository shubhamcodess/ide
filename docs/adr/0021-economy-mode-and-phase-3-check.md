# ADR-0021: Economy mode for language servers, and the Phase 3 check

- Status: Accepted, except the LSP start-up targets, which are proposed and
  wait for the product owner's confirmation
- Date: 2026-12-16
- Principles: lean by default; honest numbers; the repository is the truth

## Context
Phase 3's exit criteria ask for three things: semantic completion in a
Spring/Kafka service within the cold-start target, an idle stop with a warm
restart that is faster than a cold one, and economy mode holding the IDE to
one Tier 1 language server (§7.4, §10.1). Economy mode was not built, and
the northstar names no LSP start-up target: §4.3 has only "cold start to
interactive editor ≤ 1.5 s", which is about the IDE itself.

The check was run against public services: Kotlin services with Kafka
Streams (one of them a production service of a public-sector team, 92
Kotlin files over five Maven modules), Java Spring services with Kafka
Streams, and a large Spring application (147 Java files). The build
environment may not build or run downloaded code, so their dependencies
could not be fetched; everything that reads source ran on them, and the
language-server timings ran on the repository's own two-module fixture.

## Decision
- **Economy mode is the setting `resources.economy`.** While it is on:
  at most one Tier 1 language server, idle stop after at most 3 minutes,
  and a JDT LS heap of at most 768 MB. Turning it on stops the extra servers
  at the next idle check, keeping the most recently used one; opening a file
  in another worktree swaps the one server over (most recently focused
  worktree wins, §10.1). `lsp.status` and `lsp.configure` report `economy`.
  Detecting low resources and switching automatically (rule D3) comes with
  the resource governor in Phase 5.
- **A new server for a worktree waits for that worktree's previous server
  to finish stopping.** Before this, reopening a file right after an idle
  stop could fail because the old process was still exiting.
- **JDT LS keeps a class-data archive** (`-XX:+AutoCreateSharedArchive`,
  Java 19+, which JDT LS needs anyway) in the language-server cache, one per
  Java runtime and JDT LS build, shared by all worktrees. The first start
  writes it on exit; every later start maps it. This is what makes a warm
  restart faster than a cold one.
- **Kotest specs are tests.** A class extending a Kotest spec style
  (`FunSpec`, `StringSpec`, `BehaviorSpec`, …) is a test class; its tests are
  read from `test("…")`, `"…" { }`, `should`, `it`, `then`, `expect` and
  `scenario` calls, with containers (`context`, `Given`, …) giving the
  display path and `x`-prefixed forms disabled. Lenses run a spec as a whole
  class, since picking one Kotest test by name needs Kotest's own filters.
- **Grammars can get a same-length rewrite before parsing** (`prepare` in a
  language spec). Kotlin uses it to blank the dollars of Kotlin 2.2
  multi-dollar strings (`$$"…"`), which the grammar does not know and which
  otherwise hide the whole class from the outline, the index and test
  discovery. Offsets and lines are unchanged, and an edit after a rewritten
  parse reparses in full.
- **Gradle `include(…)` may span lines** (and Groovy's `include 'a',`
  continues on the next line).
- **Proposed LSP start-up targets** (on Ref-A, for a service the size of
  the public samples): a cold open to the first semantic completion within
  5 s, and a warm restart to the first completion within 3.5 s. They become
  budgets in §4.3 once confirmed.

## Measured
On the two-module fixture, release build, Linux dev container:

| Step | Cold | Warm restart |
|---|---|---|
| Open to first completion | 3.1–3.3 s | 2.9–3.0 s |
| Completion once the server is up | 0.8–1.1 s | 0.3 s |
| First diagnostics | 4.1–4.9 s | 3.1–3.2 s |

Before the class-data archive, a warm restart was no faster than a cold
one (3.5–4.0 s to the first completion). Economy mode with two worktrees
kept one server and answered completion in the second worktree 0.6–0.9 s
after its server came up.

Read-only commands on the 11 public services: project model ≤ 13 ms,
test discovery ≤ 52 ms cold and ≤ 16 ms warm (449 tests in the largest),
first search, which builds the index, ≤ 0.3 s, and run lenses ≤ 31 ms a
file. Every test class found was also found by symbol search.

## Not yet checked
- Language-server timings on a real Spring/Kafka service: it needs its
  dependencies, which means building the service.
- Kotlin through kotlin-lsp: its download host is closed to the build
  environment.
- Running the public services' tests (also needs a build).
- A pre-UI smoke test of every feature on the product owner's own
  microservice is planned just before the UI stage.

## Consequences
- The economy cap is enforced by the idle check, so after turning it on a
  second server can live for up to one check interval (at most 10 s).
- The archive costs one file per Java runtime and JDT LS build in the
  cache; deleting it only costs the next start its speed-up.
