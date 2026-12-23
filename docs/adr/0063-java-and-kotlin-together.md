# ADR-0063: Java and Kotlin in one repository

Status: accepted (2026-12-24). Adds to ADR-0016, ADR-0025, ADR-0038 and
ADR-0062.

## Context

Each language has its own server. The Kotlin server reads Java sources, so
Kotlin knows Java. The Java server (JDT LS) reads Java sources and class files
only: in a mixed repository every Kotlin class is an error in Java until a
build has run, and stale after each edit. We run no build unasked. Neither
server renames across both: the Kotlin one refuses when Java is involved, the
Java one does not know of Kotlin.

## Decision

- **Kotlin is compiled for the Java server, by us.** Where a repository has
  both languages, a task beside the Java server compiles the Kotlin of each
  module, those it depends on first, with the Java as sources, into our cache.
  The generated Java project names those folders as libraries. It runs after a
  save (settled for 0.7 s), only for modules that changed, in one supervised
  process at a time (768 MB heap, 1.5 GB cap, 5 min), and only in trusted
  folders. Nothing is written in the repository and no build tool runs.
- **With the build's own compiler:** `kotlin-compiler-embeddable` of the
  version of the project's Kotlin library, or the newest newer one, from the
  local Maven repository or Gradle cache, where the build left it, with its
  compiler plugins. Nothing is downloaded. When it is not there the person is
  told to build once. (The compiler inside the Kotlin server does not run by
  itself.)
- **What does not compile keeps its last good classes**, and the status line
  says so.
- **Places in those classes lead to the source:** the class file names its
  source file, and the declaration is found there by name (an accessor finds
  its property).
- **Usages and rename start on either side.** The Kotlin server answers for
  both languages, but only from a place in a Kotlin file. So what Kotlin
  declares is asked there; for what Java declares one Kotlin usage is found by
  name, confirmed by its definition, and asked from. A rename is made by the
  server of the declaring language where it can; the other language's part, and
  what the Kotlin server refuses, is written by us from the usages: `total` in
  Kotlin is `getTotal` and `setTotal` in Java, and what overrides it goes along.
- **Unsaved Java is lent to the Kotlin server:** the Java files open in the
  editor are open there too, with their text, so Kotlin sees a change at once.
- **A rename leaves nothing out silently.** While the Kotlin is not known yet
  the question waits; when it cannot be checked, the rename is refused and
  says why.
- **Compiler plugins are read from the build files** (Lombok, all-open and
  Spring, no-arg and JPA, serialization) and given to the Kotlin server from
  its own copies, so Kotlin sees what Lombok makes and open Spring classes.
- **One debugger for both.** In a repository with Kotlin, `debug.attach` uses
  the debugger of the Kotlin server, which knows Java too; elsewhere
  java-debug, as before. `language` chooses.

## Consequences

- Java sees a changed Kotlin file about 4 s after the save on a small project
  (compile about 1.5 s, settling, and the check of the open files).
- Java sees Kotlin as it was last saved. A change made across both languages
  therefore saves the open Kotlin files it touches.
- A new Java server shows no problems of a mixed repository until it knows the
  Kotlin (at most a minute), and says that it is checking: names from Kotlin
  would be errors that are none.
- A build file written in an unusual way (plugins from a convention plugin or
  a parent outside the repository) hides its compiler plugins from us.
- Counts beside a declaration include Kotlin only while its server runs:
  nothing is started for a count.
- Usages in other repositories (ADR-0038) are still found in Java files only.
