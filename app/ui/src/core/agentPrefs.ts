/**
 * How the agents' window behaves, as the person set it (`ui.agents.*`). What the
 * daemon itself goes by (`ai.*`) is read there. Small: it comes with the start.
 */
import { createSignal } from "solid-js";
import { centreAlone } from "./layout";

export interface AgentPrefs {
  /** What an agent changed is marked in the editor, with Keep and Undo. */
  marks: boolean;
  /** One can talk to an agent beside the code. */
  talk: boolean;
  /** The editor goes to the file an agent works on. */
  follow: boolean;
  /** Says so when an agent waits for an answer. */
  tell_asks: boolean;
  /** Says so when an agent is done. */
  tell_done: boolean;
  /** Its thinking is among the steps. */
  thinking: boolean;
  /** Minutes a lane shows. */
  span: number;
  /** What sends what one typed: Enter, or Enter with Command or Control. */
  send: "enter" | "mod";
}
export const USUAL: AgentPrefs = {
  marks: true,
  talk: true,
  follow: true,
  tell_asks: true,
  tell_done: true,
  thinking: true,
  span: 60,
  send: "enter",
};
export const SPANS = [15, 60, 240, 1440];

const [prefs, setPrefs] = createSignal<AgentPrefs>(USUAL);
export const agentPrefs = prefs;

/** What is stored, as far as it makes sense. */
export function agentPrefsFrom(read: (key: string) => unknown): AgentPrefs {
  const out = { ...USUAL } as Record<string, unknown>;
  for (const [k, usual] of Object.entries(USUAL)) {
    const v = read(`ui.agents.${k}`);
    if (typeof v === typeof usual) out[k] = v;
  }
  if (!SPANS.includes(out.span as number)) out.span = USUAL.span;
  if (out.send !== "mod") out.send = "enter";
  return out as unknown as AgentPrefs;
}
export const loadAgentPrefs = (read: (key: string) => unknown) => {
  setPrefs(agentPrefsFrom(read));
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

// --- across the window ------------------------------------------------------------

const WIDE = "agents.wide";
const [wide, setWideNow] = createSignal(localStorage.getItem(WIDE) === "1");
centreAlone(wide());

export { wide };
export function setWide(on: boolean) {
  setWideNow(on);
  centreAlone(on);
  if (on) localStorage.setItem(WIDE, "1");
  else localStorage.removeItem(WIDE);
}
