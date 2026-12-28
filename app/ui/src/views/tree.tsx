/**
 * File tree of a folder, read lazily through `file.list` and drawn with the
 * virtualised list. Keyboard: ↑ ↓ move, → opens a folder or steps in, ← closes
 * or steps out, Enter opens, Home/End jump; with ⇧ they choose several. Rows are
 * dragged onto folders to move them. Packages that hold only the next one share
 * a row (`com.corp.shop`).
 */

import {
  batch,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  Show,
  untrack,
} from "solid-js";
import { createStore } from "solid-js/store";
import { followDisk, lookAgain, type Stamp } from "../core/disk";
import { dragFrom, dropTarget } from "../core/drag";
import { openView, ws } from "../core/layout";
import { marks } from "../core/marks";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { addProject, holds, orgHere } from "../core/places";
import { settle } from "../core/read";
import {
  onlyChanged,
  openChanged,
  reviewOf,
  setOnlyChanged,
  showReview,
  touched,
} from "../core/review";
import { call } from "../core/rpc";
import { fileInfo } from "../editor/fileActions";
import { gitMarks, type Status, workIn } from "../editor/gitStatus";
import {
  activeFile,
  activeSurface,
  compactPackages,
  dirtyFiles,
  filesTick,
  gitTick,
  openQuietly,
  problems,
  revealTick,
  setFilesTick,
  setShowAt,
  showAt,
  treeLines,
  workTick,
} from "../editor/state";
import { FileIcon, type FileKind } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { revealRow, VirtualList } from "../kit/VirtualList";
import {
  type Area,
  areaOf,
  fileKind,
  folderKind,
  isSourceFolder,
  JVM_BUILD,
  KIND,
} from "./fileKinds";
import {
  clearTreeHere,
  newChoices,
  newMenu,
  type Places,
  packageAt,
  placesFor,
  setTreeHere,
} from "./newFile";
import type { ViewProps } from "./registry";
import { cutPaths, last, movable, moveInto, parent, uncut } from "./treeActions";
import { treeMenu } from "./treeMenu";

interface Entry {
  name: string;
  dir: boolean;
  size: number;
  /** Folders below that hold nothing but the next one: `corp/shop`. */
  only?: string;
  /** A build file or a repository is in it. */
  project?: boolean;
}
interface Row {
  path: string;
  name: string;
  dir: boolean;
  depth: number;
  area?: Area;
  /** Marked as sources, or a source folder of the build. */
  source?: boolean;
  icon: FileKind;
  /** Deleted by the pull request under review: not on disk. */
  gone?: boolean;
}

/** Most folders *Expand all* opens at once. */
const MOST_OPEN = 400;

const HIDDEN = new Set([".git", ".gradle", ".idea", "node_modules", ".DS_Store"]);
const ROW_H = 24;

