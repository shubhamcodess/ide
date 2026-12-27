/**
 * Applications of the projects that were started in a terminal, by an agent or by
 * another program (ADR-0108): they stand in the list of what runs like any other.
 * Looked for when something may have changed, and again and again only while a
 * terminal is at work or one of them runs.
 */
import { openTerminalOf } from "./agentTerminal";
import { roots } from "./jvms";
import { inFolder } from "./layout";
import { call, subscribe } from "./rpc";
import { type Outside, outside, setOutside } from "./running";

interface Term {
  id: number;
  pid: number | null;
  title: string;
  busy: boolean;
}

const TICK = 3000;
/** After something changed it is looked at with every tick; a start takes a while. */
const LIVELY = 90_000;
const CALM = 15_000;

/** When each one began: told as an age, it would change with every look. */
const began = new Map<number, number>();

let looking: Promise<void> | undefined;
async function read(terms: Term[]) {
  const r = await call<{ outside?: Outside[] }>("run.outside", { roots: roots() }, 20_000);
  const list = (r.outside ?? []).map((o) => {
    if (!began.has(o.pid)) began.set(o.pid, Date.now() - (o.up_ms ?? 0));
    const t = terms.find((x) => x.pid && o.above?.includes(x.pid));
    return { ...o, up_ms: null, above: [], started_ms: began.get(o.pid), term: t?.id };
  });
  for (const pid of began.keys()) if (!list.some((o) => o.pid === pid)) began.delete(pid);
  setOutside(list);
}
const terminals = async () =>
  (await call<{ terminals?: Term[] }>("terminal.list", {})).terminals ?? [];

/** Looks now; two who ask at once get one look. */
export function lookOutside(terms?: Term[]): Promise<void> {
  looking ??= (async () => {
    try {
      await read(terms ?? (await terminals()));
    } catch {
      // A module that is off knows of none.
      setOutside([]);
    } finally {
      looking = undefined;
    }
  })();
  return looking;
}

let begun = false;
/** Begins to look; once for the window. */
export function watchOutside() {
  if (begun) return;
  begun = true;
  let last = 0;
  let changed = 0;
  let was = "";
  const soon = () => {
    changed = Date.now();
    if (!document.hidden) void lookOutside();
  };
  const tick = async () => {
    if (document.hidden) return;
    const terms = await terminals().catch(() => [] as Term[]);
    const busy = terms.filter((t) => t.busy);
    const now = busy.map((t) => t.id).join();
    if (now !== was) changed = Date.now();
    const other = now !== was;
    was = now;
    if (!busy.length && !outside().length && !other) return;
    const wait = Date.now() - changed < LIVELY ? TICK : CALM;
    if (Date.now() - last < wait - 100) return;
    last = Date.now();
    await lookOutside(terms);
  };
  setInterval(() => void tick(), TICK);
  window.addEventListener("focus", soon);
  // An agent may have started something in a shell of its own.
  void subscribe(["ai.agent.tool", "ai.chat.turn", "ai.agent.terminal"], (e) => {
    if (e.topic !== "ai.agent.terminal") return soon();
    type Opened = { terminal?: number; root?: string };
    const p = e.payload as ({ data?: Opened } & Opened) | undefined;
    const d = p?.data ?? p ?? {};
    // Shown at once where the person sees what runs, and the cursor stays where they type.
    if (d.terminal && inFolder(d.root ?? "")) void openTerminalOf(d.terminal, true, true);
    soon();
  }).catch(() => undefined);
  soon();
}
