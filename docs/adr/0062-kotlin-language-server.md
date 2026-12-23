# ADR-0062: The Kotlin server is set up as the Java one is

Status: accepted (2026-12-24). Adds to ADR-0016 and ADR-0017; replaces "no
pinned release for Kotlin" there.

## Context

Kotlin has to meet the bar of Java: imports, completion, problems, navigation,
rename and fixes, with no other editor. The only server that does this is the
one JetBrains publishes. It is an alpha and partly closed. By itself it runs
the repository's Maven or Gradle, which we do not do unasked (ADR-0016,
ADR-0043), and it differs from most servers: it is asked for problems, answers
"nothing" until it has read the project, and writes a completion itself.

## Decision

- **Pinned download.** Release 271.4960.0 from JetBrains, checked by SHA-256
  for six systems, 370 MB, after a click that names size and source. It is run
  as published and not passed on by us. It brings its own Java. If a release
  asks for an agreement, the person is shown it; nothing is accepted for them.
- **No build run by it.** We write the project (modules, sources, libraries
  with their sources, JDK, language levels) from our build model and the cached
  classpath into a `workspace.json` in our cache and start the server there.
  Nothing is written in the repository. The file is written again when the build
  or the source folders change, and the server reads it while it runs.
- **A JDK is always given:** the project's, else the newest here, else the one
  inside the server. With none, even `String` would be an error.
- **Asked for problems.** One task per server asks about the open files after a
  change and puts the answers where pushed ones go.
- **"Nothing" is not believed early.** Until the server says it has read the
  project, no file is shown as clean and questions wait for it (30 s, then the
  person is told).
- **Completions written by the server** are run as its command, whose edits are
  caught and handed to the editor with the place of the cursor (as ADR-0020
  does for fixes). One undo takes all of it back; no file is written.
- **Links in archives.** The macOS archive holds symbolic links. In a zip they
  are made after all files, and only where they stay inside.

## Consequences

- First start about 5 s on a small project, 2 s to the first answers again
  from its index; about 0.75 GB of memory; an index of about 300 MB for each
  worktree, in our cache.
- Java and Kotlin servers run side by side, each with its own state on screen,
  within the same cap on servers and the same idle stop.
- An alpha may change what we rely on (`workspace.json`, the ready message).
  The pin protects from that; a new release is tried before it is pinned.
- `lsp.kotlin.command` still replaces all of this with a server of one's own.
