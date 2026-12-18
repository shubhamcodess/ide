# ADR-0034: Refactoring preview, and unsaved text kept for hidden tabs

- Status: Accepted
- Date: 2026-12-18
- Principles: 9 (seamless product feel), 3 (correct before clever), 2 (lean by default)
- Builds on: ADR-0033 (refactoring across files), ADR-0031 (client shell)

## Context

The refactoring mock (`docs/mocks/refactor.html`, step 3) puts a preview in the bottom
stack: files and changed lines with checkboxes, the selected change before and after,
Apply only the ticked ones. Checking it showed two problems:

- A stack mounts only its active view. Switching tabs destroyed the editor and with it
  any unsaved text: the file came back from disk. A refactoring leaves open files
  unsaved, so one tab switch left code half refactored.
- JDT LS answers a rename with large edits (one edit spanning both calls on a line, or
  a method and its use lines apart), so showing edits as written is unreadable.

## Decision

- **Edit sets that touch more than one file open the preview** (`refactoring` view,
  bottom stack); edit sets for one file apply at once as before. Each text edit is one
  change with a checkbox; a file's checkbox ticks all of its changes; file operations
  (rename, create, delete) are listed and always applied. Apply (⌘/Ctrl+⏎) sends only
  the ticked edits through the apply step of ADR-0033. Esc or Discard drops the preview.
- **The preview remembers the texts it showed.** If any file differs when Apply is
  pressed, nothing is changed and the person is asked to run the refactoring again.
- **A row shows a word-level difference** of the lines the edit touches (longest common
  subsequence of words), with unchanged lines between changes collapsed to "…". The
  right side shows the selected change before and after, with two lines around it,
  marking only lines that differ.
- **Unsaved text survives hidden tabs.** When an editor with unsaved text unmounts, its
  text and the saved text it was based on are kept in the client by file path; when the
  file is shown again the text comes back (unsaved). If the file changed on disk in
  between, the person is told and their text is kept. Refactorings and their undo treat
  that kept text like an open editor's: edits go into it, never to disk.
- **Undo goes through a shown editor.** If a file written by a refactoring has been
  opened since, undo restores it in the editor and saves, so editor and disk agree.

## Consequences

- Keeping hidden editors mounted was rejected: memory grows with every tab (principle
  2). Kept text lives only in the client; a page reload drops it, as it already did.
- Unticking some edits can leave code that does not compile (a rename applied to some
  callers only). That is the person's choice, as in IntelliJ; the counts show it.
- Server warnings for a refactoring (for example usages it could not change) have no
  source yet; the row in the mock waits for change signature and move.
- Files changed outside the app (git, other tools) are not announced to the language
  server; JDT LS then refuses with "out of sync". A file watcher is needed.
