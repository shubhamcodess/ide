/** Renders an arrangement: splits, gutters and stacks. Knows nothing about views. */

import {
  createEffect,
  createSignal,
  For,
  type JSX,
  lazy,
  onCleanup,
  Show,
  Suspense,
} from "solid-js";
import { Dynamic } from "solid-js/web";
import { agentsOpen, centreAway, hideFiles, showAgents } from "../core/agentPrefs";
import { runCommand } from "../core/commands";
import { dragFrom, dropTarget, type Over } from "../core/drag";
import {
  activate,
  canHide,
  closeTab,
  closeView,
  filling,
  fillWindow,
  focusStack,
  type LayoutNode,
  moveView,
  openView,
  pinView,
  placed,
  resize,
  type SplitNode,
  type StackNode,
  setLens,
  shutCentre,
  splitView,
  stackOf,
  stacks,
  toggleStack,
  type ViewInst,
  type Workspace,
} from "../core/layout";
import { logOfView } from "../core/logOf";
import { openContextMenu } from "../core/menu";
import { holds, orgHere } from "../core/places";
import {
  groupOf,
  isOn,
  isOpen,
  moveGroup,
  openTool,
  placeOf,
  strip,
  toolsOf,
  wasFront,
} from "../core/tools";
import { areaOfFile } from "../editor/areas";
import { isLibrary } from "../editor/library";
import { dirtyFiles, goneFiles } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { noPicking } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { fileKind } from "../views/fileKinds";
import { VIEW_TYPES, viewTitle } from "../views/registry";
import { AddWays } from "./PlaceSheet";
import { folderOf, splitName, tabLabel } from "./tabLabel";
import { stackMenu, tabMenu } from "./tabMenu";

const fileOfView = (v: { type: string; props?: Record<string, string> }) =>
  v.type === "editor" && v.props?.root
    ? `${v.props.root.replace(/[\\/]+$/, "")}/${v.props.path}`
    : "";
const dirtyOf = (v: { type: string; props?: Record<string, string> }) =>
  Boolean(dirtyFiles[fileOfView(v)]);
const goneOf = (v: { type: string; props?: Record<string, string> }) =>
  Boolean(goneFiles[fileOfView(v)]);

/** Says in words what the tab shows by its look. */
function tabTitle(v: ViewInst): string | undefined {
  const l = tabLabel(v);
  if (!l) return undefined;
  if (l.against) return `${l.file}\nComparison (${l.against}), read only`;
  const state = goneOf(v)
    ? "Deleted from disk"
    : l.readOnly
      ? "Library source, read only"
      : dirtyOf(v)
        ? "Not saved yet"
        : "";
  return state ? `${l.file}\n${state}` : l.file;
}

/** A tab's icon and name: a file, a read-only source or a comparison, never to be mixed up. */
function TabName(props: { view: ViewInst; ws: Workspace; stack: StackNode }) {
  const label = () => tabLabel(props.view);
  const icon = () => {
    const l = label();
    if (l?.against) return "compare";
    if (l?.readOnly) return "lock";
    return VIEW_TYPES[props.view.type]?.icon ?? "file";
  };
  const parts = () => splitName(label()?.name ?? "");
  const folder = () => {
    const file = label()?.file;
    if (!file) return "";
    const open = props.stack.views.flatMap((id) => {
      const v = props.ws.views[id];
      return (v && tabLabel(v)?.file) || [];
    });
    return folderOf(file, open);
  };
  return (
    <>
      <Show when={icon() === "file" && label()?.file} fallback={<Icon name={icon()} size={15} />}>
        {(f) => <FileIcon kind={fileKind(f())} />}
      </Show>
      <Show when={label()} fallback={<span class="truncate">{viewTitle(props.view)}</span>}>
        {(l) => (
          <>
            <span
              class="tab-name"
              classList={{ "tab-gone": goneOf(props.view), long: (label()?.name.length ?? 0) > 26 }}
            >
              <Show when={parts()[0]}>
                <span class="tab-start">{parts()[0]}</span>
              </Show>
              <span>{parts()[1]}</span>
            </span>
            <Show when={folder()}>
              <span class="tab-folder truncate">{folder()}</span>
            </Show>
            <Show when={l().against}>
              <span class="tab-against truncate">{l().against}</span>
            </Show>
          </>
        )}
      </Show>
    </>
  );
}

