# ADR-0053: Help in build files, and Maven Central only on request

- Status: Accepted
- Date: 2026-12-23
- Principles: 2 (local first), 3 (correct before clever), 6 (lean)
- Builds on: ADR-0049 (build changes)

## Context

*Add a dependency* and completion need names and versions of libraries, and a `pom.xml` is
only right together with its parents and BOMs. What somebody types may name an internal
library, which nobody else should learn.

## Decision

- **First what is here:** Maven's local repository and Gradle's cache.
- **Maven Central is asked only by a row that says so**, once for each time it is chosen,
  with the typed words or the chosen library's name and nothing else. Policy can switch
  it off with the other network access.
- **A dependency is written as the file writes its others** (indent, Groovy or Kotlin, no
  version when a parent or BOM gives it).
- **The model of a `pom.xml` is read from the text being edited**, with parents and BOMs
  from the checkout and from this computer. When one is missing, nothing is said about
  what it might hold: a wrong problem is worse than none.

## Consequences

- It works offline and while Maven would still be starting.
- Company mirrors with sign-in are not searched. Gradle files have no completion or
  problems of their own yet: their model is a program.
