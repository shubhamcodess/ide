/**
 * What a program prints, the same in the Run and the Tests window: coloured,
 * following its end until one scrolls up, with places that open, the frames of
 * libraries folded, logs in JSON said in words, a search, and only the lines
 * that warn or fail when one asks for them.
 */

import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { askEntry } from "../core/askAgent";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { fileManager, inShell, openWeb, saveText, showFile } from "../core/os";
import { call } from "../core/rpc";
import { has } from "../core/wild";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import {
  isLibraryFrame,
  type JsonLog,
  jsonLog,
  type Link,
  levelOf,
  mark,
  type Piece,
  paint,
  plain,
} from "../editor/logPaint";
import { relative } from "../editor/navigate";
import { Icon } from "./icons";
import { fileNameOf, partsOf, textOf } from "./logParts";
import { VirtualList } from "./VirtualList";

export interface OutLine {
  n: number;
  text: string;
  level?: string;
  /** When it was written. */
  at_ms?: number;
  /** Which of several programs wrote it. */
  from?: { text: string; cls?: string };
}
/** A line, frames folded into one row, or a row out of the JSON of line `of`. */
type Row = OutLine | { fold: number; count: number } | { of: number; text: string; level?: string };
const ROW = 18;
const WRAPPED = 1500;
/** The level of a line that was typed here, not written by the program. */
export const TOLD = "TOLD";
/** Fewer library frames in a row than this are shown. */
const FOLD = 3;

interface Facts {
  /** A frame of a library. */
  lib: boolean;
  /** Begins an entry of its own that warns or fails: what follows only belongs to it. */
  head: "" | "warn" | "error";
  json: JsonLog | null;
}
const known = new WeakMap<OutLine, Facts>();
/** What a line is; asked for every line with every new one, so kept with it. */
function factsOf(line: OutLine): Facts {
  let f = known.get(line);
  if (!f) {
    const text = plain(line.text);
    const json = line.text.startsWith("{") ? jsonLog(text) : null;
    const own = json ? json.pieces.map((p) => p.text).join("") : text.slice(0, 160);
    const says = /^\s/.test(own) ? "" : levelOf(own);
    f = {
      lib: isLibraryFrame(text),
      head: !line.level ? "" : says === "ERROR" ? "error" : says === "WARN" ? "warn" : "",
      json,
    };
    known.set(line, f);
  }
  return f;
}
const failing = (l?: string) => /^(error|fatal|severe)$/i.test(l ?? "");
const warning = (l?: string) => /^warn/i.test(l ?? "");

/** The rows to draw: runs of library frames as one, unless opened. */
export function foldFrames(lines: OutLine[], opened: ReadonlySet<number>): Row[] {
  const out: Row[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] as OutLine;
    const { lib, json } = factsOf(line);
    if (!lib) {
      out.push(line);
      if (json) {
        const more = opened.has(line.n) ? json.whole : json.trace.filter((t) => !isLibraryFrame(t));
        for (const text of more) out.push({ of: line.n, text, level: line.level });
      }
      continue;
    }
    let end = i;
    while (end < lines.length && factsOf(lines[end] as OutLine).lib) end++;
    if (end - i >= FOLD && !opened.has(line.n)) out.push({ fold: line.n, count: end - i });
    else out.push(...lines.slice(i, end));
    i = end - 1;
  }
  return out;
}

const places = new Map<string, Promise<string | null>>();
/** Opens what a line names: a page, a file, or the source of a class. */
export async function openLink(link: Link, root: string) {
  if (link.kind === "web") return void openWeb(link.url);
  let file: string | null = link.kind === "file" ? link.path : null;
  if (link.kind === "class") {
    const key = `${root}\n${link.name}`;
    const asked =
      places.get(key) ??
      call<{ source: string | null }>("run.source", { root, class: link.name }).then(
        (r) => r.source,
        () => null,
      );
    places.set(key, asked);
    file = await asked;
    // It may be written a moment later.
    if (!file) places.delete(key);
  }
  if (!file)
    return notify({
      kind: "info",
      text: `${link.kind === "class" ? link.name : "It"} is not in this repository.`,
    });
  const at = relative(file) ?? { root, path: file.replace(`${root}/`, "") };
  goTo(at.root, at.path, link.line, link.kind === "file" ? link.col : undefined);
}

