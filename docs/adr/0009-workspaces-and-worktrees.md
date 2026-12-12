# ADR-0009: Workspaces, catalog and worktrees module

- Status: Accepted
- Date: 2026-12-12
- Principles: 1 (never lose work), 3 (rebuildable), 4 (modular), 2 (lean)

## Context
Phase 1 (northstar §8): workspaces, a catalog of remote repositories, bare
stores shared by all workspaces, worktrees, service groups, a dashboard,
safe removal with ghost refs, drift checks and restore.

## Decision
- **One built-in module** (`mod-workspaces`) on the public plugin contract
  (API 1.1). All changes are `workspace.*` / `catalog.*` ledger events; state
  is two projections (`workspace_*`, `catalog_*`). Other API clients cannot
  write event types a module owns.
- **Catalog** metadata is a disposable cache file per source
  (`cache/catalog/<source>.json`) refreshed with ETags. Only sources (API
  base, never the token), pins and tags go to the ledger. Tokens live in
  the OS keychain under `catalog/<source>`. HTTPS uses the OS TLS stack
  (`native-tls`) so corporate CAs work.
- **Layout**: bare stores at `repos/<host>/<owner>/<name>.git`; worktrees at
  `ws/<workspace>/<repo>/<branch-slug>/`, root overridable per workspace
  with the `worktree_root` setting.
- **Decision flow** follows §8.3. When a branch is already checked out in
  another workspace the caller chooses `link` (same folder, shown in both)
  or `new`. Git allows a branch in one worktree only, so `new` creates
  `<branch>-<workspace>` tracking the same upstream.
- **Removal** is refused while a worktree has uncommitted changes or
  unpushed commits unless the caller picks `push`, `stash` (changes saved
  to `refs/safe/<ws>/<branch>/<time>`, kept by git GC) or `discard` (needs
  the branch name typed as confirmation). Local branches are never deleted,
  so commits stay reachable. A ghost ref records repo, branch, last SHA,
  upstream, pushed state, ticket key and notes.
- **Drift** is checked with `ls-remote` (unchanged / moved / merged /
  deleted); it fetches only when a branch vanished, to tell merged from
  deleted. Drift results are kept in memory (derived, §6.1).
- **Restore** modes: `remote` (branch as it is now), `remembered` (new
  branch at the last local commit), `base` (new branch from the default).
- A bare store found on disk but missing from state is adopted (fetched and
  recorded) instead of cloned again.

## Consequences
- Paths in events are absolute; moving the data folder or importing on a
  new machine needs a path-rewrite step (export/import, §6.5).
- Not yet: adopting worktrees created outside the IDE, economy-mode pause
  of background refresh, rate-limit scheduling across many sources, other
  git hosts (catalog provider plugins).
