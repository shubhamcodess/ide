/**
 * The layout model: views, stacks and arrangements (ADR-0032).
 *
 * - A View is any content (file, terminal, agent session…). It only shows state;
 *   moving or hiding it never stops the work behind it.
 * - A Stack is a tabbed container. Left, main, right and bottom are all stacks;
 *   any view can live in any stack.
 * - An Arrangement is a tree of splits and stacks kept as data, per workspace.
 *
 * Everything that changes the layout is a function here, called by commands.
 */
import { batch, createSignal } from "solid-js";
import { createStore, produce } from "solid-js/store";

export type Size = number | null; // px, or null = take the rest
export interface StackNode {
  kind: "stack";
  id: string;
  views: string[];
  active: string | null;
  hidden?: boolean;
}
export interface SplitNode {
  kind: "split";
  id: string;
  dir: "row" | "col";
  children: LayoutNode[];
  sizes: Size[];
}
export type LayoutNode = StackNode | SplitNode;

export interface ViewInst {
  id: string;
  type: string;
  props?: Record<string, string>;
  /** It stays when the others are closed, and stands before them. */
  pinned?: boolean;
}
/** A tab that was closed, and where it was. */
export interface Closed {
  type: string;
  props: Record<string, string>;
  stack: string;
  index: number;
  pinned?: boolean;
}
export interface Project {
  id: string;
  name: string;
  branch: string;
  dirty: number;
}
export interface Workspace {
  id: string;
  name: string;
  projects: Project[];
  activeProject: string;
  views: Record<string, ViewInst>;
  layout: LayoutNode;
  focus: string; // stack id
  lens: boolean;
  /** The panel that fills the window for now (`fillWindow`). */
  full?: string;
  /** The panels that went so that the centre fills the window. */
  away?: string[];
  /** The open files were put away beside the agents; what is opened brings them back. */
  shut?: boolean;
  /** Folder on disk this workspace is opened on (absent for the samples). */
  root?: string;
  /** The daemon's workspace it shows (repositories from the catalog); none for a plain folder. */
  space?: string;
  /** The workspace it was opened from, to go back to (a review). */
  from?: string;
  /** Tabs closed lately, the last one at the end. */
  closed?: Closed[];
}

/** An icon's place: which edge, and the upper or lower half of it. */
export interface DockPlace {
  side: "left" | "right";
  group: "top" | "bottom";
}

/** Stacks every arrangement keeps, even when empty (they are the dock targets). */
export const BASE_STACKS = ["left", "main", "right", "bottom"] as const;
const KEY = "ui.workspaces.v2";

function load(): { workspaces: Workspace[]; active: string } {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) {
      const was = JSON.parse(raw) as { workspaces: Workspace[]; active: string };
      // The keymap was a view of its own once; it is a part of Settings now.
      for (const w of was.workspaces)
        for (const v of Object.values(w.views)) {
          if (v.type === "keymap") Object.assign(v, { type: "settings", title: "Settings" });
          // The agents were a tool in a panel and have a place of the window now;
          // Ask Git is a part of their conversation.
          if (v.type !== "agents" && v.type !== "gitask") continue;
          detach(w, v.id);
          delete w.views[v.id];
        }
      return was;
    }
  } catch {
    // A broken saved layout falls back to the defaults (layouts are rebuildable).
  }
  return { workspaces: [], active: "" };
}

const [state, setState] = createStore(load());

export { state };

/** The active workspace; undefined until a folder is opened. */
export const ws = (): Workspace | undefined =>
  state.workspaces.find((w) => w.id === state.active) ?? state.workspaces[0];

/** Whether a path is in the open folder. */
export const inFolder = (path: string) => {
  const root = ws()?.root;
  return !!root && (path === root || path.startsWith(`${root}/`) || path.startsWith(`${root}\\`));
};

let saveTimer: ReturnType<typeof setTimeout> | undefined;
function update(fn: (w: Workspace) => void) {
  const id = state.active;
  setState(
    "workspaces",
    (w) => w.id === id,
    produce((w) => fn(w)),
  );
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => localStorage.setItem(KEY, JSON.stringify(state)), 250);
}

export const uid = () => Math.random().toString(36).slice(2, 9);

