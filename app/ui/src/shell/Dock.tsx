/**
 * The tool dock (D-127): a slim strip of icons on each window edge, always
 * there, one per tool. A click shows the tool (or folds it when it is already
 * in front); folding a stack never loses the way back. Every registered view
 * type gets an icon, so tools added later appear on their own.
 */
import { createMemo, For, onCleanup, Show } from "solid-js";
import { dragFrom, dropTarget } from "../core/drag";
import {
  activate,
  canHide,
  type DockPlace,
  moveView,
  openView,
  setDockPlace,
  stackOf,
  toggleStack,
  type Workspace,
} from "../core/layout";
import { openContextMenu } from "../core/menu";
import { references } from "../editor/navigate";
import { preview } from "../editor/preview";
import { problems } from "../editor/state";
import { Icon, type IconName } from "../kit/icons";
import { VIEW_TYPES } from "../views/registry";

/** Tools that open in the centre (editors, settings) are not docked. */
const docked = () => Object.entries(VIEW_TYPES).filter(([, t]) => t.home !== "main");

/** A tool's default place follows its home stack; the tray's tools sit low on the left. */
function defaultPlace(home: string): DockPlace {
  if (home === "right") return { side: "right", group: "top" };
  if (home === "bottom") return { side: "left", group: "bottom" };
  return { side: "left", group: "top" };
}

/** The stack a dock place opens its tool in: the lower group opens in the tray. */
const stackFor = (p: DockPlace) => (p.group === "bottom" ? "bottom" : p.side);

/** Counts shown on icons. */
function badge(type: string): string | null {
  if (type === "problems") {
    const n = Object.values(problems).reduce((a, f) => a + f.issues.length, 0);
    return n ? String(n > 99 ? "99+" : n) : null;
  }
  if (type === "references") {
    const n = references()?.items.length ?? 0;
    return n ? String(n > 99 ? "99+" : n) : null;
  }
  if (type === "refactoring") return preview() ? "•" : null;
  return null;
}

function Tool(props: {
  type: string;
  title: string;
  icon: IconName;
  ws: Workspace;
  place: DockPlace;
}) {
  const view = () => Object.values(props.ws.views).find((v) => v.type === props.type);
  /** In front: the active view of a stack that is showing. */
  const shown = () => {
    const v = view();
    if (!v) return false;
    const s = stackOf(props.ws.layout, v.id);
    return Boolean(s && !s.hidden && s.active === v.id);
  };
  const click = () => {
    const v = view();
    if (!v) {
      openView(props.type, { singleton: true, where: stackFor(props.place) });
      return;
    }
    const s = stackOf(props.ws.layout, v.id);
    if (shown() && s && canHide(props.ws.layout, s.id)) toggleStack(s.id);
    else activate(v.id);
  };
  const menu = (e: MouseEvent) => {
    e.preventDefault();
    // Moving the icon moves the tool with it, as in IntelliJ.
    const go = (side: DockPlace["side"], group: DockPlace["group"]) => () => {
      setDockPlace(props.type, { side, group });
      const v = view();
      if (v) moveView(v.id, stackFor({ side, group }));
    };
    const here = (side: string, group: string) =>
      props.place.side === side && props.place.group === group;
    openContextMenu(e.clientX, e.clientY, [
      { label: shown() ? `Hide ${props.title}` : `Show ${props.title}`, run: click },
      "-",
      { label: "Move to left, top", run: go("left", "top"), disabled: here("left", "top") },
      {
        label: "Move to left, bottom",
        run: go("left", "bottom"),
        disabled: here("left", "bottom"),
      },
      { label: "Move to right, top", run: go("right", "top"), disabled: here("right", "top") },
      {
        label: "Move to right, bottom",
        run: go("right", "bottom"),
        disabled: here("right", "bottom"),
      },
    ]);
  };
  return (
    <button
      type="button"
      class="dock-tool"
      classList={{ on: shown(), open: Boolean(view()) }}
      aria-label={props.title}
      aria-pressed={shown()}
      title={props.title}
      onPointerDown={(e) =>
        dragFrom(e, {
          kind: "view",
          path: view()?.id ?? props.type,
          dir: false,
          name: props.title,
        })
      }
      onClick={click}
      onContextMenu={menu}
    >
      <Icon name={props.icon} size={17} />
      <Show when={badge(props.type)}>{(b) => <span class="dock-badge">{b()}</span>}</Show>
    </button>
  );
}

export function Dock(props: { side: "left" | "right"; ws: Workspace }) {
  const tools = createMemo(() =>
    docked()
      .map(([type, t]) => ({
        type,
        t,
        place: props.ws.dock?.[type] ?? defaultPlace(t.home),
      }))
      .filter((x) => x.place.side === props.side),
  );
  /** A tool dropped here moves its icon and itself; a file only itself. */
  const takes = (group: DockPlace["group"]) => (el: HTMLElement) => {
    const place = { side: props.side, group };
    const where = group === "bottom" ? "to the bottom" : `to the ${props.side}`;
    onCleanup(
      dropTarget(el, {
        kind: "view",
        hint: (d) => `${d.name}: move ${where}`,
        drop: (d) => {
          const v = props.ws.views[d.path];
          const type = v?.type ?? d.path;
          if (VIEW_TYPES[type]?.home !== "main") setDockPlace(type, place);
          if (v) moveView(v.id, stackFor(place));
        },
      }),
    );
  };
  const group = (g: DockPlace["group"]) => tools().filter((x) => x.place.group === g);
  return (
    <Show when={tools().length}>
      <nav
        class="dock"
        classList={{ right: props.side === "right" }}
        aria-label={`${props.side} tools`}
      >
        <div class="dock-group" ref={takes("top")}>
          <For each={group("top")}>
            {(x) => (
              <Tool type={x.type} title={x.t.title} icon={x.t.icon} ws={props.ws} place={x.place} />
            )}
          </For>
        </div>
        <div class="dock-group" ref={takes("bottom")}>
          <For each={group("bottom")}>
            {(x) => (
              <Tool type={x.type} title={x.t.title} icon={x.t.icon} ws={props.ws} place={x.place} />
            )}
          </For>
        </div>
      </nav>
    </Show>
  );
}
