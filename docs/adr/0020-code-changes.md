# ADR-0020: Code changes come back as edits; the repository's own formatter

- Status: Accepted
- Date: 2026-12-15
- Principles: honest over clever; the repository is the truth; nothing changes a file behind the user's back

## Context
Phase 3 lists quick fixes, rename, extract variable and method, organise
imports, formatting that honours the repository's formatter, and run/debug
lenses (§10.3). All of them except the lenses change files. Language
servers describe a change as a workspace edit, and some (JDT LS) also ask
the client to apply edits while one of their own commands runs
(`workspace/applyEdit`). Until now our client refused those requests.

## Decision
- **Every code-changing command answers with an edit and writes nothing.**
  `lsp.code_actions`, `lsp.resolve_action`, `lsp.rename`, `lsp.extract`,
  `lsp.organize_imports` and `lsp.format` return one shape:
  `{changes, files, edits}`, where each change is, in the server's order,
  `{kind: "text", path, edits}`, `{kind: "create", path}`,
  `{kind: "rename", from, to}` or `{kind: "delete", path}`. Text edits use
  the range shape of `doc.edit` and come sorted from the end of the file to
  the start, so applying them one by one equals the server's all-at-once
  meaning.
- **`lsp.apply_edit` previews** what an edit leaves behind (file texts,
  deleted and renamed files), from unsaved document texts when given, else
  from disk. Still nothing is written: the editor applies the edit through
  its documents (`doc.edit`, `doc.save`), which keep undo and refuse a file
  that changed underneath.
- **Edits a server sends while its own command runs are captured** and
  returned with that command's answer (the server is told they were
  applied; the caller applies them). At any other time
  `workspace/applyEdit` is refused. Commands run one at a time per server
  so captured edits never mix.
- **Code actions are passed back untouched**, as hierarchy items are
  (ADR-0019). An action's edit is filled in by `codeAction/resolve` only
  when the server marked it with `data`. A command only a client could run
  is returned unrun as `client_command`.
- **Rename** asks `prepareRename` first when the server supports it;
  without a new name the command only returns the range and placeholder.
- **Extract** picks the matching refactor action (variable, constant,
  field, method). For variables and constants it prefers "replace all
  occurrences"; `all: false` picks the single one; the others come back as
  alternatives.
- **Formatting follows the repository**:
  - Indentation and whitespace from **EditorConfig** (nearest files win, up
    to the worktree or `root = true`), then the formatter profile's own
    indentation, then 4 spaces. The answer says where each option came
    from.
  - For Java, the **Eclipse formatter profile** the repository already
    uses: `lsp.java.format_profile` (a path in the repository), else the
    file named by a Spotless `eclipse` step in `pom.xml` or
    `build.gradle(.kts)`, else the formatter keys of
    `.settings/org.eclipse.jdt.core.prefs` (copied into the generated
    project in our cache, never into the repository). The profile is read
    when the server starts.
  - IntelliJ code-style files are not read (JDT LS cannot use them); teams
    that only have those get EditorConfig.
- **Run lenses** come from the tests module, not the language server:
  `test.lenses {path, file}` gives a lens above each test class and method
  (ready-made `test.run` parameters) and above each launchable `main`
  (Java static or Java 25 instance mains, Kotlin top-level `main` with its
  `@file:JvmName` or `FileKt` class, and `@JvmStatic` mains in objects),
  read with tree-sitter and no JVM. Launching a `main` and every debug lens
  wait for the run manager and debugger (Phase 5) and are `null` until
  then.

## Consequences
- The UI stage only has to show an edit and pass it to `doc.edit`; no file
  can change without the user seeing it first.
- Checked against JDT LS 1.40.0 on a two-module Maven build: a quick fix,
  renaming a local and an interface across modules, extract variable and
  method, organise imports, EditorConfig tabs and an Eclipse profile
  (about 1 s for the set on a running server). The rest is checked
  against a stand-in server on every test run.
- Not yet checked: kotlin-lsp, Windows and macOS; Spotless config written
  with unusual Gradle syntax may not be found (set
  `lsp.java.format_profile` then).