export function FileTree(props: { root: string }) {
  const [children, setChildren] = createStore<Record<string, Entry[] | "loading" | "error">>({});
  const [open, setOpen] = createStore<Record<string, boolean>>({});
  const [sel, setSel] = createSignal(0);
  /** Every chosen path; the row of `sel` is where the keys are. */
  const [chosen, setChosen] = createSignal<ReadonlySet<string>>(new Set<string>());
  /** Where a range with ⇧ starts. */
  let anchor = "";
  const base = props.root.replace(/[\\/]+$/, "");
  const full = (p: string) => (p ? `${base}/${p}` : base);
  /** In a review copy: what the pull request touches. */
  const review = () => reviewOf(props.root);
  const pr = createMemo(() => {
    const r = review();
    return r ? touched(base, r.files) : null;
  });
  /** The row a listed folder shows: itself, or the last of the packages that share it. */
  const deepest = (p: string, e: Entry) => {
    if (!compactPackages() || !e.only) return p;
    // A folder on the way that lost something does not share its row.
    let at = p;
    for (const next of e.only.split("/")) {
      if (
        pr()
          ?.gone.get(at)
          ?.some((g) => g.name !== next)
      )
        return p;
      at = `${at}/${next}`;
    }
    return at;
  };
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
    const p = call<{ entries: Entry[]; stamp: Stamp }>("file.list", {
      root: props.root,
      path,
      // Only packages share a row.
      chains: untrack(() => packageAt(props.root, path)) !== null,
    })
      .then((r) => {
        // An older question answered late knows less.
        if (turns.get(path) !== mine) return;
        stamps.set(path, r.stamp);
        const next = r.entries.filter((e) => !HIDDEN.has(e.name));
        const cur = children[path];
        const same =
          Array.isArray(cur) &&
          cur.length === next.length &&
          cur.every(
            (e, i) =>
              e.name === next[i]?.name && e.dir === next[i]?.dir && e.only === next[i]?.only,
          );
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
  /** Folders between two rows, with the one that lists the first of them. */
  const between = new Map<string, string>();
  const listed = () => {
    const out: string[] = [];
    between.clear();
    const walk = (path: string) => {
      const list = children[path];
      if (!Array.isArray(list)) return;
      out.push(path);
      for (const e of list) {
        const first = path ? `${path}/${e.name}` : e.name;
        const p = deepest(first, e);
        if (p !== first)
          for (let at = p; at.length >= first.length; at = parent(at)) between.set(at, path);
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
        untrack(() => {
          const all = new Set([...listed(), ...between.keys()]);
          return Object.fromEntries([...all].map((d) => [d, stamps.get(d) ?? null]));
        }),
      changed: (path, stamp) => {
        soonGit();
        const above =
          between.get(path) ??
          (packageAt(props.root, parent(path)) !== null ? parent(path) : undefined);
        // Packages that share a row may do so no longer.
        if (above !== undefined) {
          stamps.set(path, stamp);
          void read(above);
          if (!open[path]) return;
        }
        void read(path);
      },
    }),
  );
  createEffect(
    on(
      createMemo(() => [...listed(), ...between.keys()].join("\n")),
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

  /** What Git says about names: read again a moment after something changed. */
  const [status, setStatus] = createSignal<Status[]>([]);
  let gitTimer: ReturnType<typeof setTimeout> | undefined;
  let asking = false;
  let again = false;
  const soonGit = () => {
    clearTimeout(gitTimer);
    gitTimer = setTimeout(async () => {
      if (asking) {
        again = true;
        return;
      }
      asking = true;
      const w = untrack(ws);
      // Without Git, names are plain; what was known stays through a hiccup.
      if (w?.root) await workIn({ root: w.root, space: w.space }).then(setStatus, () => {});
      asking = false;
      if (again) {
        again = false;
        soonGit();
      }
    }, 400);
  };
  createEffect(
    on(
      [
        gitTick,
        workTick,
        filesTick,
        createMemo(() => Object.values(dirtyFiles).filter(Boolean).length),
      ],
      soonGit,
    ),
  );
  onCleanup(() => clearTimeout(gitTimer));
  // A review compares with where the pull request left its base, not with HEAD.
  const gitOf = createMemo(() => pr()?.mark ?? gitMarks(base, status()));
  /** Files with errors, and every folder above them. */
  const broken = createMemo(() => {
    const out = new Set<string>();
    for (const p of Object.values(problems)) {
      if (!p?.issues.some((i) => (i.severity ?? "error") === "error")) continue;
      const f = `${p.root.replace(/[\\/]+$/, "")}/${p.path}`;
      if (!f.startsWith(`${base}/`)) continue;
      for (let at = f.slice(base.length + 1); at; at = parent(at)) out.add(at);
    }
    return out;
  });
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
      treeMenu({ root: props.root, path, dir }, path ? chosenRows().map((r) => r.path) : [], make, {
        info,
        module,
      }),
    );
  };

  const rows = createMemo<Row[]>((last) => {
    const out: Row[] = [];
    const markAt = new Map(marks().map((m) => [m.path, m.as]));
    const t = pr();
    const only = !!t && onlyChanged();
    const walk = (path: string, depth: number, above?: Area) => {
      const listed = children[path];
      let list: (Entry & { gone?: boolean })[] = Array.isArray(listed) ? listed : [];
      const lost = t?.gone.get(path)?.filter((g) => !list.some((e) => e.name === g.name));
      if (lost?.length)
        list = [...list, ...lost.map((g) => ({ ...g, size: 0, gone: true }))].sort(
          (a, b) => Number(b.dir) - Number(a.dir) || a.name.localeCompare(b.name),
        );
      for (const e of list) {
        const first = path ? `${path}/${e.name}` : e.name;
        const p = deepest(first, e);
        if (only && !t.has(p)) continue;
        const mark = markAt.get(full(p));
        const area =
          mark === "sources"
            ? undefined
            : mark === "tests"
              ? "test"
              : (mark ?? areaOf(above, path, e.name, e.dir, list));
        const name = p === first ? e.name : `${e.name}.${e.only?.replaceAll("/", ".")}`;
        const source = mark === "sources" || (e.dir && !area && isSourceFolder(p));
        const icon = e.dir
          ? folderKind({
              path: p,
              area,
              source,
              package: packageAt(props.root, p) !== null,
              project: e.project,
            })
          : fileKind(e.name);
        out.push({ path: p, name, dir: e.dir, depth, area, source, icon, gone: e.gone });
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
  const activate = (r: Row) => {
    if (r.dir) return toggle(r);
    // A touched file of a review opens the way the person reads reviews.
    if (pr()?.file(r.path)) return openChanged(props.root, r.path);
    openView("editor", { props: { root: props.root, path: r.path } });
  };
  /** Opens the folders down to everything the pull request touches, once per commit. */
  createEffect(
    on(
      createMemo(() => review()?.head),
      async (head) => {
        if (!head) return;
        const folders = [...(pr()?.folders ?? [])].sort().slice(0, MOST_OPEN);
        for (const d of folders) {
          await load(d);
          setOpen(d, true);
        }
      },
    ),
  );
  const move = (i: number, extend = false) => {
    const n = Math.max(0, Math.min(i, rows().length - 1));
    const r = rows()[n];
    if (extend) range(n);
    else {
      anchor = r?.path ?? "";
      setChosen(new Set(r ? [r.path] : []));
    }
    setSel(n);
    revealRow(box, n, ROW_H);
  };
  /** Chooses every row from where the range starts to this one. */
  const range = (to: number) => {
    const from = rows().findIndex((r) => r.path === anchor);
    const [a, b] = from < 0 ? [to, to] : [Math.min(from, to), Math.max(from, to)];
    setChosen(
      new Set(
        rows()
          .slice(a, b + 1)
          .map((r) => r.path),
      ),
    );
  };
  const chosenRows = () => {
    const list = rows().filter((r) => chosen().has(r.path));
    const at = rows()[sel()];
    return list.length || !at ? list : [at];
  };
  const toText = (r: Row) => {
    openQuietly("");
    activate(r);
    const s = untrack(activeSurface);
    if (s?.file === full(r.path)) s.focus();
  };
  const click = (e: MouseEvent, r: Row, i: number) => {
    // Keys go to the tree from here on, whichever row element comes and goes.
    box?.focus({ preventScroll: true });
    if (e.shiftKey) {
      range(i);
      setSel(i);
    } else if (e.metaKey || e.ctrlKey) {
      const next = new Set(chosen());
      if (!next.delete(r.path)) next.add(r.path);
      setChosen(next);
      anchor = r.path;
      setSel(i);
    } else {
      move(i);
      // Keys stay here for the next one, as in other trees; a double click goes to the text.
      if (!r.dir && !r.gone && e.detail < 2) openQuietly(full(r.path));
      if (e.detail < 2 || r.dir) activate(r);
      else toText(r);
    }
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

  createEffect(() => {
    const at = showAt();
    if (at?.root !== props.root) return;
    setShowAt(null);
    void reveal(at.path);
  });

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
    chosen: () => chosenRows().map((r) => ({ path: r.path, dir: r.dir })),
    select: async (paths: string[]) => {
      for (const p of paths) await reveal(p, true);
      if (paths.length > 1) setChosen(new Set(paths));
    },
    expand: async (dir: string) => {
      let next = [dir];
      let n = 0;
      while (next.length && n < MOST_OPEN) {
        const now = next.slice(0, MOST_OPEN - n);
        n += now.length;
        await Promise.all(now.map((d) => load(d)));
        batch(() => {
          for (const d of now) if (d) setOpen(d, true);
        });
        const area = new Map(rows().map((r) => [r.path, r.area]));
        next = now.flatMap((d) => {
          const list = children[d];
          return Array.isArray(list)
            ? list.filter((e) => e.dir).map((e) => deepest(d ? `${d}/${e.name}` : e.name, e))
            : [];
        });
        // What tools made or was put aside is not what one looks for.
        next = next.filter((d) => area.get(d) !== "build" && area.get(d) !== "excluded");
      }
      if (next.length)
        notify({
          kind: "info",
          text: `Opened the first ${MOST_OPEN} folders; choose one to go on below it.`,
        });
    },
    collapse: (dir: string) =>
      batch(() => {
        for (const p of Object.keys(open))
          if (open[p] && p !== dir && (!dir || p.startsWith(`${dir}/`))) setOpen(p, false);
        if (dir) setOpen(dir, false);
      }),
    fold: async (dir: string, to: boolean) => {
      await reveal(dir);
      // Packages that share a row: the row is that of the last of them.
      const at = rows().findIndex((r) => r.dir && (r.path === dir || r.path.startsWith(`${dir}/`)));
      const r = rows()[at];
      if (!r) return;
      move(at);
      if (to) await load(r.path);
      setOpen(r.path, to);
    },
    rows: () => rows().map((r) => ({ path: r.path, dir: r.dir, open: r.dir && !!open[r.path] })),
  };
  setTreeHere(here);
  onCleanup(() => clearTreeHere(here));
  // Another way of showing packages: the folders that show now may not be read yet.
  createEffect(
    on(
      compactPackages,
      () => {
        for (const p of Object.keys(open))
          if (open[p])
            for (let at = p; at; at = parent(at)) {
              setOpen(at, true);
              void load(at, true);
            }
      },
      { defer: true },
    ),
  );

  /** The folder a dragged row would go into, marked while it is over it. */
  const [into, setInto] = createSignal<string | null>(null);
  const folderAt = (under: Element) => {
    const id = under.closest(".tree-row")?.id;
    const r = id ? rows()[Number(id.slice(5))] : undefined;
    return !r ? "" : r.dir ? r.path : parent(r.path);
  };
  const dragged = (d: { path: string; all?: string[] }, dir: string) =>
    movable(
      (d.all ?? [d.path])
        .filter((p) => p.startsWith(`${base}/`))
        .map((p) => p.slice(base.length + 1)),
      dir,
    );
  let opener: ReturnType<typeof setTimeout> | undefined;
  let scroller: ReturnType<typeof setInterval> | undefined;
  const still = () => {
    clearTimeout(opener);
    clearInterval(scroller);
  };
  const takeDrops = (el: HTMLElement) =>
    dropTarget(el, {
      hint: (d, under) => {
        const dir = folderAt(under);
        return dragged(d, dir).length ? `Move to ${last(dir || base)}` : null;
      },
      drop: (d, under) => {
        const dir = folderAt(under);
        void moveInto(props.root, dragged(d, dir), dir);
      },
      over: (at) => {
        clearInterval(scroller);
        const dir = at && dragged(at.d, folderAt(at.under)).length ? folderAt(at.under) : null;
        if (dir !== into()) {
          clearTimeout(opener);
          setInto(dir);
          // Staying on a closed folder opens it.
          if (dir && !open[dir])
            opener = setTimeout(() => {
              void load(dir);
              setOpen(dir, true);
            }, 700);
        }
        if (!at) return still();
        const r = el.getBoundingClientRect();
        const step = at.y < r.top + ROW_H ? -ROW_H : at.y > r.bottom - ROW_H ? ROW_H : 0;
        if (step) scroller = setInterval(() => el.scrollBy(0, step), 60);
      },
    });
  onCleanup(still);

  const key = (e: KeyboardEvent) => {
    const r = rows()[sel()];
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const keys: Record<string, () => void> = {
      ArrowDown: () => move(sel() + 1, e.shiftKey),
      ArrowUp: () => move(sel() - 1, e.shiftKey),
      Home: () => move(0, e.shiftKey),
      End: () => move(rows().length - 1, e.shiftKey),
      Escape: () => {
        uncut();
        move(sel());
      },
      Enter: () => r && (r.dir ? activate(r) : toText(r)),
      ArrowRight: () => {
        if (r?.dir && !open[r.path]) toggle(r, true);
        else move(sel() + 1);
      },
      ArrowLeft: () => {
        if (r?.dir && open[r.path]) return toggle(r, false);
        for (let up = parent(r?.path ?? ""); up; up = parent(up)) {
          const at = rows().findIndex((x) => x.path === up);
          if (at >= 0) return move(at);
        }
      },
    };
    const run = keys[e.key];
    if (run) {
      e.preventDefault();
      run();
    }
  };

  return (
    <div class="tree-wrap">
      <Show when={children[""] === "error"}>
        <div class="editor-error">This folder cannot be read.</div>
      </Show>
      <Show when={review()}>
        {(r) => (
          <div class="review-head">
            <button type="button" class="log-ref" title="Show the review" onClick={showReview}>
              Review #{r().number}
            </button>
            <span class="grow" />
            <label class="review-check">
              <input
                type="checkbox"
                checked={onlyChanged()}
                onChange={(e) => setOnlyChanged(e.currentTarget.checked)}
              />
              Only its {r().files.length} {r().files.length === 1 ? "file" : "files"}
            </label>
          </div>
        )}
      </Show>
      <Show when={holds()?.kind === "empty" && holds()?.path === props.root && orgHere()}>
        {(o) => (
          <div class="tree-start">
            <p class="fg2">No projects in {o().name} yet.</p>
            <button type="button" class="btn" onClick={() => addProject(o())}>
              Add projects
            </button>
          </div>
        )}
      </Show>
      <VirtualList
        items={rows()}
        rowHeight={ROW_H}
        class={`tree ${into() === "" ? "drop-here" : ""}`}
        multi
        role="tree"
        label="Files"
        ref={(e) => {
          box = e;
          onCleanup(takeDrops(e));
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
            aria-selected={chosen().has(r.path)}
            class="row tree-row"
            classList={{
              on: chosen().has(r.path),
              at: sel() === i,
              "in-test": r.area === "test",
              "in-build": r.area === "build",
              "in-excluded": r.area === "excluded",
              "is-source": r.source,
              "git-new": gitOf()(r.path) === "new",
              "git-changed": gitOf()(r.path) === "changed",
              "git-conflict": gitOf()(r.path) === "conflict",
              "pr-gone": r.gone,
              "pr-file": !r.dir && !!pr()?.file(r.path),
              broken: broken().has(r.path),
              cut: cutPaths()?.root === base && cutPaths()?.paths.includes(r.path),
              "drop-here": into() === r.path,
            }}
            title={
              broken().has(r.path) ? (r.dir ? "Has files with errors" : "Has errors") : undefined
            }
            onPointerDown={(e) => {
              if (r.gone) return;
              const all = chosen().has(r.path) ? chosenRows().map((x) => full(x.path)) : [];
              dragFrom(e, {
                path: full(r.path),
                dir: r.dir,
                name: all.length > 1 ? `${all.length} items` : r.name,
                all: all.length > 1 ? all : undefined,
              });
            }}
            style={{
              "padding-left": `${16 + r.depth * 14 + (r.dir ? 0 : 16)}px`,
              height: `${ROW_H}px`,
              "--deep": treeLines() ? r.depth : 0,
            }}
            onClick={(e) => click(e, r, i)}
            onContextMenu={(e) => {
              // Nothing can be done to a file that is not there.
              if (r.gone) return e.preventDefault();
              box?.focus({ preventScroll: true });
              if (chosen().has(r.path)) setSel(i);
              else move(i);
              void menuAt(e, r.path, r.dir);
            }}
          >
            <Show when={r.dir}>
              <Icon name="chevron" size={12} class={open[r.path] ? "" : "rot"} />
            </Show>
            <FileIcon kind={r.icon} open={r.dir && !!open[r.path]} />
            <Mid text={r.name} />
            <Show when={!r.dir && pr()?.file(r.path)}>
              {(f) => <span class={`pr-kind log-kind ${f().status}`}>{KIND[f().status]}</span>}
            </Show>
          </div>
        )}
      </VirtualList>
    </div>
  );
}

/** The files view type: the workspace folder's tree. */
export function Files(props: ViewProps) {
  return (
    <Show when={props.ws.root} fallback={<div class="editor-error">It has no folder.</div>}>
      {(root) => <FileTree root={root()} />}
    </Show>
  );
}
