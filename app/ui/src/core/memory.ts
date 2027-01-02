/**
 * Memory for all agents (ADR-0144): notes of the person, kept as files on this
 * computer, each for one project, one organisation or everywhere.
 */
import { createSignal } from "solid-js";
import { current, draftOf, folderHere } from "./agents";
import { rootsOf } from "./agentText";
import { notify } from "./notify";
import { choosePlace, copyToClipboard, inShell, keepFile, showFile } from "./os";
import { lastPart } from "./places";
import { call, subscribe } from "./rpc";

export type Kind = "me" | "correction" | "code" | "project" | "how-to";
export type Scope = "project" | "organisation" | "everywhere";
export type State = "on" | "unsure" | "asleep" | "wrong";
export interface Note {
  /** The name of its file; empty for a new one. */
  id: string;
  kind: Kind;
  scope: Scope;
  /** The address of its project, or its folder. */
  project: string;
  organisation: string;
  languages: string[];
  /** Only for work on files like these; none: for all. */
  files: string[];
  from: "said" | "shown" | "agent" | "brought";
  state: State;
  /** Only for models on this computer. */
  local: boolean;
  outside: boolean;
  seen: number;
  first: string;
  last: string;
  chat: string;
  text: string;
  /** The day it went to an agent last. */
  used?: string | null;
  /** Its words of before are kept. */
  before?: boolean;
  /** The person said that it holds, whatever the code has. */
  holds?: boolean;
  /** What it names and the code has not any more, by folder (D-456). */
  gone?: Gone[];
  /** All that it is about is gone somewhere: no agent is told it there. */
  aside?: boolean;
  /** Where its words stand in a file of a project, for the team (D-460). */
  shared?: { root: string; name: string }[];
}
/** How the file of a project would be with a note in it. */
export interface Share {
  /** `AGENTS.md`, or the one that the project has in its place. */
  name: string;
  path: string;
  heading: string;
  /** What a section for notes of this kind is called. */
  new: string;
  headings: string[];
  line: string;
  before: string;
  after: string;
}
export interface Gone {
  folder: string;
  since: string;
  aside: boolean;
  names: { name: string; now: string | null }[];
}
/** A question that waits for the person, and nobody else waits for it. */
export interface Ask {
  id: number;
  about: "place" | "account";
  chat: string;
  notes: string[];
  text: string | null;
  project: string;
  organisation: string;
  account: string;
  /** Beside its session; else only on the page. */
  shown: boolean;
}
export interface Stands {
  on: boolean;
  folder: string | null;
  asks: Ask[];
  accounts: Record<string, boolean>;
  today: { asked: number; runs: number; letters: number };
  runs: number;
  joined: number;
  slept: number;
}
/** Where one is, as the notes name it. */
export interface Here {
  projects: {
    key: string;
    name: string;
    root?: string;
    org: { key: string; name: string } | null;
  }[];
  organisation: { key: string; name: string } | null;
}
export interface Source {
  app: string;
  path: string;
  project: string | null;
  other: string | null;
  notes: number;
}
/** Something found elsewhere that may become a note. */
export interface Item {
  note: Note;
  /** Nothing says where it holds: the person has to. */
  place: boolean;
  named: string | null;
  from: string;
  is: "new" | "known" | "like" | "clash" | "no";
  like: { id: string; text: string } | null;
  why: string | null;
}

export const KINDS: [Kind, string][] = [
  ["me", "About you"],
  ["code", "Code"],
  ["correction", "Correction"],
  ["project", "Project"],
  ["how-to", "How to"],
];
export const kindWord = (k: Kind) => KINDS.find(([x]) => x === k)?.[1] ?? k;
export const NEW: Note = {
  ...{ id: "", kind: "code", scope: "project", project: "", organisation: "", languages: [] },
  files: [],
  ...{ from: "said", state: "on", local: false, outside: false, seen: 1 },
  ...{ first: "", last: "", chat: "", text: "" },
};

