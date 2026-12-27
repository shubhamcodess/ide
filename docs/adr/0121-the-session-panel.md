# 0121. What belongs to a session has one panel, which becomes tabs beside the code

Status: accepted, 2026-12-28.

## Why

With the code tucked away the agents have the whole window, and people go to the maker's own program
for the overview (product owner, 2026-12-28). With the code open there is no room for a third column,
and what covers the talk is in the way.

## What

- One list of parts (*Plan, Changes, Made, Running, Helpers, Context, Project*), each a head, a sign and a
  body. A part without anything in it is not there. Beside the talk they stand as cards; with the code
  open, or in a window under 1060 px, the same parts are tabs under the head of the session. An open tab
  stands in the flow: the talk moves down and is never covered.
- They are made of what ACP gives for every agent (plan, tool calls, differences, terminals, usage) and
  of what the app knows (files on the disk, Git, runs, logs, swarm, skills). What an agent does not
  tell is not shown and never guessed.
- *Helpers* are read from tool calls whose input names a kind of agent. ACP's own messages for
  subagents are opt-in and not settled; we ask for them once they are and an agent sends them.
- What the panel or an open tab shows is not repeated above the message box.
- A change and a document open at full size in the panel. Words about lines of a change go into the
  message box with those lines as a piece, not to the agent directly: the person sends.
- Pages (HTML) are not drawn inside the app: they open in the browser or the editor.
- Open or not and the widths are kept for the computer; which parts show is a setting
  (`ui.agents.panel_off`), so an organisation can lock it.

## Instead of

- A view of its own in the window's layout: it would open and close with other tools, which users of
  other programs complain about.
- A layer over the talk: it hides what one is reading.
