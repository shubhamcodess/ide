/**
 * What an account offers before there is a session: its models, modes and
 * commands (ADR-0099). Known from the last one at once; the program is asked
 * only when the person is about to begin, and what was chosen stays for the next.
 */
import { createSignal } from "solid-js";
import { text } from "./access";
import type { Choice, Session } from "./agentText";
import { call } from "./rpc";

export interface Offer {
  options: Choice[];
  commands: Session["commands"];
  /** Told by the program itself for this folder and model, not long ago. */
  fresh: boolean;
}
type Want = Record<string, unknown>;

const WANT = "agents.want";
function kept(): Record<string, Want> {
  try {
    const v = JSON.parse(localStorage.getItem(WANT) ?? "{}") as Record<string, Want>;
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}
const [wants, setWants] = createSignal(kept());
const [offers, setOffers] = createSignal<Record<string, Offer>>({});
const [asking, setAsking] = createSignal<string[]>([]);
/** Why an account did not say what it offers. */
const [refused, setRefused] = createSignal<Record<string, string>>({});

export { refused };

const place = (agent: string, root: string) => `${agent}\n${root}`;
export const offerOf = (agent: string, root: string): Offer | undefined =>
  offers()[place(agent, root)];
export const isAsking = (agent: string) => asking().includes(agent);
/** What was chosen for new sessions of an account. */
export const wantOf = (agent: string): Want => wants()[agent] ?? {};

/** The last question of each account; answers to older ones are not used. */
const last = new Map<string, number>();

export async function readOffer(agent: string, root: string, ask: boolean) {
  if (!agent || !root) return;
  const mine = (last.get(agent) ?? 0) + 1;
  last.set(agent, mine);
  if (ask) setAsking((l) => (l.includes(agent) ? l : [...l, agent]));
  try {
    const q = { agent, root, want: wantOf(agent), ask };
    const o = await call<Offer | null>("ai.options", q, ask ? 90_000 : 20_000);
    if (last.get(agent) !== mine) return;
    if (o) setOffers((all) => ({ ...all, [place(agent, root)]: o }));
    if (ask) setRefused(({ [agent]: _, ...rest }) => rest);
  } catch (e) {
    if (last.get(agent) === mine) setRefused((all) => ({ ...all, [agent]: text(e) }));
  } finally {
    if (last.get(agent) === mine) setAsking((l) => l.filter((x) => x !== agent));
  }
}

/** Chooses for the next session; another model may offer other efforts. */
export function wantIt(agent: string, root: string, choice: Choice, value: unknown) {
  const key = choice.category === "model" ? "model" : choice.id;
  const next = { ...wants(), [agent]: { ...wantOf(agent), [key]: value } };
  setWants(next);
  localStorage.setItem(WANT, JSON.stringify(next));
  setOffers((all) => {
    const o = all[place(agent, root)];
    if (!o) return all;
    const options = o.options.map((c) => (c.id === choice.id ? { ...c, currentValue: value } : c));
    return { ...all, [place(agent, root)]: { ...o, options } };
  });
  if (key === "model") void readOffer(agent, root, true);
}
