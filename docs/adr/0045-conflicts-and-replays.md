# ADR-0045: Solving conflicts and trying a rebase beforehand

- Status: Accepted
- Date: 2026-12-22
- Decision: D-151 to D-153

## Context

U4b needs a three-way conflict editor, a rebase whose result is seen before it
runs, and remembered answers. Git's own conflict marks lose what was before,
join changes loosely and cannot be aligned beside the two sides. The installed
Git may be older than 2.40, whose `merge-tree` cannot take a base from the
caller. A preview must not touch the working tree, the index or any ref.

## Decision

- The editor merges the three stages itself, by lines (`editor/lineDiff.ts`,
  `editor/merge3.ts`): anchors on lines that occur once, exact in between.
  What one side changed is taken; changes that touch are a clash, as in Git;
  nothing is merged on a guess. Git stays the judge of which files clash, and
  `git.resolve` writes the file only if it is still as it was read.
- "Mine" is always the person's own work. In a rebase that is what Git calls
  "theirs"; `git.conflicts` says which side is whose.
- `git.rebase.preview` replays the plan with `git merge-tree --write-tree` on
  commits written to a scratch object directory, which is deleted. What comes
  after a clash is marked as not certain.
- `rerere` is switched on per command for merges, rebases, cherry-picks and
  reverts, unless the person has configured it. A remembered answer is shown
  and confirmed, never committed unseen, and can be forgotten.

## Consequences

- No new dependency. The line comparison is ours to maintain; it is tested on
  made-up files and on 50,000 lines.
- Before Git 2.38 there is no preview, and the page says so.
- Answers are kept in the repository's `.git/rr-cache`, where Git's own
  commands find them too.