const DOCK_NAME: Record<string, string> = {
  left: "to the left",
  main: "to the middle",
  right: "to the right",
  bottom: "to the bottom",
};

/** What letting a view go would do: a place between tabs, this pane, or a new half of it. */
interface Spot {
  part: "tabs" | "all" | "right" | "down";
  index?: number;
  /** Where the mark between two tabs stands. */
  left?: number;
}
const EDGE = 0.24;
function spotAt(el: HTMLElement, at: Over, stack: StackNode): Spot {
  const box = el.getBoundingClientRect();
  const bar = el.querySelector(".tabbar")?.getBoundingClientRect();
  if (bar && at.y < bar.bottom) {
    const tabs = [...el.querySelectorAll(".tab")].map((t) => t.getBoundingClientRect());
    const i = tabs.findIndex((t) => at.x < t.left + t.width / 2);
    const index = i < 0 ? tabs.length : i;
    const x = i < 0 ? (tabs.at(-1)?.right ?? box.left) : (tabs[i]?.left ?? box.left);
    return { part: "tabs", index, left: x - box.left };
  }
  // Half of a pane needs something for the other half, and only the middle has the room.
  const others = stack.views.some((v) => v !== at.d.path);
  if (others && !["left", "right", "bottom"].includes(stack.id)) {
    if (at.x > box.right - box.width * EDGE) return { part: "right" };
    if (at.y > box.bottom - box.height * EDGE) return { part: "down" };
  }
  return { part: "all" };
}

