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
import { meantBy, splitPath, whatIsAt, wholePath } from "./agentFiles";
import { wantOf } from "./agentOffers";
import {
  type AgentLog,
  agentPrefs,
  agentsOpen,
  logs,
  nowUsed,
  setLogs,
  setSessionAt,
  teamsOn,
  workShown,
} from "./agentPrefs";
import {
  type Asked,
  type By,
  type Group,
  groupsOf,
  inOrder,
  joinSteps,
  lastPart,
  type Picture,
  type Piece,
  type Place,
  pathIn,
  projectsOf,
  rootsOf,
  type Session,
  type Step,
  sayProjects,
  titleOf,
  upIn,
  withPieces,
} from "./agentText";
import { askConfirm } from "./confirm";
import { goesAlong, openView, ws } from "./layout";
import { notify } from "./notify";
import { inShell, openFile, showFile } from "./os";
import type { Connection } from "./ownText";
import { openPicker } from "./palette";
import { call } from "./rpc";
import { repoHere } from "./running";
import { partOf } from "./swarm";
import { openTool } from "./tools";
import { withTrust } from "./trust";

export interface Account {
  id: string;
  vendor: string;
  vendor_title: string;
  name: string;
  own_sign_in: boolean;
  /** False where a maker keeps one sign-in on a computer. */
  several?: boolean;
  only_in: string[];
  /** It asks a model of one's own, not its maker's server (ADR-0148). */
  connection?: Connection | null;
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
const PANES = "agents.panes";
/** Which sessions stood open in each folder; once it was one list for all. */
function keptPanes(): Record<string, string[]> {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(PANES) ?? "{}");
    if (Array.isArray(v)) return { [ws()?.root ?? ""]: v.map(String) };
    return v && typeof v === "object" ? (v as Record<string, string[]>) : {};
  } catch {
    return {};
  }
}
function panesOf(root: string): string[] {
  const kept = listFrom(JSON.stringify(keptPanes()[root] ?? [])).slice(0, 2);
  return kept.length ? [...new Set(kept)] : [""];
}
function keepPanes(root: string, list: string[]) {
  const { [root]: _, ...rest } = keptPanes();
  const all = [...Object.entries(rest), [root, list] as const].slice(-40);
  localStorage.setItem(PANES, JSON.stringify(Object.fromEntries(all)));
}
const firstPanes = () => panesOf(ws()?.root ?? "");
/** The sessions side by side, two at most; "" is a new one. */
const [panes, setPanes] = createSignal<string[]>(firstPanes());
/** The one of them that is worked in: what one adds and opens goes there. */
const [front, setFront] = createSignal(0);
/** The session looked at; "" is a new one. */
const chosen = () => panes()[front()] ?? panes()[0] ?? "";
/** Bumped to put the cursor where one talks to the session. */
export const [talkTick, setTalkTick] = createSignal(0);
export const [searchTick, setSearchTick] = createSignal(0);
/** The list of sessions lies over the conversation. */
export const [listOver, setListOver] = createSignal(false);

export const session = (id: string): Session | undefined => state.chats[id];
export const sessions = (): Session[] => inOrder(Object.values(state.chats));
export const stepsOf = (id: string): Step[] | undefined => state.steps[id];
export const current = (): Session | undefined => state.chats[chosen()];

export const under = (path: string, root: string) =>
  path === root || path.startsWith(`${root}/`) || path.startsWith(`${root}\\`);
/** Those of the open folder, of a project in it, or of what it lies in. */
export const isHereRoot = (r: string) => {
  const root = ws()?.root;
  return !!root && (under(r, root) || under(root, r));
};
export const isHere = (s: Session) => rootsOf(s).some(isHereRoot);

