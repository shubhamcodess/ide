/**
 * What is said about a pull request (U4e, ADR-0059): the threads on the
 * server, the comments written here and not sent, and on which line of the
 * text that is shown each of them stands. A comment belongs to lines of one
 * commit; when another one is shown the lines are found again, or it is said
 * that they are gone.
 */
import { createSignal } from "solid-js";
import { createStore, produce, reconcile, unwrap } from "solid-js/store";
import { diffLines, type LineEdit } from "../editor/lineDiff";
import { text } from "./access";
import { notify } from "./notify";
import type { Trouble } from "./pulls";
import { call } from "./rpc";

export type Side = "old" | "new";
export interface Said {
  who: string;
  body: string;
  at: string;
  url: string;
  mine: boolean;
}
export interface Thread {
  id: string;
  path: string;
  side: Side;
  /** Lines of `sha`; none when it is about the file as a whole. */
  from: number | null;
  to: number | null;
  sha: string | null;
  whole: boolean;
  outdated: boolean;
  resolved: boolean;
  by: string | null;
  can_reply: boolean;
  can_resolve: boolean;
  hunk: string | null;
  total: number;
  comments: Said[];
}
export interface Comment {
  id: string;
  kind: "comment";
  path: string;
  side: Side;
  from: number;
  to: number;
  sha: string;
  body: string;
  suggestion: string | null;
  quote: string;
}
export interface Reply {
  id: string;
  kind: "reply";
  thread: string;
  body: string;
}
export interface Summary {
  id: "summary";
  kind: "summary";
  body: string;
}
export type Item = Comment | Reply | Summary;

/** Which pull request, as this folder has it. */
export interface Pr {
  root: string;
  number: number;
}
/** One file of it as it is shown: its text at `head`, before it at `from`. */
export interface PrFile extends Pr {
  path: string;
  head: string;
  from: string;
}
export interface Talk {
  threads: Thread[];
  drafts: Item[];
  me?: string | null;
  own?: boolean | null;
  open?: boolean | null;
  more?: boolean | null;
  at?: number | null;
  problem?: Trouble | null;
}

const clean = (root: string) => root.replace(/[\\/]+$/, "");
const idOf = (p: Pr) => `${clean(p.root)}#${p.number}`;
const [talks, setTalks] = createStore<Record<string, Talk>>({});
export const talkOf = (p: Pr): Talk | undefined => talks[idOf(p)];

export async function loadTalk(p: Pr, kept = false): Promise<void> {
  const id = idOf(p);
  try {
    const t = await call<Talk>("pulls.threads", { root: p.root, number: p.number, kept }, 60_000);
    const next = { ...t, threads: t.threads ?? [] };
    // Said once by a read that asked; a read of what is kept does not take it away.
    if (kept && talks[id]) next.problem = unwrap(talks[id]).problem;
    setTalks(id, reconcile(next));
  } catch (e) {
    if (!talks[id]) setTalks(id, { threads: [], drafts: [] });
    if (!kept) notify({ kind: "error", text: text(e) });
  }
}
/** The same pull request can be open in its review copy and on its page. */
const everywhere = (number: number) =>
  Promise.all(
    Object.keys(talks)
      .filter((id) => id.endsWith(`#${number}`))
      .map((id) => loadTalk({ root: id.slice(0, id.lastIndexOf("#")), number }, true)),
  );

export async function saveItem(p: Pr, item: Item): Promise<boolean> {
  try {
    await call("pulls.draft.save", { root: p.root, number: p.number, item });
  } catch (e) {
    notify({ kind: "error", text: text(e) });
    return false;
  }
  await everywhere(p.number);
  return true;
}
export async function dropItem(p: Pr, item: Item) {
  try {
    await call("pulls.draft.drop", { root: p.root, number: p.number, ids: [item.id] });
  } catch (e) {
    return void notify({ kind: "error", text: text(e) });
  }
  await everywhere(p.number);
  notify({
    kind: "info",
    text: item.kind === "reply" ? "Reply removed." : "Comment removed.",
    actions: [{ label: "Undo", run: () => void saveItem(p, item) }],
  });
}
export async function resolveThread(p: Pr, t: Thread) {
  try {
    const a = await call<{ problem?: Trouble }>(
      "pulls.thread.resolve",
      { root: p.root, thread: t.id, resolved: !t.resolved },
      60_000,
    );
    if (a.problem) return void notify({ kind: "error", text: a.problem.message });
  } catch (e) {
    return void notify({ kind: "error", text: text(e) });
  }
  await loadTalk(p);
}

// --------------------------------------------------------------- being written

