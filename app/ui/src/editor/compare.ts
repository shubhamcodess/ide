/**
 * Opening diffs (U2c): the working copy against HEAD, two files, or the
 * clipboard. The diff view loads the texts itself; texts that are not files
 * (the clipboard) wait here until it asks.
 */

import { createSignal } from "solid-js";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { readClipboard } from "../core/os";
import { call } from "../core/rpc";
import { unix } from "./doc";
import { openEditors } from "./state";

/** Texts handed to a diff view by id (the clipboard). */
const handed = new Map<string, string>();
let next = 0;
export const takeText = (id: string) => handed.get(id);

/** The file the tree marked "Select for compare". */
export const [compareBase, setCompareBase] = createSignal<{ root: string; path: string } | null>(
  null,
);

const name = (p: string) => p.split("/").pop() ?? p;
const abs = (root: string, p: string) => `${root.replace(/[\\/]+$/, "")}/${p}`;

/** A file's current text: the open editor's (unsaved too), else disk. */
export async function currentText(root: string, path: string): Promise<string> {
  const ed = openEditors.get(abs(root, path));
  if (ed) return ed.text();
  const f = await call<{ text: string | null }>("file.read", { root, path });
  if (f.text == null) throw new Error(`${path} is too large or not text`);
  return unix(f.text);
}

export function compareWithHead(root: string, path: string) {
  openView("diff", {
    props: { title: `${name(path)} (HEAD ↔ now)`, mode: "head", root, path },
  });
}

export function compareFiles(root: string, a: string, b: string) {
  openView("diff", { props: { title: `${name(a)} ↔ ${name(b)}`, mode: "files", root, a, b } });
}

export async function compareWithClipboard(root: string, path: string) {
  let clip: string;
  try {
    clip = await readClipboard();
  } catch {
    notify({ kind: "error", text: "Reading the clipboard is not allowed here." });
    return;
  }
  const id = `c${++next}`;
  handed.set(id, unix(clip));
  openView("diff", {
    props: { title: `${name(path)} ↔ clipboard`, mode: "clipboard", root, path, ref: id },
  });
}

/** Loads both sides for a diff view's props. */
export interface HeadFile {
  text: string | null;
  exists: boolean;
  binary: boolean;
  /** The repository it is in, and its path there. */
  repo?: { root: string; path: string };
}
/** A file at the last commit. Asked from its own folder, so a workspace of many repositories works. */
export async function headOf(file: string): Promise<HeadFile> {
  const cut = Math.max(file.lastIndexOf("/"), file.lastIndexOf("\\"));
  const f = await call<HeadFile>("git.file", {
    root: file.slice(0, cut) || "/",
    path: file.slice(cut + 1),
  });
  return { ...f, text: f.text == null ? null : unix(f.text) };
}

export async function loadSides(
  p: Record<string, string>,
): Promise<{ left: string; right: string; leftLabel: string; rightLabel: string }> {
  const root = p.root ?? "";
  if (p.mode === "head") {
    const path = p.path ?? "";
    const head = await headOf(`${root.replace(/[\\/]+$/, "")}/${path}`);
    if (head.binary) throw new Error(`${path} is binary`);
    return {
      left: head.text ?? "",
      right: await currentText(root, path),
      leftLabel: head.exists ? "HEAD" : "HEAD (not in the last commit)",
      rightLabel: "Working copy",
    };
  }
  if (p.mode === "commit") {
    const at = async (rev: string | undefined, path: string | undefined) => {
      if (!rev || !path) return "";
      const f = await call<HeadFile>("git.file", { root, path, rev });
      if (f.binary) throw new Error(`${path} is binary`);
      return unix(f.text ?? "");
    };
    // Without a second commit it is compared with the file as it is now.
    const now = () => currentText(root, p.path ?? "").catch(() => "");
    const [left, right] = await Promise.all([at(p.base, p.old), p.now ? now() : at(p.rev, p.path)]);
    return {
      left,
      right,
      leftLabel: p.baseName || (p.base ? p.base.slice(0, 8) : "Nothing"),
      rightLabel: p.now ? "Working copy" : p.name || (p.rev ?? "").slice(0, 8),
    };
  }
  if (p.mode === "files") {
    const a = p.a ?? "";
    const b = p.b ?? "";
    return {
      left: await currentText(root, a),
      right: await currentText(root, b),
      leftLabel: a,
      rightLabel: b,
    };
  }
  const path = p.path ?? "";
  return {
    left: takeText(p.ref ?? "") ?? "",
    right: await currentText(root, path),
    leftLabel: "Clipboard",
    rightLabel: path,
  };
}