export const vendorOf = (id: string) => accounts()?.find((a) => a.id === id)?.vendor ?? id;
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
  /** Sessions whose steps are told anew: some were taken away. */
  anew?: string[];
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
    const before = state.chats[c.chat]?.running;
    if ((state.chats[c.chat]?.rev ?? 0) > c.rev) continue;
    setState("chats", c.chat, reconcile(c, { key: null, merge: true }));
    if (c.running && !before && (c.chat === chosen() || c.chat === chased())) setHeld(false);
    if (!first && c.running && c.spot && followed() === c.chat) goAlong(c.chat);
    if (!first && was !== c.state) told.push(() => tell(c));
    if (!first && ["done", "failed", "stopped", "halted"].includes(c.state) && was !== c.state)
      void import("./agentUsage").then((u) => u.afterTurn(c.agent));
  }
  for (const [id, more] of Object.entries(n.items)) {
    known[id] = Math.max(known[id] ?? 0, n.rev);
    const was = state.steps[id];
    const anew = n.anew?.includes(id);
    if (was && !more.length && !anew) continue;
    const now = anew ? more : joinSteps(was ?? [], more);
    setState("steps", id, reconcile(now, { key: "n", merge: true }));
  }
  if (n.whole) {
    const left = panes().filter((id) => !id || state.chats[id]);
    if (left.length < panes().length) show(left.length ? left : [""], 0);
  }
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
  // A part of a team is told by the team, above the box of the one that leads.
  const lead = partOf(c.chat) && c.parent;
  const near =
    seen() &&
    panes().some((x) => x === c.chat || (!!lead && x === lead)) &&
    document.visibilityState === "visible";
  // The list and the start tell it already; a notice would only lie over the box.
  const told = isHere(c) && document.querySelector(".agents-rail, .agents-place .live");
  if (told && document.visibilityState === "visible") return;
  if (near || (c.at && document.querySelector(`[data-session="${c.chat}"]`))) return;
  const show = { label: "Show", run: () => openSession(c.chat) };
  if (c.state === "asks" && p.tell_asks)
    notify({ text: `${c.title}: ${c.asks[0]?.title ?? "it has a question"}`, actions: [show] });
  else if (c.state === "done" && p.tell_done && !lead)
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
/** A session the person said to follow; else the one that is looked at. */
const [chased, setChased] = createSignal("");
/** The person went elsewhere: nobody is followed until the next turn. */
const [held, setHeld] = createSignal(false);
/** The session the editor goes along with, or "". */
export function followed(): string {
  if (held()) return "";
  if (state.chats[chased()]?.running) return chased();
  // Folded code stays folded: only the person brings it back.
  return agentPrefs().follow && agentsOpen() && workShown() && !typing() ? chosen() : "";
}
export function followIt(id: string, on: boolean) {
  setChased(on ? id : "");
  setHeld(!on);
  if (on) goAlong(id);
}
let went = "";
/** The file is opened; its editor goes to the place and leaves the cursor alone. */
function goAlong(id: string) {
  const c = state.chats[id];
  if (!c?.spot) return;
  const at = `${id} ${c.spot.path}`;
  if (at === went && openFiles().has(wholePath(c.root, c.spot.path))) return;
  went = at;
  openAt(id, c.spot.path, null, true);
}
const openFiles = () => {
  const f = activeFile();
  return new Set(f ? [`${f.root.replace(/[\\/]+$/, "")}/${f.path}`] : []);
};
/** What one does by hand in the code or the tools ends following. */
function mine(e: Event) {
  const to = e.target instanceof Element ? e.target : null;
  if (!to || held() || !Object.values(state.chats).some((c) => c.running)) return;
  const elsewhere =
    e.type === "pointerdown"
      ? !to.closest(".agents-view, .agents-rail, .agents-place, .cm-agent-name")
      : !!to.closest(".cm-editor, .xterm");
  if (elsewhere && !to.closest(".agent-box")) setHeld(true);
}
for (const kind of ["pointerdown", "wheel", "keydown"])
  document.addEventListener(kind, mine, { capture: true, passive: true });

/** The sessions that are at work in a file, with their place in it. */
export const inFile = (file: string): Session[] =>
  Object.values(state.chats).filter(
    (c) => c.running && c.spot && wholePath(c.root, c.spot.path) === file,
  );

/** Opens a file a session speaks of, wherever it is; in full, or below its folder. Its lines light up. */
export function openAt(id: string, path: string, line?: number | null, quiet = false, to = line) {
  const full = wholePath(state.chats[id]?.root ?? "", path);
  const at = relative(full);
  if (!at) {
    if (!quiet) void openOutside(full, line, to);
    return;
  }
  if (quiet) {
    openQuietly(full);
    return void openView("editor", { props: at });
  }
  void import("../editor/goto").then((g) => {
    if (line) g.goTo(at.root, at.path, line, 1, to ?? line);
    else openView("editor", { props: at });
  });
}