/** One output with its tools; `lines` may grow all the time. */
export function createOutput(
  lines: () => OutLine[],
  root: () => string,
  opts: {
    clear?: () => void;
    /** What wrote it: the name of a file it is saved in. */
    name?: () => string;
    /** A letter typed on the output: the start of what the program is told. */
    onType?: (letter: string) => void;
  } = {},
) {
  const [words, setWords] = createSignal("");
  /** Only the lines with the words; else they are marked among the others. */
  const [only, setOnly] = createSignal(true);
  /** Only what is at least this bad. */
  const [least, setLeast] = createSignal<"" | "warn" | "error">("");
  /** The place of the search one is at. */
  const [at, setAt] = createSignal(-1);
  /** Everything is chosen: the rows out of view are not in the page to select. */
  const [all, setAll] = createSignal(false);
  /** Lines chosen by dragging over them or with Shift, by their first and last number. */
  const [range, setRange] = createSignal<{ from: number; to: number } | null>(null);
  const [wrap, setWrap] = createSignal(false);
  const [follow, setFollow] = createSignal(true);
  const [opened, setOpened] = createSignal<ReadonlySet<number>>(new Set());
  let box: HTMLElement | undefined;
  let field: HTMLInputElement | undefined;
  let was = 0;

  const query = createMemo(() => words().trim().toLowerCase());
  const counts = createMemo(() => {
    let warn = 0;
    let error = 0;
    for (const l of lines()) {
      const { head } = factsOf(l);
      if (head === "warn") warn++;
      else if (head === "error") error++;
    }
    return { warn, error };
  });
  const chosen = createMemo(() => {
    const min = least();
    return min
      ? lines().filter((l) => failing(l.level) || (min === "warn" && warning(l.level)))
      : lines();
  });
  const rows = createMemo<Row[]>(() => {
    const q = query();
    return q && only()
      ? chosen().filter((l) => has(l.text.toLowerCase(), q))
      : foldFrames(chosen(), opened());
  });
  /** The rows with the words, by their place. */
  const hits = createMemo<number[]>(() => {
    const q = query();
    if (!q) return [];
    const out: number[] = [];
    rows().forEach((x, i) => {
      if (only() || (!("fold" in x) && has(x.text.toLowerCase(), q))) out.push(i);
    });
    return out;
  });
  createEffect(
    on(
      [query, only, least],
      () => {
        setAt(-1);
        setAll(false);
        setRange(null);
      },
      { defer: true },
    ),
  );
  createEffect(() => {
    if (lines().length) return;
    setAll(false);
    setRange(null);
  });
  const go = (by: number) => {
    const n = hits().length;
    if (!n) return;
    // The first look is at the newest: that is what one reads a log for.
    const next = at() < 0 ? (by > 0 ? n - 1 : 0) : (at() - by + n) % n;
    setAt(next);
    setFollow(false);
    const row = hits()[next] ?? 0;
    if (wrap())
      box?.children[row - Math.max(0, rows().length - WRAPPED)]?.scrollIntoView({
        block: "center",
      });
    else box?.scrollTo(0, Math.max(0, row * ROW - (box.clientHeight - ROW) / 2));
  };
  const toEnd = () => box?.scrollTo(0, box.scrollHeight);
  createEffect(
    on([rows, follow, wrap], () => {
      if (!follow()) return;
      queueMicrotask(toEnd);
      // Once more when the new rows have their height.
      requestAnimationFrame(() => follow() && toEnd());
    }),
  );
  /** The first and last line a row stands for. */
  const spanOf = (row: Row): [number, number] => {
    if ("of" in row) return [row.of, row.of];
    if ("n" in row) return [row.n, row.n];
    const l = lines();
    const at = l.findIndex((x) => x.n === row.fold);
    return [row.fold, l[at + row.count - 1]?.n ?? row.fold];
  };
  const rowOf = new WeakMap<Element, Row>();
  const inRange = (row: Row) => {
    const r = range();
    if (!r) return false;
    const [a, b] = spanOf(row);
    return b >= r.from && a <= r.to;
  };
  /**
   * Whole lines by dragging or with Shift. Rows out of view are not in the
   * page, so the browser's own selection holds only inside one line.
   */
  const pickRows = (el: HTMLElement) => {
    let anchor: [number, number] | null = null;
    let end = () => {};
    const under = (x: number, y: number) => {
      const b = el.getBoundingClientRect();
      const row = document
        .elementFromPoint(
          Math.min(Math.max(x, b.left + 2), b.left + el.clientWidth - 2),
          Math.min(Math.max(y, b.top + 2), b.top + el.clientHeight - 2),
        )
        ?.closest(".run-line");
      const found = row && rowOf.get(row);
      return found ? spanOf(found) : null;
    };
    const reach = (to: [number, number]) => {
      if (!anchor) return;
      setFollow(false);
      setRange({ from: Math.min(anchor[0], to[0]), to: Math.max(anchor[1], to[1]) });
      getSelection()?.removeAllRanges();
    };
    el.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      setAll(false);
      const here = under(e.clientX, e.clientY);
      // The bar at the side is only for scrolling.
      if (e.clientX > el.getBoundingClientRect().left + el.clientWidth) return;
      if (e.shiftKey && anchor && here) {
        e.preventDefault();
        el.focus();
        reach(here);
        return;
      }
      setRange(null);
      anchor = here;
      if (!here) return;
      const start = here;
      let last = { x: e.clientX, y: e.clientY };
      const see = () => {
        const to = under(last.x, last.y);
        if (to && (to[0] !== start[0] || range())) reach(to);
      };
      const move = (m: PointerEvent) => {
        last = { x: m.clientX, y: m.clientY };
        see();
      };
      // Held beyond the edge it goes on, faster the farther away.
      const roll = setInterval(() => {
        if (!range()) return;
        const b = el.getBoundingClientRect();
        const over = last.y < b.top ? last.y - b.top : last.y > b.bottom ? last.y - b.bottom : 0;
        if (!over) return;
        el.scrollTop += Math.sign(over) * Math.min(ROW * 20, ROW + Math.abs(over));
        see();
      }, 50);
      end();
      end = () => {
        clearInterval(roll);
        removeEventListener("pointermove", move);
        removeEventListener("pointerup", end);
        removeEventListener("pointercancel", end);
      };
      addEventListener("pointermove", move);
      addEventListener("pointerup", end);
      addEventListener("pointercancel", end);
    });
    onCleanup(() => end());
  };
  const watch = (el: HTMLElement) => {
    box = el;
    was = 0;
    // The hand on the wheel is asked first: a new line in between must not pull back.
    el.addEventListener(
      "wheel",
      (e) => {
        if (e.deltaY < 0 && el.scrollHeight > el.clientHeight && el.scrollTop > 0) setFollow(false);
      },
      { passive: true },
    );
    el.addEventListener(
      "scroll",
      () => {
        const top = el.scrollTop;
        const left = el.scrollHeight - el.clientHeight - top;
        // Up leaves the end, however little; down to the end follows again.
        if (top < was && left > 1) setFollow(false);
        else if (top > was && left < ROW / 2) setFollow(true);
        was = top;
      },
      { passive: true },
    );
    pickRows(el);
    // Opened, made larger or shown again: the end stays the end.
    const size = new ResizeObserver(() => requestAnimationFrame(() => follow() && toEnd()));
    size.observe(el);
    onCleanup(() => size.disconnect());
  };
  /** Brings a line into view, a little below the top. */
  const reveal = (n: number) => {
    setFollow(false);
    setWords("");
    setLeast("");
    setWrap(false);
    requestAnimationFrame(() => {
      const at = rows().findIndex((r) => "n" in r && r.n === n);
      if (at >= 0) box?.scrollTo(0, Math.max(0, (at - 2) * ROW));
    });
  };
  const shown = () => (query() && only() ? (rows() as OutLine[]) : chosen());
  const picked = () => {
    const r = range();
    return r ? shown().filter((l) => l.n >= r.from && l.n <= r.to) : [];
  };
  const counted = (l: OutLine[]) =>
    `${l.length.toLocaleString("en")} ${l.length === 1 ? "line" : "lines"}`;
  const copyLines = (l: OutLine[]) => void copyText(textOf(l), counted(l));
  const save = async (l: OutLine[]) => {
    try {
      const file = await saveText(fileNameOf(opts.name?.() ?? "output"), `${textOf(l)}\n`);
      if (file === null) return;
      notify({
        kind: "success",
        text: file ? `Saved ${counted(l)} in ${file}` : `Saved ${counted(l)}.`,
        ...(file && inShell()
          ? {
              actions: [
                {
                  label: `Show in ${fileManager()}`,
                  run: () => void showFile(file).catch(() => {}),
                },
              ],
            }
          : {}),
      });
    } catch (e) {
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
  };
  /** The same parts to copy and to save. */
  const ways = (act: (l: OutLine[]) => void): MenuEntry[] =>
    partsOf({ all: lines(), shown: shown(), picked: picked() }).map((p) => ({
      label: p.label,
      meta: counted(p.lines),
      disabled: !p.lines.length,
      run: () => act(p.lines),
    }));
  const openOut = (e: MouseEvent) => {
    const el = e.currentTarget as HTMLElement;
    const r = el.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "Copy", heading: true },
        ...ways(copyLines),
        "-",
        { label: "Save to a file", heading: true },
        ...ways((l) => void save(l)),
      ],
      { back: el },
    );
  };
  const toggle = (n: number) =>
    setOpened((s) => {
      const next = new Set(s);
      if (!next.delete(n)) next.add(n);
      return next;
    });

  /** The entry a line belongs to, with the stack trace under it. */
  const entryOf = (n: number): OutLine[] => {
    const l = lines();
    const here = l.findIndex((x) => x.n === n);
    const more = (x?: OutLine) =>
      !!x && /^(\s+at |\s*Caused by: |\s*\.\.\. \d|\s*Suppressed: |\t)/.test(plain(x.text));
    let from = here;
    while (from > 0 && more(l[from])) from--;
    let to = here + 1;
    while (more(l[to])) to++;
    return l.slice(from, to);
  };
  const menu = (e: MouseEvent, row: Row) => {
    e.preventDefault();
    const n = "n" in row ? row.n : "of" in row ? row.of : row.fold;
    const line = lines().find((l) => l.n === n);
    const words = getSelection()?.toString() ?? "";
    const many = inRange(row) ? picked() : [];
    const entry = entryOf(n);
    const items: MenuEntry[] = [
      ...(many.length
        ? [
            { label: `Copy ${counted(many)}`, run: () => copyLines(many) },
            { label: `Save ${counted(many)} to a file…`, run: () => void save(many) },
            "-" as const,
          ]
        : []),
      ...(words ? [{ label: "Copy", run: () => void copyText(words, "the selection") }] : []),
      {
        label: "Copy line",
        disabled: !line,
        run: () => void copyText(plain(line?.text ?? ""), "the line"),
      },
      ...(entry.length > 1
        ? [
            {
              label: "Copy with its stack trace",
              run: () =>
                void copyText(
                  entry.map((l) => plain(l.text)).join("\n"),
                  "the line and its stack trace",
                ),
            },
          ]
        : []),
      "-",
      { label: "Copy", items: ways(copyLines) },
      { label: "Save to a file", items: ways((l) => void save(l)) },
      "-",
      ...(words && !words.includes("\n")
        ? [{ label: "Find in the output", run: () => setWords(words) }]
        : []),
      ...((query() && only()) || least()
        ? [{ label: "Show among the other lines", run: () => reveal(n) }]
        : []),
      ...(line && factsOf(line).json
        ? [{ label: opened().has(n) ? "Hide the JSON" : "Show the JSON", run: () => toggle(n) }]
        : []),
      ...askEntry(
        many.length || words ? "Ask an agent about the selection" : "Ask an agent about it",
        () => {
          const said = many.length ? many : entry;
          return {
            root: root(),
            piece: {
              title: `Log${opts.name ? ` of ${opts.name()}` : ""}`,
              text: words || said.map((l) => plain(l.text)).join("\n"),
            },
          };
        },
      ),
      ...(opts.clear ? ["-" as const, { label: "Clear", run: opts.clear }] : []),
    ];
    openContextMenu(e.clientX, e.clientY, items);
  };
  const keys = (e: KeyboardEvent) => {
    const mod = e.metaKey || e.ctrlKey;
    if (!mod) setAll(false);
    if (mod && e.key === "a") {
      e.preventDefault();
      setAll(true);
    } else if (mod && e.key === "c" && (all() || range())) {
      e.preventDefault();
      copyLines(all() ? shown() : picked());
    } else if (e.key === "Escape" && range()) {
      e.stopPropagation();
      setRange(null);
    } else if (mod && e.key === "f") {
      e.preventDefault();
      e.stopPropagation();
      field?.focus();
      field?.select();
    } else if (!mod && !e.altKey && e.key.length === 1 && e.key !== " " && opts.onType) {
      e.preventDefault();
      opts.onType(e.key);
    }
  };

  const painted = (row: OutLine | { of: number; text: string; level?: string }): Piece[] => {
    if (!("n" in row)) return paint(`    ${row.text}`, row.level);
    if (row.level === TOLD) return [{ text: row.text, cls: "log-told" }];
    return factsOf(row).json?.pieces ?? paint(row.text || " ", row.level);
  };
  const One = (p: { row: Row }) =>
    "fold" in p.row ? (
      <div
        class="run-line mono"
        classList={{ picked: inRange(p.row) }}
        ref={(el) => rowOf.set(el, p.row)}
      >
        <button
          type="button"
          class="log-fold"
          onClick={() => toggle((p.row as { fold: number }).fold)}
        >
          {p.row.count} frames of libraries
        </button>
      </div>
    ) : (
      // biome-ignore lint/a11y/noStaticElementInteractions: the menu's items are all on the tools too
      <div
        class="run-line mono"
        classList={{
          here: at() >= 0 && rows()[hits()[at()] ?? -1] === p.row,
          picked: inRange(p.row),
        }}
        ref={(el) => rowOf.set(el, p.row)}
        onContextMenu={(e) => menu(e, p.row)}
      >
        <Show when={"from" in p.row && p.row.from}>
          {(from) => <span class={`log-from ${from().cls ?? ""}`}>{from().text}</span>}
        </Show>
        <For each={mark(painted(p.row), query())}>
          {(piece) =>
            piece.link ? (
              <button
                type="button"
                class={`link ${piece.cls ?? ""}`}
                classList={{ "log-hit": piece.hit }}
                onClick={() => piece.link && void openLink(piece.link, root())}
              >
                {piece.text}
              </button>
            ) : (
              <span class={piece.cls} classList={{ "log-hit": piece.hit }}>
                {piece.text}
              </span>
            )
          }
        </For>
      </div>
    );

  const Level = (p: { is: "warn" | "error"; one: string; many: string }) => (
    <Show when={counts()[p.is] || least() === p.is}>
      <button
        type="button"
        class={`out-level ${p.is}`}
        classList={{ on: least() === p.is }}
        aria-pressed={least() === p.is}
        title={
          p.is === "warn" ? "Only warnings and errors" : "Only errors, with their stack traces"
        }
        onClick={() => setLeast(least() === p.is ? "" : p.is)}
      >
        <Icon name={p.is === "warn" ? "alert" : "error"} size={12} />
        {counts()[p.is]}
        <span class="out-word">{counts()[p.is] === 1 ? p.one : p.many}</span>
      </button>
    </Show>
  );
  const Tools = () => (
    <>
      <Level is="error" one="error" many="errors" />
      <Level is="warn" one="warning" many="warnings" />
      <span class="input run-filter" classList={{ none: !!query() && !hits().length }}>
        <input
          ref={field}
          placeholder="Find in output"
          aria-label="Find in output"
          value={words()}
          onInput={(e) => setWords(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              go(e.shiftKey ? -1 : 1);
            } else if (e.key === "Escape" && words()) {
              e.stopPropagation();
              setWords("");
            }
          }}
        />
        <Show when={query()}>
          <span class="meta">{at() < 0 ? hits().length : `${at() + 1} of ${hits().length}`}</span>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: only() }}
            aria-pressed={only()}
            aria-label="Only the lines with it"
            title={
              "Only the lines with it\nOff: they are marked among the others, Enter goes from one to the next"
            }
            onClick={() => setOnly(!only())}
          >
            <Icon name="filter" size={12} />
          </button>
        </Show>
      </span>
      <button
        type="button"
        class="icon-btn"
        classList={{ on: follow() }}
        aria-pressed={follow()}
        title="Follow the end"
        aria-label="Follow the end"
        onClick={() => setFollow(!follow())}
      >
        <Icon name="toEnd" size={14} />
      </button>
      <button
        type="button"
        class="icon-btn"
        classList={{ on: wrap() }}
        aria-pressed={wrap()}
        title="Wrap long lines"
        aria-label="Wrap long lines"
        onClick={() => setWrap(!wrap())}
      >
        <Icon name="wrap" size={14} />
      </button>
      <button
        type="button"
        class="icon-btn"
        title="Copy or save the output"
        aria-label="Copy or save the output"
        aria-haspopup="menu"
        disabled={!lines().length}
        onClick={openOut}
      >
        <Icon name="copy" size={14} />
      </button>
      <Show when={opts.clear}>
        <button
          type="button"
          class="icon-btn"
          title="Clear"
          aria-label="Clear"
          onClick={() => opts.clear?.()}
        >
          <Icon name="trash" size={14} />
        </button>
      </Show>
    </>
  );
  const Lines = () => (
    <>
      <Show
        when={wrap()}
        fallback={
          <VirtualList
            items={rows()}
            rowHeight={ROW}
            class={`run-out grow selectable ${all() ? "all" : ""} ${range() ? "ranged" : ""}`}
            label="Output"
            onKeyDown={keys}
            ref={watch}
          >
            {(r) => <One row={r} />}
          </VirtualList>
        }
      >
        {/* Wrapped lines have no fixed height: the last part is shown. */}
        {/* biome-ignore lint/a11y/noStaticElementInteractions: the keys are those of selecting text */}
        <div
          class="run-out grow selectable wrap"
          classList={{ all: all(), ranged: !!range() }}
          ref={watch}
          // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls and is copied with the keyboard
          tabIndex={0}
          onKeyDown={keys}
        >
          <For each={rows().slice(-WRAPPED)}>{(r) => <One row={r} />}</For>
        </div>
      </Show>
      <Show when={(query() && only() && !rows().length) || (least() && !rows().length)}>
        <p class="out-none">
          No line {query() ? <>with “{words().trim()}”</> : "as bad as that"} in {lines().length}{" "}
          lines.
        </p>
      </Show>
    </>
  );
  return { Tools, Lines, follow, setFollow, reveal };
}
