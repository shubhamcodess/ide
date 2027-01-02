/** What the sessions of agents look like as data, and what is said of them. No calls here. */

import type { Step as GitStep } from "./gitAgent";
import type { Spent } from "./ownText";
import type { TermAsk } from "./termPast";
import { has } from "./wild";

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
/** A picture that goes along with a question, its bytes as base64. */
export interface Picture {
  name: string;
  mime: string;
  data: string;
}
/** Why a session is silent: its agent's server cannot be reached. */
export interface Note {
  host: string;
  /** The settings file that sends the agent there. */
  from: string | null;
  why: "unknown_name" | "no_answer";
}
/** Where something that goes along is from. */
export interface Spot {
  kind: "file" | "folder" | "lines" | "method" | "answer" | "skill";
  /** Full path; none for a part of an answer. */
  path?: string;
  from?: number | null;
  to?: number | null;
}
export interface Piece {
  title: string;
  /** Empty for a whole file or a folder: the agent reads it itself. */
  text: string;
  at?: Spot | null;
}
/** A picture that was sent, kept by the daemon under a name; "" when it is not. */
export interface Shot {
  name: string;
  mime: string;
  file: string;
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
  pictures?: Shot[];
}
export interface Out {
  text?: string;
  path?: string;
  old?: string | null;
  new?: string | null;
  /** A command in a terminal: the agent's name for it, and how it stands. */
  terminal?: string;
  /** The terminal of this app that it runs in; none when the agent runs it itself. */
  term?: number;
  /** Only the end of what it printed. */
  less?: boolean;
  ended?: boolean;
  exit?: number | null;
  stopped?: boolean;
  by_person?: boolean;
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
  /** The tool of this app that it used; the title says what for. */
  ours?: string;
  /** The step of a helper that it belongs to. */
  within?: string;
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
  /** About a tool of this app. */
  ours?: boolean;
  /** Whether several agents shall work on this; the parts are in the team. */
  plan?: boolean;
  /** A skill to add: what is in it can be read before the answer. */
  skill?: { dir: string; files: string[]; programs: string[] };
  /** What Git is to do: every step is seen before the answer. */
  git?: { summary: string; repository: string; branch: string | null; steps: GitStep[] };
}
export interface Ended extends Base {
  kind: "ended";
  reason: string;
  error: string | null;
}
/** What was said was put into a summary, to have room again. */
export interface Compacted extends Base {
  kind: "compacted";
  status: string;
  summary: string;
  error?: string;
  /** Tokens, as the agent told them; 0: not told. */
  before: number;
  after: number;
}
/** Words that wait while the agent works. */
export interface Waiting {
  id: number;
  text: string;
  /** They go into its work by themselves in a moment; else after the turn. */
  soon: boolean;
}
/** What fills the memory of a session: the first group is the whole. */
export interface Fills {
  at: number;
  used?: number | null;
  groups: { title: string; parts: { name: string; tokens: number }[] }[];
  /** The answer as it came, where it could not be read. */
  text: string;
}
export type PanelState = "good" | "warn" | "bad" | "busy" | "off";
type Stated = { state?: PanelState | null };
/** A part of a panel, as the daemon checked it. */
export type PanelPart =
  | { kind: "text"; of: string }
  | { kind: "figures"; of: ({ label: string; value: string; note?: string | null } & Stated)[] }
  | {
      kind: "table";
      of: { columns: string[]; rows: (string | number | ({ text: string } & Stated))[][] };
    }
  | {
      kind: "chart";
      of: {
        kind: "bars" | "line";
        x: string[];
        series: { name: string; values: (number | null)[] }[];
        unit: string;
      };
    }
  | { kind: "states"; of: ({ name: string; note?: string | null } & Stated)[] }
  | { kind: "steps"; of: ({ text: string } & Stated)[] }
  | { kind: "buttons"; of: { label: string; say: string }[] }
  | {
      kind: "form";
      of: {
        say: string;
        fields: {
          label: string;
          kind: "text" | "number" | "choice" | "yes";
          options: string[];
          value?: string | null;
        }[];
      };
    };
