/**
 * What the file tree does to the chosen files and folders: cut, copy, paste
 * (also from and to the system's file manager), move, rename, duplicate and
 * delete. Code follows (editor/moves.ts); all of it can be undone.
 */
import { createSignal } from "solid-js";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { copyFiles, filesOnClipboard } from "../core/os";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { applyEditSet, closeDeleted, type EditSet, isEmpty, saveBeforeMove } from "../editor/apply";
import { carry, type Go, taken, unsavedIn } from "../editor/moves";
import { setReferences } from "../editor/navigate";
import { filesChanged, withWork } from "../editor/state";
import { askName, join, type Lang, packageAt, parseName, type TreeHere, treeHere } from "./newFile";

export interface Item {
  /** Path inside the root. */
  path: string;
  dir: boolean;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const parent = (p: string) => p.split("/").slice(0, -1).join("/");
export const last = (p: string) => p.split("/").pop() ?? p;
const trim = (p: string) => p.replace(/[\\/]+$/, "");
const abs = (root: string, p: string) => (p ? `${trim(root)}/${p}` : trim(root));
const under = (p: string, dir: string) => p === dir || p.startsWith(`${dir}/`);
const placeName = (root: string, dir: string) => last(dir || trim(root).replaceAll("\\", "/"));
const what = (paths: string[]) =>
  paths.length === 1 ? last(paths[0] ?? "") : `${paths.length} items`;

/** What is chosen without what lies in another chosen folder. */
export const outermost = (paths: string[]) =>
  paths.filter((p) => !paths.some((o) => o !== p && under(p, o)));

const code = (name: string): { type: string; lang: Lang; ext: string } | null => {
  const m = /^([^.]+)\.(java|kt)$/.exec(name);
  const lang: Lang = m?.[2] === "kt" ? "kotlin" : "java";
  return m?.[1] && parseName(m[1], lang) ? { type: m[1], lang, ext: `.${m[2]}` } : null;
};

/** A name for a copy that is not taken: `OrderCopy.java`, `notes copy.txt`. */
export function freeName(name: string, used: (n: string) => boolean): string {
  const c = code(name);
  const dot = name.lastIndexOf(".");
  const [stem, ext] = c
    ? [c.type, c.ext]
    : dot > 0
      ? [name.slice(0, dot), name.slice(dot)]
      : [name, ""];
  for (let i = 1; ; i++) {
    const n = c
      ? `${stem}Copy${i > 1 ? i : ""}${ext}`
      : `${stem} copy${i > 1 ? ` ${i}` : ""}${ext}`;
    if (!used(n)) return n;
  }
}

const tell = (changes: { path: string; kind: string }[]) =>
  void call("lsp.files_changed", { changes }).catch(() => {});

// ---- rename ---------------------------------------------------------------

/** Renames in place; a class is renamed with its file, a package with its folder. */
async function rename(root: string, t: Item, to: string) {
  const [from, at] = [abs(root, t.path), abs(root, to)];
  const [a, b] = [code(last(t.path)), code(last(to))];
  const label = `Rename ${last(t.path)} to ${last(to)}`;
  const after = () => void treeHere()?.select([to]);
  if (!t.dir && parent(t.path) === parent(to) && a?.lang === "java" && b?.lang === "java") {
    await saveBeforeMove(from);
    // In a large repository the server may take a while: that is said, and Escape gives up.
    const set = await withWork(
      `Finding uses of ${a.type}…`,
      call<EditSet>("lsp.will_rename", { from, to: at }, 60_000).catch((): EditSet => ({})),
    );
    if (!set) return;
    if (!isEmpty(set)) {
      const changes = [...(set.changes ?? []), { kind: "rename", from, to: at }];
      await applyEditSet({ ...set, changes, after }, label);
      return;
    }
  }
  await carry(root, [{ from: t.path, to }], {
    label,
    done: `Renamed ${last(t.path)} to ${last(to)}`,
    straight: !t.dir,
    after,
  });
}

export function askRename(root: string, t: Item) {
  const name = last(t.path);
  askName(`Rename ${name}`, name, "Rename to", async (n) => {
    const to = join(parent(t.path), n);
    if (to === t.path) return;
    try {
      await rename(root, t, to);
    } catch (e) {
      notify({ kind: "error", text: `Could not rename ${name}: ${message(e)}` });
    }
  });
}

// ---- move and copy -----------------------------------------------------------

/** What a move into a folder would really move. */
export const movable = (paths: string[], dir: string) =>
  outermost(paths).filter((p) => p && parent(p) !== dir && !under(dir, p));

/** Nothing is written over: says which names are there already. */
async function clash(root: string, moves: Go[], dir: string): Promise<boolean> {
  const there = await taken(
    root,
    moves.map((m) => m.to),
  );
  const names = moves.map((m) => m.to);
  const twice = names.filter((n, i) => names.indexOf(n) !== i);
  const all = [...new Set([...there, ...twice])].map(last);
  if (!all.length) return false;
  notify({
    kind: "error",
    text: `${placeName(root, dir)} already has ${all.slice(0, 3).join(", ")}${all.length > 3 ? ` and ${all.length - 3} more` : ""}; nothing was changed.`,
  });
  return true;
}

export async function moveInto(root: string, paths: string[], dir: string) {
  const moves = movable(paths, dir).map((p) => ({ from: p, to: join(dir, last(p)) }));
  if (!moves.length || (await clash(root, moves, dir))) return;
  const w = what(moves.map((m) => m.from));
  await carry(root, moves, {
    label: `Move ${w} to ${placeName(root, dir)}`,
    done: `Moved ${w} to ${placeName(root, dir)}`,
    after: () => {
      if (cutPaths()?.root === trim(root)) setClip(null);
      void treeHere()?.select(moves.map((m) => m.to));
    },
  });
}

async function copyInto(root: string, paths: string[], dir: string) {
  const list = outermost(paths).filter((p) => {
    if (!under(dir, p)) return true;
    notify({ kind: "error", text: `${last(p)} cannot be copied into itself.` });
    return false;
  });
  const go = (moves: Go[]) =>
    carry(root, moves, {
      copy: true,
      label: `Copy ${what(moves.map((m) => m.from))} to ${placeName(root, dir)}`,
      done: `Copied ${what(moves.map((m) => m.from))} to ${placeName(root, dir)}`,
      after: () => void treeHere()?.select(moves.map((m) => m.to)),
    });
  const wanted = list.map((p) => join(dir, last(p)));
  const used = new Set(await taken(root, wanted));
  const one = list[0];
  // One class beside itself: the copy is another class, so it needs a name.
  if (list.length === 1 && one && used.size && code(last(one))) {
    const c = code(last(one));
    const free = freeName(last(one), () => false).slice(0, -(c?.ext.length ?? 0));
    askName(
      `Copy ${last(one)}`,
      free,
      "Copy as",
      async (n) => {
        const to = join(dir, `${n}${c?.ext}`);
        if (!(await clash(root, [{ from: one, to }], dir))) await go([{ from: one, to }]);
      },
      (n) =>
        parseName(n, c?.lang ?? "java")?.pkg.length === 0 ? null : "Type the name of a class",
      (n) => `${n}${c?.ext}`,
    );
    return;
  }
  const moves: Go[] = [];
  for (const from of list) {
    let name = last(from);
    const gone = async (n: string) =>
      moves.some((m) => m.to === join(dir, n)) || (await taken(root, [join(dir, n)])).length > 0;
    const tried = new Set<string>();
    while (await gone(name)) {
      tried.add(name);
      name = freeName(last(from), (n) => tried.has(n));
    }
    moves.push({ from, to: join(dir, name) });
  }
  if (moves.length) await go(moves);
}

export const duplicate = (root: string, t: Item) => copyInto(root, [t.path], parent(t.path));

/** Files of another folder on this computer, as copied in the file manager. */
async function bringIn(root: string, paths: string[], dir: string) {
  const names = new Map<string, string>();
  for (const p of paths) {
    let name = last(p.replaceAll("\\", "/")).normalize("NFC");
    const own = name;
    const tried = new Set<string>();
    while (names.has(name) || (await taken(root, [join(dir, name)])).length) {
      tried.add(name);
      name = freeName(own, (n) => tried.has(n));
    }
    names.set(name, p);
  }
  const made: string[] = [];
  try {
    for (const [name, from] of names) {
      const to = join(dir, name);
      await call("file.copy", { root, from, to }, 120_000);
      made.push(to);
      const c = code(name);
      if (c) await settle(root, to, c.lang, last(from.replaceAll("\\", "/")));
    }
    notify({ kind: "success", text: `Copied ${what(made)} to ${placeName(root, dir)}.` });
  } catch (e) {
    notify({ kind: "error", text: `Could not copy everything: ${message(e)}` });
  }
  if (!made.length) return;
  tell(made.map((p) => ({ path: abs(root, p), kind: "created" })));
  filesChanged();
  void treeHere()?.select(made);
}

/** The package line of a class that came from elsewhere, and its name if that was taken. */
async function settle(root: string, path: string, lang: Lang, was: string) {
  const pkg = packageAt(root, parent(path));
  if (pkg === null) return;
  const f = await call<{ text: string | null; version: string }>("file.read", { root, path });
  if (f.text == null) return;
  const text = settled(f.text, pkg, lang, code(was)?.type, code(last(path))?.type);
  if (text !== f.text)
    await call("file.write", { root, path, text, expected_version: f.version, keep_eol: true });
}

export function settled(text: string, pkg: string, lang: Lang, was?: string, now?: string): string {
  const line = pkg ? `package ${pkg}${lang === "java" ? ";" : ""}` : "";
  const old = /^[ \t]*package[ \t]+[\w.`$]+[ \t]*;?/m;
  let out = old.test(text) ? text.replace(old, () => line) : line ? `${line}\n\n${text}` : text;
  if (was && now && was !== now) out = out.replace(new RegExp(`\\b${was}\\b`, "g"), () => now);
  return out;
}

// ---- cut, copy and paste ----------------------------------------------------

interface Clip {
  root: string;
  paths: string[];
  cut: boolean;
}
const [clip, setClip] = createSignal<Clip | null>(null);
/** What waits to be moved, shown faded. */
export const cutPaths = () => (clip()?.cut ? clip() : null);

export async function toClipboard(root: string, paths: string[], cut: boolean) {
  const list = outermost(paths).filter(Boolean);
  if (!list.length) return;
  setClip({ root: trim(root), paths: list, cut });
  await copyFiles(list.map((p) => abs(root, p))).catch((e) =>
    notify({ kind: "error", text: `Other programs cannot paste it: ${message(e)}` }),
  );
}
export const uncut = () => cutPaths() && setClip(null);

const norm = (p: string) => trim(p).replaceAll("\\", "/").normalize("NFC");

/** Pastes what was cut or copied here or in the file manager. */
export async function paste(root: string, dir: string) {
  const outside = await filesOnClipboard().catch((e) => {
    notify({ kind: "error", text: `The clipboard cannot be read: ${message(e)}` });
    return null;
  });
  if (outside === null) return;
  const c = clip();
  // Without the shell there is only what was copied here.
  const mine =
    c &&
    (outside === undefined ||
      (outside.length === c.paths.length &&
        c.paths.every((p) => outside.some((o) => norm(o) === norm(abs(c.root, p))))));
  if (mine && c.root === trim(root))
    return c.cut ? moveInto(root, c.paths, dir) : copyInto(root, c.paths, dir);
  const base = `${norm(root)}/`;
  const all = mine ? c.paths.map((p) => abs(c.root, p)) : (outside ?? []);
  if (!all.length) {
    notify({ kind: "info", text: "There are no files on the clipboard." });
    return;
  }
  if (all.every((p) => norm(p).startsWith(base)))
    return copyInto(
      root,
      all.map((p) => norm(p).slice(base.length)),
      dir,
    );
  return bringIn(root, all, dir);
}

// ---- delete -----------------------------------------------------------------

interface Use {
  path: string;
  line: number;
  col: number;
  name: string;
}

/** To the trash, with a way back; `after` runs when it went and when it is back. */
export async function remove(root: string, paths: string[], after?: () => void) {
  const gone: { path: string; id: string }[] = [];
  try {
    for (const path of paths) {
      const d = await call<{ trash_id: string }>("file.delete", { root, path }, 120_000);
      gone.push({ path, id: d.trash_id });
      closeDeleted(abs(root, path));
    }
  } catch (e) {
    notify({ kind: "error", text: `Could not delete ${what(paths)}: ${message(e)}` });
  }
  if (!gone.length) return;
  filesChanged();
  tell(gone.map((g) => ({ path: abs(root, g.path), kind: "deleted" })));
  after?.();
  const back = async () => {
    const left: string[] = [];
    for (const g of gone)
      await call("file.restore", { id: g.id }).catch((e) =>
        left.push(`${last(g.path)}: ${message(e)}`),
      );
    filesChanged();
    tell(gone.map((g) => ({ path: abs(root, g.path), kind: "created" })));
    after?.();
    if (left.length) notify({ kind: "error", text: `Could not restore ${left.join(", ")}` });
  };
  notify({
    kind: "info",
    text: `${what(gone.map((g) => g.path))} moved to the trash.`,
    actions: [{ label: "Restore", run: () => void back() }],
  });
}

/** Deletes to the trash; asks first when other files use what goes. */
export async function deleteAll(root: string, chosen: string[]) {
  const paths = outermost(chosen).filter(Boolean);
  if (!paths.length) return;
  const found = await withWork(
    "Looking for uses…",
    call<{ uses: Use[]; files: number; cut: boolean }>(
      "move.uses",
      { root: trim(root), paths, texts: unsavedIn(root) },
      30_000,
      // It can be restored, so not knowing is no reason to stop.
    ).catch(() => ({ uses: [] as Use[], files: 0, cut: false })),
  );
  if (!found) return;
  if (!found.uses.length) return remove(root, paths);
  openPicker({
    title: `Delete ${what(paths)}? ${found.files} ${found.files === 1 ? "file uses" : "files use"} ${paths.length === 1 ? "it" : "them"}`,
    placeholder: "What uses it will not compile",
    items: () => [
      {
        id: "show",
        label: "Show usages",
        icon: "search",
        run: () => {
          setReferences({
            title: "Usages",
            name: what(paths),
            items: found.uses.map((u) => ({
              uri: u.path,
              path: u.path,
              range: {
                start: { line: u.line, character: u.col },
                end: { line: u.line, character: u.col + u.name.length },
              },
            })),
          });
          openView("references", { singleton: true, where: "bottom" });
        },
      },
      {
        id: "go",
        label: "Delete anyway",
        description: "can be restored from the notice",
        icon: "trash",
        run: () => void remove(root, paths),
      },
    ],
  });
}

// ---- commands ---------------------------------------------------------------

/** Runs something on what is chosen in the tree on screen. */
export function onTree(run: (t: TreeHere, chosen: Item[]) => void) {
  const t = treeHere();
  if (t) run(t, t.chosen());
  else notify({ kind: "info", text: "Open Files first." });
}
