# ADR-0023: History, work notes and the daily update

- Status: Accepted
- Date: 2026-12-16
- Principles: the ledger is the memory; local first; no AI needed for the
  basics

## Context
§9.4 asks for a timeline per workspace, repository and ticket, work notes,
and a daily update generated from ledger events, by template when AI is off.
The ledger already holds what happened: git operations with summaries
(ADR-0022), worktrees opened and closed, stores cloned, review notes, test
runs.

## Decision
- **A built-in module, `dev.core.history` (crate `mod-history`), with its
  own projection.** Any event with a `summary` becomes a history line; a few
  well-known events without one get a line written by the projector
  (worktree opened or closed, store cloned, review note, test run finished).
  Identity and rule changes are not work and are left out. A line keeps its
  workspace, module, repository, branch and ticket.
- **Repository for events that name only a worktree** (tests, review notes)
  comes from the projection's own map of worktree to repository, filled
  from worktree and git events, so projections never read each other.
- **Tickets** are keys like `PAY-142` (two to ten upper-case letters or
  digits, a hyphen, one to seven digits, standing alone), taken from the
  event's `ticket`, then the branch name, then the summary. Lower-case
  branch names are not read as tickets, to avoid `release-2024`.
- **Undone work drops out.** When a git operation is undone, its line and
  the undo line are left out of the timeline and the daily update (unless
  `include_undone` is asked for).
- **Commands.** `history.timeline` (filters: workspace, repository,
  ticket, since, until, limit) returns lines and notes, newest first.
  `history.note.add` (kinds `note`, `next`, `blocker`), `history.notes`,
  `history.note.delete`.
- **Daily update.** `history.daily` takes a date and a UTC offset (default
  from `history.utc_offset_minutes`, else 0), gathers that local day's
  lines grouped by repository in the order they were worked on (repeats
  folded with a count) and that day's notes, and fills a template with
  `{date}`, `{done}`, `{notes}`, `{next}`, `{blockers}`. The template comes
  from the request, then the setting `history.daily_template`, then a plain
  default. Placeholders are filled in one pass, so text inside a note is
  never read as a placeholder. The answer has the text and the parts, so an
  AI summary (Phase 6) can start from the same data.

## Consequences
- A restart or a rebuild of `state.db` gives the same history, as with any
  projection.
- AI summaries, ticket systems (open question 3) and "runs" and "Kafka
  actions" in the timeline come with Phases 5 to 7; their events only need
  a `summary` to appear.
