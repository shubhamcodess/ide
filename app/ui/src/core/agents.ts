/**
 * Sessions with coding agents as the window needs them: which there are, what
 * each did, and what the person says to them. The daemon keeps them (ADR-0094);
 * news come by one question that waits, asked only while someone looks or an
 * agent works.
 */
import { createSignal } from "solid-js";
import { createStore, produce, reconcile } from "solid-js/store";
import { relative } from "../editor/navigate";
import { activeFile, openQuietly } from "../editor/state";
import { failed, text } from "./access";
import { agentPrefs, nowUsed, workShown } from "./agentPrefs";
import {
  type Asked,
  groupsOf,
  inOrder,
  joinSteps,
  type Picture,
  type Piece,
  type Place,
  pathIn,
  rootsOf,
  type Session,
  type Step,
} from "./agentText";
import { askConfirm } from "./confirm";
import { openView, ws } from "./layout";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";
import { repoHere } from "./running";
import { openTool } from "./tools";

export interface Account {
  id: string;
  vendor: string;
  vendor_title: string;
  name: string;
  own_sign_in: boolean;
  only_in: string[];
  options: Record<string, unknown>;
  allowed: boolean;
  program: string | null;
  needs: string;
  tool: string | null;
  needs_tool: string | null;
  offer: {
    version: string;
    file: string;
    url: string;
    size: number;
    sha256: string;
    licence: string;
  } | null;
  sign_in: { run: string; env: Record<string, string> } | null;
  running: boolean;
}
export interface Changed {
  path: string;
  file: string;
  /** None when there was no file. */
  before: string | null;
  /** None when there is no file now. */
  after: string | null;
  unreadable: boolean;
}

const [state, setState] = createStore<{
  chats: Record<string, Session>;
  steps: Record<string, Step[]>;
  changes: Record<string, Changed[]>;
}>({ chats: {}, steps: {}, changes: {} });
export const [accounts, setAccounts] = createSignal<Account[] | null>(null);
/** The account a new session gets when none is chosen. */
export const [usual, setUsual] = createSignal("");
/** Why nothing is known of the sessions. */
export const [trouble, setTrouble] = createSignal("");
/** The session looked at; "" is a new one. */
const [chosen, setChosen] = createSignal(localStorage.getItem("agents.chosen") ?? "");
/** Bumped to put the cursor where one talks to the session. */
export const [talkTick, setTalkTick] = createSignal(0);
export const [searchTick, setSearchTick] = createSignal(0);
/** The list of sessions lies over the conversation. */
export const [listOver, setListOver] = createSignal(false);

export const session = (id: string): Session | undefined => state.chats[id];
export const sessions = (): Session[] => inOrder(Object.values(state.chats));
export const stepsOf = (id: string): Step[] | undefined => state.steps[id];
export const current = (): Session | undefined => state.chats[chosen()];

const under = (path: string, root: string) =>
  path === root || path.startsWith(`${root}/`) || path.startsWith(`${root}\\`);
/** Those of the open folder, of a project in it, or of what it lies in. */
export const isHere = (s: Session) => {
  const root = ws()?.root;
  return !!root && rootsOf(s).some((r) => under(r, root) || under(root, r));
};

export const nameOf = (id: string) => accounts()?.find((a) => a.id === id)?.name ?? id;
export const ready = (a: Account) => a.allowed && !!a.program && (!a.needs_tool || !!a.tool);
export async function loadAccounts() {
  const r = await call<{ accounts: Account[]; default: string | null }>("ai.accounts", {}, 30_000);
  setAccounts(r.accounts);
  setUsual(r.default ?? "");
  return r.accounts;
}
/**
 * The accounts that may work in all of the folders; whether one is of an
 * organisation an account is kept to, only the daemon knows, and it says so.
 */
export const accountsFor = (...roots: string[]): Account[] =>
  (accounts() ?? []).filter(
    (a) =>
      ready(a) &&
      (!a.only_in.length ||
        roots.every((r) => a.only_in.some((p) => !/^([\\/]|[A-Za-z]:)/.test(p) || under(r, p)))),
  );