/** A box that is open. It is kept with every letter, so a restart loses nothing. */
export interface Writing {
  /** Of the draft it becomes. */
  id: string;
  pr: string;
  item: Comment | Reply;
}
const OPEN = "ui.review.writing";
const stored = (): Writing[] => {
  try {
    const v = JSON.parse(localStorage.getItem(OPEN) ?? "[]");
    return Array.isArray(v) ? v : [];
  } catch {
    return [];
  }
};
const [writing, setWriting] = createStore<Writing[]>(stored());
const store = () => {
  const said = writing.filter(
    (w) => w.item.body.trim() || (w.item.kind === "comment" && w.item.suggestion !== null),
  );
  localStorage.setItem(OPEN, JSON.stringify(said));
};
/** The box whose field takes the keyboard when it appears. */
export const [fresh, setFresh] = createSignal("");
/** Boxes of the same pull request, from whichever folder; `repo` keeps others out. */
const prOf = (p: Pr) => `${(talkOf(p) as { repo?: string } | undefined)?.repo ?? ""}#${p.number}`;
export const writingOf = (p: Pr) => writing.filter((w) => w.pr === prOf(p));

export function write(p: Pr, item: Comment | Reply) {
  // Before the box is there: it looks once, when it appears.
  setFresh(item.id);
  if (!writing.some((w) => w.id === item.id))
    setWriting(writing.length, { id: item.id, pr: prOf(p), item: { ...item } });
  store();
}
export function rewrite(id: string, change: { body?: string; suggestion?: string | null }) {
  setWriting((w) => w.id === id, "item", change);
  store();
}
export function stopWriting(id: string) {
  setWriting(
    produce((all) => {
      const i = all.findIndex((w) => w.id === id);
      if (i >= 0) all.splice(i, 1);
    }),
  );
  store();
}
export async function finishWriting(p: Pr, id: string) {
  const w = writing.find((x) => x.id === id);
  if (!w) return;
  if (await saveItem(p, { ...unwrap(w.item) })) stopWriting(id);
}
export const newId = () => crypto.randomUUID();

// ------------------------------------------------------------ finding the lines

/**
 * Where a line of one text is in the other (both from 1); null when it was
 * changed. With `near` it is then the closest line that is there.
 */
export function carry(edits: LineEdit[], line: number, near = false): number | null {
  let by = 0;
  for (const { a, b } of edits) {
    if (line - 1 < a[0]) break;
    if (line - 1 < a[1]) {
      if (!near) return null;
      return Math.max(1, b[0] + Math.min(line - a[0], Math.max(0, b[1] - b[0])));
    }
    by += b[1] - b[0] - (a[1] - a[0]);
  }
  return line + by;
}
export const turned = (edits: LineEdit[]): LineEdit[] => edits.map(({ a, b }) => ({ a: b, b: a }));
export const lines = (t: string) => t.split(/\r\n?|\n/);

const textAt = async (root: string, path: string, rev: string) => {
  const f = await call<{ text: string | null; exists: boolean }>("git.file", { root, path, rev });
  return f.exists ? f.text : null;
};
/** Between two commits of a file; null when one of them does not have it. */
const [between, setBetween] = createStore<Record<string, { edits: LineEdit[] | null }>>({});
const asked = new Set<string>();
function editsBetween(root: string, path: string, a: string, b: string) {
  const id = `${a}:${b}:${path}`;
  if (!asked.has(id)) {
    asked.add(id);
    void Promise.all([textAt(root, path, a), textAt(root, path, b)])
      .then(([x, y]) => (x === null || y === null ? null : diffLines(lines(x), lines(y))))
      // Written over with a force push, the older commit may be gone for good.
      .catch(() => null)
      .then((edits) => setBetween(id, { edits }));
  }
  return between[id];
}

export type Spot = { from: number; to: number };
/** Lines of the shown text; null when they are gone, undefined while that is looked up. */
export function spotOf(f: PrFile, x: Thread | Comment): Spot | null | undefined {
  if (!x.sha || x.from === null || x.to === null || ("whole" in x && x.whole)) return null;
  const { from, to } = x;
  if (x.side === "old") {
    const now = "outdated" in x ? !x.outdated : x.sha === f.from;
    return now ? { from, to } : null;
  }
  if (x.sha === f.head) return { from, to };
  const known = editsBetween(f.root, x.path, x.sha, f.head);
  if (!known) return undefined;
  if (!known.edits) return null;
  const [a, b] = [carry(known.edits, from), carry(known.edits, to)];
  return a !== null && b !== null && b - a === to - from ? { from: a, to: b } : null;
}