export function stacks(n: LayoutNode): StackNode[] {
  return n.kind === "stack" ? [n] : n.children.flatMap(stacks);
}
export function findStack(n: LayoutNode, id: string): StackNode | undefined {
  return stacks(n).find((s) => s.id === id);
}
export function stackOf(n: LayoutNode, viewId: string): StackNode | undefined {
  return stacks(n).find((s) => s.views.includes(viewId));
}
function parentOf(n: LayoutNode, id: string): SplitNode | undefined {
  if (n.kind === "stack") return undefined;
  for (const c of n.children) {
    if (c.id === id) return n;
    const p = parentOf(c, id);
    if (p) return p;
  }
  return undefined;
}

/** The side a stack belongs to: itself and what was split off it, never the centre. */
export function areaOf(n: LayoutNode, id: string): StackNode[] {
  let at: LayoutNode | undefined = findStack(n, id);
  while (at) {
    const up = parentOf(n, at.id);
    if (!up || findStack(up, "main")) return stacks(at);
    at = up;
  }
  return [];
}

/** Left, right and bottom can be put away; the centre stays. */
export const canHide = (n: LayoutNode, id: string) =>
  areaOf(n, id).some((s) => ["left", "right", "bottom"].includes(s.id));

/** The stacks that have the window to themselves; none when all share it. */
export function filling(w: Workspace): StackNode[] | undefined {
  if (!w.full) return undefined;
  const area = areaOf(w.layout, w.full).filter((s) => !s.hidden && s.views.length > 0);
  return area.length ? area : undefined;
}
/**
 * The code and the tools are folded away, and the agents have the room
 * (core/agentPrefs.ts). They keep their state; whatever is opened brings them back.
 */
const [folded, foldWork] = createSignal(false);

export { folded, foldWork };

/** Whether a stack has a place: not put away, and no other fills the window. */
export function placed(w: Workspace, s: StackNode): boolean {
  if (s.hidden) return false;
  const full = filling(w);
  return !full || full.some((x) => x.id === s.id);
}
/** Whether it can be seen now. */
export const shows = (w: Workspace, s: StackNode) => !folded() && placed(w, s);
/** Something in this stack is to be seen: another one gives the window back. */
function show(w: Workspace, id: string) {
  if (w.full && !areaOf(w.layout, w.full).some((s) => s.id === id)) w.full = undefined;
  // With a panel back the centre no longer fills the window: nothing to bring back.
  if (canHide(w.layout, id)) w.away = undefined;
  else w.shut = undefined;
  foldWork(false);
}

/** The tools that stand there now, in the panels at the sides and below. */
export const panels = (w: Workspace): StackNode[] =>
  stacks(w.layout).filter((s) => s.views.length > 0 && placed(w, s) && canHide(w.layout, s.id));

/** Puts the open files away, or brings them back; their tabs stay (core/agentPrefs.ts). */
export function shutCentre(on: boolean) {
  if (!!ws()?.shut !== on)
    update((w) => {
      w.shut = on || undefined;
    });
}
/** Without a panel there is nothing the files would make room for. */
function unshut(w: Workspace) {
  if (w.shut && !panels(w).length) w.shut = undefined;
}

/**
 * Gives the window to one place, or shares it again: a panel covers all the
 * rest, the centre sends the panels away and brings the same ones back.
 */
export function fillWindow(id = ws()?.focus ?? "main") {
  update((w) => {
    if (canHide(w.layout, id)) {
      const same = filling(w)?.some((s) => s.id === id);
      w.full = same ? undefined : id;
      w.focus = id;
      return;
    }
    const sides = stacks(w.layout).filter((s) => canHide(w.layout, s.id));
    const open = sides.filter((s) => !s.hidden && s.views.length > 0);
    if (open.length) {
      w.away = open.map((s) => s.id);
      for (const s of open) s.hidden = true;
    } else {
      // Only what this sent away; what one closed oneself stays closed.
      for (const s of sides) if (w.away?.includes(s.id)) s.hidden = false;
      w.away = undefined;
    }
    w.full = undefined;
    w.focus = id;
  });
}

/** Told by core/tools.ts, which knows the groups: where a tool opens, and which share a panel. */
export const placing: {
  stack: (type: string) => string | undefined;
  together: (a: string, b: string) => boolean;
} = { stack: () => undefined, together: () => true };

