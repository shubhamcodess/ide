# ADR-0033: Refactoring across files: one apply step, one undo, and change signature

- Status: Accepted
- Date: 2026-12-18
- Principles: 9 (seamless product feel), 3 (correct before clever), 2 (lean by default)
- Builds on: ADR-0020 (code changes come back as edits), ADR-0031 (client shell)

## Context

ADR-0020 has every code-changing command answer with an edit set and write nothing;
`lsp.apply_edit` only previews. The client applied edits to the open file and sent the
rest to `lsp.apply_edit`, so a rename used in other files changed only the open file.
The product owner asked for refactoring as deep as IntelliJ and VS Code: rename and
change signature across the repository, a preview of every change, and one undo.

JDT LS runs some refactorings (change signature; extracts when the client offers
advanced extract support; introduce parameter and others) as a command the client
must send back with `java/getRefactorEdit`. It also needs to hear about files written
on disk (`workspace/didChangeWatchedFiles`), or it keeps working from stale copies.

## Decision

- **The client applies an edit set in one step** (`app/ui/src/editor/apply.ts`):
  1. It reads every file the set touches (an open editor's unsaved text, else disk
     with its version) and checks the whole set with `lsp.apply_edit`; if it does not
     fit, nothing is changed.
  2. Open editors take their edits as one undoable change each. Other files are
     written with `file.write` only if their version is still the one read; renames go
     through `file.rename`, deletions through `file.delete` (to the trash). A file that
     moves while open in an editor must have no unsaved text; its editor follows it.
  3. If any step fails, the steps already done are reverted and the person is told.
  4. The language servers are told which files changed on disk (`lsp.files_changed`).
  5. One undo (`Undo last refactoring`, and the notice's Undo) reverts every file, in
     reverse order, skipping (and naming) files that changed since.
- **`lsp.files_changed {changes: [{path, kind}]}`** sends
  `workspace/didChangeWatchedFiles` to every running server whose root holds a path,
  and closes the server's in-memory copy of those files first, so it re-reads them.
- **`lsp.change_signature {path, line, character, change?}`**: without `change`, the
  method's current signature (`name`, `modifier`, `return_type`, `parameters` with
  `original_index`, `exceptions`); with `change`, the edit set for the new signature.
  Parameters are listed in their new order; kept ones carry `original_index`, new ones
  need a `default_value` for existing callers. `delegate` keeps the old method as a
  delegate. JDT LS's eight `commandArguments` are built from it; its `errorMessage`
  becomes the error.
- **`lsp.resolve_action` handles `java.action.applyRefactoringCommand`** through
  `java/getRefactorEdit` (with the repository's formatting options), except change
  signature, which returns `client_command: {command: "changeSignature"}` so the client
  opens its sheet. A follow-up rename the server asks for comes back as `follow_up`.
- **`lsp.apply_edit`** resolves the paths of unsaved texts to real paths (macOS
  `/var` is `/private/var`), so unsaved text is not ignored.

## Consequences

- Multi-file renames and every later refactoring (change signature, extract, inline,
  move) share one tested path for writing, checking and undo.
- Edits go to files as their versions were read; a file changed in between stops the
  whole refactoring before anything is written, or reverts what was written.
- Undo across files lives in the client and lasts until the next refactoring; it does
  not survive a reload (the editor's own history covers open files).
- The workspace root must hold every file a refactoring touches; a file outside it
  (another repository of the project, a root reached through a link) stops the
  refactoring with nothing changed. Multi-root projects need roots per project (later).
- Move (`java/getMoveDestinations`, `java/move`, `moveRefactoringSupport`) is not
  wired yet; it comes with its UI.
