/**
 * Values of a stopped program as a tree, and the box for an expression, which
 * knows what can follow. Used by the Debugger window and the breakpoints.
 */
import { createEffect, createSignal, For, type JSX, on, onCleanup, Show } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { Dynamic } from "solid-js/web";
import { laidOut } from "../core/httpText";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { message } from "../core/running";
import {
  asJson,
  PAGE,
  readChildren,
  type Suggestion,
  sayValue,
  session,
  setPeek,
  setValue,
  setWatches,
  shown,
  suggest,
  type Value,
  type Variable,
  watches,
  watchField,
  written,
} from "../editor/debug";
import { copyText } from "../editor/gitActions";
import { Icon } from "../kit/icons";

/** What is inside a value, read when it is opened; long lists come in pages. */
export function Values(props: { of: number; depth: number; place: string; indexed?: number }) {
  const [list, setList] = createStore<Variable[]>([]);
  const [bad, setBad] = createSignal("");
  const paged = () => (props.indexed ?? 0) > PAGE;
  const read = async (more: boolean) => {
    const { of } = props;
    const before = more ? list.length : 0;
    try {
      await readChildren(
        shown(),
        of,
        props.place,
        (got) => {
          if (of !== props.of) return;
          setBad("");
          setList(reconcile([...list.slice(0, before), ...got], { key: "name" }));
        },
        paged() ? before : undefined,
      );
    } catch (e) {
      if (of === props.of) setBad(message(e));
    }
  };
  // The same object is another number at each stop: it is read again.
  createEffect(on([() => props.of, () => session()?.stops], () => void read(false)));
  const left = () => (paged() ? (props.indexed ?? 0) - list.length : 0);
  return (
    <>
      <For each={list}>
        {(v) => (
          <Node v={v} parent={props.of} depth={props.depth} place={`${props.place}/${v.name}`} />
        )}
      </For>
      <Show when={left() > 0 && list.length}>
        <button
          type="button"
          class="row link"
          style={{ "padding-left": `${props.depth * 14 + 26}px` }}
          onClick={() => void read(true)}
        >
          {Math.min(PAGE, left())} more of {left()}
        </button>
      </Show>
      <Show when={bad()}>
        <div class="meta" style={{ "padding-left": `${props.depth * 14 + 26}px` }}>
          {bad()}
        </div>
      </Show>
    </>
  );
}

export const asValue = (name: string, got?: Value | string): Variable =>
  typeof got === "object"
    ? { name, value: got.result, type: got.type, reference: got.reference, expression: name }
    : { name, value: got ?? "", reference: 0 };

/** The words of a value to copy: a text without its quotes, an object as it says itself. */
export const plainText = (v: Variable) => {
  const { kind, text } = sayValue(v);
  return kind === "string" ? v.value.replace(/^"([\s\S]*)"$/, "$1") : text || v.value;
};
export async function copyJson(v: Variable) {
  try {
    const { text, left } = await asJson(v);
    await copyText(
      text,
      left
        ? `the value as JSON, ${left} left out (inside itself, or too deep)`
        : "the value as JSON",
    );
  } catch (e) {
    notify({ kind: "error", text: `${v.name} was not copied: ${message(e)}` });
  }
}
const watchIt = (v: Variable) => setWatches([...new Set([...watches(), v.expression || v.name])]);
/** What can be done with a value, wherever it is shown. */
export function valueMenu(v: Variable, parent: number, edit?: () => void): MenuEntry[] {
  const evaluated = !parent;
  return [
    { label: "Set value…", disabled: !edit, run: () => edit?.() },
    { label: "Copy value", run: () => void copyText(plainText(v), "the value") },
    { label: "Copy as JSON", run: () => void copyJson(v) },
    { label: "Copy name", run: () => void copyText(v.name, "the name") },
    "-",
    {
      label: "Evaluate with it…",
      run: () =>
        setPeek({
          text: v.expression || v.name,
          x: window.innerWidth / 3,
          y: window.innerHeight / 3,
          ask: true,
        }),
    },
    { label: "Add to watches", run: () => watchIt(v) },
    {
      label: "Stop when it is written",
      disabled: evaluated,
      run: () => void watchField(parent, v.name),
    },
    {
      label: "Stop when it is read or written",
      disabled: evaluated,
      run: () => void watchField(parent, v.name, true),
    },
  ];
}