const LAST = "agents.last";
export function accountFor(...roots: string[]): Account | undefined {
  const list = accountsFor(...roots);
  const last = localStorage.getItem(LAST);
  return list.find((a) => a.id === last) ?? list.find((a) => a.id === usual()) ?? list[0];
}

// --- news -------------------------------------------------------------------------

let rev = 0;
const known: Record<string, number> = {};
let turning = false;
/** Windows and boxes that show sessions. */
let lookers = 0;
interface News {
  rev: number;
  chats: Session[];
  gone: string[];
  items: Record<string, Step[]>;
  whole: boolean;
}

function take(n: News, first: boolean) {
  const told: (() => void)[] = [];
  setState(
    produce((d) => {
      if (n.whole) {
        const there = new Set(n.chats.map((c) => c.chat));
        for (const id of Object.keys(d.chats)) if (!there.has(id)) drop(d, id);
      }
      for (const id of n.gone) drop(d, id);
    }),
  );
  for (const c of n.chats) {
    const was = state.chats[c.chat]?.state;
    if ((state.chats[c.chat]?.rev ?? 0) > c.rev) continue;
    setState("chats", c.chat, reconcile(c, { key: null, merge: true }));
    if (!first && was !== c.state) told.push(() => tell(c));
    if (!first && ["done", "failed", "stopped", "halted"].includes(c.state) && was !== c.state)
      void import("./agentUsage").then((u) => u.afterTurn(c.agent));
  }
  for (const [id, more] of Object.entries(n.items)) {
    known[id] = Math.max(known[id] ?? 0, n.rev);
    const was = state.steps[id];
    if (was && !more.length) continue;
    setState("steps", id, reconcile(joinSteps(was ?? [], more), { key: "n", merge: true }));
    if (was) follow(id, more);
  }
  if (chosen() && !first && !state.chats[chosen()] && n.whole) select("");
  for (const t of told) t();
}
function drop(d: typeof state, id: string) {
  delete d.chats[id];
  delete d.steps[id];
  delete d.changes[id];
  delete known[id];
}

const seen = () => !!document.querySelector(".agents-view")?.getClientRects().length;
/** An agent that waits, or is done, while one looks elsewhere. */
function tell(c: Session) {
  const p = agentPrefs();
  const near = seen() && chosen() === c.chat && document.visibilityState === "visible";
  // The list and the start tell it already; a notice would only lie over the box.
  const told = isHere(c) && document.querySelector(".agents-rail, .agents-place .live");
  if (told && document.visibilityState === "visible") return;
  if (near || (c.at && document.querySelector(`[data-session="${c.chat}"]`))) return;
  const show = { label: "Show", run: () => openSession(c.chat) };
  if (c.state === "asks" && p.tell_asks)
    notify({ text: `${c.title}: ${c.asks[0]?.title ?? "it has a question"}`, actions: [show] });
  else if (c.state === "done" && p.tell_done)
    notify({ kind: "success", text: `${c.title}: done.`, actions: [show] });
  else if (c.state === "failed")
    notify({ kind: "error", text: `${c.title}: ${c.error ?? "it failed"}`, actions: [show] });
}

const needed = () => lookers > 0 || Object.values(state.chats).some((c) => c.running);
async function turn() {
  if (turning) return;
  turning = true;
  try {
    for (let first = rev === 0; first || needed(); first = false) {
      try {
        const n = await call<News>("ai.chat.watch", { rev, after: known }, 20_000);
        const start = rev === 0;
        rev = n.rev;
        take(n, start);
        setTrouble("");
      } catch (e) {
        setTrouble(text(e));
        if (!needed()) break;
        await new Promise((r) => setTimeout(r, 2000));
      }
    }
  } finally {
    turning = false;
  }
}
/** Asks once, and goes on while an agent works. */
export const look = () => void turn();
/** Follows the news until the returned function is called. */
export function watching(): () => void {
  lookers++;
  void turn();
  return () => {
    lookers--;
  };
}
/** The steps of a session, from now on. */
export function wantSteps(id: string) {
  if (!id || id in known) return;
  known[id] = 0;
  // Its first steps at once; the question that waits does not know it yet.
  call<News>("ai.chat.watch", { rev, after: { [id]: 0 } }, 20_000).then(
    (n) => take({ ...n, chats: [], gone: [], whole: false }, false),
    (e) => {
      delete known[id];
      setTrouble(text(e));
    },
  );
}

