/** Renders an arrangement: splits, gutters and stacks. Knows nothing about views. */

import { createEffect, createSignal, For, type JSX, Show, Suspense } from "solid-js";
import { Dynamic } from "solid-js/web";
import { runCommand } from "../core/commands";
import {
  activate,
  BASE_STACKS,
  closeView,
  dragging,
  focusStack,
  type LayoutNode,
  moveView,
  resize,
  type SplitNode,
  type StackNode,
  setDragging,
  setLens,
  splitView,
  stacks,
  type Workspace,
} from "../core/layout";
import { openContextMenu } from "../core/menu";
import { dirtyFiles, goneFiles } from "../editor/state";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { VIEW_TYPES, viewTitle } from "../views/registry";
import { tabMenu } from "./tabMenu";

const fileOfView = (v: { type: string; props?: Record<string, string> }) =>
  v.type === "editor" && v.props?.root
    ? `${v.props.root.replace(/[\\/]+$/, "")}/${v.props.path}`
    : "";
const dirtyOf = (v: { type: string; props?: Record<string, string> }) =>
  Boolean(dirtyFiles[fileOfView(v)]);
const goneOf = (v: { type: string; props?: Record<string, string> }) =>
  Boolean(goneFiles[fileOfView(v)]);

/** Open a menu upward when it would run past the bottom of the window. */
export function fitMenu(el: HTMLElement) {
  requestAnimationFrame(() => {
    const r = el.getBoundingClientRect();
    if (r.bottom > window.innerHeight - 4) el.classList.add("up");
    if (r.left < 4) el.classList.add("right");
  });
}

const DOCK_NAME: Record<string, string> = {
  left: "left",
  main: "main",
  right: "right",
  bottom: "tray",
};

export function visible(n: LayoutNode): boolean {
  if (n.kind === "split") return n.children.some(visible);
  const isBase = (BASE_STACKS as readonly string[]).includes(n.id);
  if (dragging()) return isBase || n.views.length > 0;
  // The centre is always there: empty, it shows what to do next.
  if (n.id === "main") return !n.hidden;
  return !n.hidden && n.views.length > 0;
}

export function NodeView(props: { node: LayoutNode; ws: Workspace }): JSX.Element {
  return (
    <Show
      when={props.node.kind === "split"}
      fallback={<StackView stack={props.node as StackNode} ws={props.ws} />}
    >
      <SplitView split={props.node as SplitNode} ws={props.ws} />
    </Show>
  );
}

function SplitView(props: { split: SplitNode; ws: Workspace }) {
  const shown = () =>
    props.split.children
      .map((_, i) => i)
      .filter((i) => {
        const c = props.split.children[i];
        return c !== undefined && visible(c);
      });
  const flexOf = (i: number) => {
    const ids = shown();
    const anyFill = ids.some((j) => props.split.sizes[j] == null);
    const size = props.split.sizes[i];
    if (size == null || (!anyFill && i === ids[ids.length - 1])) return "1 1 0";
    return `0 0 ${size}px`;
  };
  return (
    <div class={`split dir-${props.split.dir}`}>
      <For each={shown()}>
        {(i, k) => (
          <>
            <Show when={k() > 0}>
              <Gutter split={props.split} a={shown()[k() - 1] ?? 0} b={i} />
            </Show>
            <div class="cell" style={{ flex: flexOf(i) }}>
              <NodeView node={props.split.children[i] as LayoutNode} ws={props.ws} />
            </div>
          </>
        )}
      </For>
    </div>
  );
}

function Gutter(props: { split: SplitNode; a: number; b: number }) {
  let last = 0;
  const row = () => props.split.dir === "row";
  const down = (e: PointerEvent) => {
    last = row() ? e.clientX : e.clientY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };
  const move = (e: PointerEvent) => {
    if (!(e.currentTarget as HTMLElement).hasPointerCapture(e.pointerId)) return;
    const now = row() ? e.clientX : e.clientY;
    resize(props.split.id, props.a, props.b, now - last);
    last = now;
  };
  return <div class={`gutter dir-${props.split.dir}`} onPointerDown={down} onPointerMove={move} />;
}

