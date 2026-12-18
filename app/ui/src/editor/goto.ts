/** Show a line of a file: in its editor if open, else open it there first. */
import { openView } from "../core/layout";
import { activeFile, activeSurface, setPendingGoto } from "./state";

export function goTo(root: string, path: string, line: number, col = 1) {
  const f = activeFile();
  const s = activeSurface();
  if (s && f && f.root === root && f.path === path) {
    s.gotoLine(line, col);
    return;
  }
  setPendingGoto({ root, path, line, col });
  openView("editor", { props: { root, path } });
}
