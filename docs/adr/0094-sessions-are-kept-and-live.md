# ADR-0094: Sessions are kept in files, told live, and remember what a file was before

- Status: accepted
- Date: 2026-12-26
- Builds on ADR-0027, ADR-0088 (questions that wait for news); accepts D-099

## Context

A session was a list in memory that went with its process, was read by asking
again and again, and knew no texts before an edit. Agents write files in three
ways: through us, by their own tools, and by commands in a shell.

## Decision

- **A session is a record of ours**, not the agent's: id, title, agent, folder,
  parent, place in the code, times, and steps (said, thought, did, planned,
  asked, ended). It outlives the process. Going on with it uses the agent's
  `session/resume` or `session/load`; an agent that can do neither gets a new
  session with what was said before.
- **Kept in files** (`agents/sessions/<id>`), readable by their owner only, for
  90 days unless set otherwise. Not in the ledger: that is never deleted and a
  transcript must be. The ledger has the facts, as before: who, which tool, which
  file, which answer.
- **News**: `ai.chat.watch` waits up to 8 s for a newer revision and answers with
  what changed since, a few times a second at most.
- **What a file was before** is kept per session and file. In a Git repository
  the state is looked at when a turn begins and after each step that may write,
  so it does not matter how a file was changed; elsewhere from what the agent
  tells. *Keep* moves this text forward, for a block or the whole; *Undo* puts it
  back. A file is done when both are equal.
- What a person types outside the agent's lines is theirs and moves into the
  text before, so it is never shown as the agent's.
- **Questions** wait for the person. `ai.allow` answers a kind of step by itself,
  always for once only; each such answer is recorded as given by the setting.
- A session can have a parent from the start; the swarm (U7e) needs no other record.

## Consequences

- What someone else changes in the same folder during a turn counts as the
  agent's; the window says "changed while it worked".
- Two sessions in one folder can both claim a file. Own copies come with U7e.
