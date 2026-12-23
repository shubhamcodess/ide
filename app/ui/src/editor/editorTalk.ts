/**
 * Comments in the ordinary editor of a review copy. Its text may hold changes
 * of the person's own, so lines are found through the text of the commit.
 */
import type { Extension } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { createRoot, createSignal } from "solid-js";
import { notify } from "../core/notify";
import { reviewFor, reviewOf } from "../core/review";
import { call } from "../core/rpc";
import { carry, comment, lines, loadTalk, type PrFile, rowsOf, talkOf, turned } from "../core/talk";
import { diffLines } from "./lineDiff";
import { ofSide, talkMarks } from "./talkMarks";

export async function editorTalk(
  root: string,
  path: string,
  view: () => EditorView,
): Promise<Extension | null> {
  if (!(await reviewFor(root))) return null;
  const [text, setText] = createRoot(() =>
    createSignal<{ head: string; lines: string[] } | null>(null),
  );
  let asked = "";
  const file = (): PrFile | null => {
    const r = reviewOf(root);
    if (!r) return null;
    if (asked !== r.head) {
      asked = r.head;
      const { head } = r;
      void call<{ text: string | null; exists: boolean }>("git.file", { root, path, rev: head })
        .then((f) => setText(f.exists && f.text !== null ? { head, lines: lines(f.text) } : null))
        .catch(() => setText(null));
    }
    // A file of the person's own has no lines there to speak of.
    if (text()?.head !== r.head) return null;
    return { root, number: r.number, path, head: r.head, from: r.from };
  };
  const first = reviewOf(root);
  if (first && !talkOf({ root, number: first.number }))
    void loadTalk({ root, number: first.number });
  /** From the commit's text to the one in the editor, as it is now. */
  const edits = () => diffLines(text()?.lines ?? [], lines(view().state.doc.toString()));
  return talkMarks({
    file: () => {
      const f = file();
      return f && talkOf(f) ? f : null;
    },
    rows: () => {
      const f = file();
      const rows = f ? ofSide(rowsOf(f), "new") : [];
      if (!rows.length) return [];
      const e = edits();
      return rows.map((r) => ({
        ...r,
        spot: {
          from: carry(e, r.spot.from, true) ?? r.spot.from,
          to: carry(e, r.spot.to, true) ?? r.spot.to,
        },
      }));
    },
    add: (at, quote, suggest) => {
      const f = file();
      if (!f) return;
      const e = turned(edits());
      const [from, to] = [carry(e, at.from), carry(e, at.to)];
      if (from === null || to === null || to - from !== at.to - at.from)
        return void notify({
          kind: "info",
          text: "You changed these lines here; the author does not have them. Comment on a line beside them.",
        });
      comment(f, "new", { from, to }, quote, suggest);
    },
  });
}
