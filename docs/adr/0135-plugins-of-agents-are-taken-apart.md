# 0135. Plugins of agents are taken apart and shared

Status: accepted, 2026-12-29. Builds on ADR-0104 (MCP servers), ADR-0118 (skills), ADR-0129 (for whom), ADR-0130
(instructions), ADR-0131 (hooks). Not the plugins of the IDE itself.

## Why

Plugins for agents hold skills, hooks, MCP servers and commands in one folder. Each agent installs them for itself, in
its own folders, and shows little of what they run. Here one adds a plugin once, sees all of it first, and every agent
has it.

## What

- **Seen before it counts.** A folder, an archive or a Git address is looked at in the cache. The page shows every
  hook with its command, every server with its command and the names of the values it is given, skills, instructions,
  commands, helpers, programs, all files, and what cannot be used here with why. Nothing of it runs.
- **A yes for just that.** The yes names the sum over names and contents of all files. Another byte in between and it is
  refused. A copy is kept below our own folder for agents, with its list of files. When the app starts, and when the
  page is opened, the sum is taken again: files that changed behind one's back count no more, with a word on the page.
  Files that its programs write beside them are not part of it.
- **Taken apart.** Skills go through our tools, instructions into what each agent is told, hooks through ours, whichever
  agent they were written for. MCP servers are kept with the person's servers, marked with the plugin, so secrets lie in
  the keychain and the rules of an organisation for servers hold; what a person chose at one stays when it is replaced.
- **What only Claude Code knows** (commands, helpers) lies in a second folder that holds nothing else and is given to it
  for the session. Its hooks, skills and servers are not in there, so nothing counts twice.
- **One switch for all, one for each part,** and for whom (ADR-0129). A server is given only while its plugin is on and
  is for this agent. Skills keep the switch of the page of skills.
- **Removing** takes the copy, what its programs kept, its servers with their secrets, and how its hooks did.
- **Settings:** `ai.plugins.on`. The settings for skills with programs, hooks and servers hold for plugins too.

## What it does not do yet

Language servers, styles of answers and values that a plugin asks for (`userConfig`) are left out and said. So are hooks
for moments that we do not know. Second part: lists of plugins, updates that show what changed, making one, the lists an
organisation allows, and plugins that an agent has already.

## Not chosen

- *Handing the whole folder to Claude Code and Copilot:* parts would count twice or for one agent only, and what runs
  would not be ours to show or stop.
- *Reading the plugin where it lies:* what one agreed to could change at any time.
