/** Where topics stand in the code: listeners, senders, streams and settings, in Java and Kotlin. */

import { createSignal } from "solid-js";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { message, place, roots } from "./kafka";
import { call } from "./rpc";
import { has } from "./wild";

export interface Site {
  root: string;
  path: string;
  file: string;
  line: number;
  role: string;
  how: string;
  expr?: string;
}
export interface Links {
  topics: { topic: string; producers: Site[]; consumers: Site[]; config: Site[] }[];
  unresolved: Site[];
  files_scanned: number;
}
const OLD_MS = 30_000;
const [links, setLinks] = createSignal<Links | null>(null);
const [linksError, setLinksError] = createSignal("");
const [looking, setLooking] = createSignal(false);

export { links, linksError, looking };

let of = "";
let at = 0;
/** Reads the code again when what is known is old, belongs elsewhere, or somebody asks. */
export async function findLinks(now = false) {
  const here = place();
  if (of !== here) setLinks(null);
  else if (looking() || (!now && links() && Date.now() - at < OLD_MS)) return;
  of = here;
  if (!here) return;
  setLooking(true);
  try {
    const r = await call<Links>("kafka.links", { roots: roots() }, 180_000);
    if (of !== here) return;
    at = Date.now();
    setLinks(r);
    setLinksError("");
  } catch (e) {
    if (of === here) setLinksError(message(e));
  } finally {
    if (of === here) setLooking(false);
  }
}

export type Row =
  { kind: "topic"; topic: string; sites: number } | { kind: "site"; site: Site; does: string };
const all = (t: Links["topics"][number]): Row[] => [
  ...t.producers.map((site) => ({ kind: "site" as const, site, does: "sends" })),
  ...t.consumers.map((site) => ({ kind: "site" as const, site, does: "reads" })),
  ...t.config.map((site) => ({ kind: "site" as const, site, does: "names it" })),
];
/** The list as it is shown: each topic with its places. */
export function rowsOf(l: Links, words = "", only = ""): Row[] {
  const want = words.toLowerCase().split(/\s+/).filter(Boolean);
  const out: Row[] = [];
  for (const t of l.topics) {
    if (only) {
      if (t.topic === only) out.push(...all(t));
      continue;
    }
    const named = want.every((w) => has(t.topic.toLowerCase(), w));
    const sites = all(t).filter(
      (r) =>
        named ||
        (r.kind === "site" && want.every((w) => has(`${t.topic} ${r.site.path}`.toLowerCase(), w))),
    );
    if (sites.length) out.push({ kind: "topic", topic: t.topic, sites: sites.length }, ...sites);
  }
  return out;
}
/** Opens the place as a file of what is open, so it is the same tab as elsewhere. */
export function showSite(s: Site) {
  const whole = `${s.root.replace(/[\\/]+$/, "")}/${s.path}`;
  const r = relative(whole) ?? { root: s.root, path: s.path };
  goTo(r.root, r.path, s.line);
}
