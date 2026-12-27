/**
 * Terminal tabs (U2c): commands to open and toggle them. The shell lives in
 * the daemon (`terminal.*`, a pseudo-terminal per tab) and outlives a hidden
 * tab; closing the tab ends it.
 */
import { activate, closeHooks, openView, stackOf, toggleStack, uid, ws } from "../core/layout";
import { call } from "../core/rpc";
import { setDirtyFiles, setGoneFiles } from "./state";

closeHooks.set("editor", (v) => {
  const root = v.props?.root;
  const path = v.props?.path;
  if (!root || !path) return;
  const file = `${root.replace(/[\\/]+$/, "")}/${path}`;
  setDirtyFiles(file, undefined as unknown as boolean);
  setGoneFiles(file, undefined as unknown as boolean);
});

closeHooks.set("terminal", (v) => {
  const id = Number(v.props?.term);
  // The command of an agent goes on without its tab.
  if (id && !v.props?.kept) void call("terminal.close", { id }).catch(() => {});
});

let count = 0;
/** A new terminal tab in the tray, in the workspace folder. */
export function newTerminal() {
  count++;
  openView("terminal", { props: { title: `Terminal ${count}`, key: uid() }, where: "bottom" });
}

/** The same name twice would leave the tabs without a difference: `shop`, `shop 2`. */
export function freeTitle(title: string): string {
  const taken = new Set(Object.values(ws()?.views ?? {}).map((v) => v.props?.title));
  let name = title;
  for (let n = 2; taken.has(name); n++) name = `${title} ${n}`;
  return name;
}

/** A new terminal tab in a folder, named after it. */
export function openTerminalAt(dir: string) {
  const title = freeTitle(dir.split(/[\\/]/).pop() || "Terminal");
  openView("terminal", { props: { title, cwd: dir, key: uid() }, where: "bottom" });
}

/** Shows the terminal (opening one if none), or folds the tray when it is in front. */
export function toggleTerminal() {
  const w = ws();
  if (!w) return;
  const v = Object.values(w.views).find((x) => x.type === "terminal");
  if (!v) {
    newTerminal();
    return;
  }
  const s = stackOf(w.layout, v.id);
  if (s && !s.hidden && s.active === v.id) toggleStack(s.id);
  else activate(v.id);
}
