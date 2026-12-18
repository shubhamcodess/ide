/**
 * The file tree's right-click menu: create, rename, duplicate, delete (to the
 * trash, with Restore) and copy paths. Names are typed in the palette, as
 * renaming a symbol is.
 */
import { openView } from "../core/layout";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { closeDeleted, followMove } from "../editor/apply";

export interface TreeTarget {
  root: string;
  /** Path inside the root; "" for the root itself. */
  path: string;
  dir: boolean;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const parent = (p: string) => p.split("/").slice(0, -1).join("/");
const join = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);
const abs = (root: string, p: string) => `${root.replace(/[\\/]+$/, "")}/${p}`;
/** A file or folder name, or a relative path below the folder; no `..`. */
const valid = (n: string) =>
  n.length > 0 && !n.split("/").some((s) => !s || s === "." || s === "..");

function askName(
  title: string,
  initial: string,
  verb: string,
  run: (name: string) => Promise<void>,
) {
  openPicker({
    title,
    placeholder: "Name",
    initial,
    items: (q) => {
      const name = q.trim();
      if (!valid(name))
        return [
          { id: "hint", label: "Type a name (folders with /)", disabled: true, run: () => {} },
        ];
      return [{ id: name, label: `${verb} ${name}`, run: () => void run(name) }];
    },
  });
}

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    notify({ kind: "success", text: `Copied ${text}` });
  } catch {
    notify({ kind: "error", text: "Copying is not allowed here." });
  }
}

/** `reload(dir)` re-reads a folder of the tree after a change. */
export function treeMenu(t: TreeTarget, reload: (dir: string) => void): MenuEntry[] {
  const here = t.dir ? t.path : parent(t.path);
  const name = t.path.split("/").pop() ?? t.path;
  const create = (dir: boolean) => () =>
    askName(dir ? "New folder" : "New file", "", "Create", async (n) => {
      const p = join(here, n);
      try {
        await call("file.create", { root: t.root, path: p, dir });
        reload(here);
        if (!dir) openView("editor", { props: { root: t.root, path: p } });
      } catch (e) {
        notify({ kind: "error", text: `Could not create ${n}: ${message(e)}` });
      }
    });
  const items: MenuEntry[] = [];
  if (!t.dir)
    items.push(
      { label: "Open", run: () => openView("editor", { props: { root: t.root, path: t.path } }) },
      "-",
    );
  items.push(
    { label: "New file…", run: create(false) },
    { label: "New folder…", run: create(true) },
  );
  if (t.path) {
    items.push(
      "-",
      {
        label: "Rename…",
        run: () =>
          askName(`Rename ${name}`, name, "Rename to", async (n) => {
            const to = join(parent(t.path), n);
            try {
              await call("file.rename", { root: t.root, from: t.path, to });
              reload(parent(t.path));
              followMove(abs(t.root, t.path), abs(t.root, to));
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
              closeDeleted(abs(t.root, t.path));
              notify({
                kind: "info",
                text: `${name} moved to the trash.`,
                actions: [
                  {
                    label: "Restore",
                    run: () =>
                      void call("file.restore", { id: d.trash_id })
                        .then(() => reload(parent(t.path)))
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
  items.push(
    "-",
    { label: "Copy path", run: () => void copy(abs(t.root, t.path).replace(/\/$/, "")) },
    ...(t.path ? [{ label: "Copy relative path", run: () => void copy(t.path) }] : []),
  );
  return items;
}
