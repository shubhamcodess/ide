/**
 * Every breakpoint in one list with what it does beside it, and the same form
 * as a small window over the code for one of them.
 */
import { createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { contextMenu, openContextMenu } from "../core/menu";
import { repoName } from "../core/running";
import {
  type Breakpoint,
  breakEdit,
  breakpoints,
  changeBreakpoint,
  exceptions,
  muted,
  removeAllBreakpoints,
  setAfter,
  setBreakEdit,
  setExceptions,
  setMuted,
  toggleBreakpoint,
} from "../editor/debug";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Expression } from "./debugValues";

interface Place {
  file: string;
  b: Breakpoint;
}
const all = (): Place[] =>
  Object.entries(breakpoints).flatMap(([file, l]) => l.map((b) => ({ file, b })));
const nameOf = (file: string) => file.split("/").pop() ?? file;
const titleOf = (p: Place) => `${nameOf(p.file)}:${p.b.line}`;

/** What it does besides stopping, in words. */
export function sayBreakpoint(b: Breakpoint, after?: string): string {
  return [
    b.condition && `when ${b.condition}`,
    b.hits && `from hit ${b.hits}`,
    after && `after ${after}`,
    b.log && `says ${b.log}`,
    b.once && "once",
  ]
    .filter(Boolean)
    .join(", ");
}
const afterOf = (b: Breakpoint) => {
  const other = b.after && all().find((x) => x.b.id === b.after);
  return other ? titleOf(other) : undefined;
};

/** What one breakpoint does. Every change holds at once. */
function BreakForm(props: { file: string; line: number }) {
  const b = () => breakpoints[props.file]?.find((x) => x.line === props.line);
  const change = (c: Partial<Breakpoint>) => changeBreakpoint(props.file, props.line, c);
  const others = () => all().filter((x) => !(x.file === props.file && x.b.line === props.line));
  return (
    <Show when={b()}>
      {(x) => (
        <div class="break-form">
          <label class="break-check">
            <input type="checkbox" checked={x().on} onChange={() => change({ on: !x().on })} />{" "}
            Switched on
          </label>
          <span class="break-label">Only when</span>
          <Expression
            label="Only when"
            place="total > 100"
            value={x().condition ?? ""}
            onChange={(t) => change({ condition: t || undefined })}
          />
          <span class="break-label">From hit</span>
          <input
            class="input mono"
            inputmode="numeric"
            aria-label="From hit"
            placeholder="1"
            value={x().hits ?? ""}
            onInput={(e) => {
              e.currentTarget.value = e.currentTarget.value.replace(/\D/g, "");
            }}
            onChange={(e) => change({ hits: e.currentTarget.value || undefined })}
          />
          <span class="break-label">Only after</span>
          <Select
            label="Only after"
            value={x().after ?? ""}
            empty="Any time"
            options={[
              { value: "", label: "Any time" },
              ...others().map((o) => ({ value: o.b.id ?? titleOf(o), label: titleOf(o) })),
            ]}
            onChange={(v) => {
              const o = others().find((y) => (y.b.id ?? titleOf(y)) === v);
              setAfter(props.file, props.line, o && { file: o.file, line: o.b.line });
            }}
          />
          <span class="break-label">Say, do not stop</span>
          <Expression
            label="Say, do not stop"
            place="total is {total}"
            value={x().log ?? ""}
            onChange={(t) => change({ log: t || undefined })}
          />
          <label class="break-check">
            <input
              type="checkbox"
              checked={!!x().once}
              onChange={() => change({ once: !x().once || undefined })}
            />{" "}
            Remove it once it stopped
          </label>
        </div>
      )}
    </Show>
  );
}

function ExceptionForm() {
  const flip = (k: "caught" | "uncaught") =>
    setExceptions({ ...exceptions(), [k]: !exceptions()[k] });
  return (
    <div class="break-form">
      <label class="break-check">
        <input type="checkbox" checked={exceptions().uncaught} onChange={() => flip("uncaught")} />{" "}
        Stops when one is thrown that nobody catches
      </label>
      <label class="break-check">
        <input type="checkbox" checked={exceptions().caught} onChange={() => flip("caught")} />{" "}
        Stops when one is thrown that is caught
      </label>
      <span class="break-label">Only these</span>
      <input
        class="input mono"
        value={exceptions().classes.join(", ")}
        placeholder="Every one. Or: java.lang.IllegalStateException"
        aria-label="Only these exception classes"
        spellcheck={false}
        onChange={(e) =>
          setExceptions({
            ...exceptions(),
            classes: e.currentTarget.value.split(/[\s,]+/).filter(Boolean),
          })
        }
      />
    </div>
  );
}

