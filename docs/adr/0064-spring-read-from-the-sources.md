# ADR-0064: Spring is read from the sources, with no server and no build

Status: accepted (2026-12-24). Adds to ADR-0016 (resolved classpath) and
ADR-0053 (build files).

## Context

Spring decides at start-up what goes where: which bean, which address, which
setting. The language servers know nothing of it. IntelliJ knows it from its
own index and sells it with its subscription; VS Code runs one more Java
server for it, beside the Java one. A workspace here has many small
repositories, open at the same time, most of them only looked at.

## Decision

- **One built-in module, `mod-spring`, and no process.** It reads Java and
  Kotlin with the tree-sitter grammars that are in the daemon already, into
  one shape for both languages, and derives beans, injection points,
  endpoints, clients, listeners, senders and schedules from that. It starts no
  server, no build tool and no application of the person.
- **Settings come from the libraries themselves:** the
  `spring-configuration-metadata.json` in the jars of the classpath the build
  gave us (ADR-0016), and the repository's own `@ConfigurationProperties`.
  Names of enum values are read from the class files.
- **Only when asked.** Nothing is read until a file of a Spring build or the
  Spring view is open. A file's facts are kept while the file stays the same;
  after ten minutes without a question all of it is dropped, and at most four
  repositories are kept whole. For another repository only its endpoints are
  kept.
- **Unsaved text counts.** Every question about a file brings its text.
- **It is silent when it is not sure.** A missing bean is said only when no
  library, no condition and no registrar could supply it. An unknown setting
  is said only when the libraries were read for the build files as they are
  now. Types from libraries are taken by their name.
- **Between repositories by address:** a client and a controller meet by
  method and path, a sender and a listener by topic, over all folders open as
  workspaces. What is only known while running (an address in a variable that
  no file sets) is left out.
- **A new application is written from our own templates.** No website is
  asked; Maven Central is asked for versions only after a click.
- **Gradle files** get names from the catalog, the settings and the local
  repository, by the usual forms of a script (`mod-build`, `script.rs`).
  Gradle is not run.

## Consequences

- One edit is checked in a few milliseconds, and the memory is that of the
  daemon. There is nothing to wait for after opening a file.
- What only the running application knows (conditions as they fell, values as
  they won, live beans) is not here. It comes with running applications
  (phase U5), from the actuator and the debugger.
- What is written in an unusual way (a bean made by reflection, a script that
  computes its dependencies) is not seen, and by the rule above not
  complained about.
- Rules for each annotation are ours to keep up with Spring's versions.
