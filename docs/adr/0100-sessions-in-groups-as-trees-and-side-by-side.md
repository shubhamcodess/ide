# ADR-0100: Sessions in groups, as trees, and side by side

- Status: accepted
- Date: 2026-12-26
- Adds to ADR-0096 (sessions), ADR-0098 (one window) and ADR-0099 (branches).

## Context

With many sessions a list by day or project is not enough: people keep what
belongs together, together. A branch looked like any other session and did not
say where it came from. Only one session could be looked at.

## Decision

- **A group is a name on the session** (`ai.chat.group {chats, group}`), kept by
  the daemon with the session, inside its first project. There is no list of
  groups to keep in step: a group is there while it has sessions. Every window
  sees the same groups. By project they stand inside it, else by themselves,
  before the days or agents. A pinned session stays with the pinned ones.
- **A branch has a `parent`**: the field that a session started by another one
  has. It hangs below its parent in the list, wherever that one is, unless it was
  pinned or put in another group. Moving a session takes what hangs on it along.
  When the parent is deleted, its branches stand by themselves.
- **Two sessions side by side**, two at most, in the place of the one. Each has
  its own box. One of them is worked in (the last that had the focus): things
  added from the code, the keys and the status line belong to it. In a window
  without room they stand one below the other. Which are open, and how wide, is
  remembered by the window, not by the daemon.

## Consequences

- An empty group cannot be made first and filled later.
- Branches made before this have no parent and stay at the top level.
- A group is of one project; two projects can have groups of the same name.
