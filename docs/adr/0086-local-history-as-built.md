# ADR-0086: Local history as built: one database, no pack files; names and types from the servers

Status: accepted (2026-12-26)

Supersedes the *Storage* and *Module and commands* parts of ADR-0037; the rest of it holds.

## Context

ADR-0037 set what local history keeps and how it brings it back, and planned
pack files of our own beside an index. Built now with quick definition, safe
delete and the names and types in the line (northstar §20 U6c part 3).

## Decision

1. **Pieces of content lie in SQLite, not in pack files.** One database of its
   own, `history/index.db` in the data directory. Pieces are compressed blobs
   of a few KB with a count of who uses them, written in one transaction with
   the version that points at them. So there is no torn tail to cut back, no
   pack to compact and no order of syncing to get right. Cutting (content
   defined, whole below 64 KiB), SHA-256 and zstd are as planned.
2. **One thread owns that database.** Others hand it work through a short
   queue. A save does not wait for it. It thins out when nothing came for a
   minute, at most every six hours.
3. **Who tells it.** The editor module tells it of saves, new, deleted and
   moved files, text not saved for 30 s, and files as they are when opened.
   The index module tells it of changes from outside, which its watcher sees
   already. No second watcher runs. The window tells it of texts that a change
   puts into open editors.
4. **An action is a number and a sentence** that the window gives each change
   over several files. All files with that number come back together.
5. **Bringing back is an ordinary change** through `applyEditSet`: checked
   against the text on screen, undone like any other and itself kept.
6. **The size cap is 1 GiB**, a setting, without the share of the disk.
7. **Names of parameters and types come from the language servers**
   (`lsp.inlays`), for the lines in view and after typing rests. The Java server
   says nothing about `var`, so its hover is asked.
8. **Safe delete finds usages first** and deletes only when there are none
   outside of what goes. Otherwise it lists them.

## Consequences

- A file that was changed or deleted outside before the app ever saw it has no
  older version. Deleted files that the index knows by name only cannot come back.
- Texts are kept as UTF-8. A deleted file of another encoding comes back as UTF-8.
- SQLite does not give space back to the disk at once; it is used again first.
- `zstd` is a direct dependency now. It was built already for Kafka.
