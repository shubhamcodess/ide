/**
 * Where one is, at the left of the bottom bar: the repository, the folders, the
 * file, then the class and method of the cursor. A long way scrolls under a very
 * thin bar, with its end in sight.
 */
import { createEffect, createMemo, For, on, onCleanup, onMount, Show } from "solid-js";
import { openView } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { barShows } from "../core/statusBar";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { isLibrary } from "../editor/library";
import { activeFile, activeOutline, cursor, setShowAt } from "../editor/state";
import { scopeChain } from "../editor/sticky";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { fileKind } from "../views/fileKinds";
import { beyondFile, type Crumb, crumbsOf } from "./wayTo";

type At = { root: string; path: string };

const showInFiles = async (at: At) => {
  (await import("../core/tools")).openTool("files");
  setShowAt(at);
};

/** What is in a folder, to open one of it or go on into the next. */
async function pickIn(at: At) {
  const { entries } = await call<{ entries: { name: string; dir: boolean }[] }>("file.list", at);
  openPicker({
    title: at.path || crumbsOf(at.root, "")[0]?.name || at.root,
    placeholder: "Name of a file or folder",
    items: () =>
      entries.map((e) => {
        const to = { root: at.root, path: at.path ? `${at.path}/${e.name}` : e.name };
        return {
          id: to.path,
          label: e.name,
          ...(e.dir ? { icon: "folder" as const } : { file: e.name }),
          run: () => void (e.dir ? pickIn(to) : openView("editor", { props: to })),
        };
      }),
  });
}

export function Crumbs() {
  let nav!: HTMLElement;
  const file = createMemo(activeFile, null, {
    equals: (a, b) => a?.root === b?.root && a?.path === b?.path,
  });
  const pieces = createMemo((): Crumb[] => {
    const f = file();
    if (!f || !barShows("path")) return [];
    const all = crumbsOf(f.root, f.path);
    // Where a class of a library is unpacked to says nothing.
    return isLibrary(f.root) ? all.slice(-1) : all;
  });
  const chain = () => {
    const c = cursor();
    const f = file();
    if (!c || !f || !barShows("symbols")) return [];
    const all = scopeChain(activeOutline(), c.line - 1);
    return pieces().length ? beyondFile(f.path.split("/").pop() ?? "", all) : all;
  };
  /** The end is what one looks at: the file and the method stay in sight. */
  const toEnd = () => {
    const long = nav.scrollWidth > nav.clientWidth;
    nav.classList.toggle("long", long);
    if (long) nav.scrollLeft = nav.scrollWidth;
    edges();
  };
  /** A side fades where there is more. */
  const edges = () => {
    const more = nav.scrollWidth - nav.clientWidth;
    nav.classList.toggle("before", nav.scrollLeft > 1);
    nav.classList.toggle("after", nav.scrollLeft < more - 1);
  };
  onMount(() => {
    const watch = new ResizeObserver(() => requestAnimationFrame(toEnd));
    watch.observe(nav);
    onCleanup(() => watch.disconnect());
  });
  const words = createMemo(() => [...pieces(), ...chain()].map((x) => x.name).join("/"));
  createEffect(on(words, () => requestAnimationFrame(() => nav.isConnected && toEnd())));
  const wheel = (e: WheelEvent) => {
    if (!nav.classList.contains("long") || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    nav.scrollLeft += e.deltaY;
  };

  const menu = (e: MouseEvent, c: Crumb) => {
    const f = file();
    if (!f || isLibrary(f.root)) return;
    e.preventDefault();
    e.stopPropagation();
    const at = { root: f.root, path: c.path };
    const whole = `${f.root.replace(/[\\/]+$/, "")}${c.path && `/${c.path}`}`;
    const what = c.kind === "file" ? "the path of the file" : "the path of the folder";
    const items: MenuEntry[] = [
      { label: "Show in the files", icon: "folder", run: () => void showInFiles(at) },
      ...(c.kind === "file"
        ? []
        : [{ label: "Open something in here…", icon: "search" as const, run: () => pick(at) }]),
      "-",
      { label: "Copy the path", icon: "copy", run: () => void copyText(whole, what) },
      ...(c.path
        ? [
            {
              label: "Copy the path in the repository",
              run: () => void copyText(c.path, what),
            },
          ]
        : []),
    ];
    const r = nav.getBoundingClientRect();
    openContextMenu(e.clientX, r.bottom, items, { above: r.top - 4 });
  };
  const pick = (at: At) =>
    void pickIn(at).catch(async (e) =>
      (await import("../core/notify")).notify({ kind: "error", text: (e as Error).message }),
    );
  const click = (c: Crumb) => {
    const f = file();
    if (f && !isLibrary(f.root)) void showInFiles({ root: f.root, path: c.path });
  };
  const Sep = () => <Icon name="chevron" size={10} class="crumb-sep rot" />;

  return (
    <nav class="crumbs" aria-label="Where you are" ref={nav} onScroll={edges} onWheel={wheel}>
      <For each={pieces()}>
        {(c, i) => (
          <>
            <span class="crumb-piece">
              <Show when={i() > 0}>
                <Sep />
              </Show>
              <button
                type="button"
                class="crumb"
                classList={{ last: c.kind === "file" }}
                title={`${c.path || file()?.root}\nClick to show it in the files, right-click for more`}
                onClick={() => click(c)}
                onContextMenu={(e) => menu(e, c)}
              >
                <Show when={c.kind === "file"}>
                  <FileIcon kind={fileKind(c.name)} size={13} />
                </Show>
                {c.name}
              </button>
            </span>
          </>
        )}
      </For>
      <For each={chain()}>
        {(it, i) => (
          <span class="crumb-piece symbol">
            <Show when={i() > 0 || pieces().length > 0}>
              <Sep />
            </Show>
            <button
              type="button"
              class="crumb truncate"
              title={`${it.kind.replace(/_/g, " ")} ${it.name}`}
              onClick={() => {
                const f = activeFile();
                const at = it.selection.start;
                if (f) goTo(f.root, f.path, at.line + 1, at.col + 1);
              }}
            >
              {it.name}
            </button>
          </span>
        )}
      </For>
    </nav>
  );
}