const LONG = 80;
export function Node(props: {
  v: Variable;
  parent: number;
  depth: number;
  place: string;
  /** Not a name in the program: an expression. */
  loose?: boolean;
  bad?: boolean;
  /** Open from the start, or ready for a new value. */
  opened?: boolean;
  edit?: boolean;
  tail?: JSX.Element;
}) {
  const [open, setOpen] = createSignal(!!props.opened);
  const [editing, setEditing] = createSignal(!!props.edit);
  let row!: HTMLDivElement;
  const v = () => props.v;
  const said = () => sayValue(v());
  /** A text is read as a text, not as the characters it is made of. */
  const isText = () => said().kind === "string";
  const opens = () =>
    isText() ? v().value.length > LONG || v().value.includes("\n") : !!v().reference;
  /** The class of an object that does not name it. */
  const type = () => {
    const x = said();
    if (x.type) return x.type;
    return v().reference && !isText() && !props.bad ? (v().type ?? "").replace(/^.*[.$]/, "") : "";
  };
  const fixed = () =>
    !!props.bad ||
    (props.loose && !/^[\w$.[\]]+$/.test(v().name)) ||
    !!v().hint?.attributes?.includes("readOnly");
  const edit = () => {
    if (row.isConnected) return setEditing(true);
    // The card it was asked in is gone meanwhile: it goes on in a panel.
    setPeek({
      text: v().expression || v().name,
      x: window.innerWidth / 3,
      y: window.innerHeight / 3,
      edit: true,
    });
  };
  const set = async (text: string) => {
    setEditing(false);
    if (text === written(v())) return;
    try {
      await setValue(v(), props.parent, text);
    } catch (e) {
      notify({ kind: "error", text: `${v().name} was not changed: ${message(e)}` });
    }
  };
  return (
    <>
      <div
        ref={row}
        class="row debug-value"
        classList={{ changed: v().changed }}
        style={{ "padding-left": `${props.depth * 14 + 8}px` }}
        role="treeitem"
        aria-expanded={opens() ? open() : undefined}
        tabIndex={-1}
        onClick={(e) => {
          if (!(e.target as HTMLElement).closest("button, input")) e.currentTarget.focus();
        }}
        onKeyDown={(e) => {
          if (e.target !== e.currentTarget) return;
          if (e.key === "ArrowRight" && opens()) setOpen(true);
          else if (e.key === "ArrowLeft") setOpen(false);
          else if (e.key === "F2" && !fixed()) setEditing(true);
          else if (e.key === "c" && (e.metaKey || e.ctrlKey) && !window.getSelection()?.toString())
            void copyText(plainText(v()), "the value");
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          e.currentTarget.focus();
          openContextMenu(
            e.clientX,
            e.clientY,
            valueMenu(v(), props.parent, fixed() ? undefined : edit),
          );
        }}
      >
        <button
          type="button"
          class="hier-twisty bare"
          tabIndex={-1}
          aria-label={open() ? "Close" : "Open"}
          disabled={!opens()}
          onClick={() => setOpen(!open())}
        >
          <Show when={opens()}>
            <Icon name="chevron" size={12} class={open() ? "" : "rot"} />
          </Show>
        </button>
        <span class="mono debug-name">{v().name}</span>
        <Show
          when={!editing()}
          fallback={
            <input
              class="input mono grow"
              value={written(v())}
              aria-label={`New value of ${v().name}`}
              ref={(el) => queueMicrotask(() => el.select())}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === "Enter") void set(e.currentTarget.value);
                else if (e.key === "Escape") setEditing(false);
              }}
              onBlur={() => setEditing(false)}
            />
          }
        >
          {/* biome-ignore lint/a11y/noStaticElementInteractions: the menu and F2 do the same */}
          <span
            class={`mono truncate grow debug-said ${said().kind}`}
            classList={{ bad: props.bad }}
            title={[v().type, v().value].filter(Boolean).join("\n")}
            onDblClick={() => !fixed() && setEditing(true)}
          >
            <Show when={type()}>
              <span class="debug-type">{type()}</span>{" "}
            </Show>
            {said().text}
          </span>
          <button
            type="button"
            class="icon-btn"
            tabIndex={-1}
            title="Copy the value"
            aria-label={`Copy the value of ${v().name}`}
            onClick={() => void copyText(plainText(v()), "the value")}
          >
            <Icon name="copy" size={12} />
          </button>
        </Show>
        {props.tail}
      </div>
      <Show when={open() && opens()}>
        <Show
          when={!isText()}
          fallback={<pre class="debug-text mono selectable">{laidOut("", plainText(v()))}</pre>}
        >
          <Values
            of={v().reference}
            depth={props.depth + 1}
            place={props.place}
            indexed={v().indexed ?? 0}
          />
        </Show>
      </Show>
    </>
  );
}

/** ↑ and ↓ between the rows of a tree of values. */
export function treeKeys(e: KeyboardEvent & { currentTarget: HTMLElement }) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>(".debug-value")];
  const at = rows.indexOf(e.target as HTMLElement);
  if (at < 0) return;
  e.preventDefault();
  rows[at + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
}

