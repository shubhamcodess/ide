/**
 * File tree of a folder, read lazily through `file.list` and drawn with the
 * virtualised list. Keyboard: ↑ ↓ move, → opens a folder or steps in, ← closes
 * or steps out, Enter opens, Home/End jump.
 */

import { createEffect, createMemo, createSignal, on, onCleanup, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { openView } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { settle } from "../core/read";
import { call } from "../core/rpc";
import { activeFile, filesTick, revealTick, setFilesTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { revealRow, VirtualList } from "../kit/VirtualList";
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
}

const HIDDEN = new Set([
  ".git",
  ".gradle",
  ".idea",
  "node_modules",
  "target",
  "build",
  ".DS_Store",
]);
const ROW_H = 24;

export function FileTree(props: { root: string }) {
  const [children, setChildren] = createStore<Record<string, Entry[] | "loading" | "error">>({});
  const [open, setOpen] = createStore<Record<string, boolean>>({});
  const [sel, setSel] = createSignal(0);
  let box: HTMLDivElement | undefined;

  const pendingLoads = new Map<string, Promise<void>>();
  const load = (path: string, again = false): Promise<void> => {
    if (!again && Array.isArray(children[path])) return Promise.resolve();
    const going = pendingLoads.get(path);
    if (going && !again) return going;
    // What is listed stays until the new list is there.
    if (!Array.isArray(children[path])) setChildren(path, "loading");
    const p = call<{ entries: Entry[] }>("file.list", { root: props.root, path })
      .then((r) => {
        setChildren(
          path,
          r.entries.filter((e) => !HIDDEN.has(e.name)),
        );
      })
      .catch(() => {
        setChildren(path, "error");
      })
      .finally(() => pendingLoads.delete(path));
    pendingLoads.set(path, p);
    return p;
  };
  void load("");

  /**
   * Re-reads every folder already read, in place (no loading state), so
   * changes made outside the app appear without closing anything.
   */
  const resync = async () => {
    const dirs = Object.keys(children).filter((d) => Array.isArray(children[d]));
    await Promise.all(
      dirs.map(async (d) => {
        try {
          const r = await call<{ entries: Entry[] }>("file.list", { root: props.root, path: d });
          const next = r.entries.filter((e) => !HIDDEN.has(e.name));
          const cur = children[d];
          const same =
            Array.isArray(cur) &&
            cur.length === next.length &&
            cur.every((e, i) => e.name === next[i]?.name && e.dir === next[i]?.dir);
          if (!same) setChildren(d, next);
        } catch {
          // The folder is gone: forget it (its parent no longer lists it).
          if (d) setChildren(d, undefined as unknown as Entry[]);
        }
      }),
    );
  };
  createEffect(on(filesTick, () => void resync(), { defer: true }));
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
  const menuAt = (e: MouseEvent, path: string, dir: boolean) => {
    e.preventDefault();
    e.stopPropagation();
    openContextMenu(e.clientX, e.clientY, treeMenu({ root: props.root, path, dir }, reload));
  };

  const rows = createMemo<Row[]>((last) => {
    const out: Row[] = [];
    const walk = (path: string, depth: number) => {
      const list = children[path];
      if (!Array.isArray(list)) return;
      for (const e of list) {
        const p = path ? `${path}/${e.name}` : e.name;
        out.push({ path: p, name: e.name, dir: e.dir, depth });
        if (e.dir && open[p]) walk(p, depth + 1);
      }
    };
    walk("", 0);
    return settle(last, out);
  }, []);

  const toggle = (r: Row, to = !open[r.path]) => {
    setOpen(r.path, to);
    if (to) void load(r.path);
  };
  const activate = (r: Row) =>
    r.dir ? toggle(r) : openView("editor", { props: { root: props.root, path: r.path } });
  const move = (i: number) => {
    const n = Math.max(0, Math.min(i, rows().length - 1));
    setSel(n);
    revealRow(box, n, ROW_H);
  };

  /** Open every folder above a file, then select and show it. */
  const reveal = async (path: string) => {
    const parts = path.split("/");
    for (let i = 1; i < parts.length; i++) {
      await load(parts.slice(0, i - 1).join("/"));
      setOpen(parts.slice(0, i).join("/"), true);
    }
    await load(parts.slice(0, -1).join("/"));
    const at = rows().findIndex((r) => r.path === path);
    if (at >= 0) move(at);
  };
  createEffect(
    on([activeFile, revealTick], ([f]) => {
      if (f && f.root === props.root) void reveal(f.path);
    }),
  );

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
            if (!(ev.target as Element).closest(".tree-row")) menuAt(ev, "", true);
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
            classList={{ on: sel() === i }}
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
              menuAt(e, r.path, r.dir);
            }}
          >
            <Show when={r.dir}>
              <Icon name="chevron" size={12} class={open[r.path] ? "" : "rot"} />
            </Show>
            <Icon name={r.dir ? "folder" : "file"} size={14} />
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