/** Drop empty extra stacks and splits left with one child. Base stacks stay. */
function prune(n: LayoutNode): LayoutNode {
  if (n.kind === "stack") return n;
  const keep: LayoutNode[] = [];
  const sizes: Size[] = [];
  n.children.forEach((c, i) => {
    const p = prune(c);
    const emptyExtra =
      p.kind === "stack" &&
      p.views.length === 0 &&
      !(BASE_STACKS as readonly string[]).includes(p.id);
    if (!emptyExtra) {
      keep.push(p);
      sizes.push(n.sizes[i] ?? null);
    }
  });
  if (keep.length === 1 && keep[0]) return keep[0];
  n.children = keep;
  n.sizes = sizes.some((s) => s === null) ? sizes : [...sizes.slice(0, -1), null];
  return n;
}

function detach(w: Workspace, viewId: string) {
  const from = stackOf(w.layout, viewId);
  if (!from) return;
  const i = from.views.indexOf(viewId);
  from.views.splice(i, 1);
  if (from.active === viewId) from.active = from.views[Math.min(i, from.views.length - 1)] ?? null;
}

export function activate(viewId: string) {
  update((w) => {
    const s = stackOf(w.layout, viewId);
    if (!s) return;
    s.active = viewId;
    for (const x of areaOf(w.layout, s.id)) x.hidden = false;
    show(w, s.id);
    w.focus = s.id;
  });
}

export function focusStack(id: string) {
  if (ws()?.focus !== id)
    update((w) => {
      w.focus = id;
    });
}

export function moveView(viewId: string, toStack: string, index?: number) {
  update((w) => {
    const to = findStack(w.layout, toStack);
    if (!to) return;
    const was = to.views.indexOf(viewId);
    detach(w, viewId);
    // Moved within its own row, the places after it have shifted by one.
    const at = index !== undefined && was >= 0 && was < index ? index - 1 : index;
    to.views.splice(at ?? to.views.length, 0, viewId);
    // Pinned ones stay before the others, wherever it was let go.
    to.views = [
      ...to.views.filter((id) => w.views[id]?.pinned),
      ...to.views.filter((id) => !w.views[id]?.pinned),
    ];
    to.active = viewId;
    to.hidden = false;
    show(w, to.id);
    w.focus = to.id;
    w.layout = prune(w.layout);
  });
}

const CLOSED = 25;
/** The tab closed last is there again, where it was; false when there is none. */
export function reopenClosed(): boolean {
  const last = ws()?.closed?.at(-1);
  if (!last) return false;
  update((w) => {
    w.closed = (w.closed ?? []).slice(0, -1);
  });
  const w = ws();
  const there = () =>
    Object.values(ws()?.views ?? {}).find(
      (v) => v.type === last.type && JSON.stringify(v.props) === JSON.stringify(last.props),
    );
  // Opened another way meanwhile: the one before it is meant.
  if (there()) return reopenClosed();
  openView(last.type, {
    props: last.props,
    where: w && findStack(w.layout, last.stack) ? last.stack : "main",
  });
  const now = there();
  if (now) moveView(now.id, stackOf((ws() as Workspace).layout, now.id)?.id ?? "main", last.index);
  if (now && last.pinned) pinView(now.id, true);
  return true;
}

/** Pinned tabs stand first in their row, in the order they were pinned. */
export function pinView(viewId: string, on: boolean) {
  update((w) => {
    const v = w.views[viewId];
    const s = stackOf(w.layout, viewId);
    if (!v || !s) return;
    v.pinned = on || undefined;
    const others = s.views.filter((id) => id !== viewId);
    const at = others.filter((id) => w.views[id]?.pinned).length;
    s.views = [...others.slice(0, at), viewId, ...others.slice(at)];
  });
}

/** Closes a tab by hand; a pinned one stays, that is what it was pinned for. */
export function closeTab(viewId: string) {
  if (!ws()?.views[viewId]?.pinned) closeView(viewId);
}

/** Called when a view of a type is closed for good (a terminal ends its shell). */
export const closeHooks = new Map<string, (v: ViewInst) => void>();

/** Sets props of an open view (a terminal remembers its shell). */
export function setViewProps(viewId: string, props: Record<string, string>) {
  update((w) => {
    const v = w.views[viewId];
    if (v) v.props = { ...(v.props ?? {}), ...props };
  });
}

