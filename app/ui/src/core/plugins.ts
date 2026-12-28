/**
 * Plugins of the agents (ADR-0135): skills, hooks, instructions and MCP
 * servers in one folder. All in one is seen before anything of it counts;
 * then every agent has it, whichever it was made for.
 */
import { createSignal } from "solid-js";
import type { Hook, Kept } from "./hooks";
import type { Server } from "./mcp";
import { call, subscribe } from "./rpc";
import type { Rule } from "./rules";
import type { Skill } from "./skills";
import type { ForWhom } from "./whom";

export interface Named {
  name: string;
  about: string;
  file: string;
}
/** What it asks the person for. */
export interface Asked {
  key: string;
  title: string;
  about: string;
  kind: string;
  required: boolean;
  secret: boolean;
  usual?: Answer;
  options?: string[];
}
export type Answer = string | number | boolean | string[] | null;
export type How = "new" | "changed" | "gone";
/** What is another in it than in the one that is there. */
export interface Changes {
  version: string;
  dir: string;
  parts: { kind: string; name: string; how: How }[];
  files: { file: string; how: How }[];
}
export interface Plugin {
  name: string;
  title: string;
  /** Its files are not those that were agreed to: nothing of it counts. */
  problem?: string;
  about?: string;
  version?: string;
  author?: string;
  homepage?: string;
  dir?: string;
  sum?: string;
  files?: string[];
  programs?: string[];
  skills?: Skill[];
  texts?: Rule[];
  hooks?: { id: string; hook: Hook }[];
  servers?: Server[];
  commands?: Named[];
  helpers?: Named[];
  left?: { what: string | null; why: string }[];
  /** What an agent is told of it as a session starts. */
  letters?: number;
  /** For one that is only looked at: whether the same, or another state of it, is there. */
  had?: boolean | null;
  on?: boolean;
  source?: string;
  added?: number;
  without?: string[];
  for?: Partial<ForWhom>;
  /** Its servers as they are kept now. */
  servers_now?: Server[];
  asks?: Asked[];
  values?: Record<string, Answer>;
  /** Secrets that were given. */
  secrets?: string[];
  /** What it must know before it counts. */
  needs?: string[];
  /** Accounts whose agent has it by itself: ours is not given to them. */
  itself?: string[];
  /** The list it came from. */
  list?: string;
  changes?: Changes;
}

const [plugins, setPlugins] = createSignal<Plugin[] | null>(null);
const [counts, setCounts] = createSignal(true);
const [trouble, setTrouble] = createSignal("");

export { counts, plugins, trouble };

export const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

let turn = 0;
export async function refresh() {
  const mine = ++turn;
  try {
    const r = await call<{ on: boolean; plugins: Plugin[] }>("ai.plugins.list", {}, 60_000);
    if (mine !== turn) return;
    setPlugins(r.plugins);
    setCounts(r.on);
    setTrouble("");
  } catch (e) {
    if (mine === turn) setTrouble(saidOf(e));
  }
}
let watched = false;
export function watchPlugins() {
  void refresh();
  if (watched) return;
  watched = true;
  let soon: ReturnType<typeof setTimeout> | undefined;
  const mine = ["ai.plugins.", "mcp.state", "settings.changed"];
  void subscribe(mine, (e) => {
    if (!mine.some((m) => String(e.topic).startsWith(m))) return;
    clearTimeout(soon);
    soon = setTimeout(() => void refresh(), 150);
  }).catch(() => {
    watched = false;
  });
}

export const look = (source: string) =>
  call<{ plugins: Plugin[] }>("ai.plugins.fetch", { source }, 180_000).then((r) => r.plugins);

/** A yes for just what was seen. Gives the parts that could not be had. */
export const take = (p: Plugin, source: string) =>
  call<{ name: string; missed: { what: string; why: string }[] }>(
    "ai.plugins.take",
    { dir: p.dir, sum: p.sum, source },
    120_000,
  );
export const drop = (name: string) => call("ai.plugins.remove", { name }, 60_000);
export const setPlugin = (name: string, to: { on?: boolean; part?: string } & Partial<ForWhom>) =>
  call("ai.plugins.set", { name, ...to });
