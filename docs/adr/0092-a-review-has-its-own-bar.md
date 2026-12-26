# ADR-0092: A review has its own bar, and one comment can go out alone

- Status: accepted
- Date: 2026-12-26
- Builds on ADR-0058 (review copies) and ADR-0059 (threads and drafts)

## Context

A review opens as a folder of its own, a linked worktree, so that the person's
work is not touched. In use, three things were hard to find: how to finish the
review, how to get back to the project one came from, and how to comment on a
line without a right-click. Running the pull request meant making its run
settings anew. The list of pull requests asked the server about every
repository of the organisation each time it was opened.

## Decision

- While the open folder is a review, a bar stands under the top bar: back to
  where one came from, the title, how many files are viewed, **Set up to run…**
  and **Finish review**. The two open as sheets under their buttons, from any
  file. The workspace remembers what it was opened from; without that, the
  repository's own folder is used (`home` in `git.review.get`).
- Each line under the mouse shows a **+**; dragging it covers several lines. A
  box offers *Comment now* and *Start a review* (then *Add to review*).
- One comment or reply is sent alone through the same path as a review, with
  `only: [ids]` in `pulls.review.plan` and `pulls.review.send`. The summary and
  the other drafts go on waiting. An attempt whose answer got lost now remembers
  which drafts were in it, so that a later one is never taken for it and nothing
  is sent twice.
- *Set up to run* copies run settings of another folder of the same repository,
  with their paths moved, next to the local files Git leaves out. What holds
  secrets is marked, and not ticked when the pull request comes from a fork.
  Secrets are referred to, never copied. Removing the copy removes its run
  settings; it is refused while one of them runs.
- The list of pull requests asks only for the repository one works in; others
  when they are chosen, all of them only on *All repositories*. What was read
  less than three minutes ago is not asked for again unless the person says so.
- Split, Unified and Whole file share one bar over the file.

## Consequences

- Fewer requests on the person's token; counts of other repositories are those
  read last.
- A copied run setting keeps fixed ports: the own application and the review
  cannot run on one port at once.
