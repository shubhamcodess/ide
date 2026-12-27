# 0120. Ask Git is a part of the conversation, not a panel

Status: accepted, 2026-12-28. Supersedes the panel of ADR-0106; its plans and steps stay.

## Why

Since ADR-0119 an agent does everything with Git by a plan the person reads in the session. The
panel *Ask Git* did less of the same in a second place (product owner, 2026-12-28).

## What

- The panel, its command for plain words and its tab are gone. A saved arrangement drops the tab.
- *Ask Git* is in the Git menu of the top bar, behind the dots of a repository, in the menu *Git*,
  in the Git panel and beside an operation that stands half way. It takes the session one is in (a
  new one when there is none), adds the skill for Git to the next message, and says above the box
  that it is ready, with three things to ask. A repository the session does not work in goes along
  by name.
- Is the skill switched off, it says so and leads to it.
- `ai.git.*` stays in the daemon: the tools of agents run on it. Planning from plain words without
  an agent has no screen any more.
