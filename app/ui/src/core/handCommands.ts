/** Commands for the hands in the code, for bookmarks, and for places one was at. */
import { askKey, askNote } from "../editor/bookmarkMarks";
import { goTo } from "../editor/goto";
import type { Hand } from "../editor/hands";
import { activeFile, activeSurface } from "../editor/state";
import { type Bookmark, bookmarks, marksOf, said, stepFrom, toggleBookmark } from "./bookmarks";
import type { Command } from "./commands";
import { closeTab, focusedView, inFolder, openView, pinView, reopenClosed, ws } from "./layout";
import { notify } from "./notify";
import { readClipboard } from "./os";
import { openPicker, recentFiles } from "./palette";
import { spots } from "./recent";

const HANDS: [Hand, string][] = [
  ["nextOccurrence", "Select the next one like this too"],
  ["dropOccurrence", "Let the last selected one go"],
  ["allOccurrences", "Select all like this in the file"],
  ["cursorAbove", "Add a cursor above"],
  ["cursorBelow", "Add a cursor below"],
  ["grow", "Grow the selection"],
  ["shrink", "Shrink the selection"],
  ["duplicate", "Duplicate the line or selection"],
  ["duplicateUp", "Duplicate the line upwards"],
  ["deleteLine", "Delete the line"],
  ["lineUp", "Move the line up"],
  ["lineDown", "Move the line down"],
  ["statementUp", "Move the statement or member up"],
  ["statementDown", "Move the statement or member down"],
  ["joinLines", "Join lines"],
  ["comment", "Comment the line, or not"],
  ["blockComment", "Comment the selection, or not"],
  ["toggleCase", "Upper or lower case"],
  ["matchingBracket", "Go to the matching bracket"],
  ["surround", "Surround with…"],
  ["template", "Insert a template…"],
];

/** A field that keeps its own text, rather than the code. */
const inField = () => document.activeElement?.matches("input, textarea") ?? false;
const inPlace = (hand: Hand) => () => {
  if (inField() || !activeSurface()) document.execCommand(hand);
  else activeSurface()?.hand(hand);
};
async function paste() {
  try {
    document.execCommand("insertText", false, await readClipboard());
  } catch {
    notify({ kind: "error", text: "Pasting is not allowed here." });
  }
}

const nameOf = (path: string) => path.split(/[\\/]/).pop() ?? path;
const folderOf = (path: string) => path.split(/[\\/]/).slice(0, -1).join("/");

/** The line the cursor is on, as a bookmark. */
function lineHere(): Bookmark | null {
  const s = activeSurface();
  const f = activeFile();
  if (!s || !f) {
    notify({ kind: "info", text: "Open a file to bookmark one of its lines." });
    return null;
  }
  const line = s.at().line;
  return { ...f, line: line + 1, text: said(s.text().split("\n")[line] ?? "") };
}
export const goToMark = (b: Bookmark) => goTo(b.root, b.path, b.line);
/** Those of the folder that is open. */
export const marksHere = () => bookmarks().filter((b) => inFolder(b.root));

function step(by: 1 | -1) {
  const f = activeFile();
  const s = activeSurface();
  const to = stepFrom(marksHere(), f && s ? { ...f, line: s.at().line + 1 } : null, by);
  if (to) goToMark(to);
  else notify({ kind: "info", text: "There are no bookmarks yet." });
}

function recentFilesPicker() {
  const now = activeFile();
  const list = recentFiles().filter(
    (f) => inFolder(f.root) && !(f.path === now?.path && f.root === now.root),
  );
  openPicker({
    title: "Recent files",
    placeholder: "Name of a file",
    items: () =>
      list.length
        ? list.map((f) => ({
            id: `${f.root}/${f.path}`,
            label: nameOf(f.path),
            description: folderOf(f.path),
            file: f.path,
            run: () => openView("editor", { props: { root: f.root, path: f.path } }),
          }))
        : [{ id: "none", label: "No other file was open", disabled: true, run: () => {} }],
  });
}

function recentPlacesPicker() {
  const list = spots().filter((s) => inFolder(s.root));
  openPicker({
    title: "Recent places",
    placeholder: "What the line says",
    items: () =>
      list.length
        ? list.map((s, i) => ({
            id: String(i),
            label: s.text,
            description: `${nameOf(s.path)}:${s.line}${s.edited ? "  ·  edited" : ""}`,
            file: s.path,
            run: () => goTo(s.root, s.path, s.line),
          }))
        : [{ id: "none", label: "No place to go back to yet", disabled: true, run: () => {} }],
  });
}

export function handCommands(): Command[] {
  const list: Command[] = HANDS.map(([hand, title]) => ({
    id: `edit.${hand}`,
    title,
    category: "Edit",
    run: () => activeSurface()?.hand(hand),
  }));
  const add = (id: string, title: string, category: string, run: () => void) =>
    list.push({ id, title, category, run });
  add("edit.undo", "Undo", "Edit", inPlace("undo"));
  add("edit.redo", "Redo", "Edit", inPlace("redo"));
  add("edit.cut", "Cut", "Edit", () => void document.execCommand("cut"));
  add("edit.copy", "Copy", "Edit", () => void document.execCommand("copy"));
  add("edit.paste", "Paste", "Edit", () => void paste());
  add("edit.selectAll", "Select all", "Edit", inPlace("selectAll"));
  add("bookmarks.toggle", "Bookmark the line, or not", "Go", () => {
    const b = lineHere();
    if (b) toggleBookmark(b);
  });
  add("bookmarks.named", "Bookmark the line with a digit or letter…", "Go", () => {
    const b = lineHere();
    if (b) askKey((key) => toggleBookmark({ ...b, key }));
  });
  add("bookmarks.describe", "Describe the bookmark of the line…", "Go", () => {
    const b = lineHere();
    if (!b) return;
    if (!marksOf(b).some((x) => x.line === b.line)) toggleBookmark(b);
    const mark = marksOf(b).find((x) => x.line === b.line);
    if (mark) askNote(mark);
  });
  add("bookmarks.next", "Next bookmark", "Go", () => step(1));
  add("bookmarks.previous", "Previous bookmark", "Go", () => step(-1));
  for (const b of marksHere())
    if (b.key)
      add(`bookmarks.go.${b.key}`, `Bookmark ${b.key}: ${b.note ?? b.text}`, "Go", () =>
        goToMark(b),
      );
  add("nav.recentFiles", "Recent files", "Go", recentFilesPicker);
  add("nav.recentPlaces", "Recent places", "Go", recentPlacesPicker);
  const here = () => focusedView()?.id;
  add("ui.view.close", "Close the tab", "View", () => {
    const id = here();
    if (id) closeTab(id);
  });
  add("ui.view.reopen", "Reopen the closed tab", "View", () => {
    if (!reopenClosed()) notify({ kind: "info", text: "No tab was closed." });
  });
  add("ui.view.pin", "Pin the tab, or not", "View", () => {
    const id = here();
    if (id) pinView(id, !ws()?.views[id]?.pinned);
  });
  return list;
}
