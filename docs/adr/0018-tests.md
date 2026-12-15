# ADR-0018: Finding tests from source, running them through the build

- Status: Accepted
- Date: 2026-12-15
- Principles: lean (no idle JVM); honest over clever; the repository's own build is the truth

## Context
Phase 3 needs tests listed beside the code (gutter run buttons, a test
tree) and run at the level of a module, a class or one method, with a
result per test. IntelliJ asks its own compiler model; VS Code asks a
language server. We have neither running all the time, and both are slow
to start on large services.

## Decision
- **Discovery is static.** A new module, `dev.core.tests`, reads the test
  source roots of each build module (from the Maven/Gradle model, ADR-0015)
  with tree-sitter and no JVM.
  - Frameworks: JUnit 5 (`@Test`, `@ParameterizedTest`, `@RepeatedTest`,
    `@TestFactory`, `@TestTemplate`, `@Nested`, `@Disabled`,
    `@DisplayName`), JUnit 4 (`@Test`, `@Ignore`), JUnit 3 (`extends
    TestCase`, public `testXxx()`), TestNG (method or class-level `@Test`,
    `enabled = false`) and kotlin.test.
  - Annotation names are **resolved through the file's imports**
    (explicit, wildcard, same package, fully qualified), so a `@Test` from
    another library is not taken for a test.
  - Tests **inherited** from base classes and interfaces (across files and
    packages of the same module) are listed on the concrete class with the
    file they are declared in. Abstract classes are not runnable.
  - Parsed files are cached by size and modification time; a second
    discovery reads only what changed. Files above 2 MB are reported as
    skipped.
- **Runs go through the repository's own build** (wrapper first, else the
  tool on `PATH`) as a supervised job with the repository's JDK, so test
  results match CI.
  - Maven: `test`, `-pl <modules> -am`, `-Dtest=Class#m1+m2,...` and
    `failIfNoSpecifiedTests=false` so upstream modules do not fail.
  - Gradle: `<project>:test --tests ...` with an init script that makes
    test tasks never up to date (Run means run), does not fail a task whose
    filter matched nothing, and writes XML reports to a folder of this run.
    `--no-daemon`, as for classpaths (D-037).
  - A class without a module is placed by discovery, so only its module
    and what it depends on build.
- **Results come only from the JUnit XML reports.** Console output is
  shown live but never parsed. Per test: outcome, time, message, exception
  type, a stack trace with trailing framework frames cut, and the deepest
  frame in the test class (file and line) for a jump-to-failure. Maven
  writes reports into the build's own folder, so the run snapshots the
  report files first and reads only those it changed.
- **Plugin API 1.4** adds `stop_job` and `job_output`: a long job can be
  followed while it runs and stopped (its process tree) on request.
- **Guard rails.** One run per worktree at a time (Maven and Gradle share
  output folders). Class names must be Java identifiers; method names may
  hold letters, digits, `_`, `$`, spaces and `-` only, because on Windows
  the wrapper is a `.cmd` script; other names (some Kotlin backtick names)
  run by their class. Runs time out after 30 minutes by default. The last
  20 finished runs are kept in memory; start and finish go to the ledger.

## Consequences
- Discovery of 3,000 files / 36,000 tests takes about 0.3 s cold and
  0.06 s warm (release, 4 cores), with no JVM.
- Static discovery can miss tests that only exist at run time (dynamic
  tests, custom engines, meta-annotations from other modules) and Kotest
  and Spock specs. The run results still list them, because they come from
  the build.
- Gradle without a daemon costs a JVM start per run (about 8 s on a tiny
  project). A daemon kept as a supervised service is parked.
- Debugging a test needs the debugger (§10.5) and is not part of this.
