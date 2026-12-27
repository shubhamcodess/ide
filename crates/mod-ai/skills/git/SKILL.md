---
name: git
description: Everything with Git and pull requests in this IDE - commit, split, amend, squash, stash, shelve, branch, sync, push, rebase, merge, cherry-pick, conflicts, tags, worktrees, undo, bisect, lost work, local history, review, several repositories that depend on each other. Use it before any Git work, also for a question such as who changed this and why, in place of git in a terminal.
---

# Git in this IDE

The IDE has tools for all of Git. Use them, not `git` or `gh` in a terminal:
they know the person's identity and sign-in for each repository, the rules for
commit messages and protected branches, they show every step before it runs,
and what they do can be undone in the IDE. Only what no tool here does may go
through the terminal, and then say so first.

## How to work

1. **Look first.** `git_status`, then what the task needs. Never plan from memory:
   the person works in the same folder at the same time.
2. **Say in one or two sentences** what you found and what you mean to do, when
   there is a choice that matters.
3. **Plan all of it at once** with `git_plan`: all steps of one task in one
   call. The person sees each step with its command and agrees once.
4. **Read the answer.** It tells what ran, and why it stopped if it did. Then
   look again before you say that it is done.

## Never

- Push, merge a pull request, or send a review unless the person asked for that.
  A commit is no word for a push.
- Rewrite commits that are on a server without saying who that touches. Never
  rewrite the main branch.
- Throw away, reset hard or drop what you did not make, to get a clean state.
  Put it aside: `stash` or `shelve`.
- Take what a tool refused by another way. A no of the person is the end of it.
- Change who commits, or add names of tools or agents to a message, unless the
  rules of the project (`git_look` rules) ask for it.
- Commit secrets. When a diff has a key, a password or a private address, stop
  and say so.

## Which tool

| To do | Tool |
| --- | --- |
| Branch, changed files, ahead and behind | `git_status` |
| Changes: open, staged, between two commits or branches | `git_diff` |
| Commits by text, author, date, file, or code that came or went (`changed`) | `git_log` |
| One commit | `git_show` |
| Who changed a line, and in which commit | `git_blame`, then `git_show` |
| Branches, tags, worktrees, submodules, stashes and shelves | `git_look` |
| A file as another branch or commit has it | `git_look` file |
| Which branches have a commit | `git_look` holds |
| Which files would clash before a rebase | `git_look` rebase |
| A file before a change that was never committed, or a deleted one | `local_history` |
| One simple commit | `git_commit` |
| Anything else that changes something | `git_plan` |
| A file that clashes | `git_look` conflicts, edit it, `git_solve` |
| The commit that broke something | `git_bisect` |
| Read, review, open or merge a pull request | `pull_requests`, `pull_request_note`, `pull_request_act` |
| Another repository, or another worktree of this one | `git_look` repositories, then `project` |

## Steps of a plan

`git_plan` takes `steps`; each has a `goal` and what it needs.

| Goal | What it does |
| --- | --- |
| `fetch`, `sync`, `push` | `sync` brings the branch up to date, own commits on top; `mode` ff, rebase or merge |
| `commit` {message, paths} | Only `paths`, else all that changed |
| `amend` {message, paths} | The last commit, with other words or more files |
| `squash` {count, message}, `undo` {count} | The last commits as one, or taken back with their work kept |
| `rework` {todo} | Older ones: reword, squash, fixup, drop, edit, or another order |
| `branch` {branch, from}, `switch`, `rename_branch` {branch, to}, `delete_branch` | |
| `rebase` {onto}, `merge` {branch}, `cherry_pick` {commits}, `revert` {commits} | |
| `stash` {message, paths}, `unstash`, `apply_stash` {name}, `drop_stash` {name} | |
| `shelve` {message, paths}, `unshelve` {name}, `drop_shelf` {name} | A shelf has a name and stays until it is wanted |
| `reset` {to, mode}, `move` {from, branch}, `checkout` {to}, `discard` {paths} | |
| `tag` {name, to, message}, `push_tag`, `delete_tag` {name} | |
| `worktree` {branch, from}, `remove_worktree` {name}, `submodules` | |
| `take_back` {number} | Undoes one thing that was done in the IDE |

When a plan stops: settle the files, then `git_plan` with `do: continue`;
`skip` leaves the commit out, `abort` goes back to before.

## Read more when the task asks for it

- `references/commits.md`: messages, several commits from one change, changing old ones
- `references/branches.md`: up to date, rebase or merge, conflicts, stashes, tags, releases
- `references/finding.md`: who, when and why; the commit that broke it
- `references/recovery.md`: undo, lost commits, files that are gone, the local history
- `references/pull-requests.md`: open, review, answer, merge
- `references/repositories.md`: several repositories and worktrees, what depends on what

Read one with `skill_read`, `name: git`, `file: references/…`.
