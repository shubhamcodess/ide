/**
 * Skills (ADR-0118): tested ways to do a kind of work, from the projects and
 * the person's own. Every agent can use every skill that is on, unless it is
 * for some agents or projects only (ADR-0129).
 */
import { createSignal } from "solid-js";
import { filePiece } from "./agentPieces";
import {
  accounts,
  current,
  draftOf,
  folderHere,
  loadAccounts,
  openPage,
  setDraft,
  setTalkTick,
  under,
} from "./agents";
import { type Piece, rootsOf, withPieces } from "./agentText";
import { ws } from "./layout";
import { notify } from "./notify";
import { lastPart } from "./places";
import { locked, savePref } from "./prefs";
import { call, subscribe } from "./rpc";
import { type ForWhom, reaches } from "./whom";

export type Stands = "on" | "off" | "asks" | "barred" | "behind" | "elsewhere";
export interface Skill {
  name: string;
  about: string;
  from: "project" | "own" | "plugin" | "ide" | "tool";
  /** The tool it was found in, or its plugin. */
  of: string;
  root: string | null;
  dir: string;
  files: string[];
  programs: string[];
  problem: string | null;
  sum: string;
  stands: Stands;
  /** Made to be on for a whole session. */
  lasting?: boolean;
  /** The settings have it on in every session. */
  always?: boolean;
  /** For which agents, and where; everyone and everywhere when nothing is named. */
  for?: Partial<ForWhom>;
}
/** What an account is told of skills as a session starts. */
export interface Room {
  agent: string;
  skills: number;
  letters: number;
}

export const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));
const [skills, setSkills] = createSignal<Skill[] | null>(null);
const [lent, setLent] = createSignal(true);
const [room, setRoom] = createSignal<Room[]>([]);
const [trouble, setTrouble] = createSignal("");
/** The one the page shows. */
export const [shown, setShown] = createSignal("");
export { lent, room, skills, trouble };

/** The folders the page is about: the project one is in, and all that is open. */
export const placesHere = () =>
  [...new Set([folderHere(), ws()?.root ?? ""])].filter(Boolean) as string[];

const list = (roots: string[]) =>
  call<{ skills: Skill[]; lent: boolean; room?: Room[] }>("ai.skills.list", { roots }, 30_000);

let turn = 0;
export async function refresh() {
  const mine = ++turn;
  try {
    const r = await list(placesHere());
    if (mine !== turn) return;
    setSkills(r.skills);
    setLent(r.lent);
    setRoom(r.room ?? []);
    setTrouble("");
  } catch (e) {
    if (mine === turn) setTrouble(saidOf(e));
  }
}
let watched = false;
export function watchSkills() {
  void refresh();
  if (watched) return;
  watched = true;
  let soon: ReturnType<typeof setTimeout> | undefined;
  const mine = ["ai.skills.", "settings.changed"];
  void subscribe(mine, (e) => {
    if (!mine.some((m) => String(e.topic).startsWith(m))) return;
    clearTimeout(soon);
    soon = setTimeout(() => void refresh(), 120);
  }).catch(() => {
    watched = false;
  });
}

/** What can be picked for a session in these folders; one that is switched off too. */
export const skillsFor = (roots: string[]): Promise<Skill[]> =>
  list(roots).then(
    (r) => (r.lent ? r.skills.filter((s) => s.stands === "on" || s.stands === "off") : []),
    () => [],
  );

export const skillPiece = (name: string): Piece => ({
  title: name,
  text: "",
  at: { kind: "skill", path: "" },
});
export const isSkill = (p: Piece) => p.at?.kind === "skill";

/**
 * `/name and words` as a person types it: the skill, and what is left to say.
 * A command of the agent with the same name goes first.
 */
export function typedSkill(text: string, names: string[], commands: string[]) {
  const m = /^\/([a-z0-9-]+)(?:\s+([\s\S]*))?$/.exec(text.trim());
  const name = m?.[1] ?? "";
  if (!names.includes(name) || commands.includes(name)) return null;
  return { name, words: m?.[2]?.trim() || `Do what the skill ${name} says.` };
}

export const setOn = (name: string, on: boolean, off: string[]) =>
  savePref("ai.skills.off", on ? off.filter((n) => n !== name) : [...new Set([...off, name])]);

