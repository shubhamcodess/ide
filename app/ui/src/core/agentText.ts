/** What the sessions of agents look like as data, and what is said of them. No calls here. */

/** `[kind, from, to]`: what a session did when. */
export type Span = [kind: string, from: number, to: number];
export interface Choice {
  id: string;
  name: string;
  category?: string;
  type?: string;
  currentValue?: unknown;
  options?: { value: string; name: string; description?: string; options?: Choice["options"] }[];
}
export interface Place {
  path: string;
  from: number;
  to: number;
  quote: string;
}
export interface Piece {
  title: string;
  text: string;
}
interface Base {
  n: number;
  at: number;
  until: number | null;
  rev: number;
}
export interface Said extends Base {
  kind: "said";
  who: "person" | "agent" | "thought";
  text: string;
  pieces?: Piece[];
}
export interface Out {
  text?: string;
  path?: string;
  old?: string | null;
  new?: string | null;
}
export interface Did extends Base {
  kind: "did";
  call: string;
  title: string;
  tool: string;
  status: string;
  files: { path: string; line?: number | null }[];
  out: Out[];
  input?: Record<string, unknown> | null;
}
export interface Plan extends Base {
  kind: "plan";
  steps: { content: string; status: string }[];
}
export interface Asked extends Base {
  kind: "asked";
  id: string;
  title: string;
  call: string;
  options: { optionId: string; name: string; kind?: string }[];
  answer: string | null;
  by: string | null;
}
export interface Ended extends Base {
  kind: "ended";
  reason: string;
  error: string | null;
}
export type Step = Said | Did | Plan | Asked | Ended;
export type State = "new" | "works" | "asks" | "done" | "failed" | "stopped" | "halted";
export interface Session {
  chat: string;
  agent: string;
  root: string;
  title: string;
  created: number;
  used: number;
  parent: string | null;
  at: Place | null;
  turns: number;
  running: boolean;
  state: State;
  ended: string | null;
  error: string | null;
  /** Below the root, with changes not kept or undone yet. */
  files: string[];
  edits: number;
  want: Record<string, unknown>;
  options: Choice[];
  commands: { name: string; description?: string }[];
  usage: { used?: number; size?: number; cost?: { amount?: number; currency?: string } } | null;
  line: Span[];
  queue: string[];
  asks: Asked[];
  rev: number;
}

/** The word at the end of a lane: what it does now, or how it ended. */
export function stateWord(s: Session): string {
  if (s.state === "works") {
    const now = s.line.at(-1)?.[0];
    return (
      { read: "reading", edit: "editing", run: "running", test: "testing" }[now ?? ""] ?? "working"
    );
  }
  if (s.ended === "sign_in") return "not signed in";
  return (
    {
      new: "new",
      asks: "asks you",
      done: s.files.length ? "to look at" : "done",
      failed: "failed",
      stopped: "stopped",
      halted: "cut short",
    }[s.state] ?? s.state
  );
}
export const KINDS: Record<string, string> = {
  read: "Reads",
  edit: "Edits",
  run: "Runs",
  test: "Tests",
  ask: "Asks you",
  say: "Thinks and writes",
};

export interface Bar {
  kind: string;
  /** Hundredths of the lane. */
  left: number;
  width: number;
  from: number;
  to: number;
}
/** Bars of a lane between two moments; each at least a sliver, so that nothing short is lost. */
export function barsOf(line: readonly Span[], from: number, to: number): Bar[] {
  const long = Math.max(1, to - from);
  const out: Bar[] = [];
  for (const [kind, a, b] of line) {
    if (b < from || a > to) continue;
    const left = (Math.max(0, a - from) / long) * 100;
    const right = (Math.min(long, b - from) / long) * 100;
    const width = Math.max(0.4, right - left);
    out.push({ kind, left: Math.min(left, 100 - width), width, from: a, to: b });
  }
  return out;
}

