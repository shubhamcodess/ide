/**
 * The search for everything (docs/ui.md §10): one window with tabs, the code
 * beside the results, and everything as one left it. It can stay in front while
 * one opens results behind it, be moved and be made larger.
 */
import {
  createEffect,
  createMemo,
  createRoot,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import {
  type BuildPlace,
  buildLine,
  buildPlaces,
  goingOn,
  nearestFirst,
  runLine,
} from "../core/builds";
import { commands } from "../core/commands";
import { keyFor, resolveKeyDown } from "../core/keymap";
import { openView, ws } from "../core/layout";
import {
  askFromSearch,
  byPrefix,
  closePalette,
  closeSearch,
  lineIn,
  match,
  matchWords,
  picker,
  recent,
  recentFiles,
  remember,
  rememberFile,
  searchOpen,
  searchRow,
  searchStays,
  searchTab,
  searchText,
  searchTick,
  setSearchDocked,
  setSearchPane,
  setSearchRow,
  setSearchStays,
  setSearchTab,
  setSearchText,
  TABS,
  type Tab,
} from "../core/palette";
import { openPull, pullRef } from "../core/pulls";
import { call } from "../core/rpc";
import { configs, repoHere, repoName, start } from "../core/running";
import { openFind, type Results, setFind } from "../editor/find";
import { matchLine } from "../editor/findRows";
import { goTo } from "../editor/goto";
import { activeFile, activeOutline, activeSurface } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { fileKind } from "../views/fileKinds";
import { flattenOutline } from "../views/structure";
import { Label, PickerBody } from "./Palette";
import { forgetTexts, SearchPreview } from "./SearchPreview";
import { badge, type Group, type Hit, mixed } from "./searchRows";

interface SymbolHit {
  name: string;
  kind: string;
  fqn: string;
  container: string;
  package: string;
  detail: string;
  locations: { root: string; path: string; line: number; col: number }[];
}
interface FileHit {
  root: string;
  path: string;
}

createRoot(() =>
  createEffect(() => {
    const f = activeFile();
    if (f) rememberFile(f);
  }),
);

const TYPES = /^(class|interface|enum|record|annotation|object|struct|trait)$/;
const FEW: Partial<Record<Group, number>> = {
  Classes: 6,
  Files: 6,
  Symbols: 6,
  Run: 3,
  Commands: 5,
  Text: 6,
};
const TAB_OF: Partial<Record<Group, Tab>> = {
  Classes: "classes",
  Files: "files",
  Symbols: "symbols",
  Commands: "commands",
  Text: "text",
};
const TEXT_FROM = 3;

const [narrow, setNarrow] = remembered("search.thisRepository", false);
const [width, setWidth] = remembered("search.width", 1040);
const [height, setHeight] = remembered("search.height", 600);
/** Moved from the middle, by so much. */
const [moved, setMoved] = createSignal({ x: 0, y: 0 });

const last = (path: string) => path.split("/").pop() ?? path;
const folder = (path: string) => path.split("/").slice(0, -1).join("/");

export function Search() {
  return (
    <Show when={searchOpen()}>
      <Window />
    </Show>
  );
}

/** The same search as a tab of the middle, with the room a tab has. */
export function SearchTab() {
  return <Window tab />;
}

function Window(props: { tab?: boolean }) {
  const stays = () => props.tab || searchStays();
  let box!: HTMLInputElement;
  let list!: HTMLDivElement;
  const [sel, setSel] = [searchRow, setSearchRow];
  const [view, setView] = createSignal({ w: window.innerWidth, h: window.innerHeight });
  const [files, setFiles] = createSignal<FileHit[]>([]);
  const [symbols, setSymbols] = createSignal<SymbolHit[]>([]);
  const [texts, setTexts] = createSignal<Results | null>(null);
  const [waiting, setWaiting] = createSignal(0);
  const [problem, setProblem] = createSignal("");
  const q = () => searchText().trim();
  const tab = searchTab;

  // The repository of the open file, when the folder holds more than that one.
  const repo = () => {
    const r = repoHere()?.root;
    return r && r !== ws()?.root ? r : undefined;
  };
  const roots = () => {
    const r = (narrow() && repo()) || ws()?.root;
    return r ? [r] : [];
  };

  /** Asks again when what it depends on changed; a late answer to an old question is dropped. */
  const asking = <T,>(
    wants: () => string | null,
    wait: number,
    ask: (query: string) => Promise<T>,
    set: (v: T | null) => void,
  ) => {
    let turn = 0;
    let timer = 0;
    createEffect(
      on([wants, () => roots().join()], ([query]) => {
        const mine = ++turn;
        clearTimeout(timer);
        if (query === null || !roots().length) return void set(null);
        timer = window.setTimeout(() => {
          setWaiting((n) => n + 1);
          ask(query)
            .then((v) => {
              if (mine !== turn) return;
              setProblem("");
              set(v);
            })
            .catch((e) => {
              if (mine !== turn) return;
              set(null);
              setProblem(e instanceof Error ? e.message : String(e));
            })
            .finally(() => setWaiting((n) => n - 1));
        }, wait);
      }),
    );
    onCleanup(() => {
      turn = -1;
      clearTimeout(timer);
    });
  };
  const inTabs = (...t: Tab[]) => t.includes(tab());
  asking(
    () => ((tab() === "files" || (tab() === "all" && q())) && !lineIn(q()) ? q() : null),
    30,
    (query) => call<{ files: FileHit[] }>("search.files", { query, roots: roots(), limit: 80 }),
    (v) => setFiles(v?.files ?? []),
  );
  asking(
    () => (inTabs("all", "classes", "symbols") && q() && !lineIn(q()) ? q() : null),
    30,
    (query) =>
      call<{ symbols: SymbolHit[] }>("search.symbols", { query, roots: roots(), limit: 100 }),
    (v) => setSymbols(v?.symbols ?? []),
  );
  asking(
    () => (inTabs("all", "text") && q().length >= TEXT_FROM && !lineIn(q()) ? q() : null),
    180,
    (pattern) =>
      call<Results>("search.text", {
        pattern,
        literal: true,
        case_sensitive: false,
        whole_word: false,
        include: [],
        exclude: [],
        roots: roots(),
      }),
    setTexts,
  );

  // `mvn clean install` runs, in the project one is in or in any other here.
  const [places, setPlaces] = createSignal<BuildPlace[] | null>(null);
  const build = () => (inTabs("all", "commands") ? buildLine(q()) : null);
  createEffect(() => {
    if (!build() || places()) return;
    buildPlaces(ws()?.root)
      .then(setPlaces)
      .catch(() => setPlaces([]));
  });
  const buildHits = (): Hit[] => {
    const b = build();
    if (!b) return [];
    const f = activeFile();
    const at = f ? `${f.root}/${f.path}` : repoHere()?.root;
    const all = nearestFirst(places() ?? [], at).filter((p) => p.tool === b.tool);
    const program = b.tool === "maven" ? "mvn" : "gradle";
    const hit = (p: BuildPlace, line: string): Hit => ({
      id: `build:${p.root}:${line}`,
      label: `${program} ${line}`,
      hits: [],
      description: `in ${last(p.root)}`,
      icon: "play",
      group: "Build",
      run: () => runLine(p, line),
    });
    const [first] = all;
    if (!first) return [];
    return [
      ...(b.line ? [hit(first, b.line)] : []),
      ...goingOn(b.tool, first.root, b.line).map((l) => hit(first, l)),
      ...(b.line && !narrow() ? all.slice(1).map((p) => hit(p, b.line)) : []),
    ];
  };

  const marked = (label: string) => match(q(), label)?.hits ?? [];
  const repoOf = (root: string) => (root === ws()?.root ? "" : last(root));
  const fileHit = (f: FileHit, group: Group): Hit => ({
    id: `file:${f.root}|${f.path}`,
    label: last(f.path),
    hits: marked(last(f.path)),
    description: [repoOf(f.root), folder(f.path)].filter(Boolean).join("/"),
    file: f.path,
    at: { root: f.root, path: f.path },
    group,
    run: () => openView("editor", { props: { root: f.root, path: f.path } }),
  });
  /** The repository of a place, when there is more than one. */
  const inRepo = (at: FileHit) => repoOf(at.root) || (repo() ? at.path.split("/")[0] : "");
  const symbolHits = (types: boolean): Hit[] =>
    symbols().flatMap((h): Hit[] => {
      const at = h.locations[0];
      if (!at || TYPES.test(h.kind) !== types) return [];
      const label = `${h.name}${h.detail && !types ? h.detail : ""}`;
      return [
        {
          id: `symbol:${at.root}:${h.fqn}:${h.kind}:${h.detail}`,
          label,
          hits: marked(label),
          description: [
            h.container ? `${h.package ? `${h.package}.` : ""}${h.container}` : h.package,
            inRepo(at),
          ]
            .filter(Boolean)
            .join(" · "),
          kind: h.kind,
          at: {
            root: at.root,
            path: at.path,
            line: at.line + 1,
            from: at.col,
            to: at.col + h.name.length,
          },
          group: types ? "Classes" : "Symbols",
          run: () => goTo(at.root, at.path, at.line + 1, at.col + 1),
        },
      ];
    });
  const commandHits = (): Hit[] =>
    commands()
      .flatMap((c) => {
        const label = `${c.category}: ${c.title}`;
        const m = matchWords(q(), label);
        return m ? [{ c, label, ...m }] : [];
      })
      .sort((a, b) => (q() ? b.score - a.score : 0))
      .map(({ c, label, hits }) => ({
        id: `cmd:${c.id}`,
        label,
        hits,
        icon: "command" as const,
        keys: keyFor(c.id),
        group: "Commands" as const,
        run: c.run,
      }));
  const textHits = (): Hit[] =>
    (texts()?.files ?? []).flatMap((f) =>
      f.matches.map((m) => ({
        id: `text:${f.root}|${f.path}:${m.line}:${m.col}`,
        label: m.text.trim(),
        hits: [],
        description: `${last(f.path)}:${m.line + 1}`,
        code: { text: m.text, from: m.col, to: m.end_col },
        at: { root: f.root, path: f.path, line: m.line + 1, from: m.col, to: m.end_col },
        group: "Text" as const,
        run: () => goTo(f.root, f.path, m.line + 1, m.col + 1),
      })),
    );
  const runHits = (): Hit[] =>
    configs()
      .map((c) => ({ c, m: matchWords(q(), `Run ${c.name}`) }))
      .filter((x) => x.m)
      .map(({ c, m }) => ({
        id: `run:${c.run}`,
        label: `Run ${c.name}`,
        hits: m?.hits ?? [],
        description: repoName(c.root),
        icon: "play" as const,
        group: "Run" as const,
        run: () => void start(c),
      }));
  const hereHits = (): Hit[] => {
    const f = activeFile();
    if (!f) return [];
    return flattenOutline(activeOutline()).flatMap(({ item, depth }): Hit[] => {
      const m = match(q(), item.name);
      if (!m) return [];
      const { line, col } = item.selection.start;
      return [
        {
          id: `here:${line}:${item.name}`,
          label: `${q() ? "" : "\u2003".repeat(depth)}${item.name}`,
          hits: m.hits,
          description: `line ${line + 1}`,
          kind: item.kind,
          at: { ...f, line: line + 1, from: col, to: col + item.name.length },
          group: "",
          run: () => goTo(f.root, f.path, line + 1, col + 1),
        },
      ];
    });
  };
  const commonly = (): Hit[] => {
    const used = recent();
    return used.flatMap((id) => commandHits().filter((c) => c.id === id));
  };
  const lately = () =>
    recentFiles()
      .filter((f) => ws() && f.root.startsWith(ws()?.root ?? "\0"))
      .filter((f) => !(narrow() && repo()) || f.root === repo())
      .map((f) => fileHit(f, "Recent files"));

  const groups = createMemo((): { group: Group; hits: Hit[]; more: number }[] => {
    const whole = (group: Group, hits: Hit[]) => (hits.length ? [{ group, hits, more: 0 }] : []);
    const at = lineIn(q());
    const editor = activeSurface();
    if (at)
      return whole("", [
        {
          id: "line",
          label: editor ? `Go to line ${at.line}` : "Open a file to go to a line",
          hits: [],
          icon: "outline",
          group: "",
          run: () => editor?.gotoLine(at.line, at.col),
        },
      ]);
    switch (tab()) {
      case "files":
        return q()
          ? whole(
              "",
              files().map((f) => fileHit(f, "")),
            )
          : [
              ...whole("Recent files", lately().slice(0, 30)),
              ...whole(
                "Files",
                files().map((f) => fileHit(f, "Files")),
              ),
            ];
      case "classes":
        return whole("", symbolHits(true));
      case "symbols":
        return whole("", symbolHits(false));
      case "here":
        return whole("", hereHits());
      case "text":
        return whole("", textHits());
      case "commands":
        return q()
          ? [...whole("Build", buildHits()), ...whole("", commandHits())]
          : [...whole("Recent commands", commonly()), ...whole("Commands", commandHits())];
      default: {
        if (!q())
          return [
            ...whole("Recent files", lately().slice(0, 14)),
            ...whole("Recent commands", commonly().slice(0, 5)),
          ];
        const ref = /^#?\d+$/.test(q()) ? pullRef(q()) : null;
        return [
          ...(ref
            ? whole("", [
                {
                  id: "pull",
                  label: `Open pull request #${ref.number}`,
                  hits: [],
                  icon: "pull",
                  group: "",
                  run: () => void openPull(ref),
                },
              ])
            : []),
          ...whole("Build", buildHits()),
          ...mixed(
            [
              { group: "Classes", hits: symbolHits(true) },
              { group: "Files", hits: files().map((f) => fileHit(f, "Files")) },
              { group: "Symbols", hits: symbolHits(false) },
              { group: "Run", hits: runHits() },
              { group: "Commands", hits: commandHits() },
              { group: "Text", hits: textHits() },
            ],
            q(),
            FEW,
          ),
        ];
      }
    }
  });
  const flat = createMemo(() => groups().flatMap((g) => g.hits));
  const chosen = () => flat()[Math.min(sel(), flat().length - 1)];
  const place = createMemo(() => chosen()?.at, undefined, {
    equals: (a, b) =>
      a?.root === b?.root && a?.path === b?.path && a?.line === b?.line && a?.from === b?.from,
  });
  const wide = () => view().w >= 760 && (props.tab || width() >= 620);
  createEffect(() => setSearchPane(wide()));
  const asks = () => !!picker()?.inside;

  createEffect(on([searchText, tab, narrow], () => setSel(0), { defer: true }));
  // Looking further answers no to what a command asked.
  createEffect(on([searchText, tab, sel], () => asks() && closePalette(true), { defer: true }));
  createEffect(
    // Also when the answers arrive: the row one left is shown again.
    on([sel, () => flat().length], ([i]) =>
      list.querySelector(`[data-i="${i}"]`)?.scrollIntoView({ block: "nearest" }),
    ),
  );
  createEffect(
    on(searchTick, () => {
      box.focus();
      box.select();
    }),
  );
  // Back to the field once a command had its answer and nothing else took the keyboard.
  createEffect(
    on(asks, (now, was) => {
      if (was && !now)
        queueMicrotask(() => document.activeElement === document.body && box.focus());
    }),
  );

  const type = (text: string) => {
    const by = byPrefix(text);
    if (by) setSearchTab(by.tab);
    setSearchText(by ? by.text : text);
  };
  const go = (h: Hit | undefined) => {
    if (!h) return;
    if (h.id.startsWith("cmd:")) remember(h.id);
    if (asks()) closePalette(true);
    const command = !h.at;
    if (command) askFromSearch(true);
    else if (!stays()) closeSearch();
    h.run();
    // What a command asks is shown in here; one that only does something is done.
    if (command && !asks() && !stays()) closeSearch();
  };
  const step = (by: number) => {
    const n = flat().length;
    if (n) setSel((s) => Math.max(0, Math.min(n - 1, Math.min(s, n - 1) + by)));
  };
  const turnTab = (by: number) => {
    const i = TABS.findIndex((t) => t.id === tab());
    setSearchTab(TABS[(i + by + TABS.length) % TABS.length]?.id ?? "all");
  };
  const key = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown") step(1);
    else if (e.key === "ArrowUp") step(-1);
    else if (e.key === "PageDown") step(12);
    else if (e.key === "PageUp") step(-12);
    else if (e.key === "Tab") turnTab(e.shiftKey ? -1 : 1);
    else if (e.key === "Enter") go(chosen());
    else if (e.key === "Escape" && !props.tab) closeSearch();
    else {
      // The keys that open a tab turn to it while the window is open.
      const id = e.metaKey || e.ctrlKey || e.altKey ? resolveKeyDown(e) : undefined;
      const to = id && TABS.find((t) => t.command === id);
      if (!to) return;
      setSearchTab(to.id);
    }
    e.preventDefault();
    e.stopPropagation();
  };
  onMount(() => {
    const resized = () => setView({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener("resize", resized);
    onCleanup(() => window.removeEventListener("resize", resized));
    if (props.tab) {
      closeSearch();
      setSearchDocked(true);
    }
    onCleanup(() => {
      if (props.tab) setSearchDocked(false);
      setSearchPane(false);
    });
    forgetTexts();
    if (tab() === "here") setSearchText("");
  });

  // ---- place and size
  const w = () => Math.min(width(), view().w - 32);
  const h = () => Math.min(height(), view().h - 72);
  const left = () => Math.max(8, Math.min(view().w - w() - 8, (view().w - w()) / 2 + moved().x));
  const top = () =>
    Math.max(8, Math.min(view().h - h() - 8, Math.max(48, (view().h - h()) * 0.32) + moved().y));
  const drag = (e: PointerEvent, to: (dx: number, dy: number) => void) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    const { clientX, clientY } = e;
    el.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => to(m.clientX - clientX, m.clientY - clientY);
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      box.focus();
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
  };
  const onHead = (e: PointerEvent) => {
    if (props.tab || (e.target as HTMLElement).closest("button")) return;
    const { x, y } = moved();
    drag(e, (dx, dy) => setMoved({ x: x + dx, y: y + dy }));
  };
  const onCorner = (e: PointerEvent) => {
    const [ow, oh, l, t] = [w(), h(), left(), top()];
    drag(e, (dx, dy) => {
      const nw = Math.max(520, Math.min(view().w - l - 8, ow + dx));
      const nh = Math.max(300, Math.min(view().h - t - 8, oh + dy));
      setWidth(nw);
      setHeight(nh);
      // The corner moves, the window stays where it is.
      setMoved({
        x: l - (view().w - nw) / 2,
        y: t - Math.max(48, (view().h - nh) * 0.32),
      });
    });
  };

  const nothing = () => {
    if (problem()) return problem();
    if (waiting()) return "Searching…";
    if (tab() === "here" && !activeFile()) return "Open a file to see what is in it.";
    if (!q())
      return tab() === "all"
        ? "Type a name, some text or what to do."
        : `Type to search. ${TABS.find((t) => t.id === tab())?.place}.`;
    if (tab() === "text" && q().length < TEXT_FROM) return `Type ${TEXT_FROM} letters or more.`;
    return `Nothing is called “${q()}”${narrow() && repo() ? ` in ${repoName(repo() ?? "")}` : ""}.`;
  };

  return (
    <>
      <Show when={!stays()}>
        <div class="catcher" onPointerDown={closeSearch} />
      </Show>
      {/* biome-ignore lint/a11y/useAriaPropsSupportedByRole: both roles it has take a name */}
      <div
        class="search-window"
        classList={{ pop: !props.tab, "in-tab": props.tab }}
        role={props.tab ? "search" : "dialog"}
        aria-label="Search"
        style={
          props.tab
            ? undefined
            : {
                left: `${left()}px`,
                top: `${top()}px`,
                width: `${w()}px`,
                height: `${h()}px`,
              }
        }
      >
        <div
          class="se-head"
          role="tablist"
          aria-label="What to search"
          onPointerDown={onHead}
          onDblClick={(e) => {
            if (props.tab || (e.target as HTMLElement).closest("button")) return;
            setMoved({ x: 0, y: 0 });
            setWidth(1040);
            setHeight(600);
          }}
        >
          <For each={TABS}>
            {(t) => (
              <button
                type="button"
                role="tab"
                class="se-tab"
                classList={{ on: tab() === t.id }}
                aria-selected={tab() === t.id}
                tabIndex={-1}
                onPointerDown={(e) => {
                  e.preventDefault();
                  setSearchTab(t.id);
                }}
              >
                {t.name}
              </button>
            )}
          </For>
          <span class="grow" />
          <Show when={repo() && !inTabs("here", "commands")}>
            <button
              type="button"
              class="se-tab"
              classList={{ on: narrow() }}
              aria-pressed={narrow()}
              tabIndex={-1}
              title={`Search only in ${repoName(repo() ?? "")}`}
              onPointerDown={(e) => {
                e.preventDefault();
                setNarrow(!narrow());
              }}
            >
              This repository
            </button>
          </Show>
          <Show when={!props.tab}>
            <button
              type="button"
              class="icon-btn"
              aria-label="Open as a tab"
              title="Open as a tab in the middle"
              tabIndex={-1}
              onClick={() => {
                closeSearch();
                openView("search", { singleton: true, where: "main" });
              }}
            >
              <Icon name="expand" size={14} />
            </button>
            <button
              type="button"
              class="icon-btn"
              classList={{ on: searchStays() }}
              aria-pressed={searchStays()}
              aria-label="Keep it open"
              title="Keep it open while results are opened behind it"
              tabIndex={-1}
              onPointerDown={(e) => {
                e.preventDefault();
                setSearchStays(!searchStays());
              }}
            >
              <Icon name="pin" size={14} />
            </button>
            <button
              type="button"
              class="icon-btn"
              aria-label="Close the search"
              title="Close (Escape)"
              tabIndex={-1}
              onClick={closeSearch}
            >
              <Icon name="close" size={13} />
            </button>
          </Show>
        </div>
        <div class="se-field">
          <Icon name="search" size={16} />
          <input
            ref={box}
            value={searchText()}
            placeholder={TABS.find((t) => t.id === tab())?.place}
            aria-label="Search"
            aria-controls="search-list"
            aria-activedescendant={`se-${sel()}`}
            spellcheck={false}
            autocomplete="off"
            onInput={(e) => {
              type(e.currentTarget.value);
              if (e.currentTarget.value !== searchText()) e.currentTarget.value = searchText();
            }}
            onKeyDown={key}
          />
          <Show when={waiting()}>
            <span class="busy-ring" aria-hidden="true" />
          </Show>
          <Show when={searchText()}>
            <button
              type="button"
              class="icon-btn"
              aria-label="Clear"
              title="Clear"
              tabIndex={-1}
              onPointerDown={(e) => {
                e.preventDefault();
                setSearchText("");
                box.focus();
              }}
            >
              <Icon name="close" size={12} />
            </button>
          </Show>
        </div>
        <div class="se-body" classList={{ wide: wide() }}>
          <div class="se-list" id="search-list" role="listbox" aria-label="Results" ref={list}>
            <Show
              when={flat().length}
              fallback={
                <div class="se-nothing">
                  <p class="meta">{nothing()}</p>
                  <Show when={q() && !waiting() && !problem() && tab() !== "all"}>
                    <button type="button" class="btn sm" onClick={() => setSearchTab("all")}>
                      Look in all
                    </button>
                  </Show>
                </div>
              }
            >
              <For each={groups()}>
                {(g) => {
                  const first = () => {
                    let n = 0;
                    for (const x of groups()) {
                      if (x === g) return n;
                      n += x.hits.length;
                    }
                    return n;
                  };
                  return (
                    <>
                      <Show when={g.group}>
                        <div class="se-group">
                          <span class="grow">{g.group}</span>
                          <Show when={g.more ? TAB_OF[g.group] : undefined}>
                            {(t) => (
                              <button
                                type="button"
                                class="se-more"
                                tabIndex={-1}
                                onPointerDown={(e) => {
                                  e.preventDefault();
                                  setSearchTab(t());
                                }}
                              >
                                {g.more} more
                              </button>
                            )}
                          </Show>
                        </div>
                      </Show>
                      <For each={g.hits}>
                        {(hit, i) => {
                          const n = () => first() + i();
                          return (
                            <div
                              class="se-row"
                              classList={{ on: sel() === n() }}
                              role="option"
                              id={`se-${n()}`}
                              data-i={n()}
                              tabIndex={-1}
                              aria-selected={sel() === n()}
                              title={hit.at ? `${hit.at.root}/${hit.at.path}` : undefined}
                              onPointerDown={(e) => {
                                e.preventDefault();
                                if (e.button !== 0) return;
                                setSel(n());
                                // In a tab a click looks and two open; a command runs at once.
                                if (!props.tab || !hit.at) go(hit);
                              }}
                              onDblClick={() => props.tab && hit.at && go(hit)}
                            >
                              <Row hit={hit} />
                            </div>
                          );
                        }}
                      </For>
                    </>
                  );
                }}
              </For>
            </Show>
          </div>
          <Show when={wide()}>
            <div class="se-pane">
              <Show when={asks()}>
                <div class="se-ask">
                  <PickerBody />
                </div>
              </Show>
              <Show when={!asks()}>
                <Show
                  when={place()}
                  fallback={
                    <Show when={chosen()}>
                      {(c) => (
                        <div class="se-about">
                          <span>{c().label}</span>
                          <span class="meta">{c().description}</span>
                          <button
                            type="button"
                            class="btn primary sm"
                            tabIndex={-1}
                            onPointerDown={(e) => {
                              e.preventDefault();
                              go(c());
                            }}
                          >
                            {c().id.startsWith("run:") ? "Run" : "Do it"} <kbd>↵</kbd>
                          </button>
                          <Show when={c().keys}>
                            <span class="meta se-keys">
                              Anywhere: <Keys keys={c().keys} />
                            </span>
                          </Show>
                        </div>
                      )}
                    </Show>
                  }
                >
                  {(at) => (
                    <>
                      <div class="se-path truncate" title={`${at().root}/${at().path}`}>
                        <span class="meta">
                          {[repoOf(at().root), folder(at().path)].filter(Boolean).join("/")}/
                        </span>
                        {last(at().path)}
                        <Show when={at().line}>
                          <span class="meta">:{at().line}</span>
                        </Show>
                      </div>
                      <SearchPreview at={at()} />
                    </>
                  )}
                </Show>
              </Show>
            </div>
          </Show>
        </div>
        <div class="se-foot">
          <span>
            <kbd>↑</kbd> <kbd>↓</kbd> choose
          </span>
          <span>
            <kbd>↵</kbd>
            {props.tab ? " or two clicks open" : " or a click opens"}
          </span>
          <span>
            <kbd>⇥</kbd> next tab
          </span>
          <span class="grow" />
          <Show when={tab() === "text"}>
            <Show when={texts()?.total}>
              {(n) => (
                <span class="num">
                  {n()}
                  {texts()?.truncated ? "+" : ""} found
                </span>
              )}
            </Show>
            <button
              type="button"
              class="se-more"
              tabIndex={-1}
              onClick={() => {
                closeSearch();
                setFind("query", q());
                openFind();
              }}
            >
              Options and replace…
            </button>
          </Show>
        </div>
        <Show when={!props.tab}>
          <div class="se-corner" onPointerDown={onCorner} aria-hidden="true" />
        </Show>
      </div>
    </>
  );
}

function Row(props: { hit: Hit }) {
  return (
    <>
      <Show when={props.hit.file}>{(f) => <FileIcon kind={fileKind(f())} />}</Show>
      <Show when={props.hit.kind}>
        {(k) => <span class={`se-kind tone-${badge(k()).tone}`}>{badge(k()).letter}</span>}
      </Show>
      <Show when={props.hit.icon}>{(i) => <Icon name={i()} size={14} />}</Show>
      <Show when={props.hit.code} fallback={<Label text={props.hit.label} hits={props.hit.hits} />}>
        {(c) => {
          const cut = () => matchLine({ line: 0, col: c().from, end_col: c().to, text: c().text });
          return (
            <span class="mono truncate se-found">
              <For each={cut().before}>{(t) => <span class={t.cls}>{t.text}</span>}</For>
              <b>{cut().hit}</b>
              <For each={cut().after}>{(t) => <span class={t.cls}>{t.text}</span>}</For>
            </span>
          );
        }}
      </Show>
      <span class="grow" />
      <Show when={props.hit.description}>
        <span class="meta truncate se-desc">{props.hit.description}</span>
      </Show>
      <Keys keys={props.hit.keys} />
    </>
  );
}
