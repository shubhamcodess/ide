# ADR-0037: Local history (versions of every file, independent of Git)

- Status: Proposed (design agreed with the product owner on 2026-12-19; built at a later stage)
- Date: 2026-12-19
- Principles: 1 (never lose the user's work), 2 (lean by default), 3 (correct before clever)

## Context

Principle 1 says the user's work is sacred, but Git only keeps what was committed, and
the editor's undo dies with the tab. IntelliJ users rely on local history to get back what
an edit, a refactoring, a checkout or a script destroyed. The product owner asked for more
than a parity feature: every change kept, restorable at any scale, cheap on disk and memory,
retrieved fast, and portable to another machine.

## Decision

**What is captured.** A version of a file is recorded, without asking, on:
- every save;
- every change the app makes: a refactoring, replace in files, generate, format, a restore;
  all files of one action share an *action id*, so the action restores as one;
- unsaved editor text after 30 s idle (crash or closed tab loses nothing);
- outside changes the watcher sees (checkout, pull, rebase, scripts, other editors);
- the last version before a delete, rename or overwrite;
- a *label* the person puts on a point ("before upgrade").

**Storage: content-addressed, chunked, compressed.**
- One store per machine in the data directory (`history/`), never in a worktree.
- Content is cut into chunks at content-defined boundaries (a gear-hash chunker of our
  own, average 16 KiB, files under 64 KiB are one chunk), so an edit in a large file adds
  only the chunks around it. Chunks are keyed by SHA-256 and stored once, across files,
  branches, worktrees and repositories.
- Chunks are compressed with zstd (level 3; source code shrinks 4 to 6 times) and written
  into append-only pack files of up to 64 MiB, so the store is a few large files, not
  millions of small ones.
- An SQLite index (`lh_versions`: root, path, time, cause, action, label, size, chunk list
  hash; `lh_chunks`: hash, pack, offset, length) answers every query; the timeline of a
  file or folder is one indexed read.
- Crash safety: chunks are written and synced before the index row that points at them;
  every chunk is checked against its hash when read; a pack with a torn tail is cut back
  to its last good chunk on start.

**Footprint.**
- Recording is off the UI and off the request path: a background writer, batched, with
  a budget of 5 ms per typical file; reading a file to record reuses text the daemon
  already holds.
- Thinning as Time Machine: everything for 7 days, then the last version per hour for
  30 days, then per day for 6 months; labels and the versions of labelled actions are
  kept until removed.
- A size cap (default the smaller of 1 GiB and 2% of the disk; a setting): the oldest
  unlabelled versions go first; unreferenced chunks are collected and packs compacted
  when idle.
- Skipped by default: build output, `.git`, `node_modules`, files over 10 MiB, binary
  files; all settings.

**Retrieval and restore.**
- Timeline for a file, a folder, a repository or a workspace, filtered by cause, label or
  time; a version is shown against the current file in the diff viewer.
- Restore a file, a selection of lines (from the diff), a folder or a repository to a
  point in time, deleted files, or every file of one past action; restoring goes through
  the apply step (ADR-0033: open editors take the text, files are written only at the
  version read) and is itself recorded, so a restore can be undone.

**Portability.**
- Export any range (a file, a folder, a repository, a workspace, a time span) as one
  archive: a versioned JSON manifest plus the zstd chunks it needs, in a tar container.
- Import merges into the local store; content addressing makes a repeated import free.
- Files that look like secrets (`.env*`, key and certificate files, matches of the secret
  scanner) are left out of exports unless the person includes them.

**Module and commands.** A new `mod-localhistory` behind the plugin contract, owning its
`lh_*` tables: `localhistory.timeline`, `.version`, `.diff`, `.restore`, `.label`,
`.export`, `.import`, `.stats`, `.settings`. UI: *Show history* in the file, tab and editor
menus; a *Local history* view with the timeline, a diff, restore and labels; *Restore
deleted files* for a folder.

## Consequences

- One new dependency, `zstd` (BSD). Hashing reuses `sha2`; the chunker is ours.
- Disk use is bounded by the cap; memory use is the writer's batch and SQLite's cache.
- The store is per machine; export and import move history between machines.
- Encryption at rest is not planned: the files themselves are on the same disk; exports
  leave secrets out by default.
