/**
 * The strips at the window edges (D-127, D-249): one icon per group of tools.
 * A click shows the tool of the group that was in front last, or folds it;
 * its tools are the tabs of the panel. All tools, also those that are
 * switched off, are behind the button with the dots.
 */
import { createMemo, For, onCleanup, Show } from "solid-js";
import { agentsOpen, showAgents } from "../core/agentPrefs";
import { openSettings } from "../core/commands";
import { dragFrom, dropTarget } from "../core/drag";
import {
  activate,
  canHide,
  type DockPlace,
  moveView,
  shows,
  stackOf,
  toggleStack,
  type ViewInst,
  type Workspace,
} from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { alive, runs } from "../core/running";
import {
  frontOf,
  GROUPS,
  giveIcon,
  groupOf,
  hasOwn,
  moveGroup,
  openTool,
  placeOf,
  strip,
  switchTool,
  type ToolGroup,
  toolsOf,
} from "../core/tools";
import { preview } from "../editor/preview";
import { Icon } from "../kit/icons";
import { problemCount } from "../views/problems";
import { VIEW_TYPES } from "../views/registry";

const icon = (type: string) => VIEW_TYPES[type]?.icon ?? "file";
const title = (type: string) => VIEW_TYPES[type]?.title ?? type;

/** What an icon says of its tools: a number, or a dot. */
function badge(g: ToolGroup): string | null {
  if (g.tools.includes("problems")) {
    const n = problemCount();
    if (n) return n > 99 ? "99+" : String(n);
    return preview() ? "•" : null;
  }
  return g.tools.includes("run") && runs().some(alive) ? "•" : null;
}

export const PLACES: [string, DockPlace][] = [
  ["Left, above", { side: "left", group: "top" }],
  ["Left, below", { side: "left", group: "bottom" }],
  ["Right, above", { side: "right", group: "top" }],
  ["Right, below", { side: "right", group: "bottom" }],
];

/** Every tool by its group: the menu behind the dots, and "Tool windows" of the View menu. */
export const allTools = (): MenuEntry[] => [
  ...GROUPS.map((g) =>
    g.tools.length === 1
      ? { label: g.title, icon: g.icon, run: () => openTool(g.tools[0] ?? "") }
      : {
          label: g.title,
          icon: g.icon,
          items: g.tools.map((t) => ({
            label: title(t),
            icon: icon(t),
            command: t === "terminal" ? undefined : `ui.open.${t}`,
            run: () => openTool(t),
          })),
        },
  ),
  "-",
  { label: "Choose tools…", run: () => openSettings("Tools") },
];

function Tool(props: { group: ToolGroup; ws: Workspace }) {
  const views = () =>
    Object.values(props.ws.views).filter((v) => groupOf(v.type)?.id === props.group.id);
  const inFront = (v: ViewInst) => {
    const s = stackOf(props.ws.layout, v.id);
    return Boolean(s && shows(props.ws, s) && s.active === v.id && canHide(props.ws.layout, s.id));
  };
  const front = () => views().find(inFront);
  const agents = () => props.group.id === "agents";
  const on = () => (agents() ? agentsOpen() : Boolean(front()));
  const click = () => {
    if (agents()) return agentsOpen() ? showAgents(false) : openTool("agents");
    const f = front();
    const s = f && stackOf(props.ws.layout, f.id);
    if (s) return toggleStack(s.id);
    const type = frontOf(props.group);
    const v = views().find((x) => x.type === type);
    if (v) activate(v.id);
    else openTool(type);
  };
  const names = () => toolsOf(props.group).map(title).join(", ");
  const place = () => placeOf(props.group);
  const menu = (e: MouseEvent) => {
    e.preventDefault();
    const own = hasOwn(props.group.id);
    const list = toolsOf(props.group);
    openContextMenu(e.clientX, e.clientY, [
      { label: props.group.title, heading: true },
      ...list.map((t): MenuEntry => ({ label: title(t), icon: icon(t), run: () => openTool(t) })),
      "-",
      {
        label: "Move to",
        items: PLACES.filter(([, p]) => !agents() || p.group === "top").map(([label, p]) => ({
          label,
          checked: p.side === place().side && p.group === place().group,
          run: () => void moveGroup(props.group.id, p),
        })),
      },
      ...(own
        ? [{ label: "Back into its group", run: () => void giveIcon(props.group.id, false) }]
        : list.length > 1
          ? [
              {
                label: "Give an icon of its own",
                items: list.map((t) => ({ label: title(t), run: () => void giveIcon(t, true) })),
              },
            ]
          : []),
      {
        label: "Switch off",
        items: list.map((t) => ({ label: title(t), run: () => void switchTool(t, false) })),
      },
      "-",
      { label: "Choose tools…", run: () => openSettings("Tools") },
    ]);
  };
  return (
    <button
      type="button"
      class="dock-tool"
      classList={{ on: on(), open: views().length > 0 }}
      aria-label={props.group.title}
      aria-pressed={on()}
      title={
        props.group.tools.length > 1 && names() !== props.group.title
          ? `${props.group.title}\n${names()}`
          : props.group.title
      }
      onPointerDown={(e) =>
        dragFrom(e, {
          kind: "view",
          path: `group:${props.group.id}`,
          dir: false,
          name: props.group.title,
        })
      }
      onClick={click}
      onContextMenu={menu}
    >
      <Icon name={props.group.icon} size={20} />
      <Show when={badge(props.group)}>
        {(b) => (
          <span class="dock-badge" classList={{ dot: b() === "•" }}>
            {b() === "•" ? "" : b()}
          </span>
        )}
      </Show>
    </button>
  );
}

export function Dock(props: { side: "left" | "right"; ws: Workspace }) {
  const groups = createMemo(() => strip().filter((g) => placeOf(g).side === props.side));
  /** An icon dropped here moves its group; a tab, the tool with its group. */
  const takes = (half: DockPlace["group"]) => (el: HTMLElement) => {
    const place = { side: props.side, group: half };
    const where = `to the ${props.side}, ${half === "top" ? "above" : "below"}`;
    onCleanup(
      dropTarget(el, {
        kind: "view",
        hint: (d) => `${d.name}: move ${where}`,
        drop: (d) => {
          const v = props.ws.views[d.path];
          const id = d.path.startsWith("group:") ? d.path.slice(6) : v && groupOf(v.type)?.id;
          if (id) void moveGroup(id, place);
          else if (v) moveView(v.id, half === "bottom" ? "bottom" : props.side);
        },
      }),
    );
  };
  const half = (at: DockPlace["group"]) => groups().filter((g) => placeOf(g).group === at);
  return (
    <Show when={groups().length || props.side === "left"}>
      <nav
        class="dock"
        classList={{ right: props.side === "right" }}
        aria-label={`${props.side} tools`}
      >
        <div class="dock-group" ref={takes("top")}>
          <For each={half("top")}>{(g) => <Tool group={g} ws={props.ws} />}</For>
          <Show when={props.side === "left"}>
            <button
              type="button"
              class="dock-tool"
              aria-label="All tools"
              title="All tools"
              aria-haspopup="menu"
              onClick={(e) => {
                const box = e.currentTarget.getBoundingClientRect();
                openContextMenu(box.right + 4, box.top, allTools());
              }}
            >
              <Icon name="more" size={20} />
            </button>
          </Show>
        </div>
        <div class="dock-group" ref={takes("bottom")}>
          <For each={half("bottom")}>{(g) => <Tool group={g} ws={props.ws} />}</For>
        </div>
      </nav>
    </Show>
  );
}
