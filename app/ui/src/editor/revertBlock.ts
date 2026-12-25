/** Puts the old text of one block of a comparison back into its file. */
import { Text } from "@codemirror/state";
import { notify } from "../core/notify";
import { applyEditSet, lastApplied, undoRefactoring } from "./apply";
import type { BlockEdit } from "./diffKit";
import { gitTick, openEditors, setGitTick } from "./state";

/** `text` is the file as the comparison shows it; one undo brings the change back. */
export async function revertBlock(at: string, text: string, e: BlockEdit) {
  const open = openEditors.get(at);
  const wasSaved = open ? open.text() === open.savedText() : false;
  const doc = Text.of(text.split(/\r?\n/));
  const pos = (o: number) => {
    const line = doc.lineAt(o);
    return { line: line.number - 1, col: o - line.from };
  };
  const insert = text.includes("\r\n") ? e.insert.replace(/\n/g, "\r\n") : e.insert;
  const edit = { range: { start: pos(e.from), end: pos(e.to) }, text: insert };
  const done = await applyEditSet(
    { changes: [{ kind: "text", path: at, edits: [edit] }], edits: 1, files: 1 },
    "Revert block",
    { expect: { [at]: text } },
  );
  if (!done) return;
  const save = async () => {
    if (wasSaved) await openEditors.get(at)?.save();
    setGitTick(gitTick() + 1);
  };
  await save();
  // Only the latest one can be taken back: an older undo would act on the wrong change.
  const mine = lastApplied();
  notify({
    kind: "success",
    text: "Block reverted.",
    actions: [
      {
        label: "Undo",
        run: () => {
          if (lastApplied() === mine) void undoRefactoring().then(save);
          else notify({ kind: "info", text: "A later change is undone first." });
        },
      },
    ],
  });
}