/** A small screen that the agent described (ADR-0124). */
export interface PanelStep extends Base {
  kind: "panel";
  title: string;
  parts: PanelPart[];
}
export type Step = Said | Did | Plan | Asked | Ended | PanelStep | Compacted;
export type State = "new" | "works" | "asks" | "done" | "failed" | "stopped" | "halted";
/** Where an agent is in the files, as its last step tells it. */
export interface At {
  path: string;
  line: number | null;
  /** The first line it changes, to find the place in the text as it is now. */
  text: string | null;
  tool: string;
  /** The step is still going on. */
  live: boolean;
  at: number;
}
export interface Session {
  chat: string;
  agent: string;
  root: string;
  /** Folders it works in besides. */
  also?: string[];
  /** Skills switched on or off for all of it. */
  lasting?: Record<string, boolean>;
  /** Notes that went to it and that came of it, by their names. */
  memory?: { off: boolean; used: string[]; learned: string[] };
  title: string;
  created: number;
  used: number;
  parent: string | null;
  /** It may hand parts of its task to other agents. */
  team?: boolean;
  /** The person's own group of sessions of its project. */
  group?: string | null;
  at: Place | null;
  turns: number;
  running: boolean;
  state: State;
  ended: string | null;
  error: string | null;
  /** With changes not kept or undone yet: below the root, or whole paths elsewhere. */
  files: string[];
  edits: number;
  want: Record<string, unknown>;
  options: Choice[];
  commands: { name: string; description?: string }[];
  usage: { used?: number; size?: number; cost?: { amount?: number; currency?: string } } | null;
  /** Tokens it took with a key or a model of one's own, as its server told them. */
  spent?: Spent | null;
  fills?: Fills | null;
  line: Span[];
  queue: Waiting[];
  /** Commands that still run in terminals of the app. */
  terminals?: { term: number; title: string }[];
  asks: Asked[];
  note?: Note | null;
  spot?: At | null;
  rev: number;
}

const IDE = "This is the IDE, not the person. ";
const NEWS = /^News of your (?:team|swarm):\n/;
/** What the app told an agent of a swarm in place of the person, for the person. */
export function newsIn(whole: string): string | undefined {
  if (!whole.startsWith(IDE)) return undefined;
  const text = whole.slice(IDE.length);
  if (text.startsWith("You review")) return "The app gave it the part to review";
  if (text.startsWith("The agent worked on")) return "The part came back; it looks again";
  if (text.startsWith("The check of")) {
    const [, said] = text.split("The end of its output:\n\n");
    return `Its check failed, so it goes on\n${said?.split("\n\nFind out why")[0] ?? ""}`.trim();
  }
  if (text.startsWith("Another agent reviewed")) {
    const said = text.slice(text.indexOf("\n\n") + 2).split("\n\nMake those that")[0];
    return `The reviewer asks for changes, so it goes on\n${said ?? ""}`.trim();
  }
  if (!NEWS.test(text)) return undefined;
  return (text.replace(NEWS, "").split("\n\n")[0] ?? "").replace(/^- \S+ \((.*?)\) /gm, "$1 ");
}

/** What a session does now, or how it ended, in a word. */
export function stateWord(s: Session): string {
  if (s.state === "works") {
    if (s.note) return "cannot reach its server";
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
/** Its name; one that branched off is named by what is said in it first. */
export const titleOf = (s: Pick<Session, "title" | "parent">) =>
  s.title || (s.parent ? "New branch" : "New session");
/** The line of a text an agent is at, from 1; none when it is not there yet. */
export function lineOf(lines: readonly string[], a: Pick<At, "line" | "text">): number | null {
  if (!a.text) return Math.max(1, Math.min(a.line ?? 1, lines.length));
  let best = -1;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i] !== a.text) continue;
    if (best < 0 || (a.line && Math.abs(i + 1 - a.line) < Math.abs(best + 1 - a.line))) best = i;
  }
  return best < 0 ? null : best + 1;
}

