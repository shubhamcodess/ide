# ADR-0114: The shelf is Git commits under a ref of its own

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0086 (local history as built) and ADR-0113 (news from the server)

## Context

People put work aside in two ways: Git's stash, and the shelf they know from
IntelliJ, which takes chosen files under a name and gives them back one by one.
The app had stashes behind a list, local history behind a menu, and no shelf.
IntelliJ keeps a shelf as patch files. A patch fails when the lines around it
moved, and a file of its own can be lost with the project's settings.

Git's own `stash push -- <paths>` also puts what is ticked in *other* files into
the stash, so that bringing it back touches files nobody chose.

## Decision

**What a shelf is.** A commit made like a stash's, from an index of its own, with
the chosen files as they are on disk (a ticked part of a file is not told apart).
It lies under `refs/shelf/open/<time>`. Git does not throw it away, an ordinary
push does not send it, and the log of everything leaves it out. Every worktree of
the repository sees it.

**Putting aside.** The commit and its ref are written first; only then do the files
go back to the last commit and new files go. What cannot be put aside (files in
conflict, a repository inside) is refused before anything changes. A stash of
chosen files is made the same way and handed to Git's stash.

**Bringing back** is Git's three-way merge. Uncommitted work in the same file is
never written over: it is refused with the reason. What clashes is marked in the
files, and the shelf stays. Some files can come alone; the rest stay. New files
come back unticked, as they were.

**Nothing is lost at once.** What was brought back or removed lies under
`refs/shelf/done` for 30 days and can go on the shelf again. Putting aside and
removing can be undone.

**Where.** The Git panel has four parts: *Commit*, *Shelf*, *Stash* and *Local
history* (of the open file or of the project). The first keeps what was typed while
another is looked at. The same actions are on a changed file, a file in the tree, a
project's menu, the Git menu and in the commands.

## Consequences

- `git.kept` reads shelves and stashes in a few runs of Git, only while its part is
  open. A stash is named by its commit too, so that a list that moved meanwhile
  never brings back or deletes the wrong one.
- `git push --mirror` would send shelves, as it sends every ref.
- IntelliJ's own shelves are not read.
