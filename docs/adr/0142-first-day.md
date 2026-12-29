# 0142 — The first day with a project: causes said plainly, the right JDK

Date: 2026-12-29. Status: accepted.

## Context

Ten made-up projects of awkward shapes were opened from nothing: a level the computer has
no JDK for, a private server, no network, a mistake in the build file, a missing module, a
version catalog with toolchains in modules, no wrapper, no build at all, several builds in
one repository. Most failures were said in the words of the build tool, a JDK installed a
moment ago was not seen by builds, and the chosen JDK lost to the newest one at a start.

## Decision

- `trouble.rs` turns known causes into what is wrong and what helps: a sign-in, Work
  offline, a server that cannot be reached, a certificate, a JDK too old or too new. The
  answer of a build carries `act` and, for a sign-in, the tool's own `file`. An unknown
  cause keeps the tool's words. We ask for no password and store none.
- The last failure is kept with the project until its build files change or a load works.
- JDKs are looked for at every use, in one place (`jdks_now`): the computer's, those
  installed here, those added by hand.
- `for_repo` is the JDK of the project; `for_build` the one the build tool runs with. They
  differ only when the Gradle of the wrapper cannot run with the first.
- What a project asks for is also read from its modules, `buildSrc`, `build-logic` and the
  Spring Boot parent, when the root says nothing.
- A JDK chosen for a repository is used for its applications too, unless a run setting
  names another.
- `build.links` lists the topmost builds inside a repository that has none at its root.

## Consequences

The table of which Gradle runs with which Java must grow with new Java versions. A Gradle
newer than the table is trusted to run with anything newer.
