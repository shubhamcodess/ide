/**
 * The teams of agents (ADR-0115): a session that leads, and the parts it handed
 * to others. The daemon keeps them and says when one changes.
 */
import { createSignal } from "solid-js";
import { failed } from "./access";
import { look } from "./agents";
import { call, subscribe } from "./rpc";

export type PartState =
  "planned" | "waits" | "works" | "done" | "failed" | "stopped" | "brought" | "dropped";
export interface TeamPart {
  name: string;
  title: string;
  brief: string;
  root: string;
  after: string[];
  agent: string;
  state: PartState;
  /** The session that does it, once it is begun. */
  chat: string | null;
  dir: string | null;
  branch: string | null;
  /** The commit it began at, with the parts before it. */
  base?: string | null;
  note: string | null;
}
export interface TeamOf {
  chat: string;
  goal: string;
  parts: TeamPart[];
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
/** The part a session does for another one. */
export const partOf = (chat: string): TeamPart | undefined =>
  teams()
    .flatMap((t) => t.parts)
    .find((p) => p.chat === chat);

let follows = false;
const read = () =>
  void call<Answer>("ai.team.list", {}, 20_000).then(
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
  void subscribe(["ai.team.changed"], read);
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
  await tell("ai.team.switch", { chat, on });
  look();
}
export const giveTo = (chat: string, part: string, agent: string) =>
  tell("ai.team.change", { chat, part, agent });
export const leaveOut = (chat: string, part: string) =>
  tell("ai.team.change", { chat, part, leave_out: true });
export const stopPart = (chat: string, part?: string) => tell("ai.team.stop", { chat, part });
export const goOn = (chat: string, part: string) => tell("ai.team.go_on", { chat, part });
export const putAway = (chat: string, part: string) => tell("ai.team.drop", { chat, part });

/** Merges a part into the branch one is on, or only its changes, not committed. */
export async function bringIn(chat: string, p: TeamPart, uncommitted = false) {
  const git = await import("../editor/gitActions");
  if (!git.savedFirst(p.root)) return;
  const { act } = await import("../editor/branches");
  await act(async () => {
    const q = { chat, part: p.name, uncommitted };
    const r = await call<{ conflicts?: unknown[] }>("ai.team.bring", q, 120_000);
    if ((await import("../editor/replay")).clashed(p.root, r)) return undefined;
    return uncommitted ? `${p.title}: in your files, not committed.` : `${p.title}: merged.`;
  });
}
/** How a team stands, in a few words. */
export function teamWords(parts: readonly TeamPart[]): string {
  const n = (s: PartState) => parts.filter((p) => p.state === s).length;
  const says: [PartState, string][] = [
    ["works", "at work"],
    ["waits", "waiting"],
    ["failed", "failed"],
    ["stopped", "stopped"],
    ["done", "ready to bring in"],
    ["brought", "brought in"],
  ];
  return says
    .filter(([s]) => n(s))
    .map(([s, w]) => `${n(s)} ${w}`)
    .join(", ");
}
