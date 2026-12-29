# 0139 — Project structure: the build file decides, the IDE keeps the JDK

Date: 2026-12-29. Status: accepted. Builds on 0138.

## Context

A JDK was found by itself, but could not be chosen; the language level, folders, output
and libraries of a repository could be seen in no place. IntelliJ keeps such things beside
the build and loses them at the next import.

## Decision

- One page for each repository: project, modules, libraries, JDKs, problems. It is read
  from files (`build.structure`); no build tool runs.
- Kept by the IDE: the JDK of a repository (`project.jdk`) and JDKs added by hand
  (`jdk.homes`). Loading, running, testing and the language servers use the same one.
- All else belongs to the build. The level is changed where it is said now
  (`build.level` answers with the file as it is to be; the editor writes it, so it can be
  undone): the property, the toolchain or the compatibility line, with the target and
  Kotlin's beside it. Where nothing says it, the usual line is added. An expression is
  shown and left alone.
- A level from a parent that is a library (Spring Boot) is read from the local repository.

## Consequences

- A build in a terminal or on a server is the same as one here.
- Folders and output cannot be set on the page; it names the place in the build file.
