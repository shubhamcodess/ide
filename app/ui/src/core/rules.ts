/**
 * What agents are told of how to work (ADR-0130): the person's own instructions,
 * kept as files, beside those of the project, the workspace and the organisation.
 */
import { createSignal } from "solid-js";
import { current, draftOf, folderHere, openPage, setDraft } from "./agents";
import { rootsOf } from "./agentText";
import { ws } from "./layout";
import type { RulesOf } from "./plugins";
import { type Ready, setReady } from "./ready";
import { call, subscribe } from "./rpc";
import type { ForWhom } from "./whom";

export type Level = "org" | "ready" | "own" | "workspace" | "repo" | "session";
export interface Rule extends ForWhom {
  /** The name of its file; empty for a new one. */
  id: string;
  title: string;
  text: string;
  off: boolean;
  /** Only for work on files like these. */
  files: string[];
  problem?: string | null;
  path?: string;
}
export interface Part {
  heading: string;
  body: string;
  level: Level;
  path: string | null;
  locked: boolean;
  /** The agent reads it by itself, so it is not told. */
  itself: boolean;
}
export interface Merged {
  text: string;
  sections: Part[];
  sources: { level: Level; path: string | null }[];
  refused: { heading: string; level: Level; path: string | null }[];
  replaced: {
    heading: string;
    level: Level;
    path: string | null;
    by: Level;
    by_path: string | null;
  }[];
}
/** What an account is told as a session starts. */
export interface Told {
  agent: string;
  letters: number;
  /** Files it reads by itself. */
  itself: string[];
}
export const FROM: Record<Level, string> = {
  org: "Your organisation",
  ready: "From the IDE",
  own: "Yours",
  workspace: "All projects here",
  repo: "This project",
  session: "This session",
};
export const NEW: Rule = {
  id: "",
  title: "",
  text: "",
  off: false,
  agents: [],
  projects: [],
  files: [],
};

const [rules, setRules] = createSignal<Rule[] | null>(null);
const [ofPlugins, setOfPlugins] = createSignal<RulesOf[]>([]);
const [told, setTold] = createSignal<Told[]>([]);
const [counts, setCounts] = createSignal(true);
const [trouble, setTrouble] = createSignal("");
/** Grows when something may be told in another way. */
const [tick, setTick] = createSignal(0);

export { counts, ofPlugins, rules, tick, told, trouble };

const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The folders of the session one is in, else those a new one would have. */
export const rootsHere = () => {
  const s = current();
  if (s) return rootsOf(s);
  const d = draftOf("");
  return [d.root ?? folderHere(), ...(d.also ?? [])].filter(Boolean);
};

let turn = 0;
export async function refresh() {
  const mine = ++turn;
  try {
    const r = await call<{
      own: Rule[];
      told: Told[];
      counts: boolean;
      ready?: Ready[];
      plugins?: RulesOf[];
    }>("ai.rules.list", { roots: rootsHere(), workspace: ws()?.root });
    if (mine !== turn) return;
    setRules(r.own);
    setTold(r.told);
    setOfPlugins(r.plugins ?? []);
    setReady("instructions", r.ready ?? []);
    setCounts(r.counts);
    setTrouble("");
  } catch (e) {
    if (mine === turn) setTrouble(saidOf(e));
  }
  if (mine === turn) setTick((n) => n + 1);
}
let watched = false;
export function watchRules() {
  void refresh();
  if (watched) return;
  watched = true;
  let soon: ReturnType<typeof setTimeout> | undefined;
  const mine = ["ai.rules.", "settings.changed"];
  void subscribe(mine, (e) => {
    if (!mine.some((m) => String(e.topic).startsWith(m))) return;
    clearTimeout(soon);
    soon = setTimeout(() => void refresh(), 120);
  }).catch(() => {
    watched = false;
  });
}

export async function keep(rule: Rule): Promise<string> {
  const { id } = await call<{ id: string }>("ai.rules.save", { rule });
  await refresh();
  return id;
}
export async function drop(id: string) {
  await call("ai.rules.remove", { id });
  await refresh();
}

/** What the last message of this session went with, in place of an account. */
export const SENT = "\nsent";
/** As whom the page shows the whole; empty for the agent of the session. */
export const [asWhom, setAsWhom] = createSignal("");
export function showSent() {
  setAsWhom(SENT);
  openPage("rules");
}

/** `*.java, *.kt` as one writes it. */
export const globsOf = (words: string) => [
  ...new Set(
    words
      .split(/[,\s]+/)
      .map((w) => w.trim())
      .filter(Boolean),
  ),
];

/** Reckoned at four letters a token, in tens. */
export const aboutTokens = (letters: number) =>
  `about ${(Math.round(letters / 40) * 10).toLocaleString("en")} tokens`;

/** An agent looks at the project and drafts it; the person reads it in the question. */
export function askForDraft() {
  const d = draftOf("");
  setDraft("", {
    text:
      d.text ||
      "Look at this project and draft its AGENTS.md: how to build and test it, its languages and versions (Java, Kotlin) as the build says, how the code is laid out, and rules one cannot see in the code. Keep it short and leave out what you are not sure of. If there is one already, keep what still holds. Then show it to me with `instruction_write`, without a title.",
  });
  openPage("");
}