export function StackView(props: { stack: StackNode; ws: Workspace }) {
  const [menu, setMenu] = createSignal(false);
  const [over, setOver] = createSignal(false);
  const focused = () => props.ws.focus === props.stack.id;
  const active = () => (props.stack.active ? props.ws.views[props.stack.active] : undefined);
  const drop = (e: DragEvent) => {
    e.preventDefault();
    const id = dragging();
    setOver(false);
    setDragging(null);
    if (id) moveView(id, props.stack.id);
  };
  const act = (fn: () => void) => () => {
    setMenu(false);
    fn();
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: a stack is a drop target and focus region, its tabs are the controls
    <section
      class="stack"
      data-stack={props.stack.id}
      classList={{ focused: focused(), over: over(), ghost: props.stack.views.length === 0 }}
      onPointerDown={() => focusStack(props.stack.id)}
      onDragOver={(e) => {
        e.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={drop}
    >
      <Show
        when={props.stack.views.length > 0}
        fallback={
          props.stack.id === "main" && !dragging() ? (
            <EmptyCentre />
          ) : (
            <div class="dropzone">
              <Icon name="dock" size={18} />
              Dock {DOCK_NAME[props.stack.id] ?? "here"}
            </div>
          )
        }
      >
        <header class="tabbar">
          <div
            class="tabs"
            role="tablist"
            ref={(el) => {
              // The wheel scrolls tabs sideways (VS Code); the active tab stays in view.
              el.addEventListener(
                "wheel",
                (e) => {
                  if (Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
                  e.preventDefault();
                  el.scrollLeft += e.deltaY;
                },
                { passive: false },
              );
              createEffect(() => {
                void props.stack.active;
                queueMicrotask(() =>
                  el
                    .querySelector<HTMLElement>(".tab.on")
                    ?.scrollIntoView({ block: "nearest", inline: "nearest" }),
                );
              });
            }}
          >
            <For each={props.stack.views}>
              {(id) => {
                const v = () => props.ws.views[id];
                return (
                  <Show when={v()}>
                    {(view) => (
                      <div
                        class="tab"
                        classList={{ on: props.stack.active === id }}
                        role="tab"
                        aria-selected={props.stack.active === id}
                        tabIndex={props.stack.active === id ? 0 : -1}
                        draggable={true}
                        onDragStart={(e) => {
                          e.dataTransfer?.setData("text/plain", id);
                          setDragging(id);
                        }}
                        onDragEnd={() => setDragging(null)}
                        onClick={() => activate(id)}
                        onKeyDown={(e) => {
                          const list = props.stack.views;
                          const at = list.indexOf(id);
                          const go = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
                          if (e.key === "Enter") activate(id);
                          else if (go) {
                            e.preventDefault();
                            const to = list[(at + go + list.length) % list.length];
                            if (to) {
                              activate(to);
                              queueMicrotask(() =>
                                (
                                  e.currentTarget.parentElement?.querySelector(
                                    ".tab.on",
                                  ) as HTMLElement | null
                                )?.focus(),
                              );
                            }
                          }
                        }}
                        onAuxClick={(e) => e.button === 1 && closeView(id)}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          openContextMenu(e.clientX, e.clientY, tabMenu(props.ws, props.stack, id));
                        }}
                        title={
                          view().type === "editor" && view().props?.root
                            ? `${view().props?.root?.replace(/[\\/]+$/, "")}/${view().props?.path}`
                            : undefined
                        }
                      >
                        <Icon name={VIEW_TYPES[view().type]?.icon ?? "file"} size={14} />
                        <span class="truncate" classList={{ "tab-gone": goneOf(view()) }}>
                          {viewTitle(view())}
                        </span>
                        <button
                          type="button"
                          class="tab-x"
                          classList={{ dirty: dirtyOf(view()) }}
                          aria-label="Close"
                          onClick={(e) => {
                            e.stopPropagation();
                            closeView(id);
                          }}
                        >
                          <Icon name="close" size={12} />
                        </button>
                      </div>
                    )}
                  </Show>
                );
              }}
            </For>
          </div>
          <div class="tabbar-actions">
            <For each={(active() && VIEW_TYPES[active()?.type ?? ""]?.actions) || []}>
              {(a) => (
                <button
                  type="button"
                  class="icon-btn"
                  aria-label={a.label}
                  title={a.label}
                  onClick={() => runCommand(a.command)}
                >
                  <Icon name={a.icon} size={15} />
                </button>
              )}
            </For>
            <button
              type="button"
              class="icon-btn"
              aria-label="Stack actions"
              onClick={() => setMenu(!menu())}
            >
              <Icon name="more" size={16} />
            </button>
            <Show when={menu() && active()}>
              {(v) => (
                <>
                  <div class="scrim" onPointerDown={() => setMenu(false)} />
                  <div class="menu pop" role="menu" ref={fitMenu}>
                    <div class="section-label menu-label">Move “{viewTitle(v())}” to</div>
                    <For each={["main", "left", "right", "bottom"]}>
                      {(to) => (
                        <button
                          type="button"
                          class="menu-item"
                          disabled={to === props.stack.id}
                          onClick={act(() => moveView(v().id, to))}
                        >
                          {to === "main"
                            ? "Main (centre)"
                            : to === "bottom"
                              ? "Tray (bottom)"
                              : to[0]?.toUpperCase() + to.slice(1)}
                        </button>
                      )}
                    </For>
                    <hr />
                    <button
                      type="button"
                      class="menu-item"
                      onClick={act(() => splitView(v().id, "row"))}
                    >
                      Split right
                    </button>
                    <button
                      type="button"
                      class="menu-item"
                      onClick={act(() => splitView(v().id, "col"))}
                    >
                      Split down
                    </button>
                    <button
                      type="button"
                      class="menu-item"
                      onClick={act(() => {
                        activate(v().id);
                        setLens(true);
                      })}
                    >
                      Open in Lens
                    </button>
                    <hr />
                    <button
                      type="button"
                      class="menu-item danger"
                      onClick={act(() => closeView(v().id))}
                    >
                      Close
                    </button>
                  </div>
                </>
              )}
            </Show>
          </div>
        </header>
        <div class="stack-body">
          <Suspense fallback={<div class="loading" />}>
            <Show when={active()} keyed>
              {(v) => <Dynamic component={VIEW_TYPES[v.type]?.component} view={v} ws={props.ws} />}
            </Show>
          </Suspense>
        </div>
      </Show>
    </section>
  );
}

const START = [
  { label: "Go to file", id: "ui.palette.files" },
  { label: "Search everything", id: "ui.palette.open" },
  { label: "Show all commands", id: "ui.palette.commands" },
  { label: "Show or hide the files", id: "ui.stack.left.toggle" },
];

/** What the centre shows with nothing open: the next steps and their keys. */
function EmptyCentre() {
  return (
    <div class="empty-centre">
      <For each={START}>
        {(s) => (
          <button type="button" class="empty-row" onClick={() => runCommand(s.id)}>
            <span>{s.label}</span>
            <Keys command={s.id} />
          </button>
        )}
      </For>
    </div>
  );
}

/** Lens: the focused view, plus only the views it declares as related. */
export function LensView(props: { ws: Workspace }) {
  const main = () => {
    const s = stacks(props.ws.layout).find((x) => x.id === props.ws.focus);
    return s?.active ? props.ws.views[s.active] : undefined;
  };
  const related = () => {
    const m = main();
    const types = m ? (VIEW_TYPES[m.type]?.related ?? []) : [];
    return Object.values(props.ws.views).filter((v) => types.includes(v.type) && v.id !== m?.id);
  };
  return (
    <div class="lens">
      <div class="lens-bar">
        <Icon name="lens" size={14} />
        <span class="strong">Lens</span>
        <span class="grow truncate">
          {main() ? viewTitle(main() as NonNullable<ReturnType<typeof main>>) : ""}
        </span>
        <button type="button" class="btn ghost sm" onClick={() => setLens(false)}>
          Show full arrangement <kbd>Esc</kbd>
        </button>
      </div>
      <div class="split dir-row">
        <Show when={main()} keyed>
          {(v) => (
            <div class="cell" style={{ flex: "1 1 0" }}>
              <section class="stack focused">
                <div class="stack-body">
                  <Suspense>
                    <Dynamic component={VIEW_TYPES[v.type]?.component} view={v} ws={props.ws} />
                  </Suspense>
                </div>
              </section>
            </div>
          )}
        </Show>
        <For each={related()}>
          {(v) => (
            <>
              <div class="gutter dir-row" />
              <div class="cell lens-side" style={{ flex: "0 0 300px" }}>
                <section class="stack">
                  <div class="stack-body">
                    <Suspense>
                      <Dynamic component={VIEW_TYPES[v.type]?.component} view={v} ws={props.ws} />
                    </Suspense>
                  </div>
                </section>
              </div>
            </>
          )}
        </For>
      </div>
    </div>
  );
}

/** Phone: the same arrangement, one stack at a time, switched from a bottom bar. */
export function PhoneShell(props: { ws: Workspace }) {
  const list = () => stacks(props.ws.layout).filter((s) => s.views.length > 0 || s.id === "main");
  const current = () => list().find((s) => s.id === props.ws.focus) ?? list()[0];
  return (
    <div class="phone">
      <div class="phone-stage">
        <Show when={current()} keyed>
          {(s) => <StackView stack={s} ws={props.ws} />}
        </Show>
      </div>
      <nav class="phone-nav" aria-label="Stacks">
        <For each={list()}>
          {(s) => {
            const v = () => (s.active ? props.ws.views[s.active] : undefined);
            const label = () => {
              const view = v();
              return view ? viewTitle(view) : s.id;
            };
            return (
              <button
                type="button"
                class="phone-tab"
                classList={{ on: current()?.id === s.id }}
                aria-label={label()}
                title={label()}
                onClick={() => focusStack(s.id)}
              >
                <Icon name={VIEW_TYPES[v()?.type ?? ""]?.icon ?? "file"} size={18} />
              </button>
            );
          }}
        </For>
      </nav>
    </div>
  );
}