export const lastPart = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
export const nameAt = lastPart;

const samePiece = (a: Piece, b: Piece) =>
  a.at?.kind === b.at?.kind &&
  a.at?.path === b.at?.path &&
  a.at?.from === b.at?.from &&
  a.at?.to === b.at?.to &&
  (a.at?.kind === "skill" ? a.title === b.title : !!a.at?.path || a.text === b.text);
/** One thing goes along once; the newer version of it. */
export const withPieces = (had: readonly Piece[], more: readonly Piece[]): Piece[] => [
  ...had.filter((p) => !more.some((m) => samePiece(p, m))),
  ...more,
];
/** "12" or "12–20", for the end of a name. */
export function linesOf(p: Piece): string {
  const { from, to } = p.at ?? {};
  if (!from) return "";
  return to && to !== from ? `${from}–${to}` : `${from}`;
}

/** The words of a person in parts, each drawn as what it is. */
export interface Word {
  kind: "text" | "code" | "block" | "command" | "file" | "link";
  text: string;
}
const PART = /`([^`\n]+)`|(https?:\/\/[^\s<>"'`)\]]+)|(?<=^|\s)@([\w.\-\\/]*\w)/g;
export function cutWords(text: string): Word[] {
  const out: Word[] = [];
  const add = (kind: Word["kind"], t: string) => t && out.push({ kind, text: t });
  const plain = (t: string) => {
    let at = 0;
    for (const m of t.matchAll(PART)) {
      add("text", t.slice(at, m.index));
      if (m[1]) add("code", m[1]);
      else if (m[2]) {
        const url = m[2].replace(/[.,;:!?]+$/, "");
        add("link", url);
        at = m.index + url.length;
        continue;
      } else add("file", m[3] ?? "");
      at = m.index + m[0].length;
    }
    add("text", t.slice(at));
  };
  const command = /^\/[\w:.-]+(?=\s|$)/.exec(text)?.[0] ?? "";
  add("command", command);
  let rest = text.slice(command.length);
  for (;;) {
    const m = /(^|\n)```[^\n]*\n([\s\S]*?)(?:\n```[ \t]*(?:\n|$)|$)/.exec(rest);
    if (!m) break;
    plain(rest.slice(0, m.index));
    add("block", m[2] ?? "");
    rest = rest.slice(m.index + m[0].length);
  }
  plain(rest);
  return out;
}
/** What came out of a tool, without the fence some programs put around all of it. */
export function unfenced(text: string): string {
  const m = /^\s*(`{3,})[^\n`]*\n([\s\S]*?)\n?\1[ \t]*\s*$/.exec(text);
  return m && !(m[2] ?? "").includes(m[1] as string) ? (m[2] ?? "") : text;
}
const within = (f: string, dir: string) =>
  f.startsWith(dir) && /[\\/]/.test(f.slice(dir.length, dir.length + 1) || dir.slice(-1));
/**
 * One more folder, or one less. A folder and one inside it are never both
 * there: the one chosen last counts. The last one stays.
 */
export function flipFolder(roots: readonly string[], f: string): string[] {
  const rest = roots.filter((r) => r !== f);
  if (rest.length < roots.length) return rest.length ? rest : [...roots];
  return [...roots.filter((r) => !within(r, f) && !within(f, r)), f];
}
/** Every folder it works in, the first one first. */
export const rootsOf = (s: Pick<Session, "root" | "also">) => [s.root, ...(s.also ?? [])];
export const projectsOf = (s: Pick<Session, "root" | "also">) => rootsOf(s).map(nameAt);
/** "shop", "shop and prices", "shop and 2 more". */
export function sayProjects(names: readonly string[]): string {
  const [first = "", second] = names;
  if (!second) return first;
  return `${first} and ${names.length > 2 ? `${names.length - 1} more` : second}`;
}
/** The whole path of a file a session speaks of. */
export const pathIn = (s: Pick<Session, "root">, file: string) =>
  /^([\\/]|[A-Za-z]:)/.test(file) ? file : `${s.root}/${file}`;

