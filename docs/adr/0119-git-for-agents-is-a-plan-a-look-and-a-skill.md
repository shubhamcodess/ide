# ADR-0119: Git for agents is a plan, a look and a skill

- Status: accepted
- Date: 2026-12-28
- Builds on: ADR-0101 (tools for agents), ADR-0106 (a plan for Git from goals), ADR-0118 (skills)

## Context

Agents could look at Git, commit and push. For all else they used `git` in a
terminal, which knows nothing of the person's identity for a repository, of
protected branches, of the rules for messages, or of a way back. *Ask Git* knew
all that, but was a panel of its own beside the talk.

## Decision

1. **One tool changes, by a plan.** `git_plan` takes goals, not commands. The
   recipes of ADR-0106 turn them into steps; they now cover all that the Git
   module does (amend, rework of older commits, reset, move, tags, shelves,
   stashes, worktrees, taking back what was done). The question shows each step
   with its command. One yes runs all of it. What turns up on the way and would
   lose something is asked again. A conflict comes back to the agent with the
   files and the way on.
2. **One tool looks** (`git_look`) at what the plain ones do not show.
   `git_solve`, `git_bisect`, `local_history` and `local_history_restore` stand
   beside it.
3. **Pull requests:** a review is written into the person's own drafts and
   waits (`pull_request_note`). What others see goes through
   `pull_request_act`, which reads all it needs first, so the question holds
   every word that is sent.
4. **Reach.** Another worktree of a repository of the session is the same
   repository and may be read. Another repository of the workspace, or one
   beside it with the same owner on the same server, is read after one question
   for the session. Everything else stays out. Only a plan may change one, and
   its question names the repository.
5. **The skill `git` comes with the app** and says when to take which tool. It
   stands last: a project's or one's own of the same name goes first. It can be
   switched off, and needs no yes, as it has no programs. It is not what keeps
   history safe: that is in the tools.
6. *Ask Git* begins a session with this skill. Without an agent, or with skills
   switched off, it opens the panel for plain words as before; that stays under
   its own command.

## Consequences

- The text about all tools grew from 40,000 to about 51,000 characters. It is
  the largest group; an account can be left without it in *Settings*.
- A step takes whole files. Two changes in one file are one commit.
- Cloning, remotes and identities stay with the person.
