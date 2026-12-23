/**
 * The command palette: one surface for files, commands, symbols, lines, help
 * and pickers. It opens over the title-bar search field, so it reads as that
 * field expanding rather than a dialog. No dimming; a click outside closes it.
 */

import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { commands } from "../core/commands";
import { keyFor } from "../core/keymap";
import { openView, ws } from "../core/layout";
import {
  closePalette,
  MODES,
  match,
  modeOf,
  type PickItem,
  paletteOpen,
  paletteText,
  picker,
  recent,
  remember,
  setPaletteText,
} from "../core/palette";
import { openPull, pullRef } from "../core/pulls";
import { call } from "../core/rpc";
import { goTo } from "../editor/goto";
import { activeFile, activeOutline, activeSurface } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { fileKind } from "../views/fileKinds";
import { flattenOutline } from "../views/structure";

interface Row extends PickItem {
  hits: number[];
  score: number;
}

function rank(items: PickItem[], q: string): Row[] {
  const out: Row[] = [];
  for (const it of items) {
    const m = match(q, it.label);
    if (m) out.push({ ...it, ...m });
  }
  return q ? out.sort((a, b) => b.score - a.score) : out;
}

/** Files found by the daemon's finder for the current query (real workspaces). */
const [found, setFound] = createSignal<{ root: string; path: string }[]>([]);
let seq = 0;
function findFiles(query: string) {
  const root = ws()?.root;
  if (!root) {
    setFound([]);
    return;
  }
  const mine = ++seq;
  call<{ files: { root: string; path: string }[] }>("search.files", {
    query,
    roots: [root],
    limit: 60,
  })
    .then((r) => mine === seq && setFound(r.files))
    .catch(() => mine === seq && setFound([]));
}

interface SymbolHit {
  name: string;
  kind: string;
  fqn: string;
  container: string;
  package: string;
  detail: string;
  locations: { root: string; path: string; line: number; col: number }[];
}

/** Classes and members of every repository in the workspace (the index's symbols). */
const [symbols, setSymbols] = createSignal<SymbolHit[]>([]);
let symSeq = 0;
function findSymbols(query: string) {
  const mine = ++symSeq;
  if (!query) {
    setSymbols([]);
    return;
  }
  const root = ws()?.root;
  call<{ symbols: SymbolHit[] }>("search.symbols", {
    query,
    limit: 60,
    ...(root ? { roots: [root] } : {}),
  })
    .then((r) => mine === symSeq && setSymbols(r.symbols))
    .catch(() => mine === symSeq && setSymbols([]));
}

const TYPE_KINDS = new Set([
  "class",
  "interface",
  "enum",
  "record",
  "annotation",
  "object",
  "struct",
  "trait",
]);

function symbolItems(): PickItem[] {
  return symbols().flatMap((h) => {
    const at = h.locations[0];
    if (!at) return [];
    const where = h.container ? `${h.package ? `${h.package}.` : ""}${h.container}` : h.package;
    const repo = at.root.split("/").pop() ?? "";
    return [
      {
        id: `wsym:${h.fqn}:${h.kind}:${h.detail}`,
        label: `${h.name}${h.detail && !TYPE_KINDS.has(h.kind) ? h.detail : ""}`,
        description: [h.kind.replace(/_/g, " "), where, repo].filter(Boolean).join(" · "),
        icon: "outline" as const,
        group: TYPE_KINDS.has(h.kind) ? "Classes" : "Symbols",
        run: () => goTo(at.root, at.path, at.line + 1, at.col + 1),
      },
    ];
  });
}

function fileItems(): PickItem[] {
  return found().map((f) => ({
    id: `file:${f.root}|${f.path}`,
    label: f.path.split("/").pop() ?? f.path,
    description: f.path.split("/").slice(0, -1).join("/"),
    file: f.path,
    group: "Files",
    run: () => openView("editor", { props: { root: f.root, path: f.path } }),
  }));
}

function commandItems(): PickItem[] {
  return commands().map((c) => ({
    id: `cmd:${c.id}`,
    label: `${c.category}: ${c.title}`,
    keys: keyFor(c.id),
    icon: "command",
    group: "Commands",
    run: c.run,
  }));
}

