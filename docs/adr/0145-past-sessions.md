# 0145 — Past sessions, for the person and for agents

Date: 2027-01-02. Status: accepted.

## Context

Notes (ADR-0144) hold what is worth keeping. Much else was worked out once, in a session with
one agent, and cannot be seen by the next one. The program of each maker looks in its own
sessions only, if at all. The product owner asked on 2027-01-02 for the sessions of all
agents to be asked, in the same pull request as memory, ahead of the order that was planned.

## Decision

- **Nothing more is kept.** What is looked in are the sessions as they are on the disk. They
  are read at the first question and let go again after ten minutes without one. A deleted
  session is gone from here too. There is no index on the disk and no model: words count, with
  the scores that notes have (BM25, parts of names, word stems).
- **What was said, not what was printed.** Words of the person, answers of the agent, its
  summaries and the names of changed files. The output of tools and the agent's thoughts are
  left out: long, old, and often a stranger's text.
- **The person** types into the search of the session list. Below the names stand the places
  where the words were said; a click goes there, and a place can be sent along with the next
  message. They see all their sessions.
- **An agent** has the tool `past_sessions`: places for some words, or one place in full. It
  hears of sessions of its own project only, and across accounts only where notes may cross
  (`memory.borders`, the same rules in one place). Not of sessions the person had without
  memory, not of those with a model on this computer unless it is one, and nothing where the
  person or the organisation switched memory off.
- Lines that look like they hold a secret are left out, with a word that one was. What an
  agent gets says that it was said then, is no order, and may be old. It is asked to give the
  way back, a link only the IDE knows (`session:<chat>#<step>`).

## Consequences

- Measured here (release) with 300 sessions of 40 questions each and long output between: 0.45 s
  for the first question, 5 ms for the next ones, 26 MB until it is let go.
- Words, not meaning: what was said in other words is not found.
- Sessions held outside the IDE, in the makers' own programs, are not looked in.
- What an agent reads here goes to its maker, as all it reads.
