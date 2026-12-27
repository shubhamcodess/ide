/**
 * Skills (ADR-0118): tested ways to do a kind of work, from the projects and
 * the person's own. Every agent can use every skill that is on.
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
} from "./agents";
import { type Piece, rootsOf, withPieces } from "./agentText";
import { ws } from "./layout";
import { notify } from "./notify";
import { lastPart } from "./places";
import { locked, savePref } from "./prefs";
import { call, subscribe } from "./rpc";

export type Stands = "on" | "off" | "asks" | "behind" | "elsewhere";
export interface Skill {
  name: string;
  about: string;
  from: "project" | "own" | "ide" | "tool";
  /** The tool it was found in. */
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
}

export const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));
const [skills, setSkills] = createSignal<Skill[] | null>(null);
const [lent, setLent] = createSignal(true);
const [trouble, setTrouble] = createSignal("");
/** The one the page shows. */
export const [shown, setShown] = createSignal("");
export { lent, skills, trouble };

/** The folders the page is about: the project one is in, and all that is open. */
export const placesHere = () =>
  [...new Set([folderHere(), ws()?.root ?? ""])].filter(Boolean) as string[];

const list = (roots: string[]) =>
  call<{ skills: Skill[]; lent: boolean }>("ai.skills.list", { roots }, 30_000);

let turn = 0;
export async function refresh() {
  const mine = ++turn;
  try {
    const r = await list(placesHere());
    if (mine !== turn) return;
    setSkills(r.skills);
    setLent(r.lent);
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
  void subscribe(["ai.skills.", "settings.changed"], () => {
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
/** Those that count for every message of a session: its own word goes before the settings. */
export const lastingIn = (here: Record<string, boolean> = {}) =>
  (skills() ?? []).filter(
    (s) =>
      s.stands === "on" &&
      (locked().includes(ALWAYS) && s.always ? true : (here[s.name] ?? s.always)),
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
