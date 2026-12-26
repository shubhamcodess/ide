/** Commands of the agents' window. What they need comes with the window, not with the start. */
import { activeSurface } from "../editor/state";
import {
  agentPrefs,
  agentsOpen,
  saveAgentPref,
  showAgents,
  showWork,
  workShown,
} from "./agentPrefs";
import type { Command } from "./commands";
import { notify } from "./notify";

const agents = () => import("./agents");
const AGENTS = "Agents";
export const agentCommands: Command[] = [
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
    id: "agents.show",
    title: "Show or hide the agents",
    category: AGENTS,
    run: () =>
      agentsOpen() ? showAgents(false) : void import("./tools").then((t) => t.openTool("agents")),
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
    id: "agents.search",
    title: "Search the sessions of the agents",
    category: AGENTS,
    run: () => void agents().then((a) => a.searchSessions()),
  },
  {
    id: "agents.settings",
    title: "Settings of the agents",
    category: AGENTS,
    run: () => void import("./commands").then((c) => c.openSettings("Agents")),
  },
];
