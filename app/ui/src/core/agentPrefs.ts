/**
 * How the agents' window behaves, as the person set it (`ui.agents.*`). What the
 * daemon itself goes by (`ai.*`) is read there. Small: it comes with the start.
 */
import { createSignal } from "solid-js";
import { remembered } from "../kit/Grip";
import {
  areaOf,
  canHide,
  filling,
  folded,
  foldWork,
  frontIn,
  openView,
  panels,
  shutCentre,
  stacks,
  tuck,
  type Workspace,
  ws,
} from "./layout";
import { holds } from "./places";

export interface AgentPrefs {
  /** What an agent changed is marked in the editor, with Keep and Undo. */
  marks: boolean;
  /** One can talk to an agent beside the code. */
  talk: boolean;
  /** The editor goes to the file an agent works on. */
  follow: boolean;
  /** Where an agent is in a file is shown there. */
  cursor: boolean;
  /** Says so when an agent waits for an answer. */
  tell_asks: boolean;
  /** Says so when an agent is done. */
  tell_done: boolean;
  /** Its thinking is among the steps. */
  thinking: boolean;
  /** What is used of an account's plan is in the status line. */
  usage: boolean;
  /** A mark for each message of the person, beside a wide conversation. */
  passes: boolean;
  /** What one says while it works is heard at once, where the agent can. */
  steer: boolean;
  /** Commands of an answer can be run in a terminal. */
  run: boolean;
  /** What came out goes back to the agent by itself. */
  output: boolean;
  /** What sends what one typed: Enter, or Enter with Command or Control. */
  send: "enter" | "mod";
  /** A long text that is pasted goes along as a piece. */
  paste: boolean;
  /** The word before plain words in a terminal; "" for none. */
  terminal_word: string;
  /** New terminals begin in agent mode. */
  terminal_mode: boolean;
  /** A new terminal says that it can help. */
  terminal_hint: boolean;
  /** Parts of the session panel that are left out, by their names. */
  panel_off: string;
}
export const USUAL: AgentPrefs = {
  marks: true,
  talk: true,
  follow: true,
  cursor: true,
  tell_asks: true,
  tell_done: true,
  thinking: true,
  usage: true,
  passes: true,
  steer: true,
  run: true,
  output: false,
  send: "enter",
  paste: true,
  terminal_word: "/t",
  terminal_mode: false,
  terminal_hint: true,
  panel_off: "",
};

const [prefs, setPrefs] = createSignal<AgentPrefs>(USUAL);
export const agentPrefs = prefs;

const [awake, setAwake] = createSignal(true);

/** The computer does not fall asleep while an agent works; the daemon sees to it. */
export { awake };

/** Sessions may lead a swarm (ADR-0115): an organisation can say no. */
export const [teamsOn, setTeamsOn] = createSignal(true);

/** The account that writes commit messages; "" for the usual one, "rules" for none. */
export const [commitAgent, setCommitAgent] = createSignal("");
/** The account that understands words for Git, in the same way. */
export const [gitAgent, setGitAgent] = createSignal("");
/** The account that helps in terminals, in the same way. */
export const [termAgent, setTermAgent] = createSignal("");
/** The last output of a terminal may go to it when the person sends it. */
export const [termOutput, setTermOutput] = createSignal(true);
/** Who suggests code, when, and where not by itself. A new one for every change. */
export const [suggestSet, setSuggestSet] = createSignal({ agent: "", when: "" });
/** So long the keys rest before a suggestion comes by itself. */
export const [suggestPause, setSuggestPause] = createSignal(400);
export function readSuggest(read: (key: string) => unknown) {
  const text = (k: string) => String(read(`ai.suggest.${k}`) ?? "");
  setSuggestSet({ agent: text("agent"), when: text("when") });
  const rest = Number(read("ai.suggest.pause"));
  setSuggestPause(rest >= 100 && rest <= 10_000 ? rest : 400);
}

/** Talking and reading aloud, as the page needs it; the rest is read by the daemon. */
export const [voiceSet, setVoiceSet] = createSignal({
  on: true,
  microphone: "",
  /** Seconds of silence after which it is sent; 0 for never. */
  send_after: 0,
  speed: 1,
  /** A short sound when the microphone opens or closes and reading begins or stops. */
  sounds: true,
});
export function readVoice(read: (key: string) => unknown) {
  const num = (k: string, or: number, least: number, most: number) => {
    const n = Number(read(k) ?? or);
    return n >= least && n <= most ? n : or;
  };
  setVoiceSet({
    on: read("voice.on") !== false,
    microphone: String(read("voice.listen.microphone") ?? ""),
    send_after: num("voice.listen.send_after", 0, 0, 60),
    speed: num("voice.read.speed", 1, 0.5, 2),
    sounds: read("voice.sounds") !== false,
  });
}

/** A sound when a long turn is done, a hook of the app's own (ADR-0133). */
export const [longSound, setLongSound] = createSignal(false);

const AWAKE = "ai.sessions.awake";
export async function saveAwake(on: boolean) {
  setAwake(on);
  const { savePref } = await import("./prefs");
  if (!(await savePref(AWAKE, on))) setAwake(!on);
}