function build(text: string): Row[] {
  const p = picker();
  if (p?.asTyped) return p.items(text).map((it) => ({ ...it, hits: [], score: 0 }));
  if (p) return rank(p.items(text), text);
  const mode = modeOf(text);
  const q = text.slice(mode.prefix.length).trim();
  switch (mode.prefix) {
    case ">": {
      const rows = rank(commandItems(), q);
      if (q) return rows;
      const r = recent();
      const used = rows
        .filter((x) => r.includes(x.id))
        .map((x) => ({ ...x, group: "Recently used" }));
      return [
        ...used,
        ...rows.filter((x) => !r.includes(x.id)).map((x) => ({ ...x, group: "Other commands" })),
      ];
    }
    case "@": {
      const f = activeFile();
      if (!f) return [];
      return rank(
        flattenOutline(activeOutline()).map(({ item, depth }) => ({
          id: `sym:${item.name}:${item.selection.start.line}`,
          label: `${"  ".repeat(depth)}${item.name}`,
          description: `${item.kind.replace(/_/g, " ")} · line ${item.selection.start.line + 1}`,
          icon: "outline" as const,
          group: f.path.split("/").pop(),
          run: () =>
            goTo(f.root, f.path, item.selection.start.line + 1, item.selection.start.col + 1),
        })),
        q,
      );
    }
    case "#": {
      // The index ranks; keep its order, classes first, but mark the matched letters.
      const rows = symbolItems().map((it) => ({
        ...it,
        ...(match(q, it.label) ?? { hits: [], score: 0 }),
      }));
      const ref = pullRef(q);
      return [
        ...(ref
          ? [
              {
                id: "pull",
                label: `Open pull request #${ref.number}`,
                hits: [],
                score: 0,
                run: () => void openPull(ref),
              },
            ]
          : []),
        ...rows.filter((r) => r.group === "Classes"),
        ...rows.filter((r) => r.group !== "Classes"),
      ];
    }
    case ":": {
      const [ln, col] = q.split(":").map((x) => Number.parseInt(x, 10));
      const editor = activeSurface();
      const ok = editor !== null && Number.isFinite(ln) && (ln ?? 0) > 0;
      return [
        {
          id: "line",
          label: !editor
            ? "Open a file to go to a line"
            : ok
              ? `Go to line ${ln}${col ? `, column ${col}` : ""}`
              : "Type a line number, or line:column",
          disabled: !ok,
          hits: [],
          score: 0,
          run: () => editor?.gotoLine(ln ?? 1, col && col > 0 ? col : 1),
        },
      ];
    }
    case "?":
      return MODES.map((m) => ({
        id: `help:${m.prefix}`,
        label: m.prefix ? `${m.prefix}  ${m.name}` : "No prefix  Files",
        description: m.placeholder,
        group: "Prefixes",
        hits: [],
        score: 0,
        run: () => queueMicrotask(() => setPaletteText(m.prefix)),
      }));
    default: {
      const files = rank(fileItems(), q);
      const r = recent();
      const ordered = q
        ? files
        : [
            ...files
              .filter((x) => r.includes(x.id))
              .map((x) => ({ ...x, group: "Recently opened" })),
            ...files.filter((x) => !r.includes(x.id)),
          ];
      const cmds = q ? rank(commandItems(), q).slice(0, 4) : [];
      return [...ordered.slice(0, 40), ...cmds];
    }
  }
}

function Label(props: { text: string; hits: number[] }) {
  const parts = () => {
    const set = new Set(props.hits);
    const out: { t: string; hit: boolean }[] = [];
    for (const [i, ch] of [...props.text].entries()) {
      const hit = set.has(i);
      const last = out.at(-1);
      if (last && last.hit === hit) last.t += ch;
      else out.push({ t: ch, hit });
    }
    return out;
  };
  return (
    <span class="truncate pl-label">
      <For each={parts()}>{(p) => (p.hit ? <b>{p.t}</b> : p.t)}</For>
    </span>
  );
}