const [notes, setNotes] = createSignal<Note[] | null>(null);
const [odd, setOdd] = createSignal<string[]>([]);
const [stands, setStands] = createSignal<Stands | null>(null);
const [here, setHere] = createSignal<Here | null>(null);
const [trouble, setTrouble] = createSignal("");

export { here, notes, odd, stands, trouble };

const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** What fails is said, and the page shows what is there. */
export const quietly = (work: Promise<unknown>) =>
  work.catch((e) => notify({ kind: "error", text: saidOf(e) }));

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
    const [l, s, w] = await Promise.all([
      call<{ notes: Note[]; odd: string[] }>("memory.list", {}),
      call<Stands>("memory.state", {}),
      call<Here>("memory.where", { roots: rootsHere() }),
    ]);
    if (mine !== turn) return;
    setNotes(l.notes);
    setOdd(l.odd);
    setStands(s);
    setHere(w);
    setTrouble("");
  } catch (e) {
    if (mine === turn) setTrouble(saidOf(e));
  }
}
/** Looks the notes of the open folders up in their code; what is new is told. */
export const checkNotes = () =>
  call("memory.check", { roots: rootsHere() }).catch((e) =>
    console.info("the notes were not looked up in the code", e),
  );

let watched = false;
export function watchMemory() {
  void refresh();
  if (watched) return;
  watched = true;
  let soon: ReturnType<typeof setTimeout> | undefined;
  const mine = ["memory.", "settings.changed"];
  void subscribe(mine, (e) => {
    if (!mine.some((m) => String(e.topic).startsWith(m))) return;
    clearTimeout(soon);
    soon = setTimeout(() => void refresh(), 120);
  }).catch(() => {
    watched = false;
  });
}

const did = async (command: string, p: object) => {
  const r = await call(command, p);
  await refresh();
  return r;
};
export const putNote = (n: Partial<Note>) => did("memory.put", n);
export const dropNotes = (ids: string[]) => did("memory.drop", { ids });
export const backTo = (id: string) => did("memory.back", { ids: [id] });
/** Shows it only; with `was`, the file as it was shown, the line is written. */
export const shareNote = (q: {
  id: string;
  root: string;
  heading?: string;
  line?: string;
  was?: string;
}) => call<Share>("memory.share", q);
/** Projects that are open here and may have the note, by their folders. */
export function teamsFor(n: Note): { root: string; name: string }[] {
  return (here()?.projects ?? []).flatMap((p) => {
    const may =
      n.scope === "everywhere" ||
      (n.scope === "project" ? p.key === n.project : p.org?.key === n.organisation);
    return may && p.root ? [{ root: p.root, name: p.name }] : [];
  });
}
/** Why a note is not one for the team; nothing where it is. */
export function notForTeam(n: Note) {
  if (n.kind === "me") return "It is about you";
  if (n.local) return "It is only for models on this computer";
  if (n.state !== "on") return "Keep it first";
  return teamsFor(n).length ? undefined : "Its project is not open here";
}
export const answerAsk = (id: number, answer: string) => did("memory.answer", { id, answer });
export const forgetAll = () => did("memory.forget_all", {});
/** Whether a session gets and keeps notes. */
export const setMemory = (chat: string, on: boolean) =>
  quietly(call("ai.chat.memory", { chat, on }));

/** What is gone from the code, as one says it; empty where nothing is. */
export function goneWord(n: Note) {
  const all = (n.gone ?? []).map((g) => {
    const names = g.names.map((m) =>
      m.now ? `${m.name} is ${m.now} now` : `${m.name} is not in the code any more`,
    );
    return `In ${lastPart(g.folder)}: ${names.join(", ")}`;
  });
  return all.join(". ");
}
/** The words with the new names, if there are any. */
export function renewed(n: Note) {
  let text = n.text;
  for (const m of (n.gone ?? []).flatMap((g) => g.names)) {
    if (!m.now) continue;
    const name = m.name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const now = m.now;
    text = text.replace(
      new RegExp(`(?<![\\p{L}\\p{N}_])${name}(?![\\p{L}\\p{N}_])`, "gu"),
      () => now,
    );
  }
  return text === n.text ? undefined : text;
}

