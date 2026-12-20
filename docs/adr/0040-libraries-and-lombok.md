# ADR-0040: Libraries and Lombok resolved without being asked

- Status: Accepted
- Date: 2026-12-20
- Decision: D-134 (first part of D-131)

## Context

ADR-0016 left the classpath to a `build.classpath` call with `resolve: true`.
No client made it, so a service opened in the app had no libraries: Spring,
Jackson and Lombok annotations all showed as "cannot be resolved". Lombok also
needs to run inside JDT LS for its generated members to exist.

## Decision

1. Before a Java server starts, the LSP module asks the build module for the
   classpath and, when it is missing or the build files changed, has it
   resolved (one supervised Maven or Gradle job, cached by fingerprint). The
   event `lsp.preparing {root, step: "libraries"}` lets the UI say so. One
   start per repository at a time; another repository is not held up. When it
   fails the server starts with what is known and says why in
   `detail.classpath_error`. `lsp.java.resolve_classpath = false` turns it off;
   a custom `lsp.java.command` never resolves.
2. When the classpath holds Lombok, JDT LS runs with it as a Java agent
   (`-javaagent`): the project's own jar, or the newest one in the local
   repository when the project's is older than 1.18.30 (the first that runs on
   Java 21). Such a server does not use the shared class archive: the JVM does
   not write one while an agent changes classes.
3. Without a JVM, the syntax tier derives the members Lombok will generate from
   the annotations, for the outline, the symbol index and completion.

## Consequences

- Opening a Java file runs the repository's own build tool, which can run code
  from its build files, as IntelliJ and VS Code do after their trust prompt. A
  trust prompt for unknown repositories belongs with cloning (U3).
- The first open of a repository waits for Maven or Gradle (3 s on a small
  project here, longer when it must download); later opens use the cache.
- Projects without Lombok are started exactly as before.
