/**
 * Hooks (ADR-0102, ADR-0131): what the app does or says at a moment of an
 * agent's work, set once for every agent, tried before it counts.
 */
import { createSignal } from "solid-js";
import { agentPrefs, longSound } from "./agentPrefs";
import { current, openPage, openSession } from "./agents";
import { chime, readyToSound } from "./chime";
import { notify } from "./notify";
import type { HooksOf } from "./plugins";
import { savePref } from "./prefs";
import { type Ready, setReady } from "./ready";
import { call, subscribe } from "./rpc";
import { rootsHere } from "./rules";

export type On =
  | "start"
  | "sent"
  | "before"
  | "after"
  | "edit"
  | "helper"
  | "helped"
  | "compact"
  | "compacted"
  | "waits"
  | "end"
  | "close";
export type Does = "run" | "say" | "refuse" | "ask" | "allow" | "change" | "tool" | "call";
/** As `ai.hooks` holds it. */
export interface Hook {
  name?: string;
  on: On;
  match?: string | string[];
  do?: Does;
  run?: string;
  text?: string;
  tool?: string;
  args?: Record<string, unknown>;
  url?: string;
  /** Its program was made for the hooks of this agent. */
  like?: "claude" | "copilot";
  agents?: string[];
  projects?: string[];
  seconds?: number;
  off?: boolean;
}
export interface Kept {
  id: string;
  hook: Hook;
  problem?: string;
  fails?: number;
  off_since?: number | null;
  why?: string;
}
export interface OfProject {
  root: string;
  path: string;
  stands: "on" | "waits" | "changed" | "gone" | "bad";
  problem?: string;
  /** What has a yes now. */
  counts: Kept[] | null;
  /** What the file holds, when it has none. */
  hooks?: Kept[];
  text?: string;
  sum?: string;
}
export interface Run {
  at: number;
  id: string;
  name: string;
  on: On;
  chat: string;
  about: string;
  result: string;
  code: number | null;
  ms: number;
  output: string;
}
export interface Found {
  kind: string;
  path: string;
  problem?: string;
  hooks?: Hook[];
  left?: { event: string; what: string | null; why: string }[];
}
export interface Tried {
  fits: boolean;
  gets?: unknown;
  result?: string;
  code?: number | null;
  ms?: number;
  output?: string;
}

export const WHEN: { value: On; label: string; about: string }[] = [
  { value: "start", label: "When a session starts", about: "Add the ticket, rules, a note" },
  { value: "sent", label: "Before a message is sent", about: "Add to it, or hold it back" },
  { value: "before", label: "Before a command or a change", about: "Refuse, ask, allow, change" },
  { value: "after", label: "After a command or a change", about: "Write it down, look at it" },
  { value: "edit", label: "After files were changed", about: "Format, check, test" },
  { value: "helper", label: "When a helper starts", about: "Another agent it calls for a part" },
  { value: "helped", label: "When a helper is done", about: "Look at what it did" },
  { value: "compact", label: "Before a session is compacted", about: "Keep the whole of it" },
  { value: "compacted", label: "After a session was compacted", about: "Tell someone" },
  { value: "waits", label: "When an agent waits for you", about: "Tell your phone" },
  { value: "end", label: "When an agent is done", about: "Keep the transcript, tell someone" },
  { value: "close", label: "When a session is deleted", about: "Keep or clean up" },
];
const RUNS: { value: Does; label: string }[] = [
  { value: "run", label: "Run a program" },
  { value: "tool", label: "Use a tool of this app" },
  { value: "call", label: "Call an address on this computer" },
];
const SAYS: { value: Does; label: string }[] = [{ value: "say", label: "Tell the agent" }, ...RUNS];
const GUARDS: { value: Does; label: string }[] = [
  { value: "refuse", label: "Refuse it" },
  { value: "ask", label: "Always ask me" },
  { value: "allow", label: "Allow it without a question" },
  { value: "change", label: "Run another command in its place" },
  { value: "run", label: "Let a program decide" },
  { value: "call", label: "Let an address on this computer decide" },
];
export const choices = (on: On) =>
  on === "before" ? GUARDS : on === "start" || on === "sent" ? SAYS : RUNS;