// --- following --------------------------------------------------------------------

const typing = () => !!document.activeElement?.closest(".cm-editor, .xterm");
let went = "";
/** The editor goes to what the chosen agent works on, unless one types. */
function follow(id: string, more: readonly Step[]) {
  // Folded code stays folded: only the person brings it back.
  if (!agentPrefs().follow || id !== chosen() || !seen() || !workShown() || typing()) return;
  const step = more.findLast(
    (s) => s.kind === "did" && (s.files.length > 0 || s.out.some((o) => o.path)),
  );
  if (step?.kind !== "did") return;
  if (!["edit", "read", "move"].includes(step.tool)) return;
  const path = step.files[0]?.path ?? step.out.find((o) => o.path)?.path ?? "";
  const line = step.files[0]?.line ?? undefined;
  const at = `${id}:${step.n}:${path}`;
  if (at === went) return;
  went = at;
  openAt(id, path, line, true);
}
/** Opens a file a session speaks of; in full, or below its folder. */
export function openAt(id: string, path: string, line?: number | null, quiet = false) {
  const full = pathIn({ root: state.chats[id]?.root ?? "" }, path);
  const at = relative(full);
  if (!at) {
    if (!quiet) notify({ kind: "info", text: "That file is not in the open folder." });
    return;
  }
  if (quiet) openQuietly(full);
  void import("../editor/goto").then((g) => {
    if (line) g.goTo(at.root, at.path, line);
    else openView("editor", { props: at });
  });
}

// --- changes ----------------------------------------------------------------------

const read = new Map<string, string>();
/** Files with changes of a session, read anew when it has written. */
export function changesOf(id: string): Changed[] {
  const c = state.chats[id];
  if (!c) return [];
  const stamp = `${c.edits} ${c.files.join("\n")}`;
  if (read.get(id) !== stamp) {
    read.set(id, stamp);
    if (c.files.length) queueMicrotask(() => void readChanges(id));
    else queueMicrotask(() => setState("changes", id, []));
  }
  return state.changes[id] ?? [];
}
const busy = new Set<string>();
export async function readChanges(id: string) {
  if (busy.has(id)) return;
  busy.add(id);
  const stamp = read.get(id);
  try {
    const r = await call<{ files: Changed[] }>("ai.chat.changes", { chat: id }, 30_000);
    setState("changes", id, reconcile(r.files, { key: "file", merge: true }));
  } catch {
    // The session went away meanwhile; its row says so.
  } finally {
    busy.delete(id);
  }
  if (read.get(id) !== stamp) void readChanges(id);
}
/** The sessions that changed a file and still wait to be looked at. */
export const touching = (file: string): Session[] =>
  Object.values(state.chats).filter((c) => c.files.some((f) => pathIn(c, f) === file));

/** Keeps the changes of a session: all, those of a file, or the file up to `now`. */
export async function keep(id: string, path?: string, now?: string) {
  try {
    await call("ai.chat.keep", { chat: id, path, text: now }, 30_000);
    await readChanges(id);
  } catch (e) {
    failed(e);
  }
}
export async function undo(id: string, path?: string) {
  const files = changesOf(id).filter((f) => !path || f.path === path);
  if (!path && files.length > 1) {
    const yes = await askConfirm({
      title: "Undo all of it?",
      body: `${files.length} files go back to how they were before this session.`,
      action: "Undo all",
    });
    if (!yes) return;
  }
  try {
    for (const f of files)
      await call("ai.chat.undo", { chat: id, path: f.path, text: f.after ?? undefined }, 30_000);
    await readChanges(id);
    const { lookAgain } = await import("./disk");
    const c = state.chats[id];
    for (const r of new Set([ws()?.root ?? "", ...(c ? rootsOf(c) : [])])) if (r) lookAgain(r);
  } catch (e) {
    failed(e);
  }
}