export function closeView(viewId: string) {
  const v = ws()?.views[viewId];
  if (v) closeHooks.get(v.type)?.(v);
  update((w) => {
    const from = stackOf(w.layout, viewId);
    // A shell ended with its tab: it does not come back.
    if (v?.props?.path && from && v.type !== "terminal")
      w.closed = [
        ...(w.closed ?? []),
        {
          type: v.type,
          props: { ...v.props },
          stack: from.id,
          index: from.views.indexOf(viewId),
          pinned: v.pinned,
        },
      ].slice(-CLOSED);
    const front = from?.active === viewId;
    detach(w, viewId);
    // The panel of a group stays with its tools; after the last of them it folds.
    if (v && from?.active && front && canHide(w.layout, from.id)) {
      const next = from.views.find((x) => placing.together(v.type, w.views[x]?.type ?? ""));
      if (next) from.active = next;
      else {
        from.hidden = true;
        w.full = undefined;
        unshut(w);
        if (w.focus === from.id) w.focus = "main";
      }
    }
    delete w.views[viewId];
    w.layout = prune(w.layout);
  });
}

/** Open a view, or bring it forward if a matching one is already open. */
export function openView(
  type: string,
  opts: { props?: Record<string, string>; where?: string; singleton?: boolean } = {},
) {
  const w = ws();
  if (!w) return;
  const match = Object.values(w.views).find(
    (v) =>
      v.type === type &&
      (opts.singleton ||
        (opts.props?.number !== undefined &&
          v.props?.number === opts.props.number &&
          v.props?.root === opts.props.root) ||
        (opts.props?.path !== undefined &&
          v.props?.path === opts.props.path &&
          v.props?.root === opts.props.root &&
          // One file has many comparisons: only the same one comes forward.
          (type !== "diff" ||
            ["mode", "rev", "base", "ref", "now"].every((k) => v.props?.[k] === opts.props?.[k])))),
  );
  if (match) {
    // An open view comes forward where it is; the user may have moved it on purpose.
    if (opts.singleton && opts.props)
      update((d) => {
        const v = d.views[match.id];
        if (v) v.props = opts.props;
      });
    activate(match.id);
    return;
  }
  const id = uid();
  // Its group may have been moved; the middle is always meant.
  const where = opts.where === "main" ? "main" : (placing.stack(type) ?? opts.where ?? "main");
  update((d) => {
    d.views[id] = { id, type, props: opts.props };
    const to = findStack(d.layout, where) ?? findStack(d.layout, "main");
    if (!to) return;
    to.views.push(id);
    to.active = id;
    to.hidden = false;
    show(d, to.id);
    d.focus = to.id;
  });
}

/** Split the stack holding a view and move the view into the new half. */
export function splitView(viewId: string, dir: "row" | "col") {
  update((w) => {
    const from = stackOf(w.layout, viewId);
    if (!from || from.views.length < 2) return;
    detach(w, viewId);
    const fresh: StackNode = { kind: "stack", id: `s-${uid()}`, views: [viewId], active: viewId };
    const pair: SplitNode = {
      kind: "split",
      id: `p-${uid()}`,
      dir,
      children: [{ ...from, views: [...from.views] }, fresh],
      sizes: [null, null],
    };
    const parent = parentOf(w.layout, from.id);
    if (!parent) w.layout = pair;
    else parent.children[parent.children.findIndex((c) => c.id === from.id)] = pair;
    w.focus = fresh.id;
  });
}

/** The kind of view that is in front at a side, also while it is folded. */
export function frontIn(id: string): string | undefined {
  const w = ws();
  const s = w ? areaOf(w.layout, id).find((x) => x.active) : undefined;
  return s?.active ? w?.views[s.active]?.type : undefined;
}

/** Folds a side to make room, or brings it back; what one works in stays where it is. */
export function tuck(id: string, away: boolean): boolean {
  const w = ws();
  const area = w ? areaOf(w.layout, id) : [];
  if (!area.some((s) => s.views.length > 0 && !!s.hidden !== away)) return false;
  update((d) => {
    for (const s of areaOf(d.layout, id)) s.hidden = away;
    if (!away) d.away = undefined;
    unshut(d);
    if (away && area.some((s) => s.id === d.focus)) d.focus = "main";
  });
  return true;
}

export function toggleStack(id: string) {
  update((w) => {
    const area = areaOf(w.layout, id);
    const hide = area.some((s) => shows(w, s) && s.views.length > 0);
    w.full = undefined;
    for (const s of area) s.hidden = hide;
    if (!hide) show(w, id);
    unshut(w);
    if (hide && area.some((s) => s.id === w.focus)) w.focus = "main";
  });
}

