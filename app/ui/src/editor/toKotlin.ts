/**
 * *Convert to Kotlin* (ADR-0056): a `.kt` beside the Java file. The Java stays
 * until the person deletes it, and what the file alone could not say is listed
 * with its line.
 */

import { openView } from "../core/layout";
import { type NoteAction, notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { remove } from "../views/treeActions";
import { compareFiles } from "./compare";
import { type FileAt, textNow } from "./fileActions";
import { goTo } from "./goto";

interface Note {
  /** In the Java, from 0. */
  line: number;
  message: string;
}

const name = (p: string) => p.split("/").pop() ?? p;

export const isJava = (path: string) =>
  path.endsWith(".java") && !/(package|module)-info\.java$/.test(path);

/** What to look at, each leading to its line in the Java. */
function look(f: FileAt, notes: Note[]) {
  openPicker({
    title: `To look at after converting ${name(f.path)}`,
    placeholder: "Filter",
    items: () =>
      notes.map((n, i) => ({
        id: String(i),
        label: n.message,
        description: `line ${n.line + 1}`,
        run: () => goTo(f.root, f.path, n.line + 1),
      })),
  });
}

export async function toKotlin(f: FileAt) {
  const path = f.path.replace(/\.java$/, ".kt");
  try {
    const text = await textNow(f);
    const k = await call<{ text: string; notes: Note[] }>("code.to_kotlin", { text, root: f.root });
    await call("file.create", { root: f.root, path, text: k.text });
    openView("editor", { props: { root: f.root, path } });
    const many = k.notes.length;
    const actions: NoteAction[] = [
      { label: "Compare", run: () => compareFiles(f.root, f.path, path) },
      { label: `Delete ${name(f.path)}`, run: () => void remove(f.root, [f.path]) },
    ];
    if (many) actions.unshift({ label: "Show them", run: () => look(f, k.notes) });
    notify({
      kind: "success",
      text: `Made ${name(path)}; ${name(f.path)} is still there, and a build takes only one of them.${
        many ? ` ${many} ${many === 1 ? "place" : "places"} to look at.` : ""
      }`,
      actions,
    });
  } catch (e) {
    notify({
      kind: "error",
      text: `Not converted: ${e instanceof Error ? e.message : String(e)}`,
    });
  }
}
