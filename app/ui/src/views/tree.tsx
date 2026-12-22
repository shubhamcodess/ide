/**
 * File tree of a folder, read lazily through `file.list` and drawn with the
 * virtualised list. Keyboard: ↑ ↓ move, → opens a folder or steps in, ← closes
 * or steps out, Enter opens, Home/End jump.
 */

import { createEffect, createMemo, createSignal, on, onCleanup, Show, untrack } from "solid-js";
import { createStore } from "solid-js/store";
import { followDisk, lookAgain, type Stamp } from "../core/disk";
import { dragFrom } from "../core/drag";
import { openView } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { settle } from "../core/read";
import { call } from "../core/rpc";
import { fileInfo } from "../editor/fileActions";
import { activeFile, filesTick, revealTick, setFilesTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { type Area, areaOf, iconOf, JVM_BUILD } from "./fileKinds";
import { clearTreeHere, newChoices, newMenu, type Places, placesFor, setTreeHere } from "./newFile";
import type { ViewProps } from "./registry";
import { treeMenu } from "./treeMenu";

interface Entry {
  name: string;
  dir: boolean;
  size: number;
}
interface Row {
  path: string;
  name: string;
  dir: boolean;
  depth: number;
  area?: Area;
}

const HIDDEN = new Set([".git", ".gradle", ".idea", "node_modules", ".DS_Store"]);
const ROW_H = 24;

export function FileTree(props: { root: string }) {
  const [children, setChildren] = createStore<Record<string, Entry[] | "loading" | "error">>({});
  const [open, setOpen] = createStore<Record<string, boolean>>({});
  const [sel, setSel] = createSignal(0);
  let box: HTMLDivElement | undefined;

  /** The mark each folder had when it was read, to know when to read it again. */
  const stamps = new Map<string, Stamp>();
  const turns = new Map<string, number>();
  const pendingLoads = new Map<string, Promise<void>>();
  /** Reads a folder; what is listed stays until the new list is there, and is left alone when it is the same. */
  const read = (path: string): Promise<void> => {
    const mine = (turns.get(path) ?? 0) + 1;
    turns.set(path, mine);
    if (!Array.isArray(children[path])) setChildren(path, "loading");
    const p = call<{ entries: Entry[]; stamp: Stamp }>("file.list", { root: props.root, path })
      .then((r) => {
        // An older question answered late knows less.
        if (turns.get(path) !== mine) return;
        stamps.set(path, r.stamp);
        const next = r.entries.filter((e) => !HIDDEN.has(e.name));
        const cur = children[path];
        const same =
          Array.isArray(cur) &&
          cur.length === next.length &&
          cur.every((e, i) => e.name === next[i]?.name && e.dir === next[i]?.dir);
        if (!same) setChildren(path, next);
      })
      .catch((e) => {
        if (turns.get(path) !== mine) return;
        // Gone: its parent no longer lists it. Any other trouble passes; the list stays.
        const gone = /no such file|not found|os error [23]\b/i.test(String(e?.message ?? e));
        if (path && gone) {
          stamps.delete(path);
          setChildren(path, undefined as unknown as Entry[]);
        } else if (!Array.isArray(children[path])) setChildren(path, "error");
      })
      .finally(() => {
        if (pendingLoads.get(path) === p) pendingLoads.delete(path);
      });
    pendingLoads.set(path, p);
    return p;
  };
  /** A closed folder is not followed, so opening it reads it again. */
  const load = (path: string, again = false): Promise<void> => {
    if (!again && Array.isArray(children[path]) && (!path || open[path])) return Promise.resolve();
    return (!again && pendingLoads.get(path)) || read(path);
  };
  void load("");

  /** The folders whose content is on screen: open, in open folders. */
  const listed = () => {
    const out: string[] = [];
    const walk = (path: string) => {
      const list = children[path];
      if (!Array.isArray(list)) return;
      out.push(path);
      for (const e of list) {
        const p = path ? `${path}/${e.name}` : e.name;
        if (e.dir && open[p]) walk(p);
      }
    };
    walk("");
    return out;
  };
  const resync = () => {
    for (const d of untrack(listed)) void read(d);
  };
  createEffect(on(filesTick, resync, { defer: true }));
  onCleanup(
    followDisk(props.root, {
      paths: () =>
        untrack(() => Object.fromEntries(listed().map((d) => [d, stamps.get(d) ?? null]))),
      changed: (path) => void read(path),
    }),
  );
  createEffect(
    on(
      createMemo(() => listed().join("\n")),
      () => lookAgain(props.root),
    ),
  );
  const onFocus = () => setFilesTick((n) => n + 1);
  const onVisible = () => {
    if (document.visibilityState === "visible") onFocus();
  };
  window.addEventListener("focus", onFocus);
  document.addEventListener("visibilitychange", onVisible);
  onCleanup(() => {
    window.removeEventListener("focus", onFocus);
    document.removeEventListener("visibilitychange", onVisible);
  });

  /** Re-reads a folder after a change made here (create, rename, delete). */
  const reload = (dir: string) => {
    if (dir) setOpen(dir, true);
    void load(dir, true);
  };
  /** Shows something just made, and opens it if it is a file. */
  const made = async (path: string, dir: boolean) => {
    await reveal(path, true);
    if (!dir) openView("editor", { props: { root: props.root, path } });
  };
  const show = (path: string, dir: boolean) => void made(path, dir);
  let menus = 0;
  const menuAt = async (e: MouseEvent, path: string, dir: boolean) => {
    e.preventDefault();
    e.stopPropagation();
    const mine = ++menus;
    const { clientX, clientY } = e;
    const here = dir ? path : path.split("/").slice(0, -1).join("/");
    const [places, info, module] = await Promise.all([
      placesFor(props.root, here).catch(() => ({}) as Places),
      dir ? undefined : fileInfo({ root: props.root, path }),
      dir &&
        call<{ entries: { name: string; dir: boolean }[] }>("file.list", {
          root: props.root,
          path,
        }).then(
          (r) => r.entries.some((x) => !x.dir && JVM_BUILD.test(x.name)),
          () => false,
        ),
    ]);
    // Another right-click came while the folder was read.
    if (mine !== menus) return;
    const make = newMenu(newChoices(props.root, here, places, show), places.main);
    openContextMenu(
      clientX,
      clientY,
      treeMenu({ root: props.root, path, dir }, reload, make, { info, module }),
    );
  };

  const rows = createMemo<Row[]>((last) => {
    const out: Row[] = [];
    const walk = (path: string, depth: number, above?: Area) => {
      const list = children[path];
      if (!Array.isArray(list)) return;
      for (const e of list) {
        const p = path ? `${path}/${e.name}` : e.name;
        const area = areaOf(above, path, e.name, e.dir, list);
        out.push({ path: p, name: e.name, dir: e.dir, depth, area });
        if (e.dir && open[p]) walk(p, depth + 1, area);
      }
    };
    walk("", 0);
    return settle(last, out);
  }, []);

  /** The selection stays on its file when rows come and go above it. */
  createEffect(
    on(rows, (now, before) => {
      const was = before?.[untrack(sel)];
      if (!was || now[untrack(sel)]?.path === was.path) return;
      const at = now.findIndex((r) => r.path === was.path);
      setSel(at >= 0 ? at : Math.max(0, Math.min(untrack(sel), now.length - 1)));
    }),
  );

  const toggle = (r: Row, to = !open[r.path]) => {
    if (to) void load(r.path);
    setOpen(r.path, to);
  };
  const activate = (r: Row) =>
    r.dir ? toggle(r) : openView("editor", { props: { root: props.root, path: r.path } });
  const move = (i: number) => {
    const n = Math.max(0, Math.min(i, rows().length - 1));
    setSel(n);
    revealRow(box, n, ROW_H);
  };

  /** Open every folder above a file, then select and show it; `fresh` reads them again. */
  const reveal = async (path: string, fresh = false) => {
    const parts = path.split("/");
    for (let i = 1; i < parts.length; i++) {
      await load(parts.slice(0, i - 1).join("/"), fresh);
      setOpen(parts.slice(0, i).join("/"), true);
    }
    await load(parts.slice(0, -1).join("/"), fresh);
    const at = rows().findIndex((r) => r.path === path);
    if (at >= 0) move(at);
  };
  createEffect(
    on([activeFile, revealTick], ([f]) => {
      if (f && f.root === props.root) void reveal(f.path);
    }),
  );

  const here = {
    root: props.root,
    here: () => {
      const r = rows()[sel()];
      return !r ? "" : r.dir ? r.path : r.path.split("/").slice(0, -1).join("/");
    },
    made: show,
    moved: (from: string, to: string) => {
      for (const p of Object.keys(open))
        if (open[p] && (p === from || p.startsWith(`${from}/`))) {
          const now = to + p.slice(from.length);
          void read(now);
          setOpen(now, true);
        }
    },
  };
  setTreeHere(here);
  onCleanup(() => clearTreeHere(here));

  const key = (e: KeyboardEvent) => {
    const r = rows()[sel()];
    const keys: Record<string, () => void> = {
      ArrowDown: () => move(sel() + 1),
      ArrowUp: () => move(sel() - 1),
      Home: () => move(0),
      End: () => move(rows().length - 1),
      Enter: () => r && activate(r),
      ArrowRight: () => {
        if (r?.dir && !open[r.path]) toggle(r, true);
        else move(sel() + 1);
      },
      ArrowLeft: () => {
        if (r?.dir && open[r.path]) return toggle(r, false);
        const parent = r?.path.split("/").slice(0, -1).join("/");
        const at = rows().findIndex((x) => x.path === parent);
        if (at >= 0) move(at);
      },
    };
    const run = keys[e.key];
    if (run) {
      e.preventDefault();
      run();
    }
  };

  return (
    <>
      <Show when={children[""] === "error"}>
        <div class="editor-error">This folder cannot be read.</div>
      </Show>
      <VirtualList
        items={rows()}
        rowHeight={ROW_H}
        class="tree"
        role="tree"
        label="Files"
        ref={(e) => {
          box = e;
          // Below the last row: the workspace folder itself.
          e.addEventListener("contextmenu", (ev) => {
            if (!(ev.target as Element).closest(".tree-row")) void menuAt(ev, "", true);
          });
        }}
        onKeyDown={key}
        activeId={`tree-${sel()}`}
      >
        {(r, i) => (
          // biome-ignore lint/a11y/useKeyWithClickEvents: the tree handles keys for its active row (aria-activedescendant)
          <div
            id={`tree-${i}`}
            tabIndex={-1}
            role="treeitem"
            aria-level={r.depth + 1}
            aria-expanded={r.dir ? !!open[r.path] : undefined}
            aria-selected={sel() === i}
            class="row tree-row"
            classList={{
              on: sel() === i,
              "in-test": r.area === "test",
              "in-build": r.area === "build",
            }}
            onPointerDown={(e) =>
              dragFrom(e, {
                path: `${props.root.replace(/[\\/]+$/, "")}/${r.path}`,
                dir: r.dir,
                name: r.name,
              })
            }
            style={{
              "padding-left": `${16 + r.depth * 14 + (r.dir ? 0 : 16)}px`,
              height: `${ROW_H}px`,
            }}
            onClick={() => {
              setSel(i);
              activate(r);
            }}
            onContextMenu={(e) => {
              setSel(i);
              void menuAt(e, r.path, r.dir);
            }}
          >
            <Show when={r.dir}>
              <Icon name="chevron" size={12} class={open[r.path] ? "" : "rot"} />
            </Show>
            <Icon name={iconOf(r.name, r.dir)} size={14} />
            <Mid text={r.name} />
          </div>
        )}
      </VirtualList>
    </>
  );
}

/** The files view type: the workspace folder's tree. */
export function Files(props: ViewProps) {
  return (
    <Show
      when={props.ws.root}
      fallback={<div class="editor-error">This workspace has no folder.</div>}
    >
      {(root) => <FileTree root={root()} />}
    </Show>
  );
}