export function Palette() {
  const [sel, setSel] = createSignal(0);
  let list: HTMLDivElement | undefined;

  const rows = createMemo(() => (paletteOpen() ? build(paletteText()) : []));
  const mode = () => (picker() ? undefined : modeOf(paletteText()));
  const placeholder = () => picker()?.placeholder ?? mode()?.placeholder ?? "";

  const [box, setBox] = createSignal({ left: 8, top: 8, width: 640 });
  createEffect(
    on(paletteOpen, (open) => {
      if (!open) return;
      setSel(0);
      // Open exactly over the title-bar search field, so the field expands into the palette.
      const r = document.querySelector(".summon-trigger")?.getBoundingClientRect();
      const vw = window.innerWidth;
      const width = Math.min(vw - 16, Math.max(r?.width ?? 0, Math.min(480, vw - 16)));
      const centre = r ? r.left + r.width / 2 : vw / 2;
      const left = Math.max(8, Math.min(centre - width / 2, vw - width - 8));
      setBox({ left, top: r ? Math.max(4, r.top - 7) : 8, width });
    }),
  );
  createEffect(on(paletteText, () => setSel(firstEnabled(0, 1))));
  createEffect(
    on([paletteOpen, paletteText], ([open, text]) => {
      if (!open || picker()) return;
      const prefix = modeOf(text).prefix;
      if (prefix === "#") findSymbols(text.slice(1).trim());
      else if (prefix === "") findFiles(text.trim());
    }),
  );
  createEffect(
    on(sel, (i) => {
      rows()[i]?.preview?.();
      list?.querySelector(`[data-i="${i}"]`)?.scrollIntoView({ block: "nearest" });
    }),
  );

  function firstEnabled(from: number, step: 1 | -1): number {
    const r = rows();
    for (let i = from; i >= 0 && i < r.length; i += step) if (!r[i]?.disabled) return i;
    return Math.max(0, Math.min(from, r.length - 1));
  }

  const accept = (i: number) => {
    const row = rows()[i];
    if (!row || row.disabled) return;
    const keepOpen = row.id.startsWith("help:");
    if (!keepOpen) {
      if (row.id.startsWith("cmd:") || row.id.startsWith("file:")) remember(row.id);
      closePalette(false);
    }
    row.run();
  };

  const key = (e: KeyboardEvent) => {
    const n = rows().length;
    if (e.key === "ArrowDown") setSel((s) => firstEnabled(Math.min(s + 1, n - 1), 1));
    else if (e.key === "ArrowUp") setSel((s) => firstEnabled(Math.max(s - 1, 0), -1));
    else if (e.key === "PageDown") setSel((s) => firstEnabled(Math.min(s + 10, n - 1), 1));
    else if (e.key === "PageUp") setSel((s) => firstEnabled(Math.max(s - 10, 0), -1));
    else if (e.key === "Enter") accept(sel());
    else if (e.key === "Escape") closePalette(true);
    else return;
    e.preventDefault();
  };

  return (
    <Show when={paletteOpen()}>
      <div class="catcher" onPointerDown={() => closePalette(true)} />
      <div
        class="palette pop"
        style={{ left: `${box().left}px`, top: `${box().top}px`, width: `${box().width}px` }}
        role="dialog"
        aria-label={picker()?.title ?? mode()?.name ?? "Palette"}
      >
        <Show when={picker()}>{(p) => <div class="pl-title">{p().title}</div>}</Show>
        <div class="pl-input">
          <Icon
            name={picker() ? "palette" : mode()?.prefix === ">" ? "command" : "search"}
            size={14}
          />
          <input
            ref={(el) =>
              queueMicrotask(() => {
                el.focus();
                // A starting name (renaming) is selected up to its extension.
                const init = picker()?.initial;
                if (init) {
                  const dot = init.lastIndexOf(".");
                  el.setSelectionRange(0, dot > 0 ? dot : init.length);
                }
              })
            }
            value={paletteText()}
            placeholder={placeholder()}
            spellcheck={false}
            autocomplete="off"
            aria-controls="palette-list"
            aria-activedescendant={`pl-opt-${sel()}`}
            onInput={(e) => setPaletteText(e.currentTarget.value)}
            onKeyDown={key}
          />
          <Show when={mode() && mode()?.prefix !== ""}>
            <span class="pl-mode">{mode()?.name}</span>
          </Show>
        </div>
        <div class="pl-list scroll" id="palette-list" role="listbox" ref={list}>
          <For
            each={rows()}
            fallback={
              <div class="pl-empty">No results. Type ? to see what the palette can do.</div>
            }
          >
            {(row, i) => (
              <>
                <Show when={row.group && (i() === 0 || rows()[i() - 1]?.group !== row.group)}>
                  <div class="pl-group" classList={{ first: i() === 0 }}>
                    {row.group}
                  </div>
                </Show>
                <div
                  class="pl-row"
                  classList={{ on: sel() === i(), disabled: !!row.disabled }}
                  role="option"
                  id={`pl-opt-${i()}`}
                  tabIndex={-1}
                  aria-selected={sel() === i()}
                  title={row.description ? `${row.label}\n${row.description}` : row.label}
                  data-i={i()}
                  onPointerMove={() => !row.disabled && sel() !== i() && setSel(i())}
                  onPointerDown={(e) => {
                    e.preventDefault();
                    accept(i());
                  }}
                >
                  <Show when={row.file}>{(p) => <FileIcon kind={fileKind(p())} />}</Show>
                  <Show when={row.icon}>{(ic) => <Icon name={ic()} size={14} />}</Show>
                  <Label text={row.label} hits={row.hits} />
                  <Show when={row.description}>
                    <span class="pl-desc truncate">{row.description}</span>
                  </Show>
                  <span class="grow" />
                  <Keys keys={row.keys} />
                </div>
              </>
            )}
          </For>
        </div>
        <div class="pl-foot">
          <For each={MODES.filter((m) => m.prefix)}>
            {(m) => (
              <button
                type="button"
                class="pl-prefix"
                classList={{ on: mode()?.prefix === m.prefix }}
                onPointerDown={(e) => {
                  e.preventDefault();
                  setPaletteText(m.prefix);
                }}
              >
                <kbd>{m.prefix}</kbd> {m.name}
              </button>
            )}
          </For>
          <span class="grow" />
          <span class="fg3">
            <kbd>↑</kbd>
            <kbd>↓</kbd> move <kbd>↵</kbd> open
          </span>
        </div>
      </div>
    </Show>
  );
}