export function visible(n: LayoutNode, ws: Workspace): boolean {
  if (n.kind === "split") return n.children.some((c) => visible(c, ws));
  if (!placed(ws, n)) return false;
  // The centre is there: empty, it shows what to do next. Beside the agents a tool can stand alone.
  if (!canHide(ws.layout, n.id) && holds()?.kind !== "empty" && centreAway(ws)) return false;
  return n.id === "main" || n.views.length > 0;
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

/** How many panes stand side by side (or one below the other) in this part. */
function across(n: LayoutNode, ws: Workspace, dir: "row" | "col"): number {
  if (n.kind !== "split") return 1;
  const all = n.children.filter((c) => visible(c, ws)).map((c) => across(c, ws, dir));
  return Math.max(1, n.dir === dir ? all.reduce((a, b) => a + b, 0) : Math.max(...all, 1));
}

function SplitView(props: { split: SplitNode; ws: Workspace }) {
  const shown = () =>
    props.split.children
      .map((_, i) => i)
      .filter((i) => {
        const c = props.split.children[i];
        return c !== undefined && visible(c, props.ws);
      });
  const flexOf = (i: number) => {
    const ids = shown();
    const anyFill = ids.some((j) => props.split.sizes[j] == null);
    const size = props.split.sizes[i];
    if (size == null || (!anyFill && i === ids[ids.length - 1])) return "1 1 0";
    // Its size as far as there is room: it gives way before anything leaves the window.
    return `0 1 ${size}px`;
  };
  /** The least a part gets: enough for its panes, and never more than its share of the room. */
  const leastOf = (i: number): JSX.CSSProperties => {
    const { dir } = props.split;
    const n = (j: number) => across(props.split.children[j] as LayoutNode, props.ws, dir);
    const share = (100 * n(i)) / shown().reduce((sum, j) => sum + n(j), 0);
    const least = `min(${n(i)} * var(${dir === "row" ? "--min-stack" : "--min-row"}), ${share}%)`;
    return dir === "row" ? { "min-width": least } : { "min-height": least };
  };
  return (
    <div class={`split dir-${props.split.dir}`}>
      <For each={shown()}>
        {(i, k) => (
          <>
            <Show when={k() > 0}>
              <Gutter split={props.split} a={shown()[k() - 1] ?? 0} b={i} />
            </Show>
            <div class="cell" style={{ flex: flexOf(i), ...leastOf(i) }}>
              <NodeView node={props.split.children[i] as LayoutNode} ws={props.ws} />
            </div>
          </>
        )}
      </For>
    </div>
  );
}

function Gutter(props: { split: SplitNode; a: number; b: number }) {
  let from = 0;
  /** As they are on screen, which can be less than what was wished. */
  let was = { a: 0, b: 0 };
  const row = () => props.split.dir === "row";
  const sizeOf = (el: Element | null) => {
    const r = el?.getBoundingClientRect();
    return Math.round((row() ? r?.width : r?.height) ?? 0);
  };
  const down = (e: PointerEvent) => {
    const el = e.currentTarget as HTMLElement;
    from = row() ? e.clientX : e.clientY;
    was = { a: sizeOf(el.previousElementSibling), b: sizeOf(el.nextElementSibling) };
    el.setPointerCapture(e.pointerId);
  };
  const move = (e: PointerEvent) => {
    if (!(e.currentTarget as HTMLElement).hasPointerCapture(e.pointerId)) return;
    const now = row() ? e.clientX : e.clientY;
    resize(props.split.id, props.a, props.b, was, now - from);
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: an edge to drag, no place for the keyboard
    <div
      class={`gutter dir-${props.split.dir}`}
      onMouseDown={noPicking}
      onPointerDown={down}
      onPointerMove={move}
    />
  );
}

export function StackView(props: { stack: StackNode; ws: Workspace }) {
  const [spot, setSpot] = createSignal<Spot | null>(null);
  const focused = () => props.ws.focus === props.stack.id;
  const active = () => (props.stack.active ? props.ws.views[props.stack.active] : undefined);
  /** A panel at the side or below shows one group of tools at a time (core/tools.ts). */
  const group = () => {
    const v = active();
    return v && canHide(props.ws.layout, props.stack.id) ? groupOf(v.type) : undefined;
  };
  createEffect(() => {
    const v = active();
    if (v && group()) wasFront(v.type);
  });
  const tabs = () => {
    const g = group();
    const all = props.stack.views;
    return g ? all.filter((id) => groupOf(props.ws.views[id]?.type ?? "")?.id === g.id) : all;
  };
  /** The group's tools that are not open; one that was moved elsewhere is not here. */
  const more = () => {
    const g = group();
    if (!g) return [];
    return toolsOf(g).filter((t) => !isOpen(t));
  };
  const takes = (el: HTMLElement) =>
    onCleanup(
      dropTarget(el, {
        kind: "view",
        hint: (d, _, at) => {
          if (d.path.startsWith("group:") && !["left", "right", "bottom"].includes(props.stack.id))
            return null;
          const s = spotAt(el, at, props.stack);
          if (s.part === "right" || s.part === "down")
            return `${d.name}: split ${s.part === "right" ? "to the right" : "below"}`;
          const here = stackOf(props.ws.layout, d.path)?.id === props.stack.id;
          return here && s.part === "all"
            ? null
            : `${d.name}: ${here ? "put here" : `move ${DOCK_NAME[props.stack.id] ?? "here"}`}`;
        },
        over: (at) => setSpot(at && spotAt(el, at, props.stack)),
        drop: (d, _, at) => {
          // An icon of the strip: its group, which has its place at the edges.
          if (d.path.startsWith("group:")) {
            const id = d.path.slice(6);
            const to = props.stack.id;
            if (to === "left" || to === "right") void moveGroup(id, { side: to, group: "top" });
            else if (to === "bottom") {
              const g = strip().find((x) => x.id === id);
              void moveGroup(id, { side: g ? placeOf(g).side : "left", group: "bottom" });
            }
            return;
          }
          const s = spotAt(el, at, props.stack);
          const id = stackOf(props.ws.layout, d.path) ? d.path : undefined;
          if (!id) openView(d.path, { singleton: true, where: props.stack.id });
          else moveView(id, props.stack.id, s.index);
          const v = id ?? Object.values(props.ws.views).find((x) => x.type === d.path)?.id;
          if (v && (s.part === "right" || s.part === "down"))
            splitView(v, s.part === "right" ? "row" : "col");
        },
      }),
    );

  return (
    <section
      class="stack"
      data-stack={props.stack.id}
      ref={takes}
      classList={{ focused: focused() }}
      onPointerDown={() => focusStack(props.stack.id)}
    >
      <Show when={spot()}>
        {(s) => (
          <div
            class={`drop-spot ${s().part}`}
            style={s().left === undefined ? undefined : { left: `${s().left}px` }}
          />
        )}
      </Show>
      <Show when={props.stack.views.length > 0} fallback={<EmptyCentre />}>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: the same is a command with a key */}
        <header
          class="tabbar"
          onDblClick={(e) => {
            const on = (e.target as Element).closest("button");
            if (!on || on.classList.contains("tool-tab")) fillWindow(props.stack.id);
          }}
        >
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
            <For each={tabs()}>
              {(id) => {
                const v = () => props.ws.views[id];
                return (
                  <Show when={v()}>
                    {(view) => (
                      <div
                        class="tab"
                        classList={{
                          on: props.stack.active === id,
                          unsaved: dirtyOf(view()),
                          against: Boolean(tabLabel(view())?.against),
                          "in-test": areaOfTab(view()) === "test",
                          "in-build": /build|excluded/.test(areaOfTab(view()) ?? ""),
                        }}
                        role="tab"
                        aria-selected={props.stack.active === id}
                        tabIndex={props.stack.active === id ? 0 : -1}
                        onPointerDown={(e) => {
                          if ((e.target as Element).closest(".tab-x")) return;
                          dragFrom(e, {
                            kind: "view",
                            path: id,
                            dir: false,
                            name: viewTitle(view()),
                            file: fileOfView(view()) || undefined,
                            log: logOfView(view()),
                          });
                        }}
                        onClick={() => activate(id)}
                        onKeyDown={(e) => {
                          const list = tabs();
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
                        onAuxClick={(e) => e.button === 1 && closeTab(id)}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          openContextMenu(e.clientX, e.clientY, tabMenu(props.ws, props.stack, id));
                        }}
                        title={tabTitle(view())}
                      >
                        <TabName view={view()} ws={props.ws} stack={props.stack} />
                        <Show
                          when={!group() || view().pinned || !VIEW_TYPES[view().type]?.singleton}
                        >
                          <button
                            type="button"
                            class="tab-x"
                            classList={{ dirty: dirtyOf(view()), pinned: view().pinned }}
                            aria-label={
                              view().pinned
                                ? "Unpin"
                                : dirtyOf(view())
                                  ? "Close (not saved)"
                                  : "Close"
                            }
                            title={view().pinned ? "Pinned: click to unpin" : undefined}
                            onClick={(e) => {
                              e.stopPropagation();
                              if (view().pinned) pinView(id, false);
                              else closeView(id);
                            }}
                          >
                            <Icon name={view().pinned ? "pin" : "close"} size={12} />
                          </button>
                        </Show>
                      </div>
                    )}
                  </Show>
                );
              }}
            </For>
            <For each={more()}>
              {(type) => (
                <button
                  type="button"
                  class="tab tool-tab"
                  title={VIEW_TYPES[type]?.title}
                  aria-label={VIEW_TYPES[type]?.title}
                  onClick={() => openTool(type)}
                >
                  <Icon name={VIEW_TYPES[type]?.icon ?? "file"} size={15} />
                  <span class="tool-tab-name">{VIEW_TYPES[type]?.title}</span>
                </button>
              )}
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
                  <Icon name={a.icon} size={16} />
                </button>
              )}
            </For>
            <button
              type="button"
              class="icon-btn"
              aria-label="Stack actions"
              title="Move, split or close this view"
              onClick={(e) => {
                const v = active();
                const box = e.currentTarget.getBoundingClientRect();
                if (v) openContextMenu(box.left, box.bottom + 2, stackMenu(props.stack, v));
              }}
            >
              <Icon name="more" size={16} />
            </button>
            <Show when={filling(props.ws)}>
              <button
                type="button"
                class="icon-btn"
                aria-label="Share the window again"
                title="Share the window again (double-click a tab)"
                onClick={() => fillWindow(props.stack.id)}
              >
                <Icon name="shrink" size={16} />
              </button>
            </Show>
            <Show when={props.ws.shut && agentsOpen() && canHide(props.ws.layout, props.stack.id)}>
              <button
                type="button"
                class="icon-btn"
                aria-label="Show the open files"
                title="Show the open files again"
                onClick={() => shutCentre(false)}
              >
                <Icon name="expand" size={16} />
              </button>
            </Show>
            <Show when={canHide(props.ws.layout, props.stack.id)}>
              <button
                type="button"
                class="icon-btn"
                aria-label="Hide this panel"
                title="Hide this panel (its icon at the side brings it back)"
                onClick={() => toggleStack(props.stack.id)}
              >
                <Icon name="minimize" size={16} />
              </button>
            </Show>
            <Show when={agentsOpen() && !canHide(props.ws.layout, props.stack.id)}>
              <button
                type="button"
                class="icon-btn"
                aria-label="Hide the open files"
                title="Hide the open files (the tabs stay; opening a file brings them back)"
                onClick={hideFiles}
              >
                <Icon name="minimize" size={16} />
              </button>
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

