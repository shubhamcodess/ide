# ADR-0098: Agents are part of the one window

- Status: accepted
- Date: 2026-12-26
- Supersedes the part *Agents across the window* of ADR-0095 and ADR-0096.
- Adds to ADR-0096 (sessions) and ADR-0097 (accounts).

## Context

The agents could be a panel or fill the window, with a way back to the editor.
That made two views of one thing. In the wide one the button that hid the code
stood beside the conversation and read as closing the conversation. A session
knew one project, though work goes over several services. A new session began at
the foot of an empty page. How much of a plan is left could not be seen, and
the box for the words held every choice as well.

## Decision

- **One window with two halves**: the agents (sessions and conversation), and the
  code with its tools. Each can be put away by a button in the title bar, by a
  command and by its key. One of the two always stays. There is no mode and no
  way back, because nobody went anywhere.
- **What is asked for appears.** Opening a file or a tool brings the code half
  back; opening a session brings the agents. Where there is little room the left
  panel makes way for the agents and returns when they close.
- **The agents are no view of the layout.** They stand beside it, left or right
  like any tool, so the arrangement of the person is left as it is. Saved
  arrangements lose an `agents` view when they are read.
- **A new session starts in the middle**: the words, the projects, the account.
  Below stand the sessions that are live, with what each does and its question to
  answer there: the place from which several agents are led.
- **A session works in one project or several** (at most 12 folders). Agents that
  take more folders get them (`additionalDirectories`); others are told them in
  words. Changes, *Keep* and *Undo* work in all of them. Folders change between
  turns, never during one.
- **The box holds words.** Projects, account, model and the memory of the session
  stand below it as quiet words.
- **What is left of a plan** stands in the status line: the limit that is closest
  to its end, and all of them on a click. It is read from the agent's own program
  after a turn or when asked, never on a clock. Claude Code answers over the
  protocol; Copilot's program is started for it only when the person asks. Where
  a program tells nothing we say so and show no guess.

## Consequences

- One set of components for every width; the phone shows one half at a time.
- An agent without the capability works in further folders by its own rules and
  may ask for each file there.
- Figures of a plan are as old as they say. They are kept in the window only.
- Connections and MCP servers join the list with U7b and U7c, when there is
  something true to show.
