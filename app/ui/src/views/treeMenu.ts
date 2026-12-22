/**
 * The file tree's right-click menu: create, rename, duplicate, delete (to the
 * trash, with Restore) and copy paths. Names are typed in the palette, as
 * renaming a symbol is.
 */
import { openView, splitView, ws } from "../core/layout";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { copyToClipboard, fileManager, inShell, showFile } from "../core/os";
import { call } from "../core/rpc";
import {
  applyEditSet,
  closeDeleted,
  type EditSet,
  followMove,
  isEmpty,
  saveBeforeMove,
} from "../editor/apply";
import { compareBase, compareFiles, compareWithHead, setCompareBase } from "../editor/compare";
import type { FileInfo } from "../editor/fileActions";
import { openHistory, openTimelineOf } from "../editor/history";
import { withWork } from "../editor/state";
import { openTerminalAt } from "../editor/terminal";
import { keptItems, kindItems, outsideItem } from "./fileMenu";
import { askName, join, parseName, treeMoved } from "./newFile";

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

const tell = (changes: { path: string; kind: string }[]) =>
  void call("lsp.files_changed", { changes }).catch(() => {});

/** Renames a file with the class in it and all that uses it, as one step to undo; else on disk alone. */
async function renameFile(t: TreeTarget, to: string) {
  const [from, at] = [abs(t.root, t.path), abs(t.root, to)];
  const same = parent(t.path) === parent(to);
  const type = (p: string) => /([^/]+)\.java$/.exec(p)?.[1];
  await saveBeforeMove(from);
  if (!t.dir && same && type(t.path) && parseName(type(to) ?? "", "java")?.pkg.length === 0) {
    // In a large repository the server may take a while: that is said, and Escape gives up.
    const set = await withWork(
      `Finding uses of ${type(t.path)}…`,
      call<EditSet>("lsp.will_rename", { from, to: at }, 60_000).catch((): EditSet => ({})),
    );
    if (!set) return;
    if (!isEmpty(set)) {
      await applyEditSet(
        { ...set, changes: [...(set.changes ?? []), { kind: "rename", from, to: at }] },
        `Rename to ${to.split("/").pop()}`,
      );
      return;
    }
  }
  await call("file.rename", { root: t.root, from: t.path, to });
  tell([
    { path: from, kind: "deleted" },
    { path: at, kind: "created" },
  ]);
  if (t.dir) treeMoved(t.root, t.path, to);
  followMove(from, at);
}

/** `reload(dir)` re-reads a folder of the tree after a change; `make` is the *New* submenu. */
export function treeMenu(
  t: TreeTarget,
  reload: (dir: string) => void,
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
  if (t.path) {
    items.push(
      "-",
      {
        label: "Rename…",
        run: () =>
          askName(`Rename ${name}`, name, "Rename to", async (n) => {
            const to = join(parent(t.path), n);
            try {
              await renameFile(t, to);
              reload(parent(t.path));
            } catch (e) {
              notify({ kind: "error", text: `Could not rename ${name}: ${message(e)}` });
            }
          }),
      },
      ...(t.dir
        ? []
        : [
            {
              label: "Duplicate",
              run: () =>
                void call<{ path: string }>("file.duplicate", { root: t.root, path: t.path })
                  .then(() => reload(parent(t.path)))
                  .catch((e) =>
                    notify({ kind: "error", text: `Could not duplicate ${name}: ${message(e)}` }),
                  ),
            },
          ]),
      {
        label: "Delete",
        danger: true,
        run: () =>
          void call<{ trash_id: string }>("file.delete", { root: t.root, path: t.path })
            .then((d) => {
              reload(parent(t.path));
              tell([{ path: abs(t.root, t.path), kind: "deleted" }]);
              closeDeleted(abs(t.root, t.path));
              notify({
                kind: "info",
                text: `${name} moved to the trash.`,
                actions: [
                  {
                    label: "Restore",
                    run: () =>
                      void call("file.restore", { id: d.trash_id })
                        .then(() => {
                          reload(parent(t.path));
                          tell([{ path: abs(t.root, t.path), kind: "created" }]);
                        })
                        .catch((e) =>
                          notify({
                            kind: "error",
                            text: `Could not restore ${name}: ${message(e)}`,
                          }),
                        ),
                  },
                ],
              });
            })
            .catch((e) =>
              notify({ kind: "error", text: `Could not delete ${name}: ${message(e)}` }),
            ),
      },
    );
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
  items.push(...(kept.length ? [] : ["-" as const]), {
    label: "Git",
    items: [
      ...(t.dir ? [] : [{ label: "History of the file", run: () => void openHistory(at) }]),
      {
        label: t.dir ? "Timeline of the folder" : "Timeline of the file",
        run: () => void openTimelineOf(at, t.dir),
      },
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
    ...(t.path ? [{ label: "Copy relative path", run: () => void copy(t.path) }] : []),
  );
  return items;
}