/** A box for an expression in the language of the program. */
export function Expression(props: {
  label: string;
  place: string;
  value?: string;
  disabled?: boolean;
  /** Enter. `true` clears the box. */
  onEnter?: (text: string, shift: boolean) => boolean | undefined;
  /** When it is left or Enter was pressed, if it changed. */
  onChange?: (text: string) => void;
  /** Earlier ones, for ↑ and ↓. */
  past?: string[];
  /** Takes several lines, with Shift and Enter. */
  lines?: boolean;
  ref?: (el: HTMLInputElement | HTMLTextAreaElement) => void;
}) {
  let box!: HTMLInputElement | HTMLTextAreaElement;
  const [list, setList] = createSignal<Suggestion[]>([]);
  const [at, setAt] = createSignal(-1);
  let asked = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let back = 0;
  onCleanup(() => clearTimeout(timer));
  const close = () => {
    asked++;
    clearTimeout(timer);
    setList([]);
    setAt(-1);
  };
  /** As high as its text. */
  const grow = () => {
    if (!props.lines) return;
    box.style.height = "0";
    box.style.height = `${Math.min(160, box.scrollHeight + 2)}px`;
  };
  const typed = () => {
    back = 0;
    grow();
    clearTimeout(timer);
    const mine = ++asked;
    timer = setTimeout(async () => {
      if (box.selectionStart !== box.value.length) return setList([]);
      const got = await suggest(box.value);
      if (mine !== asked) return;
      setAt(-1);
      setList(got);
    }, 90);
  };
  const take = (s?: Suggestion) => {
    if (!s) return;
    box.value = box.value.replace(/[\w$]*$/, () => s.text);
    close();
    box.focus();
    // Between the brackets of a call.
    if (s.text.endsWith(")") && !s.text.endsWith("()"))
      box.setSelectionRange(box.value.length - 1, box.value.length - 1);
  };
  const left = () => {
    if (box.value.trim() !== (props.value ?? "")) props.onChange?.(box.value.trim());
  };
  const keys = (e: KeyboardEvent) => {
    const n = list().length;
    const move = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (n && move) setAt((at() + move + n + (at() < 0 && move < 0 ? 1 : 0)) % n);
    else if (n && e.key === "Tab") take(list()[Math.max(0, at())]);
    else if (n && e.key === "Escape") close();
    else if (n && e.key === "Enter" && at() >= 0) take(list()[at()]);
    else if (move && props.past?.length && !box.value.includes("\n")) {
      back = Math.min(props.past.length, Math.max(0, back - move));
      box.value = back ? (props.past[props.past.length - back] ?? "") : "";
    } else if (e.key === "Enter" && !(props.lines && e.shiftKey)) {
      const text = box.value.trim();
      close();
      if (text && props.onEnter?.(text, e.shiftKey)) box.value = "";
      left();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const where = () => {
    const r = box.getBoundingClientRect();
    const up = window.innerHeight - r.bottom < 220 && r.top > 220;
    return {
      left: `${r.left}px`,
      "min-width": `${Math.min(r.width, 280)}px`,
      ...(up ? { bottom: `${window.innerHeight - r.top + 3}px` } : { top: `${r.bottom + 3}px` }),
    };
  };
  return (
    <>
      <Dynamic
        component={props.lines ? "textarea" : "input"}
        ref={(el: HTMLInputElement | HTMLTextAreaElement) => {
          box = el;
          props.ref?.(el);
          queueMicrotask(grow);
        }}
        {...(props.lines ? { rows: 1 } : {})}
        class="input mono grow"
        value={props.value ?? ""}
        placeholder={props.place}
        aria-label={props.label}
        aria-autocomplete="list"
        disabled={props.disabled}
        spellcheck={false}
        autocomplete="off"
        onInput={typed}
        onKeyDown={keys}
        onBlur={() => {
          close();
          left();
        }}
      />
      <Show when={list().length}>
        <div class="pop debug-suggest" role="listbox" aria-label="What can follow" style={where()}>
          <For each={list()}>
            {(s, i) => (
              <button
                type="button"
                role="option"
                aria-selected={i() === at()}
                class="menu-item mono"
                classList={{ on: i() === at() }}
                ref={(el) =>
                  createEffect(() => i() === at() && el.scrollIntoView({ block: "nearest" }))
                }
                onMouseDown={(e) => {
                  e.preventDefault();
                  take(s);
                }}
              >
                <span class="truncate">{s.label}</span>
              </button>
            )}
          </For>
        </div>
      </Show>
    </>
  );
}
