/**
 * Swarms (ADR-0115, ADR-0116): a session that leads, and the parts it handed to
 * others. The daemon keeps them and says when one changes.
 */
import { createSignal } from "solid-js";
import { failed } from "./access";
import { look } from "./agents";
import { call, subscribe } from "./rpc";

export type PartState =
  "planned" | "waits" | "works" | "done" | "failed" | "stopped" | "brought" | "dropped";
export type Want = Record<string, unknown>;
/** An account with what was chosen of it: its model, its effort. */
export interface Who {
  agent: string;
  want: Want;
}
/** What a check or a review said. */
export interface Verdict {
  ok: boolean;
  said: string;
}
export interface TeamPart {
  name: string;
  title: string;
  brief: string;
  root: string;
  after: string[];
  agent: string;
  want?: Want;
  size?: "small" | "usual" | "hard";
  /** The command that shows whether it works. */
  check?: string | null;
  /** Skills its agent has to work by. */
  skills?: string[];
  state: PartState;
  /** Where it is while it works. */
  stage?: "writes" | "checks" | "reviews" | "mends";
  /** The session that reviews it. */
  reviewer?: string | null;
  checked?: Verdict | null;
  reviewed?: Verdict | null;
  rounds?: number;
  /** The session that does it, once it is begun. */
  chat: string | null;
  dir: string | null;
  branch: string | null;
  /** The commit it began at, with the parts before it. */
  base?: string | null;
  note: string | null;
  /** It is its turn, but the plan of its account is nearly used. */
  held?: { percent: number; label: string; resets: number | null } | null;
}
/** What is ready, all together in a copy of its own: one for each repository. */
export interface Trial {
  id: string;
  root: string;
  dir: string;
  branch: string;
  base: string;
  head: string;
  parts: string[];
  /** Those that changed the same lines as one before them. */
  clash: string[];
  state: "checks" | "done" | "stopped";
  checks: { command: string; ok: boolean; said: string }[];
  note: string | null;
  /** The parts went on since, or others are ready. */
  old: boolean;
}
export interface TeamOf {
  chat: string;
  goal: string;
  /** Who reviews; nobody when not given. */
  review?: Who | null;
  parts: TeamPart[];
  trials?: Trial[];
}
type Answer = { teams: TeamOf[] };

const [teams, setTeams] = createSignal<TeamOf[]>([]);
const over = (p: TeamPart) => p.state === "brought" || p.state === "dropped";

/** The parts a session handed out, until nothing of them is left to do. */
export function teamOf(chat: string): TeamOf | undefined {
  const t = teams().find((x) => x.chat === chat);
  return t?.parts.some((p) => p.state !== "planned" && !over(p)) ? t : undefined;
}
/** What is only proposed. */
export const plannedOf = (chat: string): TeamPart[] =>
  teams()
    .find((x) => x.chat === chat)
    ?.parts.filter((p) => p.state === "planned") ?? [];
export const reviewOf = (chat: string): Who | null | undefined =>
  teams().find((x) => x.chat === chat)?.review;
/** The part a session does or reviews for another one. */
export const partOf = (chat: string): TeamPart | undefined =>
  teams()
    .flatMap((t) => t.parts)
    .find((p) => p.chat === chat || p.reviewer === chat);

let follows = false;
const read = () =>
  void call<Answer>("ai.swarm.list", {}, 20_000).then(
    (r) => {
      setTeams(r.teams);
      // Parts are sessions of their own, begun by the daemon.
      look();
    },
    () => undefined,
  );
/** From the first look at the agents on. */
export function followTeams() {
  read();
  if (follows) return;
  follows = true;
  void subscribe(["ai.swarm.changed"], read);
}

async function tell(command: string, q: object): Promise<boolean> {
  try {
    const r = await call<Partial<Answer>>(command, q, 120_000);
    if (r.teams) setTeams(r.teams);
    return true;
  } catch (e) {
    failed(e);
    return false;
  }
}
export async function setLeads(chat: string, on: boolean) {
  await tell("ai.swarm.switch", { chat, on });
  look();
}
type Change = { agent?: string; want?: Want; brief?: string; check?: string };
export const changePart = (chat: string, part: string, to: Change) =>
  tell("ai.swarm.change", { chat, part, ...to });
