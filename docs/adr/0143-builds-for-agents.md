# 0143 — Builds, set-up and run settings for agents; the last gaps

Date: 2026-12-29. Status: accepted.

## Context

The windows for Maven, Gradle, Project structure and run settings were there, but only for
a person with a mouse. The search did not know `mvn clean install`, an agent could run it
only as a line in a terminal, and could not see or change how a project is set up. Five
things of IntelliJ were left out: coverage of an application, folders without a build,
folders of other names, levels for Kotlin warnings, run settings with free names and steps.

## Decision

- **Search.** A line that starts with the name or wrapper of a build tool is a build: in
  the project of the open file first, then in the others of the same tool.
- **Agent tools**, group "Projects": `build_run`, `project_setup`, `project_change`,
  `jdk_install`, `run_setting`, `run_setting_write`. They call the same commands as the
  windows. Goals that publish or deploy, a JDK to download, and a run setting that starts
  another program ask every time, whatever is allowed. Secrets are refused; they belong in
  the keychain.
- **Settings written by a module** (contract 1.11): `set_setting` needs the permission
  `settings:<key>:write` in the manifest. The kernel writes, so that locks hold and
  `settings.changed` tells every window; a changed JDK restarts the language servers.
- **Coverage of an application.** The JaCoCo agent is added to a direct start. Sources and
  classes are copied at that moment; the report is made when the process ends.
- **No build.** `javac`, and a Kotlin compiler that is on the computer (`kotlinc`,
  `KOTLIN_HOME`, or one a build has left), compile `src/main`, `src` or the folder itself
  against `lib` and `libs` into our cache. Nothing is downloaded.
- **Folders.** Maven: `build-helper-maven-plugin`, or `<resources>`; a Kotlin plugin with
  folders of its own is told, too. Gradle: a line both script languages read.
- **Names and steps.** A name is what a file can be called on every system. A step whose
  first word is `$` is another program.

## Consequences

- The whole table of tools is about 64 KB for agents outside; a session still sends names.
- Coverage of an application that is killed hard, or started by the build tool, is not
  known, and both are said.
- A folder without a build has no Project structure, tests or coverage.
