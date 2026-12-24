/**
 * A value over the code: what it holds as a tree, and a box in which any
 * expression can be evaluated. Opened from a value beside the code, with ⌥ and
 * a click on a name, or by the command; a smaller one shows on hover.
 */
import { createEffect, createSignal, on, onCleanup, onMount, Show } from "solid-js";
import { render } from "solid-js/web";
import { contextMenu } from "../core/menu";
import {
  evaluated,
  harmless,
  nameHere,
  type Peek,
  peek,
  session,
  setPeek,
  setWatches,
  stopTick,
  type Value,
  type Variable,
  watches,
  whyNot,
} from "../editor/debug";
import { Icon } from "../kit/icons";
import { asValue, Expression, Node, treeKeys } from "./debugValues";

const asked: string[] = [];

/** The value of a name of the frame, or what an expression came to. */
function Held(props: {
  text: string;
  got: { of: string; value: Value | string } | null;
  edit?: boolean;
}) {
  const named = () => {
    stopTick();
    return nameHere(props.text);
  };
  const own = () => (props.got?.of === props.text ? props.got : null);
  return (
    <Show
      when={named()}
      fallback={
        <Show when={own()}>
          {(g) => (
            <Node
              v={asValue(g().of, g().value)}
              bad={typeof g().value === "string"}
              parent={0}
              depth={0}
              place={`peek/${g().of}`}
              loose
              opened
              edit={props.edit}
            />
          )}
        </Show>
      }
    >
      {(n) => (
        <Node
          v={n().v as Variable}
          parent={n().parent}
          depth={0}
          place={`peek/${props.text}`}
          opened
          edit={props.edit}
        />
      )}
    </Show>
  );
}

export function ValuePanel() {
  return (
    <Show when={peek()} keyed>
      {(p) => <Panel p={p} />}
    </Show>
  );
}

function Panel(props: { p: Peek }) {
  let box!: HTMLDivElement;
  let tree!: HTMLDivElement;
  const [text, setText] = createSignal(props.p.text);
  const [got, setGot] = createSignal<{ of: string; value: Value | string } | null>(null);
  const [busy, setBusy] = createSignal(false);
  const close = () => setPeek(null);
  const run = async (q: string) => {
    setText(q);
    setGot(null);
    if (asked.at(-1) !== q) asked.push(q);
    if (nameHere(q)) return;
    setBusy(true);
    const value = await evaluated(q).catch(whyNot);
    setBusy(false);
    if (text() === q) setGot({ of: q, value });
  };
  // What was evaluated at an earlier stop is no longer true; a plain name goes along.
  createEffect(
    on(
      () => session()?.stops,
      () => setGot(null),
      { defer: true },
    ),
  );
  createEffect(() => session()?.state !== "stopped" && close());
  onMount(() => {
    const { p } = props;
    const r = box.getBoundingClientRect();
    box.style.left = `${Math.max(8, Math.min(p.x, window.innerWidth - r.width - 8))}px`;
    const below = window.innerHeight - p.y;
    if (below < 260 && p.y > below) box.style.bottom = `${window.innerHeight - p.y + 26}px`;
    else box.style.top = `${p.y}px`;
    box.style.maxHeight = `${Math.max(below, p.y) - 40}px`;
    if (p.text && (p.run || harmless(p.text))) void run(p.text);
    if (!p.ask && !p.edit)
      queueMicrotask(() => tree.querySelector<HTMLElement>("[role=treeitem]")?.focus());
    const press = (e: MouseEvent) => {
      if (!contextMenu() && !box.contains(e.target as globalThis.Node)) close();
    };
    const key = (e: KeyboardEvent) => {
      if (
        e.key !== "Escape" ||
        contextMenu() ||
        box.querySelector(".debug-suggest, .debug-value input")
      )
        return;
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
  const watched = () => watches().includes(text());
  return (
    <div class="pop value-panel" role="dialog" aria-label="Evaluate" ref={box}>
      <div class="debug-ask">
        <Expression
          label="Evaluate"
          place="Evaluate an expression"
          value={props.p.text}
          lines
          past={asked}
          onEnter={(q) => {
            void run(q);
            return false;
          }}
          ref={(el) =>
            props.p.ask &&
            queueMicrotask(() => {
              el.focus();
              el.select();
            })
          }
        />
        <button
          type="button"
          class="icon-btn"
          classList={{ on: watched() }}
          disabled={!text()}
          aria-pressed={watched()}
          title={watched() ? "Stop watching it" : "Watch it in the Debugger window"}
          aria-label="Watch it"
          onClick={() =>
            setWatches(watched() ? watches().filter((w) => w !== text()) : [...watches(), text()])
          }
        >
          <Icon name="pin" size={13} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Close  Esc"
          aria-label="Close"
          onClick={close}
        >
          <Icon name="close" size={13} />
        </button>
      </div>
      <div class="value-tree scroll" role="tree" tabIndex={-1} ref={tree} onKeyDown={treeKeys}>
        <Held text={text()} got={got()} edit={props.p.edit} />
        <Show when={busy()}>
          <div class="value-note meta">Evaluating…</div>
        </Show>
        <Show when={!busy() && !got() && !nameHere(text())}>
          <div class="value-note meta">
            Enter evaluates it where the program stands, ⇧Enter starts a new line. It may call and
            change things.
          </div>
        </Show>
      </div>
    </div>
  );
}

/** The same tree in a card of the editor, for the name under the pointer. */
export function showHeld(dom: HTMLElement, text: string, value: Value | null): () => void {
  return render(
    () => (
      <div class="value-tree scroll" role="tree" tabIndex={-1} onKeyDown={treeKeys}>
        <Held text={text} got={value && { of: text, value }} />
      </div>
    ),
    dom,
  );
}