/** An empty agent is nobody. */
export const setReview = (chat: string, agent: string, want: Want = {}) =>
  tell("ai.swarm.change", { chat, reviewer: { agent, want } });
export const leaveOut = (chat: string, part: string) =>
  tell("ai.swarm.change", { chat, part, leave_out: true });
export const stopPart = (chat: string, part?: string) => tell("ai.swarm.stop", { chat, part });
export const goOn = (chat: string, part: string) => tell("ai.swarm.go_on", { chat, part });
export const putAway = (chat: string, part: string) => tell("ai.swarm.drop", { chat, part });

/** Merges what is ready in a copy and runs the checks there once more. */
export const tryAll = (chat: string) => tell("ai.swarm.try", { chat });
export const putTrialAway = (chat: string) => tell("ai.swarm.untry", { chat });
/** Whether there is something to try: two that are ready in one repository. */
export function worthTrying(t: TeamOf): boolean {
  const ready = t.parts.filter((p) => p.state === "done" && p.branch).map((p) => p.root);
  if (!ready.some((r, i) => ready.indexOf(r) !== i)) return false;
  return !t.trials?.length || t.trials.some((x) => x.old || x.state === "stopped");
}
export const fine = (t: Trial) =>
  t.state === "done" && !t.old && !t.note && !t.clash.length && t.checks.every((c) => c.ok);
/** What does not go together, as the person would tell the one that leads. */
export function askToMend(t: Trial, titles: (names: readonly string[]) => string): string {
  const out = [
    `I tried the parts that are ready together, in the copy ${t.dir}. They do not go together yet.`,
  ];
  if (t.clash.length)
    out.push(
      `${titles(t.clash)}: changed the same lines as the parts before it (${titles(t.parts)}).`,
    );
  for (const c of t.checks.filter((x) => !x.ok))
    out.push(`\`${c.command}\` fails there. The end of its output:\n\n${c.said.slice(-3000)}`);
  out.push(
    "Find out which part has to change and send it back with `message_worker`. Do not change the copy.",
  );
  return out.join("\n\n");
}

/** Merges a part into the branch one is on, or only its changes, not committed. */
export async function bringIn(chat: string, p: TeamPart, uncommitted = false): Promise<boolean> {
  const git = await import("../editor/gitActions");
  if (!git.savedFirst(p.root)) return false;
  let whole = false;
  const { act } = await import("../editor/branches");
  await act(async () => {
    const q = { chat, part: p.name, uncommitted };
    const r = await call<{ conflicts?: unknown[] }>("ai.swarm.bring", q, 120_000);
    if ((await import("../editor/replay")).clashed(p.root, r)) return undefined;
    whole = true;
    return uncommitted ? `${p.title}: in your files, not committed.` : `${p.title}: merged.`;
  });
  return whole;
}
/** Those that are ready and nobody has something against, in the order of the plan. */
export function readyOf(parts: readonly TeamPart[]): TeamPart[] {
  const left = parts.filter((p) => p.state === "done" && p.branch && !openIn(p));
  const out: TeamPart[] = [];
  while (left.length) {
    const at = left.findIndex((p) => !left.some((o) => o !== p && p.after.includes(o.name)));
    out.push(...left.splice(Math.max(at, 0), 1));
  }
  return out;
}
/** One after the other; the first that does not go in cleanly ends it. */
export async function bringAll(chat: string, parts: readonly TeamPart[]) {
  for (const p of readyOf(parts)) if (!(await bringIn(chat, p))) return;
}
/** It is done, but its check, its review or the app says: look first. */
export const openIn = (p: TeamPart): boolean =>
  !!p.note || p.checked?.ok === false || p.reviewed?.ok === false;

/** How a swarm stands, in a few words. */
export function teamWords(parts: readonly TeamPart[]): string {
  const look = (p: TeamPart) => p.state === "done" && openIn(p);
  const n = (s: PartState | "look") =>
    parts.filter((p) => (s === "look" ? look(p) : p.state === s && !look(p))).length;
  const says: [PartState | "look", string][] = [
    ["works", "at work"],
    ["waits", "waiting"],
    ["failed", "failed"],
    ["stopped", "stopped"],
    ["look", "to look at"],
    ["done", "ready to bring in"],
    ["brought", "brought in"],
  ];
  return says
    .filter(([s]) => n(s))
    .map(([s, w]) => `${n(s)} ${w}`)
    .join(", ");
}