/** A file as a person reads it: of another project, with that project's name before it. */
export function shownPath(s: Pick<Session, "root" | "also">, file: string): string {
  const of = (s.also ?? []).find((r) => file.startsWith(`${r}/`) || file.startsWith(`${r}\\`));
  return of ? `${nameAt(of)}/${file.slice(of.length + 1)}` : file;
}

const DAY = 86_400_000;
export type By = "day" | "project" | "agent";
export interface Group {
  /** What it is known by; its title can be there twice. */
  key: string;
  title: string;
  list: Session[];
  /** A group the person made, of the sessions of one project. */
  own?: { root: string; name: string };
  /** The key of the group it stands in. */
  under?: string;
  /** All sessions of another organisation. */
  org?: boolean;
}
/**
 * The session one hangs on in the list: what it branched off, or what started
 * it, unless the person put either of them elsewhere.
 */
export function upIn(list: readonly Session[], pinned: readonly string[] = []) {
  const there = new Map(list.map((s) => [s.chat, s]));
  return (s: Session): Session | undefined => {
    const p = s.parent ? there.get(s.parent) : undefined;
    return p && !pinned.includes(s.chat) && (p.group || "") === (s.group || "") ? p : undefined;
  };
}
/**
 * The parts of the list: who needs the person, who works, those that were
 * pinned, the person's own groups, and the rest by day, by project or by agent.
 * What hangs on another session comes right after it, wherever that one is.
 */
export function groupsOf(
  list: readonly Session[],
  now: number,
  by: By = "day",
  pinned: readonly string[] = [],
  agentName: (id: string) => string = (id) => id,
): Group[] {
  const midnight = new Date(now).setHours(0, 0, 0, 0);
  const up = upIn(list, pinned);
  const kids = new Map<string, Session[]>();
  for (const s of [...list].sort((a, b) => a.created - b.created)) {
    const p = up(s)?.chat;
    if (p) kids.set(p, [...(kids.get(p) ?? []), s]);
  }
  const family = (s: Session): Session[] => [s, ...(kids.get(s.chat) ?? []).flatMap(family)];
  const plain = (title: string): Group => ({ key: title, title, list: [] });
  const part = (s: Session, used: number): Group => {
    const pin = pinned.includes(s.chat);
    if (s.group && !pin) {
      const own = { root: s.root, name: s.group };
      const under = by === "project" ? nameAt(s.root) : undefined;
      return { key: `${s.root}\n${s.group}`, title: s.group, list: [], own, under };
    }
    if (s.state === "asks") return plain("Asks you");
    if (s.running) return plain("At work");
    if (pin) return plain("Pinned");
    if (by === "project") return plain(nameAt(s.root));
    if (by === "agent") return plain(agentName(s.agent));
    if (used >= midnight) return plain("Today");
    if (used >= midnight - DAY) return plain("Yesterday");
    return plain(used >= midnight - 6 * DAY ? "This week" : "Earlier");
  };
  const out = new Map<string, Group>();
  const have = (g: Group) => {
    const was = out.get(g.key);
    if (was) return was;
    out.set(g.key, g);
    return g;
  };
  const done = new Set<string>();
  for (const s of inOrder(list)) {
    let top = s;
    for (let p = up(top); p; p = up(top)) top = p;
    if (done.has(top.chat)) continue;
    done.add(top.chat);
    const all = family(top);
    const g = part(top, Math.max(...all.map((x) => x.used)));
    if (g.under) have(plain(g.under));
    have(g).list.push(...all);
  }
  const first = ["Asks you", "At work", "Pinned"];
  const rank = (g: Group) => (g.own ? 3 : (first.indexOf(g.key) + 1 || 9) - 1);
  const flat = [...out.values()].filter((g) => !g.under);
  flat.sort((a, b) => rank(a) - rank(b) || (a.own && b.own ? a.title.localeCompare(b.title) : 0));
  const inside = [...out.values()].filter((g) => g.under);
  inside.sort((a, b) => a.title.localeCompare(b.title));
  return flat.flatMap((g) => [g, ...inside.filter((x) => x.under === g.key)]);
}

