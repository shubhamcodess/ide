/**
 * The file tree's right-click menu: create, rename, duplicate, delete (to the
 * trash, with Restore) and copy paths. Names are typed in the palette, as
 * renaming a symbol is.
 */

import { openView, splitView, ws } from "../core/layout";
import { type MarkAs, markFolder, markOf } from "../core/marks";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { copyToClipboard, fileManager, inShell, showFile } from "../core/os";
import {
  compareBase,
  compareFiles,
  compareWithHead,
  headOf,
  setCompareBase,
} from "../editor/compare";
import type { FileInfo } from "../editor/fileActions";
import { createGist } from "../editor/gist";
import { openHistory, openTimelineOf } from "../editor/history";
import { openTerminalAt } from "../editor/terminal";
import { keptItems, kindItems, outsideItem } from "./fileMenu";
import { treeHere } from "./newFile";
import { askRename, deleteAll, duplicate, paste, toClipboard } from "./treeActions";

export interface TreeTarget {
  root: string;
  /** Path inside the root; "" for the root itself. */
  path: string;
  dir: boolean;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const parent = (p: string) => p.split("/").slice(0, -1).join("/");
const abs = (root: string, p: string) => `${root.replace(/[\\/]+$/, "")}/${p}`;
async function copy(text: string) {
  try {
    await copyToClipboard(text);
    notify({ kind: "success", text: `Copied ${text}` });
  } catch {
    notify({ kind: "error", text: "Copying is not allowed here." });
  }
}

/** `make` is the *New* submenu; `chosen` holds every path when several are chosen. */
export function treeMenu(
  t: TreeTarget,
  chosen: string[] = [],
  make: MenuEntry[] = [],
  known: { info?: FileInfo; module?: boolean } = {},
): MenuEntry[] {
  const here = t.dir ? t.path : parent(t.path);
  const name = t.path.split("/").pop() ?? t.path;
  const items: MenuEntry[] = [];
  if (!t.dir)
    items.push(
      { label: "Open", run: () => openView("editor", { props: { root: t.root, path: t.path } }) },
      {
        label: "Open to the side",
        run: () => {
          openView("editor", { props: { root: t.root, path: t.path } });
          const w = ws();
          const v =
            w &&
            Object.values(w.views).find((x) => x.props?.path === t.path && x.type === "editor");
          if (v) splitView(v.id, "row");
        },
      },
      "-",
    );
  if (make.length) items.push({ label: "New", items: make });
  items.push("-", ...kindItems(t, !!known.module));
  const many = chosen.length > 1;
  const paths = many ? chosen : [t.path];
  items.push(
    "-",
    ...(t.path
      ? [
          { label: "Cut", command: "files.cut", run: () => void toClipboard(t.root, paths, true) },
          {
            label: "Copy",
            command: "files.copy",
            run: () => void toClipboard(t.root, paths, false),
          },
        ]
      : []),
    { label: "Paste", command: "files.paste", run: () => void paste(t.root, here) },
  );
  if (t.path)
    items.push(
      "-",
      {
        label: "Rename…",
        command: "files.rename",
        disabled: many,
        reason: "One at a time",
        run: () => askRename(t.root, t),
      },
      {
        label: "Duplicate",
        disabled: many,
        reason: "One at a time",
        run: () => void duplicate(t.root, t),
      },
      {
        label: many ? `Delete ${chosen.length} items` : "Delete",
        command: "files.delete",
        danger: true,
        run: () => void deleteAll(t.root, paths),
      },
    );
  if (t.dir) {
    items.push(
      "-",
      { label: "Expand all below", run: () => void treeHere()?.expand(t.path) },
      { label: "Collapse all below", run: () => treeHere()?.collapse(t.path) },
    );
    const full = abs(t.root, t.path);
    const now = markOf(full);
    const as = (label: string, m: MarkAs | null) => ({
      label: now === m && m ? `${label} (now)` : label,
      disabled: now === m && !!m,
      reason: "It is marked so",
      run: () =>
        void markFolder(full, m).then((ok) => {
          if (ok)
            notify({
              kind: "success",
              text: m ? `${name} is marked as ${m}.` : `${name} is no longer marked.`,
              actions: [{ label: "Undo", run: () => void markFolder(full, now ?? null) }],
            });
        }),
    });
    if (t.path)
      items.push({
        label: "Mark folder as",
        items: [
          as("Sources", "sources"),
          as("Tests", "tests"),
          as("Excluded", "excluded"),
          ...(now ? ["-" as const, as("Nothing special", null)] : []),
        ],
      });
  }
  if (t.path && !t.dir) {
    const base = compareBase();
    items.push(
      "-",
      { label: "Compare with HEAD", run: () => compareWithHead(t.root, t.path) },
      { label: "Select for compare", run: () => setCompareBase({ root: t.root, path: t.path }) },
      ...(base && base.root === t.root && base.path !== t.path
        ? [
            {
              label: `Compare with ${base.path.split("/").pop()}`,
              run: () => compareFiles(t.root, base.path, t.path),
            },
          ]
        : []),
    );
  }
  const kept = !t.dir && known.info ? keptItems(t, known.info) : [];
  if (kept.length) items.push("-", { label: "File", items: kept });
  const at = abs(t.root, t.path).replace(/\/$/, "");
  const past = (run: (m: typeof import("../editor/localHistory")) => void) => () =>
    void import("../editor/localHistory").then(run);
  if (!kept.length) items.push("-");
  items.push(
    t.dir
      ? {
          label: "Local history",
          items: [
            { label: "Show", run: past((m) => m.openLocalHistory(at, true)) },
            { label: "Restore deleted files…", run: past((m) => void m.restoreDeleted(at)) },
            { label: "Put a label…", run: past((m) => m.putLabel(at)) },
          ],
        }
      : { label: "Local history", run: past((m) => m.openLocalHistory(at)) },
  );
  items.push({
    label: "Git",
    items: [
      ...(t.dir ? [] : [{ label: "History of the file", run: () => void openHistory(at) }]),
      {
        label: t.dir ? "Timeline of the folder" : "Timeline of the file",
        run: () => void openTimelineOf(at, t.dir),
      },
      ...(t.dir
        ? []
        : [
            "-" as const,
            { label: "Shelve…", icon: "shelf" as const, run: () => void aside("shelf", at) },
            { label: "Stash…", icon: "layers" as const, run: () => void aside("stash", at) },
          ]),
    ],
  });
  items.push(
    "-",
    {
      label: "Open in terminal",
      run: () => openTerminalAt(abs(t.root, here).replace(/\/$/, "")),
    },
    ...(t.dir ? [] : outsideItem(t)),
    ...(inShell()
      ? [
          {
            label: `Show in ${fileManager()}`,
            run: () => void showFile(at).catch((e) => notify({ kind: "error", text: message(e) })),
          },
        ]
      : []),
    "-",
    { label: "Copy path", run: () => void copy(abs(t.root, t.path).replace(/\/$/, "")) },
    ...(t.dir || !t.path
      ? []
      : [{ label: "Create gist…", run: () => void createGist({ root: t.root, path: t.path }) }]),
    ...(t.path ? [{ label: "Copy relative path", run: () => void copy(t.path) }] : []),
  );
  return items;
}

/** The changes of one file, in whichever repository it is. */
async function aside(where: "shelf" | "stash", file: string) {
  const { repo } = await headOf(file).catch(() => ({ repo: undefined }));
  if (!repo) return notify({ kind: "info", text: "This file is in no Git repository." });
  await (await import("../editor/shelf")).putAside(where, repo.root, [repo.path]);
}