/** `github.com/acme/shop` as one says it: shop. */
export const nameOfPlace = (key: string) =>
  here()?.projects.find((p) => p.key === key)?.name ?? lastPart(key);
const nameOfOrg = (key: string) =>
  here()?.organisation?.key === key ? (here()?.organisation?.name ?? key) : lastPart(key);
export function placeWord(n: Pick<Note, "scope" | "project" | "organisation">) {
  if (n.scope === "everywhere") return "Everywhere";
  return n.scope === "organisation"
    ? `All of ${nameOfOrg(n.organisation)}`
    : `Only ${nameOfPlace(n.project)}`;
}
export const fromWord = (n: Note) =>
  ({
    said: "you said it",
    shown: "from what you said",
    agent: "an agent found it",
    brought: "brought along",
  })[n.from];

/** Places a note can have: those of the open folder and of all notes. */
export function places() {
  const all = new Map<string, Pick<Note, "scope" | "project" | "organisation">>();
  const add = (scope: Scope, project: string, organisation: string) => {
    const key = placeKey({ scope, project, organisation });
    if (!all.has(key)) all.set(key, { scope, project, organisation });
  };
  for (const p of here()?.projects ?? []) add("project", p.key, p.org?.key ?? "");
  const o = here()?.organisation;
  if (o) add("organisation", "", o.key);
  add("everywhere", "", "");
  for (const n of notes() ?? [])
    if (n.scope !== "everywhere")
      add(n.scope, n.scope === "project" ? n.project : "", n.organisation);
  return all;
}
export const placeKey = (n: Pick<Note, "scope" | "project" | "organisation">) =>
  n.scope === "everywhere"
    ? "everywhere"
    : n.scope === "organisation"
      ? `all ${n.organisation}`
      : `only ${n.project}`;

// ---- bringing and taking out -------------------------------------------------

export const found = () =>
  call<{ found: Source[] }>("memory.found", { roots: rootsHere() }).then((r) => r.found);
export const look = (q: { files?: string[]; text?: string; data?: string; password?: string }) =>
  call<{ items: Item[] }>("memory.look", { roots: rootsHere(), ...q }).then((r) => r.items);
export const take = (list: { note: Note; instead?: string }[]) =>
  did("memory.take", { notes: list }) as Promise<{ ids: string[]; left: { why: string }[] }>;

/** What one asks another assistant; its answer is read by `memory.look`. */
export const PROMPT = `List what you have learned about me and how I like to work, so that I can take it
to another tool. Only what you really know from memory or our talks; do not guess.
Leave out passwords, keys, names of customers and private matters.
One note per block, exactly like this, and nothing else:
---
kind: me | code | project | how-to | correction
project: name or empty
---
One or two sentences. Why: the reason, if you know it.`;

/** Saves them where the person says; false when they changed their mind. */
export async function takeOut(q: { ids: string[]; way: "zip" | "text"; password: string }) {
  if (q.way === "text") {
    const r = await call<{ text: string; left: number }>("memory.out", q);
    await copyToClipboard(r.text);
    notify({
      kind: "success",
      text: `Copied.${r.left ? ` ${r.left} only for this computer stayed here.` : ""}`,
    });
    return true;
  }
  const day = new Date().toISOString().slice(0, 10);
  const name = `notes-${day}.${q.password ? "locked" : "zip"}`;
  const to = inShell() ? await choosePlace(name) : undefined;
  if (to === null) return false;
  const r = await call<{ path?: string; data?: string; notes: number }>("memory.out", {
    ...q,
    file: !!to,
  });
  if (to && r.path) {
    await keepFile(r.path, to);
    notify({
      kind: "success",
      text: `${many(r.notes)} saved to ${to}.`,
      actions: [{ label: "Show the file", run: () => void showFile(to) }],
    });
    return true;
  }
  const bytes = Uint8Array.from(atob(r.data ?? ""), (c) => c.charCodeAt(0));
  const url = URL.createObjectURL(new Blob([bytes]));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
  return true;
}
export const many = (n: number) => `${n} ${n === 1 ? "note" : "notes"}`;
