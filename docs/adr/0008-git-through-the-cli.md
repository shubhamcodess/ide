# ADR-0008: Git through the command line

- Status: Accepted
- Date: 2026-12-12
- Principles: 1 (never lose work), 6 (enterprise-shaped), 8 (built deliberately)

## Context
Phase 1 needs partial clones, worktrees, fetch/ls-remote and status. Library
bindings (libgit2, gitoxide) lag on partial clone and worktree behaviour,
and enterprise machines already have a configured git (proxies, custom CAs,
credential helpers, SSO-backed hosts).

## Decision
- `core-git` wraps the `git` executable with typed calls; output is parsed
  from porcelain formats (`status --porcelain=v2`, `worktree list
  --porcelain`).
- Bare stores are partial (`--filter=blob:none`), keep remote branches under
  `refs/remotes/origin/*` and start with no local branches, so every local
  branch exists because a worktree asked for it.
- Credentials from the catalog are given to git as an HTTP header through
  `GIT_CONFIG_*` environment variables, never as arguments, and never
  persisted in git config.
- `GIT_TERMINAL_PROMPT=0` and `LC_ALL=C` on every call; calls are blocking
  and run on worker threads.

## Consequences
Requires git ≥ 2.31 on the machine (environment config). Each call is a
process start (a few ms); hot paths must batch. Parsing depends on
porcelain formats, which git keeps stable.
