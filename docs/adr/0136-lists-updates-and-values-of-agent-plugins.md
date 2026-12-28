# 0136. Lists, updates and values of agent plugins

Status: accepted, 2026-12-29. Continues ADR-0135.

## Why

A plugin is rarely found by its address: a team keeps a list. It changes, and the yes was for what it was before. Some
need a value to work. And many people have plugins in Claude Code or Copilot already.

## What

- **Lists** are addresses or folders with a `marketplace.json`, as Claude Code and Copilot know it, in the setting
  `ai.plugins.lists`. None is there from the start. One is read when the person asks, then kept in the cache; opening the
  page fetches nothing. One plugin is fetched when it is looked at, at the commit that the list names.
- **Only from the lists** (`ai.plugins.only_lists`): an organisation can lock both settings. Then nothing from elsewhere
  is added, and one that came from elsewhere, or from a list that is gone, does not count. The core checks it, not only
  the page.
- **An update is never taken by itself.** The person asks; what is there now is fetched beside the one in use, and shown
  with its parts that are new, changed or gone and the lines that changed in each file. The old one counts until the yes.
- **Values a plugin asks for** (`userConfig`) are given in a form. Secrets lie in the keychain and are never shown again
  nor told to an agent: they reach only the environment of its hooks and the environment and headers of its servers. One
  that a server wants elsewhere, such as in its command, is not put in, and that is said. Nothing of a plugin counts
  before it has what it must have.
- **What an agent has by itself** is read from its own records and never changed. It is shown under that agent. Added
  here, the others get it; the account that has it keeps its own and is not given ours, so nothing counts twice.
- **Making one** copies chosen skills, hooks and instructions into a new folder in the form of Claude Code, which other
  tools read too. What has no place there is left out and said. It overwrites nothing and publishes nothing.

## What it does not do

Entries of a list that come as a package of npm, an archive or a command are shown with why they cannot be had: a
package or a command would run programs of others before anything was seen. A bare address of a `marketplace.json` is not
read. Plugins installed in Codex are not read. Language servers and styles of answers stay left out.

## Not chosen

- *Updating by itself:* a hook is a program that runs as the person; a change of it needs a yes.
- *Bringing lists of our own or of agent makers:* what one trusts is for the person or the organisation to say.
