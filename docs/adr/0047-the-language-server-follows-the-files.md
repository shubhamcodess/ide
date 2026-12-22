# ADR-0047: The language server follows the files

- Status: Accepted
- Date: 2026-12-22
- Principles: 3 (correct before clever), 9 (seamless product feel)
- Builds on: ADR-0016 (generated Java project), ADR-0033, ADR-0035 (files changed outside)

## Context

The product owner made a class, renamed it in the text and saw no error until the
language server was restarted, although the status said "ready"; the offered fix
"Rename file to ..." did nothing. Behind it were several gaps:

- text typed while the server started was dropped: the server kept the first text;
- the editor asked for diagnostics a few times and then gave up, for good;
- an open file was not checked again when a class it uses changed, moved or went;
- a file deleted and brought back (a checkout) was closed by the server but held
  open by us, so its later edits were ignored;
- a source folder made after the start (the first test) and a folder moved in
  were unknown to the server; a changed `pom.xml` was not noticed;
- an edit set counted text edits only, so one that renames a file was "nothing".

## Decision

- **The text wins.** When the server has started, the editor compares and sends
  the text as it is now. It asks for diagnostics until the server has looked at
  that text; after 1.5 s the status says "checking" instead of "ready".
- **`lsp.watch`**: one waiting question for all open files, answered when a server
  says something new about any of them, or no longer holds one open (the editor
  opens it again). Not ledger events: diagnostics are many and not history.
- **Open files are checked again** after changes on disk, with an edit that changes
  nothing, and after edits in other open files with JDT LS's own setting
  `java.edit.validateAllOpenBuffersOnChanges`.
- **Source folders are read again** when a Java file appears outside the known
  ones, a known one goes, or a build file changes. The generated project's links
  are named after their folder, so the others stay as they are. JDT LS loads the
  new project files without a restart.
- **A changed build file asks** (`lsp.build_changed`) before libraries are
  resolved again: that runs the build tool, as in IntelliJ's "Load changes".
- **Renaming a Java file renames its class** and all uses (`lsp.will_rename`,
  `workspace/willRenameFiles`), as one step to undo. Unsaved text of a file that
  moves is saved first. Its tab stays in place, with the cursor.

## Consequences

- Rechecking costs one reconcile per open Java editor for each batch of changes;
  only visible editors are open in the server.
- JDT LS gives no edit for a renamed package folder in the generated project;
  the wrong package shows as an error with its fix. FA3 closes this.
- The new link names make JDT LS build its data once more after the update.