const ALWAYS = "ai.skills.always";
export const setAlways = (name: string, on: boolean) => {
  const now = (skills() ?? []).filter((s) => s.always && s.name !== name).map((s) => s.name);
  return savePref(ALWAYS, [...new Set(on ? [...now, name] : now)]).then(refresh);
};
/** Whether an account gets it when it works in these folders. */
export const isFor = (s: Skill, a: { id: string; vendor: string }, roots: string[]) =>
  reaches(s.for?.agents, a.id, a.vendor) &&
  (!s.for?.projects?.length || roots.some((r) => s.for?.projects?.some((p) => under(r, p))));
const FOR = "ai.skills.for";
/** All that is said of one goes together, so that nothing of before is left over. */
export const setFor = (name: string, to: ForWhom) =>
  savePref(`${FOR}.${name}`, {
    ...(to.agents.length && { agents: to.agents }),
    ...(to.projects.length && { projects: to.projects }),
  }).then(refresh);
export const forLocked = (name: string) =>
  locked().some((l) => l === FOR || l === `${FOR}.${name}` || l.startsWith(`${FOR}.${name}.`));

/**
 * Those that count for every message of a session: its own word goes before the
 * settings, and before for whom one is.
 */
export const lastingIn = (
  here: Record<string, boolean> = {},
  a?: { id: string; vendor: string },
  roots: string[] = [],
) =>
  (skills() ?? []).filter(
    (s) =>
      s.stands === "on" &&
      (locked().includes(ALWAYS) && s.always ? true : (here[s.name] ?? s.always)) &&
      (here[s.name] === true || !a || isFor(s, a, roots)),
  );
export const alwaysLocked = () => locked().includes(ALWAYS);

/** Where one comes from, in a word. */
export const whence = (s: Skill) =>
  s.from === "project"
    ? lastPart(s.root ?? "")
    : s.from === "own"
      ? "yours"
      : s.from === "ide"
        ? "comes with this app"
        : s.from === "plugin"
          ? `from the plugin ${s.of}`
          : s.of;

export function openSkill(name = "") {
  setShown(skills()?.find((s) => s.name === name && s.stands !== "behind")?.dir ?? "");
  openPage("skills");
  if (name && !shown())
    void refresh().then(() =>
      setShown(skills()?.find((s) => s.name === name && s.stands !== "behind")?.dir ?? ""),
    );
}

/** The conversation that was just made ready for Git, until it is spoken in or the word closed. */
export const [gitReady, setGitReady] = createSignal<string | undefined>();

/**
 * Makes the conversation one is in ready for Git: the skill goes along with the
 * next message, and a word above the box says what can be asked. Without a
 * conversation it is a new one.
 */
export async function askGit(root = "") {
  await (accounts() ?? loadAccounts().catch(() => []));
  const now = current();
  const id = now?.chat ?? "";
  const roots = now ? rootsOf(now) : [root || draftOf("").root || folderHere()];
  const has = (await skillsFor(roots)).find((s) => s.name === "git");
  openPage("");
  if (has?.stands !== "on") {
    notify({
      kind: "info",
      text: "The skill for Git is switched off, so an agent knows less of what this app can do.",
      actions: [{ label: "Look at skills", run: () => openSkill("git") }],
    });
    return;
  }
  const more = [skillPiece("git")];
  // Asked from another repository than the ones it works in: that one goes along by name.
  const inside = roots.some((r) => root === r || root.startsWith(`${r}/`));
  if (now && root && !inside) more.push(filePiece(root, true));
  setDraft(id, {
    ...(now ? {} : { root: roots[0] }),
    pieces: withPieces(draftOf(id).pieces, more),
  });
  setGitReady(id);
  setTalkTick((n) => n + 1);
}

/** An agent writes it, and the person reads it before it is kept. */
export function askForOne() {
  const d = draftOf("");
  setDraft("", {
    text:
      d.text ||
      "Write a skill for me and keep it with `skill_write`. Look at how this project does it first, and ask me what you cannot find out. It is for: ",
  });
  openPage("");
}

export const TEMPLATE = `---
name: my-skill
description: What it does, and when to use it. Agents choose it by this line.
---

# Steps

1. 
`;