const NARROW = 200;
const LOW = 90;
/**
 * Drag a gutter between visible children a and b of a split. `was` is how large
 * they were on screen as it began: one grows by what the other gives, no more.
 */
export function resize(
  splitId: string,
  a: number,
  b: number,
  was: { a: number; b: number },
  deltaPx: number,
) {
  update((w) => {
    const find = (n: LayoutNode): SplitNode | undefined =>
      n.kind === "stack" ? undefined : n.id === splitId ? n : n.children.map(find).find(Boolean);
    const s = find(w.layout);
    if (!s) return;
    const least = Math.min(s.dir === "row" ? NARROW : LOW, was.a, was.b);
    const by = Math.max(least - was.a, Math.min(was.b - least, deltaPx));
    if (s.sizes[a] != null) s.sizes[a] = was.a + by;
    if (s.sizes[b] != null) s.sizes[b] = was.b - by;
  });
}

export function setLens(on?: boolean) {
  update((w) => {
    w.lens = on ?? !w.lens;
  });
}

/** What goes along with the folder, changed in one step with it: from which to which. */
export const goesAlong = new Set<(was: string, now: string) => void>();
function moving(change: () => void) {
  batch(() => {
    const was = ws()?.root ?? "";
    change();
    const now = ws()?.root ?? "";
    if (now !== was) for (const f of goesAlong) f(was, now);
  });
}
export function switchWorkspace(id: string) {
  moving(() => setState("active", id));
  localStorage.setItem(KEY, JSON.stringify(state));
}

/** Left side views, centre views; right and bottom start empty (dock targets). */
function defaultArrangement(left: string[], main: string[]): LayoutNode {
  const st = (id: string, views: string[]): StackNode => ({
    kind: "stack",
    id,
    views,
    active: views[0] ?? null,
  });
  return {
    kind: "split",
    id: "root",
    dir: "row",
    sizes: [260, null],
    children: [
      st("left", left),
      {
        kind: "split",
        id: "center",
        dir: "col",
        sizes: [null, 220],
        children: [
          {
            kind: "split",
            id: "upper",
            dir: "row",
            sizes: [null, 340],
            children: [st("main", main), st("right", [])],
          },
          st("bottom", []),
        ],
      },
    ],
  };
}

/** Open a folder as its own workspace (or switch to it if it is open). */
export function openFolder(root: string, named?: { name: string; space?: string; from?: string }) {
  const clean = root.replace(/[\\/]+$/, "");
  const found = state.workspaces.find((w) => w.root === clean);
  if (found) {
    if (named?.from && named.from !== found.id)
      setState("workspaces", (w) => w.id === found.id, "from", named.from);
    switchWorkspace(found.id);
    return;
  }
  const name = named?.name ?? (clean.split(/[\\/]/).pop() || clean);
  const files: ViewInst = { id: uid(), type: "files" };
  const w: Workspace = {
    id: `ws-${uid()}`,
    name,
    root: clean,
    space: named?.space,
    from: named?.from,
    projects: [{ id: name, name, branch: "", dirty: 0 }],
    activeProject: name,
    views: { [files.id]: files },
    focus: "left",
    lens: false,
    layout: defaultArrangement([files.id], []),
  };
  setState("workspaces", (list) => [...list, w]);
  switchWorkspace(w.id);
}

export function setProject(id: string) {
  update((w) => {
    w.activeProject = id;
  });
}

/** Put the current workspace back to the default arrangement, keeping its open views. */
export function resetLayout() {
  update((w) => {
    const all = stacks(w.layout).flatMap((st) => st.views);
    const side = all.filter((id) => w.views[id]?.type === "files");
    const rest = all.filter((id) => !side.includes(id));
    w.layout = defaultArrangement(side, rest);
    w.focus = "main";
    w.lens = false;
    w.full = undefined;
  });
}

/** Close a workspace (its files stay on disk). */
export function closeWorkspace(id: string) {
  moving(() => {
    setState("workspaces", (list) => list.filter((w) => w.id !== id));
    if (state.active === id) setState("active", state.workspaces[0]?.id ?? "");
  });
  localStorage.setItem(KEY, JSON.stringify(state));
}

/** The view that has focus: the active view of the focused stack. */
export function focusedView(): ViewInst | undefined {
  const w = ws();
  if (!w) return undefined;
  const s = findStack(w.layout, w.focus);
  return s?.active ? w.views[s.active] : undefined;
}
