# 0145 — Past sessions: asked, and gone on with by another agent

Date: 2027-01-02. Status: accepted.

## Context

Notes (ADR-0144) hold what is worth keeping. Much else was worked out once, in a session with
one agent, and cannot be seen by the next one. The program of each maker looks in its own
sessions only, if at all. The product owner asked on 2027-01-02 for the sessions of all
agents to be asked, in the same pull request as memory, ahead of the order that was planned,
and for a session to go on in another agent, for example when a limit is near.

## Decision

- **Nothing more is kept** (D-458). What is looked in are the sessions as they are on the disk. They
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
- **Going on with another agent** (D-459). *Go on with another agent…* in the menu of a session, and a
  button where a limit is near or reached. One chooses the account, those with room first; the
  one at work is stopped. A new session is then ready in the box: its first message carries
  *the work so far*, the person reads it, changes or removes it, and sends it. Nothing is sent
  by itself, and the old session stays as it was.
- **The work so far is made by plain code** (`ai.chat.handover`), not by a model: it has to
  work when the first account has nothing left. What the person asked for and said since, what
  they did not allow, the last list of tasks, the files that changed, the agent's own summary
  if it made one, its last answer, why it broke off; 14,000 letters at most, without secrets.
  For the rest the next agent has `past_sessions`, where its account may look at all. The
  files themselves are as the first one left them, as it works in the same folder.
- It is made when it is wanted and kept only as a part of the new session: a *work* note of
  every session, as U7o planned it, would be one more thing that gets old.
- The next account has to be allowed in all folders of the session. A session without memory
  stays without. Words of a session with a model on this computer leave it when one goes on
  with a maker's agent; the window says so before anything is sent.

## Consequences

- Measured here (release) with 300 sessions of 40 questions each and long output between: 0.45 s
  for the first question, 5 ms for the next ones, 26 MB until it is let go.
- Words, not meaning: what was said in other words is not found.
- Sessions held outside the IDE, in the makers' own programs, are not looked in.
- What an agent reads here goes to its maker, as all it reads.
- The work so far is as good as what was said: a decision that was only in the agent's head
  (its thoughts) is not in it.
- What the first agent knew beyond the words (its own plan files, sub-agents) does not come along.
