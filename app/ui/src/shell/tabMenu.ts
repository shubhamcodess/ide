/**
 * The right-click menu of a tab (IntelliJ's editor-tab menu): close variants,
 * paths, splitting and moving, and file actions shared with the file tree.
 * Built to grow: file items come from the tree's menu where they exist.
 */

import { lent, used } from "../core/agentPrefs";
import { runCommand } from "../core/commands";
import {
  activate,
  closeView,
  fillWindow,
  moveView,
  pinView,
  reopenClosed,
  type StackNode,
  setLens,
  splitView,
  type ViewInst,
  type Workspace,
} from "../core/layout";
import type { MenuEntry, MenuItem } from "../core/menu";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { openEditors, unsavedText } from "../editor/state";
import { VIEW_TYPES } from "../views/registry";
import { treeMenu } from "../views/treeMenu";

const abs = (root: string, p: string) => `${root.replace(/[\\/]+$/, "")}/${p}`;

/** The file an editor tab shows, if it is an editor. */
export function fileOf(v: ViewInst | undefined): { root: string; path: string } | null {
  return v?.type === "editor" && v.props?.root && v.props.path
    ? { root: v.props.root, path: v.props.path }
    : null;
}

/** Whether an editor tab holds unsaved text. */
export function isDirty(v: ViewInst): boolean {
  const f = fileOf(v);
  if (!f) return false;
  const file = abs(f.root, f.path);
  const ed = openEditors.get(file);
  return unsavedText.has(file) || Boolean(ed && ed.text() !== ed.savedText());
}

async function copy(text: string) {
  try {
    await copyToClipboard(text);
    notify({ kind: "success", text: `Copied ${text}` });
  } catch {
    notify({ kind: "error", text: "Copying is not allowed here." });
  }
}

