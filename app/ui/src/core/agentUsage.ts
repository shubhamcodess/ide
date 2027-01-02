/**
 * How much of a plan an account has used, as its own program tells it
 * (ADR-0098). The last reading is kept, so that it is there at once and says
 * when it was true. Nothing is asked while nobody uses an agent.
 */
import { createSignal } from "solid-js";
import { text } from "./access";
import { agentPrefs } from "./agentPrefs";
import { accounts } from "./agents";
import type { Session } from "./agentText";
import { costs, type Price, type Spent } from "./ownText";
import { call } from "./rpc";

export interface Meter {
  id: string;
  label: string | null;
  /** How much is used; none when the program does not say. */
  percent: number | null;
  used?: number | null;
  limit?: number | null;
  /** When it starts anew. */
  resets?: string | number | null;
  unlimited?: boolean;
  state?: string | null;
}
export interface Usage {
  agent: string;
  /** When it was read. */
  at: number;
  /** The program can tell it at all. */
  says: boolean;
  pools: Pool[];
  /** With a key or a model of one's own: what was asked today, counted here. */
  own?: boolean;
  today?: Spent;
  price?: Price | null;
}
export interface Pool {
  id: string;
  label: string | null;
  /** What the program says of it, in its own words. */
  note: string | null;
  /** The maker's own page about it. */
  url?: string | null;
  meters: Meter[];
}

const KEY = "agents.usage";
function kept(): Record<string, Usage> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, Usage>;
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}
const [used, setUsed] = createSignal(kept());
const [asking, setAsking] = createSignal<string[]>([]);
/** Why an account did not tell it, the last time it was asked. */
const [silent, setSilent] = createSignal<Record<string, string>>({});

export { asking, silent, used };

export async function readUsage(agent: string, ask: boolean) {
  if (asking().includes(agent)) return;
  setAsking((l) => [...l, agent]);
  try {
    const u = await call<Usage | null>("ai.usage", { agent, ask }, 90_000);
    if (u) {
      setUsed((all) => ({ ...all, [agent]: u }));
      localStorage.setItem(KEY, JSON.stringify(used()));
    }
    setSilent(({ [agent]: _, ...rest }) => rest);
  } catch (e) {
    setSilent((all) => ({ ...all, [agent]: text(e) }));
  } finally {
    setAsking((l) => l.filter((x) => x !== agent));
  }
}
/** Copilot's program has to be started for it: not after every answer. */
const PAUSE = 5 * 60_000;
export function afterTurn(agent: string) {
  if (!agentPrefs().usage) return;
  const a = accounts()?.find((x) => x.id === agent);
  // With a key of one's own it is counted here, which costs nothing.
  const starts = a?.vendor === "copilot" && !a.connection;
  if (starts && Date.now() - (used()[agent]?.at ?? 0) < PAUSE) return;
  void readUsage(agent, starts);
}

/** Money of a session: what its program says, or with a key of one's own, by the price typed in. */
export function costOf(s: Pick<Session, "agent" | "usage" | "spent">): string {
  const c = accounts()?.find((a) => a.id === s.agent)?.connection;
  // What the program reckons then is its maker's price, not what one pays.
  if (c || s.spent) return costs(s.spent ?? undefined, c?.price);
  const m = s.usage?.cost;
  if (!m?.amount) return "";
  return m.amount.toLocaleString([], { style: "currency", currency: m.currency ?? "USD" });
}

/** When a meter starts anew, in ms; seconds and dates are both told. */
export function anewAt(m: Pick<Meter, "resets">): number | null {
  if (m.resets === null || m.resets === undefined) return null;
  const t =
    typeof m.resets === "number" ? m.resets * (m.resets < 1e11 ? 1000 : 1) : Date.parse(m.resets);
  return Number.isFinite(t) ? t : null;
}
/** Started anew since it was read: what was used then says nothing now. */
export const isOld = (m: Meter, now: number) => {
  const t = anewAt(m);
  return t !== null && t <= now;
};
/** The meter that runs out first: the one worth a place in the status line. */
export function tightest(u: Usage | undefined, now: number): Meter | undefined {
  const all = (u?.pools ?? [])
    .flatMap((p) => p.meters)
    .filter((m) => m.percent !== null && m.percent !== undefined && !isOld(m, now));
  return all.reduce<Meter | undefined>(
    (a, b) => (a && (a.percent ?? 0) >= (b.percent ?? 0) ? a : b),
    undefined,
  );
}
/** A limit that is reached or nearly so, as the account's own program tells it. */
export interface Near {
  meter: Meter;
  pool: Pool;
  gone: boolean;
  /** What a person closes: this limit at this step, until it starts anew. */
  key: string;
}
export function nearing(u: Usage | undefined, now: number): Near | undefined {
  const all = (u?.pools ?? []).flatMap((pool) =>
    pool.meters.flatMap((meter): Near[] => {
      const p = meter.percent ?? 0;
      const gone = meter.state === "exceeded" || p >= 100;
      if (isOld(meter, now) || !(gone || meter.state === "warning" || p >= 80)) return [];
      const step = gone ? "gone" : p >= 95 ? "last" : "near";
      // The minute, not the second: some programs tell the time a little differently each time.
      const anew = Math.round((anewAt(meter) ?? 0) / 600_000);
      return [{ meter, pool, gone, key: [u?.agent, meter.id, anew, step].join(" ") }];
    }),
  );
  const rank = (n: Near) => (n.gone ? 1000 : 0) + (n.meter.percent ?? 0);
  return all.sort((a, b) => rank(b) - rank(a))[0];
}
const CLOSED = "agents.usage.closed";
const [closed, setClosed] = createSignal<string[]>(
  (localStorage.getItem(CLOSED) ?? "").split("\n").filter(Boolean),
);

export { closed };
export function closeNear(key: string) {
  setClosed((l) => [...l, key].slice(-30));
  localStorage.setItem(CLOSED, closed().join("\n"));
}

/** "18:40" today, "Mon 09:00" this week, "1 Jan" later. */
export function sayWhen(at: number, now: number): string {
  const d = new Date(at);
  const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  if (d.toDateString() === new Date(now).toDateString()) return time;
  if (at - now < 6.5 * 86_400_000)
    return `${d.toLocaleDateString([], { weekday: "short" })} ${time}`;
  return d.toLocaleDateString([], { day: "numeric", month: "short" });
}
export const levelOf = (percent: number) =>
  percent >= 100 ? "gone" : percent >= 80 ? "low" : "well";
