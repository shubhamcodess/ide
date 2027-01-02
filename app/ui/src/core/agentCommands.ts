/** Commands of the agents' window. What they need comes with the window, not with the start. */
import { activeSurface } from "../editor/state";
import {
  agentPrefs,
  agentsOpen,
  awake,
  saveAgentPref,
  saveAwake,
  showAgents,
  showWork,
  workShown,
} from "./agentPrefs";
import type { Command } from "./commands";
import { notify } from "./notify";

const agents = () => import("./agents");
const pieces = () => import("./agentPieces");
const AGENTS = "Agents";
const suggest = (id: import("../editor/ghost").Step, title: string): Command => ({
  id: `suggest.${id}`,
  title: `Suggestion: ${title}`,
  category: AGENTS,
  run: () => {
    if (!activeSurface()?.suggest(id))
      notify({ kind: "info", text: "Open a file of a project first." });
  },
});
export const agentCommands: Command[] = [
  suggest("ask", "code at the cursor"),
  suggest("all", "take all"),
  suggest("word", "take a word"),
  suggest("line", "take a line"),
  suggest("next", "another one"),
  suggest("previous", "the one before"),
  {
    id: "agents.open",
    title: "Agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.openAgents()),
  },
  {
    id: "agents.new",
    title: "New session with an agent",
    category: AGENTS,
    run: () => void agents().then((a) => a.newSession()),
  },
  {
    id: "agents.talk",
    title: "Talk to the agent: begin or end",
    category: AGENTS,
    run: () => void agents().then(async (a) => (await import("./voice")).byKey(a.openAgents)),
  },
  {
    id: "agents.show",
    title: "Show or hide the agents",
    category: AGENTS,
    run: () =>
      agentsOpen() ? showAgents(false) : void import("./tools").then((t) => t.openTool("agents")),
  },
  {
    id: "agents.panel",
    title: "Show or hide the session panel",
    category: AGENTS,
    run: () =>
      void import("./sessionPanel").then((p) => {
        if (workShown() || !agentsOpen()) showWork(false);
        else p.setPanelOpen(!p.panelOpen());
      }),
  },
  {
    id: "agents.work",
    title: "Show or hide the code beside the agents",
    category: AGENTS,
    run: () => showWork(!workShown()),
  },
  {
    id: "agents.next",
    title: "Next session",
    category: AGENTS,
    run: () => void agents().then((a) => a.step(1)),
  },
  {
    id: "agents.previous",
    title: "Previous session",
    category: AGENTS,
    run: () => void agents().then((a) => a.step(-1)),
  },
  {
    id: "agents.beside",
    title: "Open a session beside this one",
    category: AGENTS,
    run: () => void agents().then((a) => a.askBeside()),
  },
  {
    id: "agents.here",
    title: "Ask an agent about the lines",
    category: AGENTS,
    run: () => {
      if (!activeSurface()?.ask())
        notify({
          kind: "info",
          text: agentPrefs().talk
            ? "Open a file of a project first."
            : "Talking beside the code is switched off in Settings, Agents.",
        });
    },
  },
  {
    id: "agents.addFile",
    title: "Add the file to the agent’s chat",
    category: AGENTS,
    run: () => void pieces().then((p) => p.addHere("file")),
  },
  {
    id: "agents.addLines",
    title: "Add the selected lines to the agent’s chat",
    category: AGENTS,
    run: () => void pieces().then((p) => p.addHere("lines")),
  },
  {
    id: "agents.addMethod",
    title: "Add the method to the agent’s chat",
    category: AGENTS,
    run: () => void pieces().then((p) => p.addHere("method")),
  },
  {
    id: "agents.awake",
    title: "Keep the computer awake while an agent works, or not",
    category: AGENTS,
    run: () => void saveAwake(!awake()),
  },
  {
    id: "agents.nextChange",
    title: "Next change of an agent",
    category: AGENTS,
    run: () => {
      if (!activeSurface()?.nextAgentChange())
        notify({ kind: "info", text: "No agent changed this file." });
    },
  },
  {
    id: "agents.follow",
    title: "Follow the agent in the editor, or not",
    category: AGENTS,
    run: () => void saveAgentPref("follow", !agentPrefs().follow),
  },
  {
    id: "agents.activity",
    title: "What the agents did",
    category: AGENTS,
    run: () => void import("./tools").then((t) => t.openTool("activity")),
  },
  {
    id: "agents.mcp",
    title: "MCP servers for the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.openPage("mcp")),
  },
  {
    id: "agents.skills",
    title: "Skills for the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.openPage("skills")),
  },
  {
    id: "agents.rules",
    title: "Instructions given to the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.openPage("rules")),
  },
  {
    id: "agents.memory",
    title: "Memory of the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.openPage("memory")),
  },
  {
    id: "agents.bringNotes",
    title: "Bring notes along from other agents…",
    category: AGENTS,
    run: () => void import("../views/memoryParts").then((m) => m.bringNotes()),
  },
  {
    id: "agents.hooks",
    title: "Hooks for the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.openPage("hooks")),
  },
  {
    id: "agents.plugins",
    title: "Plugins for the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.openPage("plugins")),
  },
  {
    id: "agents.search",
    title: "Search the sessions of the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.searchSessions()),
  },
  {
    id: "agents.ownKey",
    title: "Add Copilot with your own key or model…",
    category: AGENTS,
    run: () => void import("./own").then((o) => o.addOwnKey()),
  },
  {
    id: "agents.settings",
    title: "Settings of the agents",
    category: AGENTS,
    run: () => void import("./commands").then((c) => c.openSettings("Agents")),
  },
];