/** Tests and build output have the colour they have in the tree. */
const areaOfTab = (v: { type: string; props?: Record<string, string> }) =>
  v.type === "editor" && v.props?.path && !isLibrary(v.props.root ?? "")
    ? areaOfFile(v.props.root ?? "", v.props.path)
    : undefined;

/** What the centre shows with nothing open: the next steps and their keys. */
function EmptyCentre() {
  // An organisation without projects: the next step is the first of them.
  return (
    <Show when={holds()?.kind === "empty" && orgHere()} fallback={<NextSteps />}>
      {(o) => (
        <div class="welcome-page">
          <div class="welcome-col">
            <h2 class="home-title">Add the first project to {o().name}</h2>
            <AddWays org={o()} />
          </div>
        </div>
      )}
    </Show>
  );
}

function NextSteps() {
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

const Agents = lazy(async () => ({ default: (await import("../views/agents")).Agents }));

/** Phone: the same arrangement, one stack at a time, switched from a bottom bar. */
export function PhoneShell(props: { ws: Workspace }) {
  const list = () => stacks(props.ws.layout).filter((s) => s.views.length > 0 || s.id === "main");
  const current = () => list().find((s) => s.id === props.ws.focus) ?? list()[0];
  return (
    <div class="phone">
      <div class="phone-stage">
        <Show
          when={!agentsOpen()}
          fallback={
            <Suspense>
              <Agents phone />
            </Suspense>
          }
        >
          <Show when={current()} keyed>
            {(s) => <StackView stack={s} ws={props.ws} />}
          </Show>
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
                classList={{ on: !agentsOpen() && current()?.id === s.id }}
                aria-label={label()}
                title={label()}
                onClick={() => {
                  showAgents(false);
                  focusStack(s.id);
                }}
              >
                <Icon name={VIEW_TYPES[v()?.type ?? ""]?.icon ?? "file"} size={18} />
              </button>
            );
          }}
        </For>
        <Show when={isOn("agents")}>
          <button
            type="button"
            class="phone-tab"
            classList={{ on: agentsOpen() }}
            aria-label="Agents"
            title="Agents"
            onClick={() => showAgents(true)}
          >
            <Icon name="agent" size={18} />
          </button>
        </Show>
      </nav>
    </div>
  );
}
