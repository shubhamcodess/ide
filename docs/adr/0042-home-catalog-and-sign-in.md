# ADR-0042: Home, catalog, first run and the GitHub sign-in

- Status: Accepted
- Date: 2026-12-20
- Decision: D-136

## Context

U3 needs screens over commands that existed (`workspace.*`, `catalog.*`,
`repo.*`, `worktree.*`). Open questions: how a workspace of the daemon maps to
one in the window, how people sign in without a registered OAuth application
(the product has no name yet, so no device-code client), and what to show for
a plain folder of repositories, which is how the app is used so far.

## Decision

- A workspace of the daemon is opened on its worktree folder
  (`workspace.create` makes it, `workspace.list` gives it as `root`), so files,
  search, usages across repositories and language servers work unchanged. The
  window's workspace keeps its id (`space`).
- `repo.scan {path}` answers for a plain folder in the shape of
  `repo.dashboard`: checkouts up to two levels down, at most 200, eight
  `git status` at a time. Home shows both kinds in one list.
- Sign-in: the GitHub CLI's token, taken only when the person presses the
  button (`catalog.source.from_cli`), or a pasted token. Both go straight to
  the OS keychain and are never returned, logged or recorded. The device-code
  flow waits for a registered application.
- The catalog is filtered in the window (the whole list, at most 5,000, is in
  memory); repositories are ticked and opened together, three at a time. A
  branch already checked out in another workspace is a choice on its row.
- First run is one page (keys, theme, Java found, memory on small machines) and
  then the code; it comes once and stays available as *Set up*.

## Consequences

- Linking a worktree of another workspace (`mode: "link"`) is not offered: it
  lives outside the workspace's folder. *Go there* opens that workspace instead.
- Tests that sign in write to the real keychain unless the kernel is built
  without `os-keychain` (a feature of `core-kernel`, not of `daemon`).
