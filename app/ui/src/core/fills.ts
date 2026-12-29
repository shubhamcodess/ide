/**
 * What an agent told of its memory of a session, sorted: what is in it, and
 * what it only knows of. The agent is asked once, since its answer stays in the
 * conversation; from then on the messages grow by what the total grew.
 */
import type { Fills } from "./agentText";

export interface Filled {
  name: string;
  tokens: number;
  /** What it is made of, the largest first. */
  of: { name: string; tokens: number }[];
}
export interface Sorted {
  inside: Filled[];
  /** Known by name and read when it is needed; it takes no room now. */
  waiting: Filled[];
  more: Fills["groups"];
  /** Kept free by the agent for compacting. */
  buffer: number;
  /** Where it compacts by itself, when the agent told. */
  limit?: number;
}

const KEPT = /compact|^buffer$/i;
const LATER = /\s*\(deferred\)\s*$/i;
const plain = (s: string) => s.replace(LATER, "").trim().toLowerCase();

export function sorted(fills: Fills, used?: number | null): Sorted {
  // Some agents give their answer twice.
  const seen = new Set<string>();
  const groups = fills.groups.filter((g) => {
    const key = JSON.stringify([g.title, g.parts]);
    return !seen.has(key) && !!seen.add(key);
  });
  const [whole, ...details] = groups;
  const all = whole?.parts ?? [];
  const free = all.find((p) => /^free\b/i.test(p.name))?.tokens;
  const buffer = all.find((p) => KEPT.test(p.name))?.tokens ?? 0;
  const parts = all.filter((p) => !/^free\b/i.test(p.name) && !KEPT.test(p.name));
  const taken = new Set<number>();
  const rows = parts.map((p) => {
    const twice = parts.filter((o) => plain(o.name) === plain(p.name)).length > 1;
    const at = twice ? -1 : details.findIndex((g) => plain(g.title) === plain(p.name));
    if (at >= 0) taken.add(at);
    const of = [...(details[at]?.parts ?? [])].sort((a, b) => b.tokens - a.tokens);
    return { name: p.name, tokens: p.tokens, of };
  });
  const inside = rows.filter((r) => !LATER.test(r.name));
  const sum = inside.reduce((n, r) => n + r.tokens, 0);
  const grew = (used ?? 0) - (fills.used ?? sum);
  const said = inside.find((r) => /^messages$/i.test(r.name));
  if (said && fills.used && grew > 0) said.tokens += grew;
  return {
    inside: inside.sort((a, b) => b.tokens - a.tokens),
    buffer,
    waiting: rows
      .filter((r) => LATER.test(r.name))
      .map((r) => ({ ...r, name: r.name.replace(LATER, "") })),
    more: details.filter((_, i) => !taken.has(i)),
    ...(free !== undefined ? { limit: sum + free } : {}),
  };
}