const RANK: Record<string, number> = { asks: 0, works: 1 };
/** Those that wait for the person first, then those at work, then the latest. */
export const inOrder = (list: readonly Session[]) =>
  [...list].sort((a, b) => (RANK[a.state] ?? 2) - (RANK[b.state] ?? 2) || b.used - a.used);

export function fits(s: Session, query: string, agentName: string): boolean {
  const all = `${s.title} ${s.group ?? ""} ${agentName} ${projectsOf(s).join(" ")} ${s.files.join(" ")}`;
  const hay = all.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((w) => has(hay, w));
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
/** A command without the way to its folder before it: that is no news. */
export function commandIn(command: string): string {
  const way = /^\s*cd\s+(?:"[^"]*"|'[^']*'|\S+)\s*(?:&&|;|\n)\s*/;
  let c = command;
  while (way.test(c) && c.replace(way, "").trim()) c = c.replace(way, "");
  const lines = c
    .trim()
    .split("\n")
    .filter((l) => l.trim() && !/^\s*#/.test(l));
  return (lines[0] ?? c.trim()) + (lines.length > 1 ? " …" : "");
}
/** Steps that only keep the agent's own list, which is shown as such. */
export const keepsList = (d: Did) =>
  Array.isArray(d.input?.todos) ||
  (d.tool === "think" && /^((create|update|get) task\b|list tasks|update todos)/i.test(d.title));
/** What came out, in a few words for the end of the line. */
export function cameOut(d: Did): string {
  const bad = d.out.find((o) => typeof o.exit === "number" && o.exit !== 0);
  if (bad) return `exit ${bad.exit}`;
  if (d.status === "failed") return "failed";
  if (d.status !== "completed" || !["read", "search"].includes(d.tool) || d.ours) return "";
  const text = unfenced(d.out.map((o) => o.text ?? "").join("\n")).trim();
  const n = text ? text.split("\n").length : 0;
  return n > 1 ? `${n} lines` : "";
}
/** What it was given, but for what the line or the parts below say already. */
export function givenTo(d: Did): [string, string][] {
  if (["edit", "delete", "move"].includes(d.tool)) return [];
  return Object.entries(d.input ?? {}).flatMap(([k, v]): [string, string][] => {
    if (v === null || v === "" || (d.tool === "execute" && ["command", "description"].includes(k)))
      return [];
    const t = typeof v === "string" ? v : JSON.stringify(v, null, 2);
    return [[k.replace(/_/g, " "), t.length > 4000 ? `${t.slice(0, 4000)}…` : t]];
  });
}
/** What came out, as one reads it: JSON in lines of its own. */
export function readable(text: string): string {
  const t = unfenced(text).replace(/\n+$/, "");
  if (!/^\s*[[{]/.test(t) || t.length > 200_000) return t;
  try {
    return JSON.stringify(JSON.parse(t), null, 2);
  } catch {
    return t;
  }
}

export function stepOf(d: Did): { verb: string; about: string; code: boolean } {
  const command = typeof d.input?.command === "string" ? d.input.command : "";
  const file = d.files[0]?.path ?? d.out.find((o) => o.path)?.path;
  const name = file?.split(/[\\/]/).pop();
  const more = new Set([...d.files.map((f) => f.path), ...d.out.flatMap((o) => o.path ?? [])]).size;
  const files = name ? (more > 1 ? `${name} and ${more - 1} more` : name) : "";
  const title = d.title.replace(/^`(.*)`$/s, "$1");
  if (d.ours) return { verb: "", about: title.split("\n")[0] ?? "", code: false };
  const about = d.input?.description;
  if ((d.input?.subagent_type || d.input?.agent_type) && typeof about === "string" && about)
    return { verb: "Helper:", about, code: false };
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
      return typeof d.input?.description === "string" && d.input.description.trim()
        ? { verb: "", about: d.input.description.trim(), code: false }
        : { verb: "Ran", about: commandIn(command || title), code: true };
    default:
      return {
        verb: "",
        about: /^toolsearch$/i.test(title)
          ? "Looked for tools"
          : title.replace(/^mcp__(.+?)__(.+)$/, (_, s, t) => `${s}: ${t.replace(/_/g, " ")}`) ||
            "Something",
        code: false,
      };
  }
}

export type Sort = "changes" | "commands" | "reading" | "questions" | "terminal";
/** One thing an agent did, among those of all sessions. */
export interface Deed {
  id: string;
  chat: string;
  at: number;
  sort: Sort;
  bad: boolean;
  /** At it now. */
  live: boolean;
  verb: string;
  about: string;
  code: boolean;
  /** The words after it: how it was allowed, or how it went. */
  note: string;
  step: Did | Asked;
  /** A question of a terminal: it has no session. */
  asked?: TermAsk;
}
const SORT: Record<string, Sort> = {
  edit: "changes",
  delete: "changes",
  move: "changes",
  read: "reading",
  search: "reading",
  fetch: "reading",
};
/** What a session did, for the list of all that agents do. */
export function deedsOf(chat: string, steps: readonly Step[], running: boolean): Deed[] {
  return steps.flatMap((s): Deed[] => {
    const base = { id: `${chat}:${s.n}`, chat, at: s.at };
    if (s.kind === "did") {
      const bad = s.status === "failed";
      const live = running && !bad && s.status !== "completed";
      const took = s.until ? s.until - s.at : 0;
      return [
        {
          ...base,
          ...stepOf(s),
          sort: SORT[s.tool] ?? "commands",
          bad,
          live,
          note: bad ? "failed" : took >= 1000 ? lasted(took) : "",
          step: s,
        },
      ];
    }
    if (s.kind !== "asked") return [];
    const by = { setting: "by your settings", rule: "by a rule", cancelled: "not answered" }[
      s.by ?? ""
    ];
    return [
      {
        ...base,
        sort: "questions",
        bad: false,
        live: running && !s.by,
        verb: "Asked",
        about: s.title,
        code: false,
        note: [s.by === "cancelled" ? "" : s.answer, by].filter(Boolean).join(", "),
        step: s,
      },
    ];
  });
}

/** What a row of steps came to: "Read 3 files, ran 2 commands". */
export function sumOf(steps: readonly Did[]): string {
  const read = new Set<string>();
  let looked = 0;
  let ran = 0;
  let other = 0;
  let ours = 0;
  for (const s of steps) {
    if (s.ours) ours++;
    else if (s.tool === "read") read.add(s.files[0]?.path ?? s.title);
    else if (s.tool === "search" || s.tool === "fetch") looked++;
    else if (s.tool === "execute") ran++;
    else other++;
  }
  const many = (n: number, one: string, more: string) => (n === 1 ? one : `${n} ${more}`);
  const says = [
    read.size && `read ${many(read.size, "a file", "files")}`,
    looked && `searched ${looked === 1 ? "once" : `${looked} times`}`,
    ran && `ran ${many(ran, "a command", "commands")}`,
    ours && `used ${many(ours, "a tool of this app", "tools of this app")}`,
    other && `used ${many(other, "a tool", "tools")}`,
  ]
    .filter(Boolean)
    .join(", ");
  return says.charAt(0).toUpperCase() + says.slice(1);
}

/** What the agent asks to do, for the head of its question. */
export const wantsTo = (tool: string | undefined): string =>
  ({
    read: "wants to read",
    search: "wants to search",
    fetch: "wants to open a web page",
    edit: "wants to change a file",
    delete: "wants to delete",
    move: "wants to move",
    execute: "wants to run a command",
  })[tool ?? ""] ?? "asks";

/** Why nothing comes, and what helps. */
export function noteText(n: Note): string {
  const where = n.from ? "" : " Is this computer online?";
  const says =
    n.why === "unknown_name"
      ? `The address ${n.host} is not known here.`
      : `${n.host} does not answer.`;
  return `${says}${where}`;
}

/** The plan that counts is the last one. */
export const planOf = (steps: readonly Step[]): Plan | undefined =>
  steps.findLast((s): s is Plan => s.kind === "plan");

/** What a chooser shows: "Opus 5.6" rather than "Default (recommended)", "Effort: default" rather than "Default". */
export function faceOf(c: Choice): string {
  if (c.type === "boolean") return `${c.name}: ${c.currentValue === true ? "on" : "off"}`;
  const v = valuesOf(c).find((x) => x.value === String(c.currentValue ?? ""));
  const name = (v?.name ?? "").replace(/\s*\([^)]*\)$/, "");
  if (name && !/^default$/i.test(name)) return name;
  const says = v?.description?.trim() ?? "";
  if (says && says.length <= 24) return says;
  return `${c.name}: ${name.toLowerCase() || "default"}`;
}
/** How long ago, as short as a list needs it: "now", "12 min", "3 h", "2 d", "4 Dec". */
export function shortAgo(at: number, now = Date.now()): string {
  const min = Math.max(0, now - at) / 60_000;
  if (min < 1) return "now";
  if (min < 60) return `${Math.floor(min)} min`;
  if (min < 24 * 60) return `${Math.floor(min / 60)} h`;
  if (min < 7 * 24 * 60) return `${Math.floor(min / 1440)} d`;
  return new Date(at).toLocaleDateString([], { day: "numeric", month: "short" });
}
/** All values of a choice; some agents put them in groups. */
export const valuesOf = (c: Choice): { value: string; name: string; description?: string }[] =>
  c.type === "boolean"
    ? [
        { value: "true", name: "On" },
        { value: "false", name: "Off" },
      ]
    : ((c.options ?? []).flatMap((o) => (o.options ? o.options : [o])) as {
        value: string;
        name: string;
        description?: string;
      }[]);

/** Steps by their number, the newer version of each. */
export function joinSteps(was: readonly Step[], more: readonly Step[]): Step[] {
  if (!more.length) return was as Step[];
  const by = new Map(was.map((s) => [s.n, s]));
  for (const s of more) if ((by.get(s.n)?.rev ?? -1) <= s.rev) by.set(s.n, s);
  return [...by.values()].sort((a, b) => a.n - b.n);
}

/** Where each choice of an agent has its place: at the left what it does and may, at the right its model. */
export function sortOut(list: readonly Choice[]) {
  const some = list.filter((c) => valuesOf(c).length > 1);
  const at = (what: string) => some.filter((c) => (c.category ?? c.id) === what);
  const left = [...at("mode"), ...at("permissions")];
  const [model] = at("model");
  const rest = some.filter((c) => c !== model && !left.includes(c));
  const effort = (c: Choice) => ((c.category ?? c.id) === "thought_level" ? 0 : 1);
  return { left, model, rest: rest.sort((a, b) => effort(a) - effort(b)) };
}
/** What was chosen beside the model, in a word each; what is as usual is not said. */
export const extrasOf = (list: readonly Choice[]): string[] =>
  list.flatMap((c) => {
    if (c.type === "boolean") return c.currentValue === true ? [c.name] : [];
    const face = faceOf(c);
    return face.startsWith(`${c.name}: `) ? [] : [face];
  });
/** It goes on without asking the person anything. */
export const freeHand = (c: Choice) =>
  /bypass|allow.?all|autopilot|full.?access|yolo|dont.?ask/i.test(
    `${c.currentValue ?? ""} ${faceOf(c)}`,
  );
/** The folder of a file in a few words, where it begins and where it ends: "pay/…/shop". */
export function shortFolder(path: string): string {
  const all = path.split("/").slice(0, -1);
  return all.length > 2 ? `${all[0] || "/"}/…/${all.at(-1)}` : all.join("/");
}
