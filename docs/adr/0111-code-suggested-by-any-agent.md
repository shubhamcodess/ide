# ADR-0111: Code at the cursor, suggested by any agent

- Status: accepted
- Date: 2026-12-27
- Takes the place of the part of ADR-0027 that gives completions to Copilot alone; the rest of it stands
- Builds on ADR-0110 (the quickest model), ADR-0099 (what an account offers)

## Context

The person uses Copilot, Claude Code or Codex and wants code suggested ahead of
the cursor from whichever it is. Only Copilot has a program made for that. The
others answer questions in a session, which takes longer and counts against the
plan of the person. Editing must not get slower for it.

What the makers say (read on 2026-12-27): Copilot's language server is meant for
completions in any editor. Claude Code may be used through its unmodified program
with one's own sign-in, meant for ordinary use by a person; its terms do not speak
of requests that typing sets off. Codex allows its server in local and open-source
programs; it does not speak of that either.

## Decision

**One command, two sources.** `ai.suggest` takes the text and the cursor and gives
the text to put there. For a Copilot account with the language server on the
computer it asks that program. For every other account it asks the agent's own
program in a session of its own.

**By a key first.** Without a setting, only Copilot's language server suggests by
itself. Any other agent is asked with a key. *By itself, after a pause* can be
switched on; the setting says that each question counts against the plan and that
the terms are the person's to read. An organisation can lock it.

**A session is kept ready.** After each answer the next session is opened, with the
quickest model of the account (ADR-0110), and used for one question only, so no
older code is in it. It is given up after five minutes. Before the first question
nothing is started in key mode. For Claude Code the session has a short text of our
own as its beginning, no tools, no servers and low effort. For the others that text
goes before the question. All sessions are read-only.

**The newest question wins.** A newer one ends the older one, and so does moving
the cursor away. Typing just what was suggested keeps the suggestion.

**Little is sent.** Some 6,000 characters before the cursor, 2,000 behind it and
the first lines of the file. Files of keys and passwords are never sent, not even
by the key. The ledger is told who, which file and how many lines were taken, never
the code. Copilot's language server gets the open file, as it is made to.

**Speed is measured, not promised.** Settings show the middle time of the last
answers of each account, and advise the key where it is over three seconds.

## Measured

Debug build, the real program of Claude Code against a made-up model that answers
at once: 0.6 to 0.7 s for the first question, 0.07 to 0.2 s with a session ready.
That is our part and the agent's program; the time of a real model comes on top and
is not measured yet.

## Consequences

- One program of the agent stays in memory while suggestions are used; it stops
  when it is idle, as before.
- An agent's answer is text, so it is cleaned: only what stands between the marks
  is taken, and what is before or behind the cursor already is dropped.
- Copilot and Codex over ACP send their own beginnings and tools with each question,
  so they cost more there than Claude Code does.
