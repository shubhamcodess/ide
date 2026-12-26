# ADR-0105: Where an agent is, following it, and commit messages by an agent

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0028 (commit rules, drafts), ADR-0095 (agents beside the code)
  and ADR-0099 (sessions).

## Context

An agent changes files while the person works in others. One should see where it
is without reading its steps, go along with it when one wishes, and never lose
the own place or the keys to it. `ai.commit.draft` could ask an agent for a title
only, could not be stopped, and had no place in the window.

## Decision

**The place comes from the steps.** ACP tells files and lines with each step, and
the text of an edit. The session keeps the last one as `spot` (path, line, first
changed line, kind, still going on) and sends it with its news. It is not stored,
and it goes with the end of the turn or a step that failed. An edit is found by its
text in the file as it is now; when it is not there yet, nothing is shown.

**The editor shows it** in a layer of its own: a cursor, a tinted line and the name
of the account, which opens the session. Files that are not open cost nothing.

**Following** opens the file and scrolls to the place. It does not focus, does not
move the person's cursor and leaves no trace in Back. A click elsewhere, or scrolling
or typing in the code, ends it until the next turn or the button in the session.

**Commit messages** are asked for in a session that only reads, gets no tools and is
forgotten. The agent sees the staged change (24 KB at most), the branch, the last
titles, what the person began and wishes from the settings. Of keys, password files
and generated files only the name goes along. The answer is a title and up to eight
lines; lines that credit a program are taken out, since the rules decide on
trailers. The commit rules fill and check the message as before. `ai.commit.stop`
ends it. If the agent fails, the rules' own draft is used and the reason is told.

Settings, each lockable: `ai.commit.agent` (an account, empty for the usual one,
`rules` for none; locked, no other can be asked), `ai.commit.model`,
`ai.commit.body`, `ai.commit.words`, `ui.agents.cursor`, `ui.agents.follow`.

## Consequences

- An agent that tells no files with its steps has no place.
- Names of files are a guess at what is secret: a key pasted into an ordinary file
  goes along, as it would with any session.
- A message costs a short request of the account.
