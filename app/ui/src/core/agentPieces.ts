/**
 * What goes along with words to an agent, each with the place it is from: a
 * file, a folder, some lines, a method, a part of an answer (ADR-0099).
 */
import { DocSession, type OutlineItem } from "../editor/doc";
import { methodAt } from "../editor/history";
import { relative } from "../editor/navigate";
import { activeFile, activeOutline, activeSurface, setShowAt } from "../editor/state";
import { lastPart, type Piece } from "./agentText";
import { cutMiddle } from "./askAgent";
import { openView, ws } from "./layout";
import { notify } from "./notify";
import { call } from "./rpc";

export const filePiece = (path: string, dir = false): Piece => ({
  title: lastPart(path),
  text: "",
  at: { kind: dir ? "folder" : "file", path: path.replace(/[\\/]+$/, "") },
});
const linesPiece = (path: string, text: string, from: number, to: number): Piece => ({
  title: lastPart(path),
  text: cutMiddle(text),
  at: { kind: "lines", path, from, to },
});
const cutLines = (text: string, from: number, to: number) =>
  text
    .split("\n")
    .slice(from - 1, to)
    .join("\n");
const methodPiece = (path: string, m: OutlineItem, text: string): Piece => {
  const [from, to] = [m.range.start.line + 1, m.range.end.line + 1];
  return {
    title: m.name,
    text: cutMiddle(cutLines(text, from, to)),
    at: { kind: "method", path, from, to },
  };
};
export const answerPiece = (words: string): Piece => {
  const line = words.trim().split("\n")[0] ?? "";
  return {
    title: line.length > 40 ? `${line.slice(0, 40).trimEnd()}…` : line,
    text: cutMiddle(words.trim()),
    at: { kind: "answer" },
  };
};

const activePath = () => {
  const f = activeFile();
  return f ? `${f.root.replace(/[\\/]+$/, "")}/${f.path}` : undefined;
};
/** The lines chosen in the editor, or none. */
export function chosenLines(): Piece | undefined {
  const s = activeSurface();
  if (!s?.selectedText().trim()) return;
  const { start, end } = s.selection();
  // A selection that ends at the start of a line does not hold that line.
  const to = end.col === 0 && end.line > start.line ? end.line : end.line + 1;
  return linesPiece(s.file, cutLines(s.text(), start.line + 1, to), start.line + 1, to);
}
/** The method the cursor is in, or none. */
export function methodHere(): Piece | undefined {
  const s = activeSurface();
  const m = s && methodAt(activeOutline(), s.at().line);
  return s && m ? methodPiece(s.file, m, s.text()) : undefined;
}
export type Kind = "file" | "lines" | "method";
export function pieceHere(kind: Kind): Piece | undefined {
  if (kind === "lines") return chosenLines();
  if (kind === "method") return methodHere();
  const path = activePath();
  return path ? filePiece(path) : undefined;
}
/** From the editor, by a key or a menu: goes into the box of the session one is in. */
export function addHere(kind: Kind) {
  const p = pieceHere(kind);
  if (p) return addToChat([p]);
  notify({
    kind: "info",
    text: {
      file: "Open a file first.",
      lines: "Select some lines first.",
      method: "The cursor is not in a method.",
    }[kind],
  });
}
export const addToChat = (list: Piece[]) => void import("./agents").then((a) => a.addPieces(list));

/** What is declared at a line of a file that need not be open. */
export async function symbolPiece(
  at: { root: string; path: string; line: number },
  name: string,
): Promise<Piece> {
  const path = `${at.root.replace(/[\\/]+$/, "")}/${at.path}`;
  const d = await DocSession.open(at.root, at.path);
  try {
    const find = (items: OutlineItem[]): OutlineItem | undefined => {
      for (const i of items) {
        if (i.name === name && i.selection.start.line === at.line) return i;
        const deep = find(i.children ?? []);
        if (deep) return deep;
      }
    };
    const m = find(await d.view("outline"));
    return m
      ? methodPiece(path, m, d.text)
      : linesPiece(path, cutLines(d.text, at.line + 1, at.line + 1), at.line + 1, at.line + 1);
  } finally {
    d.close();
  }
}

/** A file that was named by voice, or the lines of it. */
export async function spokenPiece(
  roots: string[],
  path: string,
  lines: [number, number] | null,
): Promise<Piece> {
  const root = roots.find((r) => path.startsWith(`${r.replace(/[\\/]+$/, "")}/`));
  if (!lines || !root) return filePiece(path);
  try {
    const d = await DocSession.open(root, path.slice(root.replace(/[\\/]+$/, "").length + 1));
    try {
      const all = d.text.split("\n").length;
      const [from, to] = [Math.min(...lines), Math.min(all, Math.max(...lines))];
      if (from < 1 || from > all) return filePiece(path);
      return linesPiece(path, cutLines(d.text, from, to), from, to);
    } finally {
      d.close();
    }
  } catch {
    return filePiece(path);
  }
}

/** Whether a path that is dropped here is a folder; the tree knows only of the one it holds. */
export async function droppedPieces(paths: string[], dir: boolean): Promise<Piece[]> {
  if (paths.length === 1) return paths.map((p) => filePiece(p, dir));
  const parents = [...new Set(paths.map((p) => p.replace(/[\\/][^\\/]+$/, "")))];
  const dirs = new Set<string>();
  await Promise.all(
    parents.map(async (p) => {
      const at = relative(p) ?? (ws()?.root === p ? { root: p, path: "" } : null);
      if (!at) return;
      const r = await call<{ entries: { name: string; dir: boolean }[] }>("file.list", at).catch(
        () => ({ entries: [] }),
      );
      for (const e of r.entries) if (e.dir) dirs.add(`${p}/${e.name}`);
    }),
  );
  return paths.map((p) => filePiece(p, dirs.has(p)));
}

/** Goes to where a piece is from. */
export function openPiece(p: Piece) {
  const at = p.at?.path ? relative(p.at.path) : null;
  if (!at) {
    if (p.at?.path) notify({ kind: "info", text: "That is not in the open folder." });
    return;
  }
  if (p.at?.kind === "folder") {
    void import("./tools").then((t) => t.openTool("project"));
    setShowAt(at);
  } else if (p.at?.from) {
    const line = p.at.from;
    void import("../editor/goto").then((g) => g.goTo(at.root, at.path, line));
  } else openView("editor", { props: at });
}