/** Lets the session one looks at read a terminal. */
function lendItems(term: number): MenuEntry[] {
  if (!used()) return [];
  const go = async (on: boolean) => {
    const [{ chosen, session }, { lend }, { notify }] = await Promise.all([
      import("../core/agents"),
      import("../core/agentRuns"),
      import("../core/notify"),
    ]);
    const s = session(chosen());
    if (!s) return notify({ kind: "info", text: "Open a session with an agent first." });
    try {
      await lend(s.chat, term, on);
      notify({
        kind: "success",
        text: on ? `"${s.title}" can read this terminal.` : `"${s.title}" reads it no more.`,
      });
    } catch (e) {
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
  };
  const on = Object.values(lent()).some((of) => of.includes(term));
  return [
    on
      ? { label: "Agent does not read it any more", run: () => void go(false) }
      : { label: "Let the agent session read it", run: () => void go(true) },
    "-",
  ];
}

export function tabMenu(ws: Workspace, stack: StackNode, id: string): MenuEntry[] {
  const view = ws.views[id];
  const list = stack.views;
  const at = list.indexOf(id);
  const closeAll = (ids: string[]) => () => {
    for (const x of ids) closeView(x);
  };
  // What is pinned stays when many are closed at once.
  const loose = (ids: string[]) => ids.filter((x) => !ws.views[x]?.pinned);
  const others = loose(list.filter((x) => x !== id));
  const left = loose(list.slice(0, Math.max(0, at)));
  const right = loose(list.slice(at + 1));
  const clean = loose(list).filter((x) => {
    const v = ws.views[x];
    return v && !isDirty(v);
  });
  const f = fileOf(view);
  // File actions the tree already has (rename, compare), so both menus agree.
  const fromTree = (label: string): MenuItem | null => {
    if (!f) return null;
    const item = treeMenu({ root: f.root, path: f.path, dir: false }).find(
      (e): e is MenuItem => e !== "-" && e.label === label,
    );
    // Its key belongs to the tree.
    return item ? { ...item, command: undefined } : null;
  };
  const rename = fromTree("Rename…");
  const compare = fromTree("Compare with HEAD");
  const git = fromTree("Git");
  const where = (to: string, label: string): MenuItem => ({
    label,
    disabled: stack.id === to,
    run: () => moveView(id, to),
  });
  return [
    { label: "Close", run: () => closeView(id) },
    { label: "Close other tabs", disabled: !others.length, run: closeAll(others) },
    { label: "Close all tabs", disabled: !loose(list).length, run: closeAll(loose(list)) },
    {
      label: "Close unmodified tabs",
      disabled: !clean.length,
      run: closeAll(clean),
    },
    { label: "Close tabs to the left", disabled: !left.length, run: closeAll(left) },
    { label: "Close tabs to the right", disabled: !right.length, run: closeAll(right) },
    "-",
    { label: view?.pinned ? "Unpin" : "Pin", run: () => pinView(id, !view?.pinned) },
    {
      label: "Reopen closed tab",
      command: "ui.view.reopen",
      disabled: !ws.closed?.length,
      run: () => void reopenClosed(),
    },
    "-",
    ...(view?.type === "terminal" && view.props?.term ? lendItems(Number(view.props.term)) : []),
    ...(f
      ? ([
          {
            label: "Local history",
            run: () =>
              void import("../editor/localHistory").then((m) =>
                m.openLocalHistory(abs(f.root, f.path)),
              ),
          },
          { label: "Copy path", run: () => void copy(abs(f.root, f.path)) },
          { label: "Copy relative path", run: () => void copy(f.path) },
          "-",
        ] as MenuEntry[])
      : []),
    {
      label: "Split right",
      disabled: list.length < 2,
      reason: "Needs another tab in this stack",
      run: () => splitView(id, "row"),
    },
    {
      label: "Split down",
      disabled: list.length < 2,
      reason: "Needs another tab in this stack",
      run: () => splitView(id, "col"),
    },
    {
      label: "Move to",
      items: [
        where("main", "Main (centre)"),
        where("left", "Left"),
        where("right", "Right"),
        where("bottom", "Tray (bottom)"),
      ],
    },
    {
      label: "Fill the window",
      command: "ui.full.toggle",
      run: () => fillWindow(stack.id),
    },
    {
      label: "Open in Lens",
      run: () => {
        activate(id);
        setLens(true);
      },
    },
    ...(f
      ? ([
          "-",
          {
            label: "Select in Files",
            run: () => {
              activate(id);
              runCommand("ui.files.reveal");
            },
          },
          ...(compare ? [compare] : []),
          ...(git ? [git] : []),
          ...(rename ? [{ ...rename, label: "Rename file…" }] : []),
        ] as MenuEntry[])
      : []),
  ];
}

/** The `⋯` of a stack: where its view goes. Same names as the tab's own menu. */
export function stackMenu(stack: StackNode, v: ViewInst): MenuEntry[] {
  const to = (id: string, label: string): MenuItem => ({
    label: `Move to ${label}`,
    disabled: stack.id === id,
    reason: "It is there",
    run: () => moveView(v.id, id),
  });
  const split = (label: string, dir: "row" | "col"): MenuItem => ({
    label,
    disabled: stack.views.length < 2,
    reason: "Needs another tab in this stack",
    run: () => splitView(v.id, dir),
  });
  const more = VIEW_TYPES[v.type]?.more ?? [];
  return [
    ...more,
    "-",
    to("main", "main (centre)"),
    to("left", "left"),
    to("right", "right"),
    to("bottom", "tray (bottom)"),
    "-",
    split("Split right", "row"),
    split("Split down", "col"),
    {
      label: "Fill the window",
      command: "ui.full.toggle",
      run: () => fillWindow(stack.id),
    },
    {
      label: "Open in Lens",
      run: () => {
        activate(v.id);
        setLens(true);
      },
    },
    "-",
    { label: "Close", run: () => closeView(v.id) },
  ];
}