/** One box beside the code. */
export interface Row {
  key: string;
  side: Side;
  spot: Spot;
}
/** Every box of one file: threads, drafts and those being written. */
export function rowsOf(f: PrFile): Row[] {
  const t = talkOf(f);
  if (!t) return [];
  const open = writingOf(f);
  const all: (Thread | Comment)[] = [
    ...t.threads,
    ...t.drafts.filter(
      (d): d is Comment => d.kind === "comment" && !open.some((w) => w.id === d.id),
    ),
    ...open.map((w) => w.item).filter((i): i is Comment => i.kind === "comment"),
  ];
  return all.flatMap((x) => {
    if (x.path !== f.path) return [];
    const spot = spotOf(f, x);
    return spot ? [{ key: x.id, side: x.side, spot }] : [];
  });
}

/** A box to go to: whichever text shows it first scrolls there. */
export const [seek, setSeek] = createSignal<string | null>(null);

/** Opens a box for a new comment on lines of the shown text. */
export function comment(f: PrFile, side: Side, at: Spot, quote: string, suggest = false) {
  write(f, {
    id: newId(),
    kind: "comment",
    path: f.path,
    side,
    ...at,
    sha: side === "old" ? f.from : f.head,
    body: "",
    suggestion: suggest && side === "new" ? quote : null,
    quote,
  });
}

/**
 * Sends one comment or reply at once, on its own; the rest of the review goes
 * on waiting. What cannot be sent stays as a comment that waits.
 */
export async function sendNow(f: PrFile, id: string): Promise<boolean> {
  const w = writing.find((x) => x.id === id);
  if (w) {
    if (!(await saveItem(f, { ...unwrap(w.item) }))) return false;
    stopWriting(id);
  }
  const ask = {
    root: f.root,
    number: f.number,
    head: f.head,
    from: f.from,
    verdict: "comment",
    only: [id],
  };
  let why = "";
  try {
    const plan = await call<Plan>("pulls.review.plan", ask, 60_000);
    why = plan.problems[0] ?? "";
    if (!why) {
      const a = await call<{ problem?: Trouble }>(
        "pulls.review.send",
        { ...ask, stamp: plan.stamp },
        120_000,
      );
      why = a.problem?.message ?? "";
    }
  } catch (e) {
    why = text(e);
  }
  if (why) notify({ kind: "error", text: `Not sent, it waits in your review: ${why}` });
  await loadTalk(f);
  return !why;
}

/** Moves drafts to the lines they have in `head`; those whose lines are gone stay as they are. */
export async function settle(p: Pr, head: string, from: string) {
  for (const d of [...(talkOf(p)?.drafts ?? [])]) {
    if (d.kind !== "comment" || d.sha === (d.side === "old" ? from : head)) continue;
    const spot = spotOf({ ...p, path: d.path, head, from }, d);
    if (spot && d.side === "new") await saveItem(p, { ...unwrap(d), ...spot, sha: head });
  }
}

// ------------------------------------------------------------------ suggestions

export type Part = { kind: "text" | "suggestion"; text: string };
/** A comment's text with its suggested code apart. */
export function partsOf(body: string): Part[] {
  const out: Part[] = [];
  const say = (ls: string[]) => {
    if (ls.some((l) => l.trim())) out.push({ kind: "text", text: ls.join("\n") });
  };
  const all = lines(body);
  let plain: string[] = [];
  for (let i = 0; i < all.length; i++) {
    const fence = all[i]?.match(/^\s*(`{3,})\s*suggestion\s*$/)?.[1];
    const end = fence ? all.findIndex((l, n) => n > i && l.trim() === fence) : -1;
    if (end < 0) {
      plain.push(all[i] ?? "");
      continue;
    }
    say(plain);
    plain = [];
    out.push({ kind: "suggestion", text: all.slice(i + 1, end).join("\n") });
    i = end;
  }
  say(plain);
  return out;
}

/** The lines a thread is about, from the piece of the difference it came with. */
export function quoteOf(t: Pick<Thread, "hunk" | "side" | "from" | "to">): string {
  if (!t.hunk || t.from === null || t.to === null) return "";
  const skip = t.side === "old" ? "+" : "-";
  return lines(t.hunk)
    .slice(1)
    .filter((l) => !l.startsWith(skip) && !l.startsWith("\\"))
    .slice(-(t.to - t.from + 1))
    .map((l) => l.slice(1))
    .join("\n");
}

export type Verdict = "comment" | "approve" | "request_changes";
export interface Plan {
  repo: string;
  server: string;
  body: string;
  threads: {
    id: string;
    send: { path: string; side: "LEFT" | "RIGHT"; line: number; startLine?: number; body: string };
  }[];
  replies: { id: string; thread: string; body: string }[];
  beside: number;
  problems: string[];
  stamp: string;
}
