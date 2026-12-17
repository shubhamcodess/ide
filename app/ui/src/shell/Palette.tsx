/**
 * The command palette: one surface for files, commands, symbols, lines, help
 * and pickers. It opens over the title-bar search field, so it reads as that
 * field expanding rather than a dialog. No dimming; a click outside closes it.
 */
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { commands, prettyKeys } from "../core/commands";
import { openView } from "../core/layout";
import { FILE_SYMBOLS, FILES, WORKSPACE_SYMBOLS } from "../core/mock";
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
import { Icon, type IconName } from "../kit/icons";

interface Row extends PickItem {
  hits: number[];
  score: number;
}

const KIND_ICON: Record<string, IconName> = {
  class: "outline",
  record: "outline",
  field: "list",
  method: "command",
};

function rank(items: PickItem[], q: string): Row[] {
  const out: Row[] = [];
  for (const it of items) {
    const m = match(q, it.label);
    if (m) out.push({ ...it, ...m });
  }
  return q ? out.sort((a, b) => b.score - a.score) : out;
}

function fileItems(): PickItem[] {
  return FILES.map((f) => ({
    id: `file:${f}`,
    label: f.split("/").pop() ?? f,
    description: f.split("/").slice(0, -1).join("/"),
    icon: "file",
    group: "Files",
    run: () => openView("editor", { props: { path: f } }),
  }));
}

function commandItems(): PickItem[] {
  return commands().map((c) => ({
    id: `cmd:${c.id}`,
    label: `${c.category}: ${c.title}`,
    keys: c.keys,
    icon: "command",
    group: "Commands",
    run: c.run,
  }));
}

function build(text: string): Row[] {
  const p = picker();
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
    case "@":
      return rank(
        FILE_SYMBOLS.map((s) => ({
          id: `sym:${s.name}`,
          label: s.name,
          description: `${s.kind} · line ${s.line}`,
          icon: KIND_ICON[s.kind] ?? "outline",
          group: "RefundRetryPolicy.java",
          run: () => {},
        })),
        q,
      );
    case "#":
      return rank(
        WORKSPACE_SYMBOLS.map((s) => ({
          id: `wsym:${s.name}`,
          label: s.name,
          description: `${s.kind} · ${s.where}`,
          icon: KIND_ICON[s.kind] ?? "outline",
          group: "Workspace symbols",
          run: () => {},
        })),
        q,
      );
    case ":": {
      const n = Number.parseInt(q, 10);
      const ok = Number.isFinite(n) && n > 0;
      return [
        {
          id: "line",
          label: ok ? `Go to line ${n}` : "Type a line number, or line:column",
          description: ok ? "in the active editor" : undefined,
          disabled: !ok,
          hits: [],
          score: 0,
          run: () => {},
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
      const ask: Row[] =
        q.length > 2
          ? [
              {
                id: "ask",
                label: `Ask the agent: ${q}`,
                icon: "agent",
                group: "Agent",
                hits: [],
                score: 0,
                run: () => openView("agent", { singleton: true }),
              },
            ]
          : [];
      return [...ordered.slice(0, 40), ...cmds, ...ask];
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
  const [anchor, setAnchor] = createSignal({ left: 0, top: 0, width: 640 });
  let list: HTMLDivElement | undefined;

  const rows = createMemo(() => (paletteOpen() ? build(paletteText()) : []));
  const mode = () => (picker() ? undefined : modeOf(paletteText()));
  const placeholder = () => picker()?.placeholder ?? mode()?.placeholder ?? "";

  createEffect(
    on(paletteOpen, (open) => {
      if (!open) return;
      setSel(0);
      const field = document.querySelector(".summon-trigger")?.getBoundingClientRect();
      const width = Math.min(640, window.innerWidth - 16);
      const centre = field ? field.left + field.width / 2 : window.innerWidth / 2;
      const left = Math.max(8, Math.min(centre - width / 2, window.innerWidth - width - 8));
      setAnchor({ left, top: field ? field.top : 6, width });
    }),
  );
  createEffect(on(paletteText, () => setSel(firstEnabled(0, 1))));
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
        role="dialog"
        aria-label={picker()?.title ?? mode()?.name ?? "Palette"}
        style={{
          left: `${anchor().left}px`,
          top: `${anchor().top}px`,
          width: `${anchor().width}px`,
        }}
      >
        <Show when={picker()}>{(p) => <div class="pl-title">{p().title}</div>}</Show>
        <div class="pl-input">
          <Icon
            name={picker() ? "palette" : mode()?.prefix === ">" ? "command" : "search"}
            size={14}
          />
          <input
            ref={(el) => queueMicrotask(() => el.focus())}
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
                  data-i={i()}
                  onPointerMove={() => !row.disabled && sel() !== i() && setSel(i())}
                  onPointerDown={(e) => {
                    e.preventDefault();
                    accept(i());
                  }}
                >
                  <Show when={row.icon}>{(ic) => <Icon name={ic()} size={14} />}</Show>
                  <Label text={row.label} hits={row.hits} />
                  <Show when={row.description}>
                    <span class="pl-desc truncate">{row.description}</span>
                  </Show>
                  <span class="grow" />
                  <Show when={row.keys}>
                    {(k) => (
                      <span class="keys">
                        <For each={prettyKeys(k())}>{(p) => <kbd>{p}</kbd>}</For>
                      </span>
                    )}
                  </Show>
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