export function Breakpoints() {
  const [at, setAt] = createSignal("");
  const files = createMemo(() => Object.entries(breakpoints));
  const chosen = createMemo(() => all().find((p) => titleOf(p) + p.file === at()));
  const menu = (e: MouseEvent, p: Place) => {
    e.preventDefault();
    openContextMenu(e.clientX, e.clientY, [
      {
        label: p.b.on ? "Switch off" : "Switch on",
        run: () => changeBreakpoint(p.file, p.b.line, { on: !p.b.on }),
      },
      { label: "Remove", run: () => toggleBreakpoint(p.file, p.b.line) },
      "-",
      { label: "Remove all breakpoints", danger: true, run: removeAllBreakpoints },
    ]);
  };
  return (
    <div class="debug-body">
      <div class="debug-frames debug-breaks scroll" role="listbox" aria-label="Breakpoints">
        <div class="row" classList={{ on: !chosen() }}>
          <input
            type="checkbox"
            aria-label="Stop at exceptions"
            checked={exceptions().caught || exceptions().uncaught}
            onChange={(e) =>
              setExceptions({ ...exceptions(), caught: false, uncaught: e.currentTarget.checked })
            }
          />
          <button type="button" class="bare truncate grow" onClick={() => setAt("")}>
            Exceptions{" "}
            <span class="meta">
              {[
                exceptions().uncaught && "not caught",
                exceptions().caught && "caught",
                ...exceptions().classes.map((c) => c.replace(/^.*\./, "")),
              ]
                .filter(Boolean)
                .join(", ")}
            </span>
          </button>
        </div>
        <For each={files()}>
          {([file, list]) => (
            <>
              <div class="section-label truncate" title={file}>
                {nameOf(file)} <span class="meta">{repoName(relative(file)?.root ?? "")}</span>
              </div>
              <For each={list}>
                {(b) => {
                  const key = () => titleOf({ file, b }) + file;
                  return (
                    // biome-ignore lint/a11y/noStaticElementInteractions: its buttons do the same
                    <div
                      class="row break-row"
                      classList={{ on: at() === key(), fg3: !b.on || muted() }}
                      onContextMenu={(e) => menu(e, { file, b })}
                    >
                      <input
                        type="checkbox"
                        checked={b.on}
                        aria-label={`Breakpoint at line ${b.line}`}
                        onChange={() => changeBreakpoint(file, b.line, { on: !b.on })}
                      />
                      <button
                        type="button"
                        class="bare truncate grow"
                        title="Show it in the code"
                        onClick={() => {
                          setAt(key());
                          const r = relative(file);
                          if (r) goTo(r.root, r.path, b.line);
                        }}
                      >
                        Line {b.line} <span class="meta">{sayBreakpoint(b, afterOf(b))}</span>
                      </button>
                      <button
                        type="button"
                        class="icon-btn"
                        aria-label="Remove"
                        title="Remove"
                        onClick={() => toggleBreakpoint(file, b.line)}
                      >
                        <Icon name="close" size={12} />
                      </button>
                    </div>
                  );
                }}
              </For>
            </>
          )}
        </For>
        <Show when={!files().length}>
          <div class="view-empty">No breakpoints. Click beside a line number to add one.</div>
        </Show>
      </div>
      <div class="debug-values scroll">
        <Show when={muted()}>
          <div class="row">
            <span class="grow">All breakpoints are switched off.</span>
            <button type="button" class="btn ghost sm" onClick={() => setMuted(false)}>
              Switch on
            </button>
          </div>
        </Show>
        <Show when={chosen()} fallback={<ExceptionForm />}>
          {(p) => <BreakForm file={p().file} line={p().b.line} />}
        </Show>
      </div>
    </div>
  );
}

/** The form over the code, where the breakpoint is. */
export function BreakPanel() {
  return (
    <Show when={breakEdit()} keyed>
      {(p) => {
        let box!: HTMLDivElement;
        const close = () => {
          // A box that is being typed in says what it holds when it is left.
          if (box.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
          setBreakEdit(null);
        };
        onMount(() => {
          const r = box.getBoundingClientRect();
          box.style.left = `${Math.max(8, Math.min(p.x, window.innerWidth - r.width - 8))}px`;
          box.style.top = `${p.y + r.height > window.innerHeight - 8 ? Math.max(8, p.y - r.height - 24) : p.y}px`;
          box.querySelector<HTMLInputElement>("input.input")?.focus();
          const press = (e: MouseEvent) => {
            if (!contextMenu() && !box.contains(e.target as globalThis.Node)) close();
          };
          const key = (e: KeyboardEvent) => {
            if (e.key !== "Escape" || contextMenu() || box.querySelector(".debug-suggest")) return;
            e.preventDefault();
            e.stopPropagation();
            close();
          };
          window.addEventListener("mousedown", press, true);
          window.addEventListener("keydown", key, true);
          onCleanup(() => {
            window.removeEventListener("mousedown", press, true);
            window.removeEventListener("keydown", key, true);
          });
        });
        return (
          <div class="pop break-panel" role="dialog" aria-label="Breakpoint" ref={box}>
            <div class="break-head">
              <span class="grow truncate">
                {nameOf(p.file)}:{p.line}
              </span>
              <button
                type="button"
                class="icon-btn"
                title="Remove this breakpoint"
                aria-label="Remove this breakpoint"
                onClick={() => {
                  toggleBreakpoint(p.file, p.line);
                  close();
                }}
              >
                <Icon name="trash" size={13} />
              </button>
            </div>
            <BreakForm file={p.file} line={p.line} />
          </div>
        );
      }}
    </Show>
  );
}
