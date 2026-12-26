# ADR-0096: A session is a conversation, and says why it is silent

- Status: accepted
- Date: 2026-12-26
- Supersedes the parts *Lanes*, *Steps* and *Agents across the window* of ADR-0095.
  Its other parts (the real editor, talk in the file, from anywhere, settings) stay.

## Context

The product owner tried U7a. The time bars were read as a timeout and took the
height the code needs; steps without bubbles did not read as a conversation; the
field had no way to add a file. A first message to Claude Code hung for minutes
without a word: a settings file of the maker's program sent it to an address
that could not be found, the program tried again and again and told its client
nothing. Settings went on offering *Sign in* after the person had signed in.

## Decision

- **Sessions are a list**: who asks, who works, then by day. A row is a sign for
  its state, the title, and a quiet second line. No time bars anywhere.
- **One session is a conversation.** The person's words are a box at the right,
  the agent's a plain text with real lists, tables and code in colours. Between
  them each step is one line; quiet ones in a row become one ("Read 2 files, ran
  a command"); a change stands out with its file and its lines.
- **Tasks and changed files lie on one shelf** over the field; a question of the
  agent is a card there with its own answers as buttons.
- **The field is one box**: words, below them add (pictures, files, a file of the
  project by `@`, the selected code, a command by `/`), mode, model and effort by
  their value, and one button that sends or stops. Pictures are made smaller in
  the window (1568 px, 3 MB in all), only their names are kept.
- **Across the window** there is no strip on top: list, conversation, code, all of
  full height. The list and the code can each be put away. The head of the list
  (or of the conversation, without the list) has the way back, as D-253 asks.
- **Silence is explained.** After 8 s without news, and every 15 s then, the
  daemon looks whether the address the agent talks to is known and answers. If
  not, the session says which address, which settings file set it, and what helps.
  Nothing is sent there: a name is looked up and a connection opened and closed.
  With a proxy or a cloud's own service we cannot know the address and say nothing.
  Settings files of the makers are read for that one value and never changed.
- **Accounts tell their state by themselves** when the page is opened and while
  a sign-in in the terminal is under way.

## Consequences

- `ui.agents.span` is gone; `ui.agents.code` says whether the code is beside the
  conversation.
- A session's `line` (what it did when) stays in the daemon: the swarm (U7e) may
  want it.
- What a new agent needs for the silence check is one entry in `reach.rs`.
