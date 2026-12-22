# ADR-0048: What is on screen follows the disk

- Status: Accepted
- Date: 2026-12-22
- Principles: 3 (correct before clever), 9 (seamless product feel)
- Builds on: ADR-0046 (reads refresh in place), ADR-0047

## Context

The tree and the open editors read the disk again after an action made in the
app and when the window got the focus. A change made while the window had the
focus (the app's own terminal, Git, a build, another program) stayed unseen. An
older answer that came late could also put back an old list. After a rename the
tree waited until the language server had been told, which may take long.

## Decision

- **`file.changed`** (module `mod-editor`): the interface sends the folders and
  files on screen with the mark each had when read (time and size; a folder's
  time changes when something in it is made, renamed or deleted). The command
  answers when one differs, or after its waiting time. It looks every 300 ms.
- **Only what is shown**: open folders in open folders, and open editors. Closed
  folders are read again when opened. A hidden window asks nothing.
- **One question per workspace folder**, shared by the tree and all editors.
- A list that is the same is left alone, the selection stays on its file, a
  renamed folder stays open, and a late answer never replaces a newer one.
- An editor with unsaved text keeps its text.
- After a rename, tree and tabs follow first; language servers are told after.

## Alternatives

- *A recursive file watcher.* The index has one for its own use, but it covers
  whole repositories, build output included, and Linux needs a watch for every
  folder. Asking about what is on screen has the same cost in any repository and
  works on network and WSL folders, where watchers often say nothing.

## Consequences

- A few hundred metadata lookups about three times a second while visible.
- A file system with coarse times can hide two changes within one tick; the next
  change, the focus or opening the folder shows them.
