# 0129. One rule for which agents get what

Status: accepted, 2026-12-28. Builds on ADR-0102 (hooks), ADR-0104 (MCP servers), ADR-0118 and ADR-0123 (skills).

## Why

MCP servers and hooks could name single accounts, skills nobody. Instructions and agent plugins need the same
(northstar, U7l). Four rules that differ a little are four things to learn, and four places to be wrong.

## What

- `Audience` in the plugin contract (API 1.10): `agents` and `projects`. An entry of `agents` is an account by its
  id, or a whole kind as `kind:claude`, which counts for accounts that are added later too. A list with nothing in
  it is everyone, or everywhere. Lists of accounts from before keep their meaning.
- Skills, hooks and MCP servers are decided by it now; `mcp.handed` is told the kind with the account. Instructions
  and agent plugins follow in their parts.
- For whom a skill is stands in the settings, `ai.skills.for.<name>`, not in its `SKILL.md`: the file is an open
  format and often not ours to change, and an organisation can lock an entry or all of them.
- An agent a skill is not for is not told of it, does not find it with `skills`, cannot read it, and does not get it
  by *Always on*. A part of a swarm is asked by the agent that does it, not by the one that leads; when the person
  gives the part to another one, that one is told that it does not have the skill.
- **The person's own word goes before it:** a skill picked for a message or switched on in a session counts there.
- An entry that cannot be read is for nobody, not for everyone.
- *Settings, Skills* also has: whether skills of projects are read (`from_projects`), whether the folders of other
  tools are looked into (`from_tools`), whether skills with programs are asked for once or never used (`programs`),
  and how many are told with their purpose at the start (`at_start`). Beside it stands what each account is told in
  the project that is open, reckoned at four letters a token.

## Limits

An agent finds skills in some folders by itself (`~/.claude/skills`, a project's `.claude/skills`). That is not ours
to stop, so a limit does not hold for a skill that lies where that agent looks. The folder of our own is read by none.

## Left

The session panel does not name yet for whom a skill is. The kinds of a hook are chosen on the page of hooks (part 3).
