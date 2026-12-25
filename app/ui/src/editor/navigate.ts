/**
 * Navigation results from the language server: one location opens directly;
 * several (usages, implementations) go to the References view.
 */

import { createSignal } from "solid-js";
import { openView, ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { goTo } from "./goto";
import { isLibrary } from "./library";
import type { LocateKind, Location, LspFile } from "./lsp";
import { activeSurface, withWork } from "./state";
import type { EditorSurface } from "./surface";

export const [references, setReferences] = createSignal<{
  title: string;
  items: Location[];
  /** The symbol looked up, to mark in the results. */
  name?: string;
  /** What is still being searched. */
  busy?: string;
} | null>(null);

const TITLE: Record<LocateKind, string> = {
  definition: "Definitions",
  implementation: "Implementations",
  type_definition: "Type definitions",
  references: "Usages",
};

/** Workspace-relative path, or null when the file is outside the workspace (a library). */
export function relative(path: string | null): { root: string; path: string } | null {
  const root = ws()?.root;
  if (!path || !root) return null;
  const r = root.replace(/[\\/]+$/, "");
  return path.startsWith(`${r}/`) ? { root: r, path: path.slice(r.length + 1) } : null;
}

/** Where library sources are kept; files there are read-only and need no server. */
export { isLibrary };

/** A class of a library, from its sources or decompiled, opened read-only. */
async function showLibrary(l: Location) {
  const path = activeSurface()?.lsp()?.path;
  if (!path) return;
  const at = await withWork(
    "Getting the library's source",
    call<{ root: string; path: string }>("lsp.library", { path, uri: l.uri }, 30_000),
  ).catch((e: Error) => {
    notify({ kind: "info", text: `The source cannot be shown: ${e.message}` });
    return null;
  });
  if (at) goTo(at.root, at.path, l.range.start.line + 1, l.range.start.character + 1);
}

export function show(l: Location) {
  if (!l.path && /^(jdt|jar|jrt):/.test(l.uri)) {
    void showLibrary(l);
    return;
  }
  const rel = relative(l.path);
  if (!rel) {
    notify({
      kind: "info",
      text: "That file is outside the open folder.",
    });
    return;
  }
  goTo(rel.root, rel.path, l.range.start.line + 1, l.range.start.character + 1);
}

export function openLocations(list: Location[], kind: LocateKind) {
  if (!list.length) {
    notify({ kind: "info", text: `No ${TITLE[kind].toLowerCase()} found here.` });
    return;
  }
  if (list.length === 1 && kind !== "references") {
    const only = list[0];
    if (only) show(only);
    return;
  }
  setReferences({ title: TITLE[kind], items: list });
  openView("references", { singleton: true, where: "bottom" });
}

const DOING: Record<LocateKind, string> = {
  definition: "Going to the declaration of",
  implementation: "Finding implementations of",
  type_definition: "Finding the type of",
  references: "Finding usages of",
};

export type Direction = "up" | "down";
/** A class or method an arrow leads to. */
export interface Relative extends Location {
  /** The class, with the ones around it: `Order.Line`. */
  name: string;
  package: string | null;
  library: boolean;
}
export interface Declared {
  line: number;
  col: number;
  name: string;
  /** A class or interface, not a method. */
  type: boolean;
}

/** So many fit a menu; more are listed in the panel below. */
const LISTED = 40;

/** The module a file belongs to: the folder that holds its `src`. */
const moduleOf = (path: string | null) => /([^\\/]+)[\\/]src[\\/]/.exec(path ?? "")?.[1] ?? "";

/** Targets as menu rows: the class, and its package (with the module when there are several). */
export function relativeRows(items: Relative[]): MenuEntry[] {
  const modules = new Set(items.filter((i) => !i.library).map((i) => moduleOf(i.path)));
  return items.map((i) => ({
    label: i.name,
    meta: [i.package, i.library ? "library" : modules.size > 1 && moduleOf(i.path)]
      .filter(Boolean)
      .join(" · "),
    run: () => show(i),
  }));
}

async function relatives(lsp: LspFile, at: { line: number; col: number }, direction: Direction) {
  return call<{ name: string; items: Relative[]; total: number }>(
    "lsp.relatives",
    { path: lsp.path, line: at.line, character: at.col, direction },
    60_000,
  );
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/**
 * Up or down a hierarchy from a declaration, or a use of one: straight there
 * when there is one place, else a list at `point`.
 */
export async function openRelatives(
  lsp: LspFile,
  at: Declared,
  ways: Direction[],
  point: { x: number; y: number } | null,
) {
  const s = activeSurface();
  const doing = `${ways.includes("down") ? DOING.implementation : "Finding what is above"} ${at.name || "this"}`;
  let found: { items: Relative[]; total: number }[] | null;
  s?.seeking(true);
  try {
    // What was typed a moment ago counts too.
    await lsp.flush();
    found = await withWork(doing, Promise.all(ways.map((w) => relatives(lsp, at, w))));
  } catch (e) {
    notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    return;
  } finally {
    s?.seeking(false);
  }
  if (!found) return;
  const all = found.flatMap((f) => f.items);
  const name = at.name || "this";
  if (!all.length) {
    notify({
      kind: "info",
      text: ways.includes("down")
        ? `Nothing in this repository implements or overrides ${name}.`
        : `${name} does not extend or override anything.`,
    });
    return;
  }
  const only = all.length === 1 ? all[0] : undefined;
  if (only) return show(only);
  const list = () => {
    setReferences({ title: TITLE.implementation, items: all, name: at.name });
    openView("references", { singleton: true, where: "bottom" });
  };
  if (!point || all.length > LISTED) return list();
  const menu: MenuEntry[] = [];
  found.forEach((f, i) => {
    if (!f.items.length) return;
    const down = ways[i] === "down";
    menu.push(
      "-",
      {
        heading: true,
        label: !down
          ? `${name} ${at.type ? "extends or implements" : "overrides"}`
          : at.type
            ? `${count(f.total, "class extends", "classes extend")} or implement${f.total === 1 ? "s" : ""} ${name}`
            : found.length > 1
              ? `${name} is overridden in ${count(f.total, "class", "classes")}`
              : `${count(f.total, "implementation")} of ${name}`,
      },
      ...relativeRows(f.items),
    );
  });
  openContextMenu(point.x, point.y, [...menu, "-", { label: "Open as a list", run: list }]);
}

/** Up or down from the symbol at the cursor. */
async function fromCursor(way: Direction) {
  const s = activeSurface();
  const lsp = s?.lsp();
  if (!s) return;
  if (!lsp?.ready) {
    notify({ kind: "info", text: "This needs the Java language server; it is not ready yet." });
    return;
  }
  const at = s.at();
  const name = s.wordAt();
  await openRelatives(lsp, { ...at, name, type: /^[A-Z]/.test(name) }, [way], s.cursorPoint());
}

/** Run a navigation from the cursor of the active editor. */
export async function navigate(kind: LocateKind) {
  const s = activeSurface();
  const lsp = s?.lsp();
  if (!s) return;
  if (kind === "references") return findUsages();
  if (kind === "implementation") return fromCursor("down");
  if (kind === "definition" && s.followName) return s.followName();
  if (kind === "definition" && lsp) return goToDeclaration(lsp, s.at(), s.cursorPoint());
  const found = await seek(s, kind, s.locate(kind));
  if (found) openLocations(found, kind);
}

/** Runs a lookup with its cues: the symbol pulses, the tools and status line say what runs. */
async function seek<T>(s: EditorSurface, kind: LocateKind, task: Promise<T>): Promise<T | null> {
  s.seeking(true);
  try {
    return await withWork(`${DOING[kind]} ${s.wordAt() || "this"}`, task);
  } finally {
    s.seeking(false);
  }
}

/** This many usages or fewer fit a popup at the cursor. */
const FEW = 8;

/**
 * Usages of the symbol at the cursor: this repository first, then the
 * workspace's others. The Usages view opens at once and fills; with `popup`
 * (a click on a declaration) a few usages are offered at that point instead.
 */
export async function findUsages(popup?: { x: number; y: number } | null) {
  const s = activeSurface();
  const lsp = s?.lsp();
  const name = s?.wordAt() ?? "";
  if (!s || !name) return;
  if (!lsp?.ready) {
    notify({ kind: "info", text: "Usages need the Java language server; it is not ready yet." });
    return;
  }
  const at = s.at();
  const title = TITLE.references;
  const fill = (items: Location[], busy?: string) => {
    setReferences({ title, items, name, busy });
    openView("references", { singleton: true, where: "bottom" });
  };
  if (!popup) fill([], "this repository");
  const own = await seek(s, "references", lsp.locate("references", at.line, at.col));
  if (!own) {
    if (!popup) setReferences({ title, items: [], name });
    return;
  }
  const many = !popup || own.length > FEW;
  if (many) fill(own, "other repositories");
  const others =
    (await seek(s, "references", lsp.locate("references", at.line, at.col, true))) ?? [];
  const all = [...own, ...others];
  if (many || all.length > FEW) return fill(all);
  if (!all.length) {
    notify({ kind: "info", text: `No usages of ${name}.` });
    return;
  }
  if (popup) openContextMenu(popup.x, popup.y, await asMenu(name, all, () => fill(all)));
}

/** Usages that were found some other way, in the Usages view. */
export function listUsages(name: string, items: Location[]) {
  setReferences({ title: TITLE.references, items, name });
  openView("references", { singleton: true, where: "bottom" });
}

/** A few usages as a menu: file, line and the code there. */
export async function asMenu(
  name: string,
  found: Location[],
  openAll: () => void,
  most = found.length,
): Promise<MenuEntry[]> {
  const list = found.slice(0, most);
  const texts = new Map<string, string[]>();
  for (const l of list) {
    const rel = relative(l.path);
    if (!rel || texts.has(rel.path)) continue;
    const r = await call<{ text?: string | null }>("file.read", rel).catch(() => null);
    texts.set(rel.path, (r?.text ?? "").split(/\r?\n/));
  }
  const entries: MenuEntry[] = list.map((l) => {
    const rel = relative(l.path);
    const line = l.range.start.line;
    const code = (texts.get(rel?.path ?? "")?.[line] ?? "").trim();
    return {
      label: `${(rel?.path ?? l.uri).split("/").pop()} line ${line + 1}: ${code}`,
      code: code.length > 90 ? `${code.slice(0, 89)}…` : code,
      meta: `${(rel?.path ?? l.uri).split("/").pop()}:${line + 1}`,
      run: () => show(l),
    };
  });
  return [
    { label: `${count(found.length, "usage")} of ${name}`, heading: true },
    ...entries,
    "-",
    { label: "Open in Usages", run: openAll },
  ];
}

async function superOf(lsp: LspFile, at: { line: number; col: number }) {
  const r = await call<{ locations: Location[]; names: (string | null)[] }>(
    "lsp.super",
    { path: lsp.path, line: at.line, character: at.col },
    15_000,
  ).catch(() => null);
  const location = r?.locations[0];
  return location ? { location, name: r?.names[0] ?? "the method above" } : null;
}

/** To the method this one overrides, or the types this one extends (IntelliJ ⌘U). */
export const goToSuper = () => fromCursor("up");

/**
 * Go to the declaration; on a declaration itself there is nowhere to go, so its
 * usages are shown instead (IntelliJ).
 */
export async function goToDeclaration(
  lsp: LspFile,
  at: { line: number; col: number },
  point: { x: number; y: number } | null,
) {
  const s = activeSurface();
  if (!s) return;
  const list = await seek(s, "definition", lsp.locate("definition", at.line, at.col));
  if (!list) return;
  const here = list.some(
    (l) =>
      l.path !== null &&
      lsp.owns(l.path) &&
      l.range.start.line === at.line &&
      l.range.start.character <= at.col &&
      at.col <= l.range.end.character,
  );
  if (here) {
    // An override: what it overrides comes first.
    const up = await superOf(lsp, at);
    if (up && point) {
      openContextMenu(point.x, point.y, [
        { label: `Overrides ${up.name}`, run: () => show(up.location) },
        { label: "Usages", run: () => void findUsages(point) },
      ]);
    } else await findUsages(point);
  } else openLocations(list, "definition");
}
