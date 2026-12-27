# 0122. An agent names its sessions

Status: accepted, 2026-12-28.

## Why

A session was called by the first line the person typed. Claude Code tells a name of its own by ACP;
others do not, or only repeat that line (product owner, 2026-12-28).

## What

- With its first message a session's own account is asked for a name of three to six words, in a session
  that only reads and is forgotten, with the quickest model the account offers (ADR-0110). It gets what
  the person said, no answers and no files. The question waits until the agent began to answer; the first words stand until then.
- Not asked: Claude Code (it names by itself), parts of a swarm (they have a title), a greeting (asked
  with the second or third message then).
- What the person typed as a name is never replaced. A name that the agent tells itself wins over the
  one we asked for; one that only repeats the first words does not.
- *Name it by its agent* in the session's menu does it at any time, for old sessions too.
- `ai.sessions.names` switches it off and can be locked; `ai.sessions.names_by.<account>.model` sets the model.

## Costs

One small question for each session, on the person's plan.
