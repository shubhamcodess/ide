# ADR-0014: JDK detection from files, choice from repository pins

- Status: Accepted
- Date: 2026-12-12
- Principles: snappy over complete; honest over clever; lean

## Context
Every Java or Kotlin feature after Tier 0 needs the right JDK for each
repository. Teams pin it in different places, and developers install JDKs
through many tools. Running `java -version` on each candidate costs a JVM
start per JDK.

## Decision
- A JDK is a directory with `bin/java` and a `release` file. Version,
  vendor (`IMPLEMENTOR`) and JRE-only (`IMAGE_TYPE`) come from that file.
  Nothing is executed.
- Places looked at: `JAVA_HOME`, `java` on `PATH` (links followed), SDKMAN,
  `~/.jdks`, Gradle's `~/.gradle/jdks`, asdf, jabba, and the usual system
  directories per platform (macOS `Contents/Home` bundles included). Each
  home is listed once with every place it was seen.
- A repository's requirement, strongest first: `.sdkmanrc`,
  `.java-version`, `.tool-versions` and a Gradle toolchain
  (`JavaLanguageVersion.of`, `jvmToolchain`, `JvmVendorSpec`) are exact;
  Maven `maven.compiler.release` / `release` / `source` / `java.version`
  and Gradle `sourceCompatibility` are a minimum.
- Choice: same feature version first, then the closest newer one for a
  minimum; within one, the pinned update and vendor, then the newest. JREs
  are never chosen. With nothing stated: `JAVA_HOME`, else the newest JDK.
  When nothing fits the answer is `missing`, never a guess.
- API: `jdk.list {refresh?}`, `jdk.for_repo {path, refresh?}` (module
  `dev.core.toolchains`). Detection is cached until `refresh`.

## Consequences
- Left for later: the Windows registry (installers that put JDKs outside
  Program Files), downloading and installing JDKs per user, Gradle and
  Maven settings that need evaluation (version catalogs, properties from
  parent POMs, `gradle.properties`), Kotlin JVM target checks.
- Fixture tests cover every place and rule (`mod-toolchains/tests/jdk.rs`).