/** Less than this is not worth a lane of its own width. */
const LEAST = 3 * 60_000;
/**
 * When the shared time begins: with the first thing one of them did in the last
 * `span` minutes, so that a short morning is not a speck at the right.
 */
export function beginOf(list: readonly Session[], now: number, span: number): number {
  const from = now - span * 60_000;
  let first = now - Math.min(LEAST, span * 60_000);
  for (const s of list)
    for (const [, a, b] of s.line) if (b >= from) first = Math.min(first, Math.max(a, from));
  return first;
}
/**
 * The time a lane shows: all lanes that did something since `from` have the same
 * one, so they can be compared; an older session has its own.
 */
export function windowOf(
  s: Session,
  now: number,
  from: number,
): { from: number; to: number; own: boolean } {
  const last = s.line.at(-1)?.[2] ?? s.used;
  if (s.running || last >= from) return { from, to: now, own: false };
  return { from: s.line[0]?.[1] ?? s.created, to: Math.max(last, s.created + 1), own: true };
}

const RANK: Record<string, number> = { asks: 0, works: 1 };
/** Those that wait for the person first, then those at work, then the latest. */
export const inOrder = (list: readonly Session[]) =>
  [...list].sort((a, b) => (RANK[a.state] ?? 2) - (RANK[b.state] ?? 2) || b.used - a.used);

export function fits(s: Session, query: string, agentName: string): boolean {
  const all = `${s.title} ${agentName} ${s.root.split(/[\\/]/).pop()} ${s.files.join(" ")}`;
  const hay = all.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((w) => hay.includes(w));
}

/** "12 s", "3 min", "1 h 20 min". */
export function lasted(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s} s`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}`;
}

/** The verb of a step and what it is about, so that a list of them reads quickly. */
export function stepOf(d: Did): { verb: string; about: string; code: boolean } {
  const command = typeof d.input?.command === "string" ? d.input.command : "";
  const file = d.files[0]?.path ?? d.out.find((o) => o.path)?.path;
  const name = file?.split(/[\\/]/).pop();
  const more = new Set([...d.files.map((f) => f.path), ...d.out.flatMap((o) => o.path ?? [])]).size;
  const files = name ? (more > 1 ? `${name} and ${more - 1} more` : name) : "";
  const title = d.title.replace(/^`(.*)`$/s, "$1");
  switch (d.tool) {
    case "read":
      return { verb: "Read", about: files || title, code: !!files };
    case "edit":
      return { verb: "Edited", about: files || title, code: !!files };
    case "delete":
      return { verb: "Deleted", about: files || title, code: !!files };
    case "move":
      return { verb: "Moved", about: files || title, code: !!files };
    case "search":
      return {
        verb: "Searched",
        about: title.replace(/^(search(ed)?|grep|find)\s+(for\s+)?/i, ""),
        code: false,
      };
    case "fetch":
      return { verb: "Fetched", about: title.replace(/^fetch(ed)?\s+/i, ""), code: false };
    case "execute":
      return { verb: "Ran", about: (command || title).split("\n")[0] ?? "", code: true };
    default:
      return { verb: "", about: title || "Something", code: false };
  }
}

/** The plan that counts is the last one. */
export const planOf = (steps: readonly Step[]): Plan | undefined =>
  steps.findLast((s): s is Plan => s.kind === "plan");

/** All values of a choice; some agents put them in groups. */
export const valuesOf = (c: Choice): { value: string; name: string; description?: string }[] =>
  (c.options ?? []).flatMap((o) => (o.options ? o.options : [o])) as {
    value: string;
    name: string;
    description?: string;
  }[];

/** Steps by their number, the newer version of each. */
export function joinSteps(was: readonly Step[], more: readonly Step[]): Step[] {
  if (!more.length) return was as Step[];
  const by = new Map(was.map((s) => [s.n, s]));
  for (const s of more) if ((by.get(s.n)?.rev ?? -1) <= s.rev) by.set(s.n, s);
  return [...by.values()].sort((a, b) => a.n - b.n);
}