/** What is stored, as far as it makes sense. */
export function agentPrefsFrom(read: (key: string) => unknown): AgentPrefs {
  const out = { ...USUAL } as Record<string, unknown>;
  for (const [k, usual] of Object.entries(USUAL)) {
    const v = read(`ui.agents.${k}`);
    if (typeof v === typeof usual) out[k] = v;
  }
  if (out.send !== "mod") out.send = "enter";
  return out as unknown as AgentPrefs;
}
export const loadAgentPrefs = (read: (key: string) => unknown) => {
  setPrefs(agentPrefsFrom(read));
  setAwake(read(AWAKE) !== false);
  const writes = read("ai.commit.agent");
  setCommitAgent(typeof writes === "string" ? writes : "");
  const plans = read("ai.git.agent");
  setGitAgent(typeof plans === "string" ? plans : "");
  const helps = read("ai.terminal.agent");
  setTermAgent(typeof helps === "string" ? helps : "");
  setTermOutput(read("ai.terminal.output") !== false);
  setTeamsOn(read("ai.tools.enabled") !== false && read("ai.tools.swarm") !== "off");
  readSuggest(read);
  readVoice(read);
  const long = (read("ai.ready.hooks") as Record<string, unknown> | undefined)?.long;
  setLongSound(long === true || (long as { on?: boolean } | undefined)?.on === true);
  // Sessions of before may have left changes to look at, or still be at work.
  if (localStorage.getItem(USED))
    setTimeout(() => void import("./agents").then((a) => a.look()), 1500);
};
export async function saveAgentPref<K extends keyof AgentPrefs>(key: K, value: AgentPrefs[K]) {
  const before = prefs();
  setPrefs({ ...before, [key]: value });
  const { savePref } = await import("./prefs");
  if (!(await savePref(`ui.agents.${key}`, value))) setPrefs(before);
}
/** Agents were used here: only then is anything asked at the start. */
export const USED = "agents.used";
const [used, setUsed] = createSignal(!!localStorage.getItem(USED));

export { used };
export function nowUsed() {
  localStorage.setItem(USED, "1");
  setUsed(true);
}

/** The log of an application, or a terminal, that a session reads by itself (ADR-0112). */
export interface AgentLog {
  run?: string;
  terminal?: number;
  name: string;
  by_agent?: boolean;
  state?: string;
  /** New ones since the agent looked last. */
  errors?: number;
  last_error?: string;
}
/** By session, as last heard; "" has those picked for the next new one. */
export const [logs, setLogs] = createSignal<Record<string, AgentLog[]>>({});
export const sameLog = (a: AgentLog, b: AgentLog) => a.run === b.run && a.terminal === b.terminal;
/** The session one is in, once the agents were opened; "" is a new one. */
export const [sessionAt, setSessionAt] = createSignal<() => string>(() => "");
/** Whether the session one is in has this log. */
export const hasLog = (l: AgentLog) => !!logs()[sessionAt()()]?.some((x) => sameLog(x, l));

// --- their place in the window -----------------------------------------------------

/*
 * The agents are a part of the window, not a mode of it (ADR-0098): open, they
 * stand beside the code and the tools, and either side folds. One is always there.
 */
const OPEN = "agents.open";
const FOLDED = "agents.alone";
const keep = (key: string, on: boolean) =>
  on ? localStorage.setItem(key, "1") : localStorage.removeItem(key);
const [open, setOpen] = createSignal(localStorage.getItem(OPEN) === "1");

export { open as agentsOpen };

if (open() && localStorage.getItem(FOLDED)) foldWork(true);

/** Below this the code beside the agents is too narrow to work in. */
const LEAST = 620;
/** Something is open in the middle, whether one sees it or not. */
const filesOpen = (w: Workspace | undefined) =>
  !!w && stacks(w.layout).some((s) => s.views.length > 0 && !canHide(w.layout, s.id));
/** The panel at the left went to make room; without a file it is what the room is for. */
let tucked = false;
export function showAgents(on: boolean, takes = 0) {
  if (on === open()) return;
  setOpen(on);
  keep(OPEN, on);
  if (on) {
    if (takes && window.innerWidth - takes < LEAST && filesOpen(ws())) tucked = tuck("left", true);
    return;
  }
  foldWork(false);
  keep(FOLDED, false);
  shutCentre(false);
  // Only the project comes back: another tool there is not what one closes the agents for.
  if (tucked && frontIn("left") === "files") tuck("left", false);
  tucked = false;
}
/** The code and the tools beside the agents, or the agents alone. */
export function showWork(on: boolean) {
  if (!on) showAgents(true);
  foldWork(!on);
  keep(FOLDED, !on);
  // Nothing is open there: the project is what one begins with.
  if (on && bare(ws())) openView("files", { singleton: true, where: "left" });
}
export const workShown = () => !folded() && !bare(ws());
/** No file and no tool to stand beside the agents: they have the room until there is one. */
function bare(w: Workspace | undefined): boolean {
  return open() && !!w && !filesOpen(w) && !panels(w).length && holds()?.kind !== "empty";
}

/**
 * Beside the agents the middle has a place only while it has something to show:
 * with no file open, or with the files put away, a tool stands there alone.
 */
export function centreAway(w: Workspace): boolean {
  if (!open()) return false;
  return (!filesOpen(w) || !!w.shut) && panels(w).length > 0;
}
/** How wide a tool is that stands alone beside the agents. */
export const [toolWidth, setToolWidth] = remembered("agents.tool", 340);
/** One panel at a side is all there is: it keeps its own width, the conversation has the rest. */
export function slim(w: Workspace | undefined): boolean {
  if (!w || filling(w) || !centreAway(w)) return false;
  const all = panels(w);
  const side = areaOf(w.layout, all[0]?.id ?? "").map((s) => s.id);
  return !side.includes("bottom") && all.every((s) => side.includes(s.id));
}
/** Puts the open files away beside the agents: the tools stay, else the agents are alone. */
export function hideFiles() {
  const w = ws();
  if (w && panels(w).length) shutCentre(true);
  else showWork(false);
}
