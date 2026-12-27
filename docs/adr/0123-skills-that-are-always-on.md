# 0123. Skills that are always on, and Telegraph

Status: accepted, 2026-12-28. Builds on ADR-0118.

## Why

Some skills are not for one task but for a way of working, such as short answers. Picked for one message
they are forgotten after a few turns (northstar, U7g part 3).

## What

- A skill can be on for every message: in all sessions by the setting `ai.skills.always` (a list of names,
  which an organisation can lock), or in one session, which goes before the setting unless that is locked.
- With the next message the agent gets the whole skill once; after that one line with each message, so that
  it does not drift. A changed skill is told again, one that is taken off is said to be off, and a new
  session of the agent is told anew. Side questions of the app (names, commit messages) get none of it.
- The line is `reminder` below `metadata` in the head of `SKILL.md`. The open format leaves that place for
  such things, so no file of our own is needed and other programs still read the skill. A skill with a
  reminder is made to last: picked in the message box it is on for the session, not for one message.
- It goes with the message, not through a hook of the agent, so it is the same for every agent.
- Only a skill that agents may have at all can be on: not one switched off, or with programs nobody allowed.

**Telegraph** is the first: fewest words, written by us. Code, errors, warnings, questions and what was not
done stay whole. It is off at first.

## Costs

The reminder is about 30 tokens a message. No saving is promised before it is measured with the same tasks.

## Left

Levels, shorter answers of our own tools, cutting long output of commands, the measurement, and skills that
bring hooks or tools.