export const whenOf = (on: On) => WHEN.find((w) => w.value === on)?.label ?? on;
export const doesOf = (h: Hook): Does => h.do ?? "run";
export const listed = (m: Hook["match"]) =>
  (typeof m === "string" ? [m] : (m ?? [])).map((x) => x.trim()).filter(Boolean);
/** Moments that are about something one can name. */
export const NAMES = ["before", "after", "edit", "helper", "helped"];
const RULES = ["refuse", "ask", "allow", "change"];

/** What a hook does, in one line. */
export function saysOf(h: Hook): string {
  const does = choices(h.on).find((d) => d.value === doesOf(h))?.label ?? doesOf(h);
  const what = { run: h.run, tool: h.tool, call: h.url }[doesOf(h) as "run"] ?? "";
  const about = listed(h.match).join(", ") || what || h.text || "";
  return about ? `${does}: ${about}` : does;
}

/** Without what says nothing for this moment. */
export function cleaned(h: Hook): Hook {
  const does = choices(h.on).some((d) => d.value === doesOf(h)) ? doesOf(h) : "run";
  const match = listed(h.match);
  const out: Hook = { on: h.on, do: does };
  if (h.name?.trim()) out.name = h.name.trim();
  if (match.length && NAMES.includes(h.on)) out.match = match;
  if (does === "run") out.run = h.run?.trim();
  else if (does === "tool") {
    out.tool = h.tool?.trim();
    if (h.args && Object.keys(h.args).length) out.args = h.args;
  } else if (does === "call") out.url = h.url?.trim();
  else if (h.text?.trim()) out.text = h.text.trim();
  if (h.like && (does === "run" || does === "call")) out.like = h.like;
  if (h.agents?.length) out.agents = h.agents;
  if (h.projects?.length) out.projects = h.projects;
  if (h.seconds) out.seconds = h.seconds;
  if (h.off) out.off = true;
  return out;
}

const HERE = /^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(:\d+)?([/?]\S*)?$/;
/** Why a hook cannot be kept yet; empty when it can. */
export function lacks(h: Hook): string {
  const c = cleaned(h);
  if (c.do === "run" && !c.run) return "It needs a program to run.";
  if (c.do === "tool" && !c.tool) return "It needs a tool.";
  if (c.do === "call" && !HERE.test(c.url ?? ""))
    return "It needs an address on this computer, such as http://localhost:8080/hook.";
  if (c.do === "say" && !c.text) return "It needs words for the agent.";
  if (c.do === "change" && !c.text) return "It needs the command to run.";
  if (RULES.includes(c.do ?? "") && !listed(c.match).length)
    return "Say what it is about: a command, a file or a tool.";
  return "";
}

export const START: { label: string; hook: Hook }[] = [
  {
    label: "Tell each session its ticket",
    hook: { name: "Ticket", on: "start", do: "say", text: "This work is for {ticket}." },
  },
  {
    label: "Never delete or force",
    hook: {
      name: "Nothing that cannot be undone",
      on: "before",
      do: "refuse",
      match: ["rm -rf *", "git push --force*", "git reset --hard*"],
      text: "Ask the user to do this by hand.",
    },
  },
  {
    label: "Allow the tests",
    hook: {
      name: "Tests",
      on: "before",
      do: "allow",
      match: ["mvn test *", "./mvnw test *", "./gradlew test *"],
    },
  },
  {
    label: "Check after each change",
    hook: {
      name: "Compiles",
      on: "edit",
      do: "run",
      match: ["*.java", "*.kt"],
      run: "mvn -q compile",
    },
  },
];

const [own, setOwn] = createSignal<Kept[] | null>(null);
const [projects, setProjects] = createSignal<OfProject[]>([]);
const [ofPlugins, setOfPlugins] = createSignal<HooksOf[]>([]);
const [runs, setRuns] = createSignal<Run[]>([]);
const [counts, setCounts] = createSignal(true);
const [projectsCount, setProjectsCount] = createSignal(true);
const [trouble, setTrouble] = createSignal("");

export { counts, ofPlugins, own, projects, projectsCount, runs, trouble };

