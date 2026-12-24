# ADR-0066: Test coverage with JaCoCo, told apart by test

Status: accepted (2026-12-24). Adds to ADR-0018 (tests) and ADR-0017 (tool
downloads).

## Context

One wants to see which lines the tests run, in Java and in Kotlin, without
changing the project's build. JaCoCo is what most builds use already. It knows
the code the Kotlin compiler adds and reads class files of current JDKs, but
it says only that a line ran, not which test ran it.

## Decision

- **JaCoCo 0.8.16, two jars** (agent and command line), fetched from Maven
  Central on the first use, after a question, and checked by SHA-256. The
  setting `tests.coverage.download` names a mirror or another release.
- **The agent goes into the JVM of the tests only**, the way the debugger
  does. No build file is changed. The project's own JaCoCo is switched off for
  that run, as two agents do not go together; its Maven exclusions are kept.
- **The agent looks at the packages of the project's own sources**, so
  libraries cost nothing.
- **A small helper of ours tells the tests apart.** It is a listener of the
  JUnit Platform that writes what ran after each test. Its three Java sources
  are in the repository and are compiled once by the JDK that runs the tests,
  so no binary of ours has to be trusted. It adds itself only where the JUnit
  Platform is there. Tests that run at the same time are not guessed at.
- **Sources and class files of the run are kept** beside its data, one run for
  each worktree. Line numbers are followed through later edits by comparing
  the text, and a later build changes nothing.
- **Classes without a source in the project are left out**: a tool made them.
- **Each build job compiles Kotlin by itself**
  (`kotlin.compiler.daemon=false`, in-process with Gradle). The shared process
  belonged to the job that started it and was stopped with it, which broke
  another job that was compiling.

## Consequences

- The tests of a covered run go through one JVM, as they do under the debugger.
- With JUnit 4 and TestNG, coverage works but the tests of a line are not known.
- Kotlin builds start a little slower, as the compiler is not kept warm.
