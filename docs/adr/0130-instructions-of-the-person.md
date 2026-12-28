# 0130. Instructions of the person, told once and only to whom they are for

Status: accepted, 2026-12-28. Builds on ADR-0027 (layers of instructions), ADR-0118 (skills) and ADR-0129 (for whom).

## Why

Instructions came only from files of the organisation, the workspace and the project. One's own were kept apart in
each agent, a change counted only for new sessions, and an agent that reads `AGENTS.md` by itself got it twice.

## What

- **One's own are Markdown files** in `<settings>/instructions/own/`, one for each, with a head: `title`, `on`,
  `agents`, `projects`, `files`. A file without a head counts for everyone, under its name. They can be written by
  hand, copied and put under Git. A head that cannot be read is for nobody, and the page says why. Files of the
  organisation may have the same head; there a mistake is told to all, so that it never takes a rule away.
- **A new layer** between organisation and workspace. The nearer heading still counts and a locked one is still kept.
  When two layers say something different under one heading, the page names both.
- **Each agent gets its own whole**, by the rule of ADR-0129. `files` (such as `*.kt`) is said in words with the
  instruction: an agent chooses its files as it goes, so we cannot do it before.
- **Not told twice.** Which agent reads which file of the folder it works in is a table, from the makers' pages (read
  2026-12-28): Codex and Bob `AGENTS.md`; Copilot that, `CLAUDE.md` and `.github/copilot-instructions.md`; Claude Code
  `CLAUDE.md`. Newer versions of Claude Code read `AGENTS.md` when there is no `CLAUDE.md`; as we cannot be sure of
  the version, it is told, unless `CLAUDE.md` takes it in with `@AGENTS.md`. Unsure means told: twice is better than
  never. When such a file breaks a heading that the organisation locked, the agent is told that those words do not
  count. The files of the other projects of a session are told, each for its own folder.
- **A change counts from the next message.** The whole is put together before each message and sent when it is not
  what this session was told last; when nothing is left, that is said too. What was sent is kept with the session and
  shown on the page as *This session*.
- **An agent may write one** with `instruction_write`, only through a question that shows all of it. Without a title
  it is a whole `AGENTS.md`; with one, a section in it or one of the person's own.
- **Where something new goes is the person's choice** in that question, for skills too: *For me, everywhere*, *For me,
  only in this project*, *Into the project, shared*. What an agent understood stands first and no more. For whom a
  skill is that came so, is kept beside the sums the person agreed to; the settings go before it.
- *Settings, Instructions* holds rules only: whether one's own count, whether files of projects are read, and how much
  room it takes. The instructions are on the page with the agents. The same split now holds for skills: what is
  always on or for some only is a filter of their page.

## Limits

Switching off *Files of projects* stops our telling, not an agent that reads its file by itself. A session of before
this change is told again only when it is compacted or started anew.