const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));
let turn = 0;
export async function refresh() {
  const mine = ++turn;
  try {
    const r = await call<{
      own: Kept[];
      projects: OfProject[];
      runs: Run[];
      counts: boolean;
      projects_count: boolean;
      ready?: Ready[];
      plugins?: HooksOf[];
    }>("ai.hooks.list", { roots: rootsHere() });
    if (mine !== turn) return;
    setOwn(r.own);
    setOfPlugins(r.plugins ?? []);
    setReady("hooks", r.ready ?? []);
    setProjects(r.projects);
    setRuns(r.runs);
    setCounts(r.counts);
    setProjectsCount(r.projects_count);
    setTrouble("");
  } catch (e) {
    if (mine === turn) setTrouble(saidOf(e));
  }
}
let watched = false;
export function watchHooks() {
  void refresh();
  if (watched) return;
  watched = true;
  let soon: ReturnType<typeof setTimeout> | undefined;
  const mine = ["ai.hooks.", "ai.hook.ran", "settings.changed"];
  void subscribe(mine, (e) => {
    if (!mine.some((m) => String(e.topic).startsWith(m))) return;
    clearTimeout(soon);
    soon = setTimeout(() => void refresh(), 150);
  }).catch(() => {
    watched = false;
  });
}

/** Puts one in place of another, at the end without one. */
export async function keep(hook: Hook, of?: string): Promise<boolean> {
  const all = own() ?? [];
  const done = cleaned(hook);
  const list = of
    ? all.map((k) => (k.id === of ? done : k.hook))
    : [...all.map((k) => k.hook), done];
  return store(list);
}
export const drop = (id: string) =>
  store((own() ?? []).filter((k) => k.id !== id).map((k) => k.hook));
export const take = (hooks: Hook[]) =>
  store([...(own() ?? []).map((k) => k.hook), ...hooks.map(cleaned)]);
async function store(list: Hook[]) {
  const ok = await savePref("ai.hooks", list);
  await refresh();
  return ok;
}
export async function again(id: string) {
  await call("ai.hooks.again", { id });
  await refresh();
}
export async function yes(p: OfProject, on: boolean) {
  await call("ai.hooks.project", { root: p.root, ...(on ? { sum: p.sum } : {}) });
  await refresh();
}
export const look = () =>
  call<{ files: Found[] }>("ai.hooks.found", { roots: rootsHere() }).then((r) => r.files);
export const tryOut = (hook: Hook, step: Record<string, unknown>) =>
  call<Tried>(
    "ai.hooks.try",
    { hook: cleaned(hook), root: rootsHere()[0], chat: current()?.chat ?? "", ...step },
    ((hook.seconds ?? 60) + 20) * 1000,
  );

interface Long {
  chat?: string;
  title?: string;
  minutes?: number;
}
/** Says it when one was switched off, wherever the person is. */
let minded = false;
export function mindHooks() {
  if (minded) return;
  minded = true;
  // A window may only sound after a click or key of the person.
  const first = () => {
    if (!longSound()) return;
    removeEventListener("pointerdown", first);
    removeEventListener("keydown", first);
    readyToSound(true);
  };
  addEventListener("pointerdown", first);
  addEventListener("keydown", first);
  void subscribe(["ai.hooks.changed", "ai.hooks.long_done"], (e) => {
    if (e.topic === "ai.hooks.long_done") {
      const p = e.payload as { data?: Long } & Long;
      const l = p.data ?? p;
      chime("over", true);
      // With the usual notice for each turn there is one already.
      if (!agentPrefs().tell_done)
        notify({
          kind: "success",
          text: `${l.title || "An agent"}: done after ${l.minutes} minutes.`,
          actions: l.chat ? [{ label: "Show", run: () => openSession(l.chat ?? "") }] : [],
        });
      return;
    }
    if (e.topic !== "ai.hooks.changed") return;
    const p = e.payload as { data?: { off?: string }; off?: string } | undefined;
    const off = p?.data?.off ?? p?.off;
    if (off)
      notify({
        kind: "error",
        text: `The hook “${off}” failed again and again, so it is switched off.`,
        actions: [{ label: "Look at it", run: () => openPage("hooks") }],
      });
  }).catch(() => {
    minded = false;
  });
}