// --- talking ----------------------------------------------------------------------

export interface Draft {
  text: string;
  pieces: Piece[];
  pictures: Picture[];
  /** Where a new session works, and which account it gets. */
  root?: string;
  also?: string[];
  agent?: string;
}
const EMPTY: Draft = { text: "", pieces: [], pictures: [] };
const [drafts, setDrafts] = createSignal<Record<string, Draft>>({});
export const draftOf = (id: string): Draft => drafts()[id] ?? EMPTY;
export const setDraft = (id: string, d: Partial<Draft>) =>
  setDrafts((all) => ({ ...all, [id]: { ...(all[id] ?? EMPTY), ...d } }));
const clearDraft = (id: string) =>
  setDrafts(({ [id]: was, ...rest }) =>
    was?.agent ? { ...rest, [id]: { ...EMPTY, agent: was.agent } } : rest,
  );

export { chosen };
export function select(id: string) {
  setChosen(id);
  localStorage.setItem("agents.chosen", id);
  setListOver(false);
  wantSteps(id);
}
export function openAgents() {
  openTool("agents");
  setTalkTick((n) => n + 1);
}
export function openSession(id: string) {
  select(id);
  openAgents();
}
export function newSession() {
  select("");
  openAgents();
}
export function searchSessions() {
  openTool("agents");
  setListOver(true);
  setSearchTick((n) => n + 1);
}

