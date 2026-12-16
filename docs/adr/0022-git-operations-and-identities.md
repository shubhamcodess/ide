# ADR-0022: Git operations, identities and undo

- Status: Accepted
- Date: 2026-12-16
- Principles: safe by default; the ledger is the memory; the user's global
  config is not ours to change

## Context
Phase 4 asks for the full git feature set of §9.1 with its safety rules, an
identity store whose rules pick the right name and email per worktree
(§9.2), and two exit checks for the backend: a commit made as the wrong
identity is blocked with a one-click fix, and interactive rebase with
conflict resolution works end to end. The Git panel itself is UI and waits
for the UI stage. The commands below are what it will call.

Developers in the target setting juggle a work identity, sometimes a
client's, and a personal one, across 100+ repositories checked out as
worktrees of shared bare stores (ADR-0008). Mixing them up leaks a personal
address into company history, and the usual fix (rewriting already-pushed
history) is risky.

## Decision
- **One built-in module, `dev.core.git` (crate `mod-git`), 48 `git.*`
  commands.** It drives the git CLI through `core-git` on blocking threads,
  one operation per worktree at a time. Reads (`status`, `diff`, `log` with
  graph lanes, `show`, `blame`, `branches`, `tags`, `stashes`,
  `submodules`, `conflicts`, `state`) return structured JSON. Diffs come
  back as files, hunks and lines with old and new numbers.
- **Hunks and lines.** `git.stage`, `git.unstage` and `git.discard` take
  whole paths or a selection of hunks and lines. The module builds a partial
  patch from the parsed diff and applies it with `git apply --recount`
  (`--cached`, `--reverse` as needed). An unselected removed line becomes
  context and an unselected added line is dropped (the reverse for
  unstaging), so any subset applies cleanly.
- **Safety rules.** There is no plain `--force` anywhere. Push uses
  `--force-with-lease=<branch>:<sha>` against the remote-tracking SHA last
  seen. Every destructive operation (discard, branch delete, force push,
  stash drop, amend of a pushed commit, abort) first answers
  `{ "confirm_required": true, ... }` with exactly what would be lost:
  commits on no other branch, remote commits a force push replaces, stashed
  files, changed paths. It runs only when asked again with `confirm: true`.
- **Ledger and undo.** Every operation that moves a ref, the stash or files
  is recorded as a `git.*` event with `before`, `after`, a one-line
  `summary` and, where git allows, an `undo` recipe: reset (soft for commits
  and amends, `--keep` otherwise, and only while HEAD is still where the
  operation left it), restore a deleted branch or tag at its SHA, rename
  back, re-store a dropped stash commit, or write back discarded file
  contents (kept as blobs, and only if the file still has the content the
  operation left). `git.undo { seq }` runs the recipe and records
  `git.undone`. Index-only changes (stage, unstage) are not recorded: they
  change no history and the index is visible anyway.
- **Stops.** Merge, rebase, cherry-pick and revert that stop on conflicts
  leave a small marker in the git dir with the operation and the SHA before
  it, so `git.continue` records the finished operation with a correct undo.
  `git.resolve` takes merged text, or takes ours, theirs or base for a path
  (including the delete side). `git.abort` previews what is thrown away.
  Committing inside a stopped rebase (an `edit` step) is allowed and is
  undone with the rebase, not on its own.
- **Interactive rebase without an editor.** `git.rebase` takes a todo of
  pick, reword (with message), edit, squash, fixup and drop. Every commit in
  the range must appear exactly once and merges are refused, so nothing is
  dropped by leaving it out. The todo is handed to git through
  `GIT_SEQUENCE_EDITOR`, reword and squash messages through `exec git commit
  --amend -F <file>` lines, so git never opens an editor.
- **Identities.** An identity is a name, an email, an optional signing key
  (SSH, GPG or x509) and an optional credential reference (`git/...` or
  `catalog/...` in the keychain). Rules map a scope to an identity:
  repository (`owner/name` or bare name), service group, org (owner, or
  `host/owner`), host, and `*` for every host. The most specific wins, in
  that order. An identity applied to a worktree by hand pins it and beats
  the rules.
- **Applied per worktree, never global.** Applying sets
  `extensions.worktreeConfig` (moving `core.bare` and `core.worktree` to
  the shared config first, as git's docs require) and writes `user.name`,
  `user.email` and the signing settings with `git config --worktree`. Two
  worktrees of one bare store can carry two identities. The user's global
  config is only read.
- **Guard rails.** Before commit, amend, merge, rebase, cherry-pick, revert
  and push, the module compares the worktree's effective identity with the
  expected one. A mismatch, or no identity where a rule applies, answers
  `{ "blocked": { ... }, "fix": { "command": "git.identity.apply", "params":
  { ... } } }`: the one-click fix. Push also checks unpushed commits: any
  authored under one of the user's *other* known emails blocks the push with
  `git.identity.rewrite` as the fix, which re-authors those commits through
  a rebase with `exec git commit --amend --reset-author`. Commits by other
  people (a cherry-picked colleague's commit) never block.
- **Credentials.** Fetch, pull and push use the identity's credential, or
  the catalog token of the store's source, passed to git as an HTTP header
  through environment-only config (`GIT_CONFIG_*`); tokens never touch the
  config files or the command line.

## Consequences
- The Git panel and the AI git window (§15.6) can call these commands as
  they are; the preview answers are the "see each step before it runs".
- Undo is only offered when it is safe; after other work moves HEAD the
  answer says why it cannot run.
- Not verified yet: macOS and Windows (CI paused; Windows quoting of the
  sequence-editor command is the main risk), GPG and x509 signing (SSH
  signing is tested), real GitHub remotes and tokens, corporate proxies.
