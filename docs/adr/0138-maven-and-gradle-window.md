# 0138 — The Maven and Gradle window, and builds as runs

Date: 2026-12-29. Status: accepted. Builds on the build model read without a tool.

## Context

Projects were loaded, run and tested, but goals, tasks, plugins, profiles and the
dependency tree could be reached from a terminal only.

## Decision

- `build.panel` answers at once from the files: modules, profiles, plugins and goals
  (from the plugins' own descriptors in the local repository). No build tool runs.
- `build.ask` runs the tool only for what files cannot tell: Gradle's tasks, the
  resolved dependency tree, the effective POM, sources. Answers are kept until a build
  file or an option changes. It needs a trusted folder, as builds run code.
- A goal or task is a run of the kind `build`: same window, log, stop and restart. It is
  kept as a run setting only when the person says so.
- How the tools are called (`build.maven.*`, `build.gradle.*`) and the JDK of a
  repository (`project.jdk`) are settings, used alike by loading, running, testing and
  the language servers. All else a build file decides is changed in the build file.

## Consequences

- The Maven tree and effective POM use pinned versions of two Maven plugins, which Maven
  downloads once; offline without them the window says so.
- One window serves both tools, so mixed folders need no second one.
