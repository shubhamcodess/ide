# ADR-0051: Moving files with their code

- Status: Accepted
- Date: 2026-12-23
- Principles: 3 (correct before clever), 6 (lean), 9 (seamless product feel)
- Builds on: ADR-0020 (edit sets), ADR-0047 (the server follows the files), ADR-0048 (the disk)

## Context

Moving a class or renaming a package has to change the package line, imports, uses
in the same package, full names in configuration, and the tests of that package. The
Java server does part of it, only once it is ready, only for Java, and not for a
folder in several source sets. There is no Kotlin server.

## Decision

- **One module, `mod-moves`, plans it** from the source (tree-sitter) and the index:
  `move.plan` answers with text edits and moves, `move.uses` with who uses what is to be
  deleted. It changes nothing itself.
- **Names are looked up as before the move** (own types, imports, same package, star
  imports) and written as needed after it. Full names in strings, comments and
  configuration follow. In build files class names follow, but not group ids.
- **The same package in the module's other source folders goes along** when a folder is
  moved or renamed (`src/test/java`).
- **What it cannot do, it says**: another repository that uses the class, types that are
  no longer visible, folders with more files than anyone wrote.
- **The editor applies the plan as one edit set.** When other files change, or more moves
  than was asked for, it is shown first in the refactoring preview; else it is done at once.
  One undo puts all of it back. Nothing is ever written over.
- **A class renamed in its folder asks the Java server first**, which knows overloads and
  shadowed names; the plan is the fallback, and does Kotlin and folders.
- **Deleting asks only when something uses it**, and goes to the trash either way.
- **Marked folders are one setting**, `folders.marks` (`[{path, as}]`, full paths). The Java
  server's project gets marked sources and tests and loses excluded folders; searches leave
  excluded folders out while they stay indexed, so that taking a mark away costs nothing.

## Consequences

- Moves work while the server starts, and in Kotlin. The tests apply plans to a project
  and ask the real JDT LS whether it still compiles.
- It is lookup by name, not a compiler: a nested type inherited from a library may be missed. The
  preview, the undo and the problems shown after it are the net for that.
- The setting holds paths of this computer; it is not for sharing with a team.
