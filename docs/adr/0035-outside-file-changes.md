# ADR-0035: Files changed outside the editor reach the language server and open editors

- Status: Accepted
- Date: 2026-12-18
- Principles: 3 (correct before clever), 2 (lean by default), 9 (seamless product feel)
- Builds on: ADR-0033 (refactoring across files), ADR-0034 (refactoring preview)

## Context

Only the editor's own writes were announced to language servers (`lsp.files_changed`).
A file changed by git, another editor or a code generator stayed stale in Eclipse JDT
LS: its next refactoring failed with "Resource ... is out of sync with file system",
and a new file was missed by rename. Open editors kept showing the old text.

The index module already watches the worktrees it has indexed, but it starts only for
search and navigation, so it cannot be the language server's source of changes. LSP
leaves watching to the client (`workspace/didChangeWatchedFiles`). Modules cannot
subscribe to each other's events, and the only module-to-UI channel is durable ledger
events, which outside changes (every build, every checkout) would flood.

## Decision

- **Each running language server gets a watch on its folder** (`mod-lsp` `watch.rs`,
  `notify-debouncer-mini`, already a dependency). It starts with the server and is
  dropped when the server stops. Batches are debounced (300 ms) and sent as
  `workspace/didChangeWatchedFiles`: a path that exists is "changed" (servers treat
  created alike), a missing one "deleted"; directories are left out.
- **Left out:** `.git`, `node_modules`, `.gradle`, `.idea`, `.svn` anywhere, and the
  build folders `target`, `build`, `out`, `bin` unless inside `src` (a package may be
  called `build`). Paths are matched against the real folder (macOS `/private/var`).
- **The watch does not count as use**: build churn never keeps an idle server alive.
- **Open editors check disk when the window gains focus or becomes visible**, as
  IntelliJ does on frame activation. An editor with no unsaved text takes the disk text
  (outside its undo history) and reopens its document, so a later save does not report
  a conflict. An editor with unsaved text is left alone; a save then reports the
  conflict as before. Hidden tabs read disk when shown again (ADR-0034).

## Consequences

- A worktree that is also indexed is watched twice (index and language server). On
  macOS (FSEvents) this costs little; on Linux it doubles inotify watches for those
  folders. Sharing one watcher needs module-to-module events, which the plugin contract
  does not have yet.
- Missed events (watcher overflow) are logged, not recovered: the server keeps stale
  copies until the files change again or it restarts.
- Open editors refresh on focus, not the moment a file changes; a change made while the
  app has focus (a future built-in terminal) shows on the next focus or tab switch.