/** How the list is put together, and the sessions that stay at its top. */
const BY = "agents.by";
const PINNED = "agents.pinned";
const listFrom = (raw: string | null): string[] => {
  try {
    const v: unknown = JSON.parse(raw ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
};
const [by, setByNow] = createSignal<"day" | "project">(
  localStorage.getItem(BY) === "project" ? "project" : "day",
);
const [pinned, setPinned] = createSignal(listFrom(localStorage.getItem(PINNED)));

export { by, pinned };
export function setBy(v: "day" | "project") {
  setByNow(v);
  localStorage.setItem(BY, v);
}
export function pin(id: string, on: boolean) {
  setPinned((l) => (on ? [...l, id] : l.filter((x) => x !== id)).filter((x) => state.chats[x]));
  localStorage.setItem(PINNED, JSON.stringify(pinned()));
}
/** The sessions of the open folder, as the list shows them. */
export const inList = (list: readonly Session[], now = Date.now()) =>
  groupsOf(list, now, by(), pinned());
/** The next session of the list, or the one before. */
export function step(way: 1 | -1) {
  look();
  const all = inList(sessions().filter(isHere)).flatMap((g) => g.list);
  if (!all.length) return openAgents();
  const at = all.findIndex((s) => s.chat === chosen());
  const to = all[at < 0 ? (way > 0 ? 0 : all.length - 1) : (at + way + all.length) % all.length];
  if (to) openSession(to.chat);
}

/** The folder a new session works in: the repository one is in, or the open folder. */
export const folderHere = () => repoHere()?.root ?? ws()?.root ?? "";

/** Starts a session with its first words; it is there at once and tells the rest by itself. */
export async function start(q: {
  text: string;
  pieces?: Piece[];
  pictures?: Picture[];
  root?: string;
  also?: string[];
  agent?: string;
  at?: Place;
}): Promise<string | null> {
  if (!accounts()) await loadAccounts().catch(() => undefined);
  const root = q.root || folderHere();
  const agent = q.agent || accountFor(root, ...(q.also ?? []))?.id;
  if (!agent) {
    notify({
      kind: "info",
      text: "No agent is set up for this folder yet.",
      actions: [
        {
          label: "Set one up",
          run: () => void import("./commands").then((c) => c.openSettings("Agents")),
        },
      ],
    });
    return null;
  }
  try {
    const r = await call<{ chat: string }>(
      "ai.chat.start",
      {
        agent,
        root,
        also: q.also ?? [],
        workspace: ws()?.root,
        at: q.at,
        text: q.text,
        pieces: q.pieces ?? [],
        pictures: q.pictures ?? [],
      },
      60_000,
    );
    localStorage.setItem(LAST, agent);
    nowUsed();
    void turn();
    wantSteps(r.chat);
    return r.chat;
  } catch (e) {
    failed(e);
    return null;
  }
}
/** Says something to a session; one that works takes it next. */
export async function say(
  id: string,
  words: string,
  pieces: Piece[] = [],
  pictures: Picture[] = [],
): Promise<boolean> {
  try {
    await call("ai.chat.send", { chat: id, text: words, pieces, pictures, wait: false }, 30_000);
    void turn();
    return true;
  } catch (e) {
    failed(e);
    return false;
  }
}
/** Sends what is written in the box of the chosen session, or starts a new one with it. */
export async function send(): Promise<boolean> {
  const id = state.chats[chosen()] ? chosen() : "";
  const d = draftOf(id);
  if (!d.text.trim()) return false;
  if (id) {
    clearDraft(id);
    if (await say(id, d.text, d.pieces, d.pictures)) return true;
    setDraft(id, d);
    return false;
  }
  const made = await start(d);
  if (!made) return false;
  clearDraft("");
  select(made);
  return true;
}
/** Stops the turn; what was still to be said comes back into the box. */
export async function stop(id: string) {
  try {
    const r = await call<{ waiting: Draft[] }>("ai.chat.cancel", { chat: id }, 30_000);
    const d = draftOf(id);
    const back = [...(r.waiting ?? []), d];
    if (back.length > 1)
      setDraft(id, {
        text: back
          .map((w) => w.text)
          .filter(Boolean)
          .join("\n\n"),
        pieces: back.flatMap((w) => w.pieces ?? []),
        pictures: back.flatMap((w) => w.pictures ?? []),
      });
  } catch (e) {
    failed(e);
  }
}
export async function answer(q: Asked, option: string) {
  try {
    await call("ai.chat.answer", { id: q.id, option }, 30_000);
  } catch (e) {
    failed(e);
  }
}
const quietly = (command: string, q: object) => call(command, q, 30_000).catch(failed);
export const choose = (chat: string, id: string, value: unknown) =>
  quietly("ai.chat.option", { chat, id, value });
/** The folders a session works in besides its first; its next turn has them. */
export async function setFolders(chat: string, also: string[]) {
  await quietly("ai.chat.folders", { chat, also });
  void turn();
}
export const unqueue = (chat: string, index: number) => quietly("ai.chat.unqueue", { chat, index });

export function rename(s: Session) {
  openPicker({
    title: "Name of the session",
    placeholder: s.title,
    initial: s.title,
    asTyped: true,
    items: (q) => [
      {
        id: "name",
        label: q.trim() ? `Call it “${q.trim()}”` : "Type a name",
        disabled: !q.trim(),
        run: () => void quietly("ai.chat.rename", { chat: s.chat, title: q.trim() }),
      },
    ],
  });
}
export async function remove(s: Session) {
  const yes = await askConfirm({
    title: "Delete the session?",
    body: s.files.length
      ? "What it wrote stays in the files and can no longer be undone here."
      : "Its steps are gone for good.",
    action: "Delete",
  });
  if (!yes) return;
  await quietly("ai.chat.end", { chat: s.chat });
  if (chosen() === s.chat) select("");
  void turn();
}
export const transcript = async (id: string): Promise<{ title: string; text: string }> =>
  call("ai.chat.transcript", { chat: id }, 30_000);

/** From anywhere: a log, a failed test, a row. The person writes the question. */
export function askAgent(q: { piece: Piece; text?: string; root?: string }) {
  const now = current();
  // One that is looked at in this window is asked; else it is a new session.
  const id = now && seen() && isHere(now) ? now.chat : "";
  const d = draftOf(id);
  setDraft(id, {
    text: d.text || (q.text ?? ""),
    pieces: [...d.pieces.filter((p) => p.text !== q.piece.text), q.piece],
    ...(id ? {} : { root: q.root || d.root }),
  });
  select(id);
  openAgents();
}
/** What is open in the editor, for the box one writes in. */
export const fileHere = () => activeFile();
