# ADR-0058: The review copy of a pull request

- Status: Accepted
- Date: 2026-12-23
- Decision: D-192
- Details: ADR-0044 (review worktrees), ADR-0043 (trusted folders)

## Context

ADR-0044 decided that a pull request is reviewed in its own worktree. It left
open where what is known about the review lives, how it is opened on screen,
and how somebody else's code is kept from running or from taking the person's
own files with it.

## Decision

- **A folder like any other.** The copy is a linked worktree,
  `<repo>.worktrees/pr-<n>`, at the fetched head with no branch, opened as its
  own workspace. Tree, editor, code help, search and terminal work there with
  no second version of them.
- **One record**, `review.json` in the worktree's own git directory: number,
  where it left its base, the head, ticks, copied settings. It goes with the
  worktree and no file tree shows it. `mod-git` owns it (`git.review.*`).
- **Changes are compared with where the pull request left its base**: in the
  tree, in Split and Unified, and as marks in the ordinary editor, which is
  the third view (*Whole file*).
- **A tick is for one content.** It stores the blob that was seen, so a newer
  commit that changes the file drops it without any bookkeeping.
- **Newer commits are moved to with a plain checkout.** Git carries
  uncommitted text over or refuses; commits made in the copy also stop it.
- **Nothing runs by itself.** A review copy counts as trusted only when it is
  listed itself: a trusted folder around it does not count, and the daemon
  checks that. No Git hook runs when the copy is made or moved. Trust is taken
  back when newer commits change files that decide what runs, and on removal.
- **Settings come by choice**, only files Git does not track, never written
  over what is there and never through a link the pull request brought.
- **Removal keeps what is the person's**: uncommitted text, commits on no
  branch and settings of their own that Git ignores all stop it, also when
  asked from the worktree list.

## Alternatives

- A screen of its own with its own tree and viewer: a second, weaker editor
  and no code intelligence or terminal.
- Keeping review state in the ledger or settings: it would outlive the folder.

## Consequences

- Two reviews of one repository are two folders and two workspaces.
- Trust is dropped on newer build files only when the app moves the copy; a
  checkout typed in a terminal keeps it.
- Build output and other ignored files are removed with the copy.
