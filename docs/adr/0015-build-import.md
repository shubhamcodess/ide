# ADR-0015: Build import in two layers, classpaths from the build tool

- Status: Accepted
- Date: 2026-12-14
- Principles: snappy over complete; honest over clever; cross-repo first; lean

## Context
Navigation, runs and the language servers need each repository's modules,
source roots and classpaths. Asking Maven or Gradle costs seconds to
minutes and a JVM; reading build files costs milliseconds but cannot see
everything a build computes (BOMs, parents outside the checkout, Gradle
plugins and conventions).

## Decision
Two layers, each honest about what it knows.

1. **Model, read statically** (`build.model`, no JVM). Maven: the reactor
   from `pom.xml` files, parents inside the checkout, properties,
   `dependencyManagement`, `sourceDirectory` overrides. Gradle: projects
   from `settings.gradle(.kts)` (`include`, `projectDir`), the usual
   dependency forms in both DSLs, `project(...)` links, the version catalog
   (`libs.versions.toml`, bundles). Source roots: conventional folders that
   exist plus generated-source folders. What it cannot read is listed in
   `notes` (imported BOMs, outside parents, included builds, `buildSrc`,
   unknown catalog aliases).
2. **Classpath, resolved by the build tool** (`build.classpath`), only when
   asked (`resolve: true`), with the repository's wrapper when it has one
   and the JDK chosen by ADR-0014 as `JAVA_HOME`.
   - Maven: `compile` with the compilers skipped, plus
     `maven-dependency-plugin:3.8.1:list` with absolute file names. The
     skipped `compile` phase lets sibling modules resolve to their
     `target/classes` without being built. Each module's list is written to
     `target/classpath-deps.txt` and deleted once read. Code generators
     bound to earlier phases do run, which also produces generated sources.
   - Gradle: a one-run init script adds a task that writes each project's
     source sets with compile and runtime classpaths as JSON. Resolving
     files builds nothing. Runs use `--no-daemon`, so no JVM stays behind.
   - The answer is cached per worktree under the cache directory, keyed by
     a fingerprint of every build file (line endings ignored) and the JDK.
     A changed build reports `stale` with the last good answer; a failed
     run reports `failed` with the tool's last output lines and still
     returns the last good answer.
3. **Links** (`build.links`): a dependency on `group:artifact` that another
   open worktree builds is reported with both versions, so later features
   can use sources instead of a published jar.

Build tools run as supervised one-off jobs: plugin API 1.2 adds
`ModuleContext::run_job` (name, program, arguments, environment, timeout,
memory cap). The kernel runs the job under the process supervisor, which
gives it logs, the platform limits, tree kill on timeout and orphan
clean-up after a crash.

## Consequences
- Static Gradle reading covers the common forms, not arbitrary script
  code; the resolved classpath is the reference.
- Gradle older than 6.6 lacks `--no-configuration-cache` and is not
  supported for resolving.
- Left for later: Maven profiles and settings.xml mirrors in the static
  model, resolving on build-file change in the background, per-module
  resolution for very large builds, using the links to swap jars for
  sources on classpaths.
- Tests: fixture models for both tools and links (`mod-build/tests/model.rs`);
  real Maven and Gradle runs through the kernel (`mod-build/tests/resolve.rs`,
  skipped where the tool is not installed).