/** Opens what an answer calls a file, also when it says less than its path. */
export async function openNamed(id: string, path: string, line?: number, to?: number) {
  const s = state.chats[id];
  try {
    const all = await meantBy(s ? rootsOf(s) : [""], path);
    const only = all[0];
    if (!only)
      return void notify({ kind: "info", text: `${lastPart(path)} is not in this project.` });
    if (all.length === 1) return openAt(id, only, line, false, to);
    openPicker({
      title: `Which ${lastPart(path)}`,
      placeholder: "File",
      items: () =>
        all.map((f) => ({
          id: f,
          label: s && f.startsWith(`${s.root}/`) ? f.slice(s.root.length + 1) : f,
          run: () => openAt(id, f, line, false, to),
        })),
    });
  } catch (e) {
    failed(e);
  }
}

/** A file of no open folder: here when it is text or a picture, else in its own app. */
async function openOutside(full: string, line?: number | null, to = line) {
  try {
    const [here] = await whatIsAt([full]);
    if (!here) return void notify({ kind: "info", text: `${lastPart(full)} is not there.` });
    if (here.dir) return void (await showFile(full));
    const app = /\.(pdf|xlsx?|docx?|pptx?)$/i.test(full);
    if (app && inShell()) return void (await openFile(full));
    if (/\.(mp4|mov|webm|mp3|wav|zip)$/i.test(full) && inShell())
      return void (await showFile(full));
    const at = splitPath(full);
    if (line) (await import("../editor/goto")).goTo(at.root, at.path, line, 1, to ?? line);
    else openView("editor", { props: at });
  } catch (e) {
    failed(e);
  }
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
    await filesWentBack(id);
  } catch (e) {
    failed(e);
  }
}
async function filesWentBack(id: string) {
  await readChanges(id);
  const { lookAgain } = await import("./disk");
  const c = state.chats[id];
  for (const r of new Set([ws()?.root ?? "", ...(c ? rootsOf(c) : [])])) if (r) lookAgain(r);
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
  /** The person's own group that it begins in. */
  group?: string;
  /** It may hand parts of its task to other agents. */
  team?: boolean;
  /** Skills switched on or off for all of the session. */
  lasting?: Record<string, boolean>;
  /** `false`: it gets no notes and keeps none. */
  memory?: boolean;
  /** The session that it goes on with, while what was done there goes along. */
  from?: { chat: string; title: string; piece: Piece };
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

export { chosen, front, panes };

setSessionAt(() => chosen);

function show(list: string[], at: number) {
  setPanes(list);
  setFront(Math.max(0, Math.min(list.length - 1, at)));
  keepPanes(ws()?.root ?? "", list);
  for (const id of list) wantSteps(id);
}
/** What was being written for a new session in the folders one is not in. */
const waiting = new Map<string, Draft>();
/** Each folder has its own open sessions and its own words not sent yet. */
goesAlong.add((was, root) => {
  waiting.set(was, draftOf(""));
  const mine = waiting.get(root);
  waiting.delete(root);
  setDrafts(({ "": _, ...rest }) => (mine ? { ...rest, "": mine } : rest));
  setHeld(false);
  const there = panesOf(root).filter((id) => {
    const s = state.chats[id];
    // Before the first news nothing is known of any.
    return !id || !rev || (s && isHere(s));
  });
  show(there.length ? there : [""], 0);
});
/** A page in place of the conversation; "" for none. */
export type AgentPage = "" | "mcp" | "skills" | "rules" | "memory" | "hooks" | "plugins" | "work";
const [page, setPage] = createSignal<AgentPage>("");

export { page };
export function openPage(p: AgentPage) {
  setPage(p);
  setListOver(false);
  openTool("agents");
}
/** Looks at a session: where it is open, else in place of the one worked in. */
export function select(id: string) {
  // Who is looked at anew is followed anew.
  if (id !== chosen()) setHeld(false);
  setPage("");
  const at = panes().indexOf(id);
  if (at >= 0) setFront(at);
  else
    show(
      panes().map((x, i) => (i === front() ? id : x)),
      front(),
    );
  setListOver(false);
}
export const goPane = (at: number) => {
  if (at !== front() && at < panes().length) setFront(at);
};
/** A second one beside the one looked at; the one that was there makes way. */
export function openBeside(id: string) {
  setPage("");
  const mine = chosen();
  if (id !== mine) show([mine, id], 1);
  setListOver(false);
  openAgents();
}
export function closePane(at: number) {
  if (panes().length < 2) return;
  show(
    panes().filter((_, i) => i !== at),
    0,
  );
}
/** Which one to open beside: a new one, or one of the list. */
export function askBeside() {
  look();
  openPicker({
    title: "Open beside",
    placeholder: "Name of a session",
    items: () => [
      ...(panes().includes("")
        ? []
        : [{ id: "new", label: "New session", icon: "plus" as const, run: () => openBeside("") }]),
      ...sessions()
        .filter((s) => !panes().includes(s.chat))
        .sort((a, b) => Number(isHere(b)) - Number(isHere(a)))
        .map((s) => ({
          id: s.chat,
          label: titleOf(s),
          description: `${sayProjects(projectsOf(s))}, ${nameOf(s.agent)}`,
          run: () => openBeside(s.chat),
        })),
    ],
  });
}
export function openAgents() {
  setPage("");
  openTool("agents");
  setTalkTick((n) => n + 1);
}
export function openSession(id: string) {
  select(id);
  openAgents();
}
export function newSession() {
  if (draftOf("").group) setDraft("", { group: undefined });
  select("");
  openAgents();
}
/** A new one that stands in a group of the person's from its first words on. */
export function newInGroup(g: { root: string; name: string }) {
  setDraft("", { root: g.root, also: [], group: g.name });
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
function listFrom(raw: string | null): string[] {
  try {
    const v: unknown = JSON.parse(raw ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}
const [by, setByNow] = createSignal<By>(
  (["project", "agent"] as const).find((x) => x === localStorage.getItem(BY)) ?? "day",
);
const [pinned, setPinned] = createSignal(listFrom(localStorage.getItem(PINNED)));

export { by, pinned };
export function setBy(v: By) {
  setByNow(v);
  localStorage.setItem(BY, v);
}
const SHUT = "agents.groups.shut";
const DETAILS = "agents.details";
function shutOnes(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(SHUT) ?? "[]") as unknown;
    return Array.isArray(v) ? v.map(String) : [];
  } catch {
    return [];
  }
}
/** Groups of the list that are folded, by how it is put together. */
const [shut, setShut] = createSignal(shutOnes());
export const isShut = (title: string) => shut().includes(`${by()} ${title}`);
export function fold(title: string, on: boolean) {
  const key = `${by()} ${title}`;
  const next = [...shut().filter((x) => x !== key), ...(on ? [key] : [])].slice(-200);
  setShut(next);
  localStorage.setItem(SHUT, JSON.stringify(next));
}
/** Project, agent and state under every title. */
const [details, setDetailsNow] = createSignal(localStorage.getItem(DETAILS) === "on");
const DENSE = "agents.dense";
/** Lines close together, for many sessions on a small screen. */
const [dense, setDenseNow] = createSignal(localStorage.getItem(DENSE) === "on");

export { dense, details };
export function setDense(on: boolean) {
  setDenseNow(on);
  localStorage.setItem(DENSE, on ? "on" : "off");
}
export function setDetails(on: boolean) {
  setDetailsNow(on);
  localStorage.setItem(DETAILS, on ? "on" : "off");
}
export function pin(id: string, on: boolean) {
  setPinned((l) => (on ? [...l, id] : l.filter((x) => x !== id)).filter((x) => state.chats[x]));
  localStorage.setItem(PINNED, JSON.stringify(pinned()));
}
/** The sessions of the open folder, as the list shows them. */
export const inList = (list: readonly Session[], now = Date.now()) =>
  groupsOf(list, now, by(), pinned(), nameOf);
/** The next session of the list, or the one before. */
export function step(way: 1 | -1) {
  look();
  const groups = inList(sessions().filter(isHere));
  const rowsOf = (g: Group): Session[] => [
    ...groups.filter((x) => x.under === g.key).flatMap(rowsOf),
    ...g.list,
  ];
  const all = groups.filter((g) => !g.under).flatMap(rowsOf);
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
  group?: string;
  at?: Place;
  logs?: AgentLog[];
  team?: boolean;
  lasting?: Record<string, boolean>;
  memory?: boolean;
  parent?: string;
  title?: string;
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
    const r = await withTrust(() =>
      call<{ chat: string }>(
        "ai.chat.start",
        {
          agent,
          root,
          also: q.also ?? [],
          workspace: ws()?.root,
          at: q.at,
          team: !!q.team && teamsOn(),
          group: q.group,
          lasting: q.lasting ?? {},
          memory: q.memory,
          parent: q.parent,
          title: q.title,
          text: q.text,
          pieces: q.pieces ?? [],
          pictures: q.pictures ?? [],
          logs: (q.logs ?? []).map(({ run, terminal, name }) => ({ run, terminal, name })),
          options: wantOf(agent),
        },
        60_000,
      ),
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
    const later = !agentPrefs().steer;
    const q = { chat: id, text: words, pieces, pictures, wait: false, later };
    await withTrust(() => call("ai.chat.send", q, 30_000));
    void turn();
    return true;
  } catch (e) {
    failed(e);
    return false;
  }
}
/** Sends what is written in the box of a session, or starts a new one with it. */
export async function send(of = chosen()): Promise<boolean> {
  const id = state.chats[of] ? of : "";
  const d = draftOf(id);
  if (!d.text.trim()) return false;
  if (id) {
    clearDraft(id);
    if (await say(id, d.text, d.pieces, d.pictures)) return true;
    setDraft(id, d);
    return false;
  }
  const at = ws()?.root ?? "";
  const from = d.from && d.pieces.includes(d.from.piece) ? d.from : undefined;
  const made = await start({ ...d, logs: logs()[""], parent: from?.chat, title: from?.title });
  if (!made) return false;
  setLogs(({ "": _, ...rest }) => rest);
  // One went to another folder meanwhile: it waits where it was begun.
  if ((ws()?.root ?? "") !== at) {
    waiting.delete(at);
    keepPanes(at, [made]);
    return true;
  }
  clearDraft("");
  // It takes the place of the box it came from, whatever one looks at by now.
  const place = panes().findIndex((x) => !state.chats[x]);
  if (place < 0) select(made);
  else
    show(
      panes().map((x, i) => (i === place ? made : x)),
      front(),
    );
  return true;
}
// --- going back --------------------------------------------------------------------

/** Waits until the session is quiet; one at work is stopped first. */
export async function quiet(id: string): Promise<boolean> {
  if (state.chats[id]?.running) await stop(id);
  for (let i = 0; i < 80 && state.chats[id]?.running; i++)
    await new Promise((r) => setTimeout(r, 100));
  return !state.chats[id]?.running;
}
/** What goes away is asked first, and whether the files go back as well. */
function askBack(files: string[], action: string): Promise<boolean | null> {
  const many = files.length === 1 ? "the file" : `the ${files.length} files`;
  const named = files.slice(0, 4).join(", ") + (files.length > 4 ? ", …" : "");
  return new Promise((answered) =>
    openPicker({
      title: `${action}? What was said after these words goes away`,
      placeholder: files.length ? "What about the files it changed" : action,
      items: () => [
        ...(files.length
          ? [
              {
                id: "back",
                label: `${action}, and put ${many} back`,
                description: named,
                run: () => answered(true),
              },
              {
                id: "leave",
                label: `${action}, and leave ${many} as now`,
                run: () => answered(false),
              },
            ]
          : [{ id: "go", label: action, run: () => answered(false) }]),
        { id: "no", label: "Cancel", run: () => answered(null) },
      ],
      onCancel: () => answered(null),
    }),
  );
}
/**
 * Takes words of the person and all that came of them out of a session, and
 * answers with what was said; null when the person thought better of it.
 */
async function goBack(id: string, n: number, action: string, sure = false): Promise<Draft | null> {
  try {
    if (!(await quiet(id))) {
      notify({ kind: "error", text: "The agent did not stop yet. Try again in a moment." });
      return null;
    }
    const { files } = await call<{ files: string[] }>("ai.chat.back", { chat: id, n }, 30_000);
    // The last words again, with no file changed: only an answer goes, and a new one comes.
    const later = stepsOf(id)?.some((x) => x.kind === "said" && x.who === "person" && x.n > n);
    const back = files.length || later || !sure ? await askBack(files, action) : false;
    if (back === null) return null;
    const q = { chat: id, n, files: back };
    const r = await call<{ said: Draft; files: string[] }>("ai.chat.rewind", q, 60_000);
    // The steps of now, before anything new is said.
    const news = await call<News>("ai.chat.watch", { rev: 0, after: { [id]: 0 } }, 20_000);
    take({ ...news, gone: [], whole: false, anew: [id] }, true);
    if (r.files.length) await filesWentBack(id);
    return r.said;
  } catch (e) {
    failed(e);
    return null;
  }
}
/** The conversation is as before these words, and they are in the box again. */
export async function rewindTo(id: string, n: number) {
  const said = await goBack(id, n, "Go back");
  if (!said) return;
  const d = draftOf(id);
  setDraft(id, {
    text: [said.text, d.text].filter(Boolean).join("\n\n"),
    pieces: withPieces(said.pieces, d.pieces),
    pictures: [...said.pictures, ...d.pictures],
  });
  setTalkTick((t) => t + 1);
}
/** Says the same again, or something else in its place. */
export async function sayAgain(id: string, n: number, now?: Pick<Draft, "text" | "pieces">) {
  const said = await goBack(id, n, now ? "Say it anew" : "Try again", true);
  if (!said) return false;
  return say(id, now?.text ?? said.text, now?.pieces ?? said.pieces, said.pictures);
}
/** Another session with all that was said up to here. */
export async function branch(id: string, n: number) {
  try {
    const r = await call<{ chat: string }>("ai.chat.branch", { chat: id, n }, 30_000);
    void turn();
    const news = await call<News>("ai.chat.watch", { rev: 0, after: { [r.chat]: 0 } }, 20_000);
    take({ ...news, gone: [], whole: false }, true);
    openSession(r.chat);
    notify({ kind: "success", text: "This is a session of its own now. The other one stays." });
  } catch (e) {
    failed(e);
  }
}
const shots = new Map<string, Promise<Picture | null>>();
/** A picture that was sent. */
export function pictureOf(id: string, file: string): Promise<Picture | null> {
  const key = `${id}/${file}`;
  const have = shots.get(key);
  if (have) return have;
  const p = call<Picture | null>("ai.chat.picture", { chat: id, file }, 30_000).catch(() => null);
  if (shots.size > 40) shots.delete([...shots.keys()][0] ?? "");
  shots.set(key, p);
  return p;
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
/** Has the agent put a session into a summary; the session shows how it stands. */
export const compact = (chat: string) => quietly("ai.chat.compact", { chat });
/**
 * Asks the agent what fills its memory; the session holds the answer then.
 * Quietly: only one that runs already, and a refusal is not told.
 */
export const askFills = (chat: string, quiet = false) =>
  call("ai.chat.context", { chat, quiet }, 60_000).catch((e) => {
    if (!quiet) failed(e);
  });
/** The folders a session works in besides its first; its next turn has them. */
export async function setFolders(chat: string, root: string, also: string[]) {
  await quietly("ai.chat.folders", { chat, root, also });
  void turn();
}
/**
 * One that waits is said now: into the turn where the agent takes it, else the
 * turn is stopped for it. The others go on waiting.
 */
export async function sayNow(chat: string, id: number): Promise<void> {
  let left: Draft[] = [];
  try {
    const r = await call<{ steered: boolean; said: Draft | null }>(
      "ai.chat.now",
      { chat, id },
      30_000,
    );
    if (r.steered || !r.said) return;
    left = [r.said];
    const c = await call<{ waiting: Draft[] }>("ai.chat.cancel", { chat }, 30_000);
    left.push(...(c.waiting ?? []));
    for (let i = 0; i < 80 && state.chats[chat]?.running; i++)
      await new Promise((r) => setTimeout(r, 100));
    while (left[0]) {
      const d = left[0];
      const q = { chat, text: d.text, pieces: d.pieces, pictures: d.pictures };
      await call("ai.chat.send", { ...q, wait: false, later: true }, 30_000);
      left.shift();
    }
    void turn();
  } catch (e) {
    failed(e);
    // Nothing that was written is lost.
    const all = [...left, draftOf(chat)];
    if (left.length)
      setDraft(chat, {
        text: all
          .map((w) => w.text)
          .filter(Boolean)
          .join("\n\n"),
        pieces: all.flatMap((w) => w.pieces ?? []),
        pictures: all.flatMap((w) => w.pictures ?? []),
      });
  }
}
/** Words that wait are not said; an empty box has them again. */
export async function unqueue(chat: string, id: number) {
  try {
    const r = await call<{ said: Draft | null }>("ai.chat.unqueue", { chat, id }, 30_000);
    const now = draftOf(chat);
    if (r.said && !now.text.trim() && !now.pieces?.length && !now.pictures?.length)
      setDraft(chat, { text: r.said.text, pieces: r.said.pieces, pictures: r.said.pictures });
  } catch (e) {
    failed(e);
  }
}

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
/** A skill counts for every message of a session, or no more. */
export const setLasting = (chat: string, name: string, on: boolean) =>
  quietly("ai.chat.lasting", { chat, name, on });
/** Its own agent reads what was said and gives it a name. */
export const suggestName = (s: Session) =>
  void call("ai.chat.name", { chat: s.chat }, 150_000).catch(failed);
/** The groups the person made of the sessions of a project. */
export const groupsIn = (root: string): string[] =>
  [...new Set(Object.values(state.chats).flatMap((s) => (s.root === root && s.group) || []))].sort(
    (a, b) => a.localeCompare(b),
  );
/** What hangs on a session goes where it goes. */
function withKids(s: Session): string[] {
  const all = Object.values(state.chats);
  const up = upIn(all);
  const below = (id: string): string[] => [
    id,
    ...all.filter((x) => up(x)?.chat === id).flatMap((x) => below(x.chat)),
  ];
  return below(s.chat);
}
async function putInto(chats: string[], group: string | null) {
  await quietly("ai.chat.group", { chats, group });
  void turn();
}
export const moveTo = (s: Session, group: string | null) => putInto(withKids(s), group);
function askGroup(title: string, was: string, go: (name: string) => void) {
  openPicker({
    title,
    placeholder: was || "Name of the group",
    initial: was,
    asTyped: true,
    items: (q) => [
      {
        id: "name",
        label: q.trim() ? `Call it “${q.trim()}”` : "Type a name",
        disabled: !q.trim(),
        run: () => go(q.trim()),
      },
    ],
  });
}
export const newGroup = (s: Session) => askGroup("New group", "", (name) => void moveTo(s, name));
const inGroup = (g: { root: string; name: string }) =>
  Object.values(state.chats)
    .filter((s) => s.root === g.root && s.group === g.name)
    .map((s) => s.chat);
export const renameGroup = (g: { root: string; name: string }) =>
  askGroup("Name of the group", g.name, (name) => void putInto(inGroup(g), name));
/** The group goes, its sessions stay. */
export const endGroup = (g: { root: string; name: string }) => putInto(inGroup(g), null);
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
  const at = panes().indexOf(s.chat);
  if (panes().length > 1) closePane(at);
  else if (at >= 0) select("");
  void turn();
}
export const transcript = async (id: string): Promise<{ title: string; text: string }> =>
  call("ai.chat.transcript", { chat: id }, 30_000);

/** One that is looked at in this window is asked; else it is a new session. */
const asked = () => {
  const now = current();
  return now && seen() && isHere(now) ? now.chat : "";
};
/** Puts things into the box one writes in. */
export function addPieces(list: Piece[]) {
  const id = asked();
  setDraft(id, { pieces: withPieces(draftOf(id).pieces, list) });
  select(id);
  openAgents();
}
/** From anywhere: a log, a failed test, a row. The person writes the question. */
export function askAgent(q: { piece: Piece; text?: string; root?: string }) {
  const id = asked();
  const d = draftOf(id);
  setDraft(id, {
    text: d.text || (q.text ?? ""),
    pieces: withPieces(d.pieces, [q.piece]),
    ...(id ? {} : { root: q.root || d.root }),
  });
  select(id);
  openAgents();
}
/** What is open in the editor, for the box one writes in. */
export const fileHere = () => activeFile();