export const isOn = (p: Plugin, part: string) => !p.without?.includes(part);

const many = (n: number | undefined, one: string) => (n ? `${n} ${one}${n === 1 ? "" : "s"}` : "");
/** What is in one, in a line. */
export const holds = (p: Plugin) =>
  [
    many(p.skills?.length, "skill"),
    many(p.hooks?.length, "hook"),
    many(p.texts?.length, "instruction"),
    many(p.servers?.length, "MCP server"),
    many(p.commands?.length, "command"),
    many(p.helpers?.length, "helper"),
  ]
    .filter(Boolean)
    .join(", ");

/** Of a plugin, for the pages of hooks and instructions. */
export interface HooksOf {
  name: string;
  title: string;
  hooks: (Kept & { on: boolean })[];
}
export interface RulesOf {
  name: string;
  title: string;
  rules: Rule[];
  on: boolean[];
}

/** One that a list names. */
export interface Entry {
  name: string;
  title: string;
  about: string;
  version: string;
  author: string;
  category: string;
  /** One of this name is there: from this list, or from elsewhere. */
  had: boolean | null;
  /** Why it cannot be had here. */
  cannot: string | null;
}
export interface ListOf {
  source: string;
  read: number | null;
  name?: string;
  about?: string;
  plugins: Entry[];
}
export const LISTS = "ai.plugins.lists";
export const ONLY = "ai.plugins.only_lists";

const [lists, setLists] = createSignal<ListOf[]>([]);
/** Plugins come from the lists only. */
const [only, setOnly] = createSignal(false);

export { lists, only };
/** The lists as they were read; `again` names one to fetch now. */
export async function readLists(again = "") {
  const r = await call<{ lists: ListOf[]; only: boolean }>(
    "ai.plugins.lists",
    again ? { again } : {},
    180_000,
  );
  setLists(r.lists);
  setOnly(r.only);
}
export const fetchOf = (list: string, entry: string) =>
  call<{ plugins: Plugin[] }>("ai.plugins.fetch", { list, entry }, 180_000).then(
    (r) => r.plugins[0],
  );
/** One as it stands now where it came from; nothing changes yet. */
export const check = (name: string) =>
  call<{ plugin: Plugin; source: string }>("ai.plugins.check", { name }, 180_000);

/** What agents have by themselves. */
export interface FoundIn {
  kind: string;
  agents: string[];
  plugins: Plugin[];
}
const [found, setFound] = createSignal<FoundIn[]>([]);

export { found };
export const readFound = () =>
  call<{ found: FoundIn[] }>("ai.plugins.found", {}, 60_000).then((r) => setFound(r.found));

export const answer = (name: string, values: Record<string, Answer>) =>
  call<{ missed: { what: string; why: string }[] }>("ai.plugins.set", { name, values }, 60_000);
export const make = (q: {
  into: string;
  name: string;
  about: string;
  version: string;
  author: string;
  skills: string[];
  hooks: string[];
  texts: string[];
}) => call<{ dir: string; notes: { what: string; why: string }[] }>("ai.plugins.make", q, 60_000);

const KINDS: Record<string, string> = {
  skill: "Skill",
  hook: "Hook",
  server: "MCP server",
  text: "Instruction",
  command: "Command",
  helper: "Helper",
  asks: "Value it asks for",
};
/** The parts that are another, in words; a hook by what it runs. */
export function partsChanged(p: Plugin) {
  return (p.changes?.parts ?? []).map((c) => {
    const hook = c.kind === "hook" && p.hooks?.find((h) => h.id === c.name)?.hook;
    const text = c.kind === "text" && p.texts?.find((t) => t.id === c.name)?.title;
    const asks = c.kind === "asks" && p.asks?.find((a) => a.key === c.name)?.title;
    return {
      how: c.how,
      kind: KINDS[c.kind] ?? c.kind,
      name: (hook && (hook.run ?? hook.url)) || text || asks || c.name,
    };
  });
}
