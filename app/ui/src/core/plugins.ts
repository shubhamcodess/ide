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
