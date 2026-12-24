/**
 * Typing XML as in IntelliJ: a tag closes itself, `</` completes the open
 * one, Enter between two tags opens a line, both names of a pair change
 * together, and the pair at the cursor is marked.
 */
import { getIndentUnit, indentService, indentUnit } from "@codemirror/language";
import { type EditorState, type Extension, Prec, EditorState as State } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap, ViewPlugin } from "@codemirror/view";

export interface Tag {
  kind: "open" | "close" | "empty";
  name: string;
  /** From `<` to after `>`. */
  from: number;
  to: number;
  /** Where the name starts. */
  at: number;
}

const PART =
  /<!--[\s\S]*?(?:-->|$)|<!\[CDATA\[[\s\S]*?(?:\]\]>|$)|<\?[\s\S]*?(?:\?>|$)|<(\/?)([\p{L}\p{N}_:.-]*)((?:"[^"<]*"|'[^'<]*'|[^<>"'])*?)(\/?)>/gu;
/** Larger files are not helped while typing: every key would read them. */
const LARGEST = 1_000_000;

/** The finished tags of a text, in order. */
export function tagsOf(text: string): Tag[] {
  const out: Tag[] = [];
  for (const m of text.matchAll(PART)) {
    if (m[2] === undefined) continue;
    const from = m.index;
    out.push({
      kind: m[1] ? "close" : m[4] ? "empty" : "open",
      name: m[2],
      from,
      to: from + m[0].length,
      at: from + 1 + (m[1]?.length ?? 0),
    });
  }
  return out;
}

/** Each opening tag with its closing one, both ways; and the ones left open. */
export function pairsOf(tags: Tag[]): { pair: Map<Tag, Tag>; open: Tag[] } {
  const pair = new Map<Tag, Tag>();
  const open: Tag[] = [];
  const left: Tag[] = [];
  for (const t of tags) {
    if (t.kind === "open") open.push(t);
    if (t.kind !== "close") continue;
    const i = open.map((o) => o.name).lastIndexOf(t.name);
    const mate = open[i];
    if (!mate) continue;
    left.push(...open.splice(i).slice(1));
    pair.set(mate, t);
    pair.set(t, mate);
  }
  return { pair, open: [...open, ...left] };
}

/** The closing tag that `>` typed at `pos` calls for, or "". */
export function closeFor(text: string, pos: number): string {
  const typed = `${text.slice(0, pos)}>${text.slice(pos)}`;
  const tags = tagsOf(typed);
  const mine = tags.find((t) => t.to === pos + 1);
  if (mine?.kind !== "open" || !mine.name) return "";
  // It takes the closing tag of one around it when that one is now left open.
  const { open } = pairsOf(tags);
  const before = pairsOf(tagsOf(`${text.slice(0, mine.from)}${text.slice(pos)}`)).open;
  return open.length > before.length ? `</${mine.name}>` : "";
}

/** The tag open at `pos` that nothing closes yet, for `</`; else the innermost one. */
export function openAt(text: string, pos: number): string {
  const inside: Tag[] = [];
  for (const t of tagsOf(text.slice(0, pos))) {
    if (t.kind === "open") inside.push(t);
    else if (t.kind === "close") {
      const i = inside.map((o) => o.name).lastIndexOf(t.name);
      if (i >= 0) inside.splice(i);
    }
  }
  return inside.at(-1)?.name ?? "";
}

const typing = EditorView.inputHandler.of((view, from, to, text) => {
  if ((text !== ">" && text !== "/") || from !== to || view.state.readOnly) return false;
  if (view.state.selection.ranges.length > 1 || view.state.doc.length > LARGEST) return false;
  const doc = view.state.doc.toString();
  let insert = "";
  let cursor = from + 1;
  if (text === ">") {
    const close = closeFor(doc, from);
    if (close) insert = `>${close}`;
  } else if (doc[from - 1] === "<") {
    const name = openAt(doc, from - 1);
    // Typing over the closing tag that is there already.
    const there = `</${name}>`;
    if (name && doc.startsWith(there, from)) {
      view.dispatch({
        changes: { from: from - 1, to: from },
        selection: { anchor: from - 1 + there.length },
        userEvent: "input",
      });
      return true;
    }
    if (name && !/^[\p{L}\p{N}_:.-]*>/u.test(doc.slice(from))) {
      insert = `/${name}>`;
      cursor = from + insert.length;
    }
  }
  if (!insert) return false;
  view.dispatch({
    changes: { from, insert },
    selection: { anchor: cursor },
    userEvent: "input.type",
    scrollIntoView: true,
  });
  return true;
});

const indentOf = (state: EditorState, pos: number) => {
  const line = state.doc.lineAt(pos);
  return /^[\t ]*/.exec(line.text)?.[0] ?? "";
};

/** Enter between an opening and its closing tag: a line of its own between them. */
const between = (view: EditorView) => {
  const { state } = view;
  const { from, to } = state.selection.main;
  if (from !== to || state.readOnly) return false;
  const line = state.doc.lineAt(from);
  if (!/<[^/!?<>][^<>]*[^/<>]>$|<[^/!?<>]>$/.test(line.text.slice(0, from - line.from)))
    return false;
  if (!line.text.slice(from - line.from).startsWith("</")) return false;
  const lead = indentOf(state, from);
  const unit = state.facet(indentUnit);
  const nl = state.lineBreak;
  const inner = `\n${lead}${unit}`;
  view.dispatch({
    changes: { from, insert: state.toText(`${inner}\n${lead}`.replace(/\n/g, nl)) },
    selection: { anchor: from + inner.length },
    userEvent: "input",
    scrollIntoView: true,
  });
  return true;
};

const indent = indentService.of((ctx, pos) => {
  const unit = getIndentUnit(ctx.state);
  let line = ctx.lineAt(pos, -1);
  let prev = line.from < pos ? line.text : "";
  while (!prev.trim() && line.from > 0) {
    line = ctx.lineAt(line.from - 1, -1);
    prev = line.text;
  }
  let col = 0;
  for (const c of /^[\t ]*/.exec(prev)?.[0] ?? "") col += c === "\t" ? ctx.state.tabSize : 1;
  let depth = 0;
  for (const t of tagsOf(prev)) {
    if (t.kind === "open") depth++;
    else if (t.kind === "close" && depth) depth--;
  }
  if (depth) col += unit;
  if (/^\s*<\//.test(ctx.textAfterPos(pos, 1))) col -= unit;
  return Math.max(0, col);
});

/** A name typed in one tag of a pair is typed in the other. */
const together = State.transactionFilter.of((tr) => {
  if (!tr.docChanged || !(tr.isUserEvent("input.type") || tr.isUserEvent("delete"))) return tr;
  if (tr.startState.doc.length > LARGEST || tr.startState.selection.ranges.length > 1) return tr;
  const one: { from: number; to: number; text: string }[] = [];
  tr.changes.iterChanges((from, to, _a, _b, t) => one.push({ from, to, text: t.toString() }), true);
  const c = one[0];
  if (one.length !== 1 || !c || !/^[\p{L}\p{N}_:.-]*$/u.test(c.text)) return tr;
  // Quickly told: the change is in a name only right after `<` or `</`.
  const line = tr.startState.doc.lineAt(c.from);
  if (!/<\/?[\p{L}\p{N}_:.-]*$/u.test(line.text.slice(0, c.from - line.from))) return tr;
  const tags = tagsOf(tr.startState.doc.toString());
  const tag = tags.find((t) => c.from >= t.at && c.to <= t.at + t.name.length);
  const mate = tag && pairsOf(tags).pair.get(tag);
  if (!tag || !mate) return tr;
  const from = mate.at + (c.from - tag.at);
  return [tr, { changes: mirror(tr.changes, from, c), sequential: true }];
});

/** The same change at `from`, in the text after `done`. */
function mirror(
  done: { mapPos(p: number, side?: number): number },
  from: number,
  c: { from: number; to: number; text: string },
) {
  const at = done.mapPos(from, 1);
  return { from: at, to: at + (c.to - c.from), insert: c.text };
}

const mark = Decoration.mark({ class: "cm-tag-pair" });
const pairAtCursor = ViewPlugin.fromClass(
  class {
    marks: DecorationSet;
    constructor(view: EditorView) {
      this.marks = this.find(view);
    }
    update(u: { view: EditorView; docChanged: boolean; selectionSet: boolean }) {
      if (u.docChanged || u.selectionSet) this.marks = this.find(u.view);
    }
    find({ state }: EditorView): DecorationSet {
      const pos = state.selection.main.head;
      if (state.doc.length > LARGEST) return Decoration.none;
      const line = state.doc.lineAt(pos);
      const col = pos - line.from;
      // Only at a name: elsewhere nothing is read.
      if (!/<\/?[\p{L}\p{N}_:.-]*$/u.test(line.text.slice(0, col))) return Decoration.none;
      const tags = tagsOf(state.doc.toString());
      const tag = tags.find((t) => pos > t.from && pos <= t.at + t.name.length);
      const mate = tag && pairsOf(tags).pair.get(tag);
      if (!tag?.name || !mate) return Decoration.none;
      return Decoration.set(
        [tag, mate].map((t) => mark.range(t.at, t.at + t.name.length)),
        true,
      );
    }
  },
  { decorations: (v) => v.marks },
);

export const markup: Extension = [
  typing,
  indent,
  together,
  pairAtCursor,
  Prec.high(keymap.of([{ key: "Enter", run: between }])),
];

/** How a language writes comments, for ⌘/ and ⌥⇧A. */
export function commentTokens(path: string): {
  line?: string;
  block?: { open: string; close: string };
} {
  const name = path.split("/").pop() ?? "";
  const block = { open: "/*", close: "*/" };
  if (
    /\.(java|kts?|gradle|groovy|scala|[cm]?[jt]sx?|c|h|cc|cpp|go|rs|swift|proto|scss|less|sbt|sc)$/i.test(
      name,
    )
  )
    return { line: "//", block };
  if (
    /\.(xml|xsd|xslt?|wsdl|pom|fxml|jrxml|x?html?|iml|svg|md|vue|ftlh?|jsp|hbs|mustache)$/i.test(
      name,
    )
  )
    return { block: { open: "<!--", close: "-->" } };
  if (/\.(cmd|bat)$/i.test(name)) return { line: "REM" };
  if (/\.sql$/i.test(name)) return { line: "--", block };
  if (/\.css$/i.test(name)) return { block };
  if (
    /\.(ya?ml|properties|toml|py|rb|sh|bash|zsh|conf|env|tf|hcl|graphqls?|gql|ini|dockerfile)$/i.test(
      name,
    ) ||
    /^(Dockerfile|Makefile|\.env.*|\.gitignore|\.dockerignore|\.gitattributes|\.editorconfig|mvnw|gradlew)$/i.test(
      name,
    )
  )
    return { line: "#" };
  return {};
}
