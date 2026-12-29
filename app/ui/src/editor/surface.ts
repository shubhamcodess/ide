/**
 * EditorSurface on CodeMirror 6 (ADR-0031). Panels and the daemon never see
 * CodeMirror: they use this contract, so a native surface could replace it.
 *
 * - Text edits go to the daemon as versioned TextEdits, in order.
 * - Colours come from the daemon's tree-sitter tokens for the lines in view
 *   (D-092). CodeMirror maps the previous colours through each change, so
 *   typing never waits for the daemon.
 */

import type { CompletionContext } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import {
  codeFolding,
  foldGutter,
  foldKeymap,
  foldService,
  getIndentation,
  getIndentUnit,
  indentOnInput,
  indentService,
  indentString,
  indentUnit,
} from "@codemirror/language";
import {
  Compartment,
  EditorState,
  RangeSetBuilder,
  StateEffect,
  StateField,
  Transaction,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  highlightWhitespace,
  keymap,
  lineNumbers,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import { createEffect, createRoot, on } from "solid-js";
import { suggestSet, used } from "../core/agentPrefs";
import { bookmarks, marksOf } from "../core/bookmarks";
import { codePref, trimmed } from "../core/codePrefs";
import { followDisk, type Stamp } from "../core/disk";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { wasAt } from "../core/recent";
import { call } from "../core/rpc";
import { foldMarker, SEARCH_PHRASES } from "../kit/codeKit";
import { Annotations, isAnnotated } from "./annotate";
import { bookmarkMarks, followBookmarks, syncBookmarks } from "./bookmarkMarks";
import { buildIssues } from "./buildErrors";
import { goFromBuild, isBuildFile, isSpringConfig, modelProblems } from "./buildFile";
import { ChangeMarks } from "./changeMarks";
import { commentPages, commentSources } from "./comments";
import { containerMarks, isCompose, isDockerfile } from "./containerMarks";
import { coverHover, coverMarks, coverMenu } from "./coverage";
import {
  DocSession,
  type Fold,
  type Issue,
  type OutlineItem,
  type Pos,
  type TextEdit,
  TOKEN_KINDS,
  unix,
} from "./doc";
import { editorTalk } from "./editorTalk";
import type { CodeHere } from "./expand";
import { type FileInfo, fileInfo } from "./fileActions";
import { indentGuides } from "./guides";
import {
  fitPaste,
  grownFrom,
  type Hand,
  type HandsOn,
  handle,
  isBraced,
  notOurs,
  severalCursors,
} from "./hands";
import { hotLines } from "./hotLines";
import { hover, hoverAtCursor, keyAbout } from "./hover";
import { isApi, isHttp } from "./httpKind";
import { iconGutter } from "./iconGutter";
import { Inheritance, inheritGutter } from "./inherit";
import { Inlays, inlayWords } from "./inlays";
import { issueNote } from "./issueNote";
import {
  currentIssues,
  issueMarks,
  issueOnLine,
  type Origin,
  setFreshness,
  showIssues,
} from "./issues";
import { type LocateKind, type Location, LspFile, langOf } from "./lsp";
import { commentTokens, markup } from "./markup";
import { editorMenu } from "./menu";
import { goToDeclaration, isLibrary } from "./navigate";
import { isPage, waysOf } from "./pageFile";
import {
  breakClicks,
  debugMarks,
  expressionAt,
  peekAt,
  refreshRunLenses,
  runGutter,
  valueAt,
} from "./runGutter";
import { showSpot } from "./spot";
import {
  autoSave,
  gitTick,
  guideLines,
  inlaysOn,
  openEditors,
  readComments,
  readPages,
  setActiveFile,
  setActiveSurface,
  setEncodings,
  setSavedAt,
  stickyLinesOn,
  unsavedText,
  usageCounts,
  whoAbove,
  whoAtLine,
  wrapLines,
} from "./state";
import { outlineState, setOutline, stickyLines } from "./sticky";
import { commentHere } from "./talkMarks";
import { UsageCounts, usagesExtension } from "./usages";

export interface Cursor {
  line: number;
  col: number;
}

export interface EditorSurface {
  focus(): void;
  /** Types `n` characters at the cursor, timing each one to the next paint; then removes them. */
  measureTyping(n: number): Promise<number[]>;
  /** Language-server locations for the symbol at the cursor. */
  locate(kind: LocateKind): Promise<Location[]>;
  /** Apply text edits (daemon positions) as one undoable change. */
  applyEdits(edits: { range: { start: Pos; end: Pos }; text: string }[]): void;
  /** Absolute path of the file. */
  readonly file: string;
  /** The editor's current text (may be unsaved). */
  text(): string;
  /** Replace the text as one change (undoable unless `history` is false). */
  setText(text: string, history?: boolean): void;
  /** Shows the file as it is on disk; undo brings unsaved text back. */
  reload(): Promise<void>;
  /** Save to disk (the editor's version check applies). */
  save(): Promise<void>;
  /** The text as last saved or loaded. */
  savedText(): string;
  /** Writes a comment about the selected lines; false where that is not possible. */
  comment(suggest: boolean): boolean;
  /** Opens a box to ask an agent about the selected lines; false where that is not possible. */
  ask(): boolean;
  /** Code of an agent ahead of the cursor: asks for it, takes it. False where that cannot be. */
  suggest(step: import("./ghost").Step): boolean;
  /** Goes to the next lines an agent changed; false when there are none. */
  nextAgentChange(): boolean;
  /** The main selection's text ("" when empty). */
  selectedText(): string;
  /** Soft-wrap long lines, or scroll sideways. */
  setWrap(on: boolean): void;
  /** Pin enclosing declarations at the top while scrolling. */
  setSticky(on: boolean): void;
  /** The language-server session of this file, if any. */
  lsp(): LspFile | null;
  /** Cursor as a 0-based line and UTF-16 column. */
  at(): Pos;
  /** The main selection as 0-based lines and UTF-16 columns (start = end when empty). */
  selection(): { start: Pos; end: Pos };
  /** The word at the cursor ("" when none). */
  wordAt(): string;
  /** What is selected, or the expression at the cursor ("" when none). */
  expression(): string;
  /** Mark the word at the cursor while a lookup runs for it. */
  seeking(on: boolean): void;
  /** Screen position just under the cursor, for a popup. */
  /** What the file declares, as last parsed. */
  outline(): OutlineItem[];
  cursorPoint(): { x: number; y: number } | null;
  /** Open the hover card at the cursor. */
  hoverCard(): Promise<boolean>;
  /** Show parameter hints for the call around the cursor. */
  parameterHints(): Promise<void>;
  /** What the hands do: cursors, a growing selection, whole lines, templates. */
  hand(what: Hand): void;
  /** Open the find bar (with replace focused when asked); loads search on first use. */
  find(replace: boolean): Promise<void>;
  /** With `to`, the lines up to it light up: of one line, all of the method it names. */
  gotoLine(line: number, col?: number, to?: number): void;
  /** Writes the file in another encoding, with what is unsaved. */
  convert(encoding: string): Promise<FileInfo>;
  /** In a pom.xml: to what the name at the cursor leads to. */
  followName?: () => void;
  destroy(): void;
}

export interface SurfaceOptions {
  onCursor?: (c: Cursor) => void;
  onDirty?: (dirty: boolean) => void;
  /** The file vanished from disk (true) or is there again (false). */
  onGone?: (gone: boolean) => void;
  onError?: (message: string) => void;
  /** Syntax issues at the latest version (after open and after every edit). */
  onIssues?: (issues: Issue[]) => void;
  /** The file's structure, refreshed shortly after typing stops. */
  onOutline?: (outline: OutlineItem[]) => void;
}

/** Brings a place on screen with some lines around it; what is well in view stays put. */
const intoView = (view: EditorView, pos: number) =>
  EditorView.scrollIntoView(pos, {
    y: "nearest",
    yMargin: Math.min(view.defaultLineHeight * 5, view.scrollDOM.clientHeight / 3),
  });

/** A window opened below takes room: the line one is at stays in view if it was. */
function keepsLine() {
  let high = 0;
  return EditorView.updateListener.of(({ view, geometryChanged }) => {
    if (!geometryChanged) return;
    const was = high;
    high = view.scrollDOM.clientHeight;
    if (!high || high >= was) return;
    const { head } = view.state.selection.main;
    const line = view.lineBlockAt(head);
    const top = line.top + view.documentPadding.top - view.scrollDOM.scrollTop;
    if (top < 0 || top > was || top + line.height * 2 < high) return;
    requestAnimationFrame(() => {
      if (view.dom.isConnected) view.dispatch({ effects: intoView(view, head) });
    });
  });
}

/** A daemon position (0-based line, UTF-16 column) as a document offset, clamped. */
function offset(state: EditorState, p: Pos): number {
  const line = state.doc.line(Math.min(p.line + 1, state.doc.lines));
  return line.from + Math.min(p.col, line.length);
}

/** The symbol a slow lookup is running for: it pulses softly until the answer is there. */
const setSeeking = StateEffect.define<{ from: number; to: number } | null>();
const seekingField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    for (const e of tr.effects)
      if (e.is(setSeeking))
        return e.value
          ? Decoration.set(Decoration.mark({ class: "cm-seeking" }).range(e.value.from, e.value.to))
          : Decoration.none;
    return deco.map(tr.changes);
  },
  provide: (f) => EditorView.decorations.from(f),
});

const setFolds = StateEffect.define<Fold[]>();
const foldField = StateField.define<Fold[]>({
  create: () => [],
  update(folds, tr) {
    for (const e of tr.effects) if (e.is(setFolds)) return e.value;
    return folds;
  },
});
/** Folds come from the daemon's tree-sitter ranges, not a grammar in the UI (D-092). */
const daemonFolds = foldService.of((state, from) => {
  const line = state.doc.lineAt(from);
  const f = state
    .field(foldField)
    .find((x) => x.start.line === line.number - 1 && x.end.line > x.start.line);
  if (!f) return null;
  const to = offset(state, f.end);
  return to > line.to ? { from: line.to, to } : null;
});

/**
 * With ⌘/Ctrl held, the word under the pointer reads as a link: a hand cursor and
 * a soft accent background (no underline; docs/ui.md §10).
 */
const setLink = StateEffect.define<{ from: number; to: number } | null>();
const linkField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    let next = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (!e.is(setLink)) continue;
      next = e.value
        ? Decoration.set([
            Decoration.mark({ class: "cm-goto-link" }).range(e.value.from, e.value.to),
          ])
        : Decoration.none;
    }
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});
let lastX = 0;
let lastY = 0;
function updateLink(v: EditorView, on: boolean, x = lastX, y = lastY) {
  let range: { from: number; to: number } | null = null;
  if (on) {
    const pos = v.posAtCoords({ x, y });
    const word = pos == null ? null : v.state.wordAt(pos);
    if (word) range = { from: word.from, to: word.to };
  }
  v.dom.classList.toggle("cm-mod-link", !!range);
  const cur = v.state.field(linkField);
  let same = false;
  cur.between(0, v.state.doc.length, (f, t) => {
    same = !!range && f === range.from && t === range.to;
  });
  if (!same && (range || cur.size)) v.dispatch({ effects: setLink.of(range) });
}
const linkHover = [
  linkField,
  EditorView.domEventHandlers({
    mousemove(e, v) {
      lastX = e.clientX;
      lastY = e.clientY;
      updateLink(v, e.metaKey || e.ctrlKey);
    },
    mouseleave(_e, v) {
      updateLink(v, false);
    },
    keydown(e, v) {
      if (e.key === "Meta" || e.key === "Control") updateLink(v, true);
    },
    keyup(e, v) {
      if (e.key === "Meta" || e.key === "Control") updateLink(v, false);
    },
  }),
];

/** Labels of the find bar in sentence case (docs/ui.md §7). */

const MARKS = TOKEN_KINDS.map((k) => Decoration.mark({ class: `t-${k}` }));

/** Replace token decorations between two document offsets. */
const setTokens = StateEffect.define<{ from: number; to: number; set: DecorationSet }>();

const tokenField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    let next = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (!e.is(setTokens)) continue;
      const { from, to, set } = e.value;
      next = next.update({ filterFrom: from, filterTo: to, filter: () => false });
      const add: { from: number; to: number; value: Decoration }[] = [];
      set.between(from, to, (f, t, v) => {
        add.push({ from: f, to: t, value: v });
      });
      next = next.update({ add: add.map((r) => r.value.range(r.from, r.to)), sort: true });
    }
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

function toEdits(update: ViewUpdate): TextEdit[] {
  const out: TextEdit[] = [];
  for (const tr of update.transactions) {
    if (!tr.docChanged) continue;
    const doc = tr.startState.doc;
    const batch: TextEdit[] = [];
    tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
      const a = doc.lineAt(fromA);
      const b = doc.lineAt(toA);
      batch.push({
        range: {
          start: { line: a.number - 1, col: fromA - a.from },
          end: { line: b.number - 1, col: toA - b.from },
        },
        text: inserted.toString(),
      });
    });
    // Later edits first, so each applies to the text as it is at that point.
    out.push(...batch.reverse());
  }
  return out;
}

/** The file's own indentation: tabs, else the smallest step of leading spaces (4 if none). */
export function detectIndent(text: string): string {
  let tabs = 0;
  let spaced = 0;
  const steps = new Map<number, number>();
  for (const line of text.split("\n", 2000)) {
    const lead = /^[\t ]*/.exec(line)?.[0] ?? "";
    if (!lead || lead.length === line.length) continue;
    if (lead.startsWith("\t")) tabs++;
    else {
      spaced++;
      for (const n of [2, 4, 8]) if (lead.length % n === 0) steps.set(n, (steps.get(n) ?? 0) + 1);
    }
  }
  if (tabs > spaced) return "\t";
  if (!spaced) {
    const said = codePref("code.indent");
    return said === "tab" ? "\t" : " ".repeat(Number(said) || 4);
  }
  // The largest step that fits nearly every indented line.
  const fit = [8, 4, 2].find((n) => (steps.get(n) ?? 0) >= spaced * 0.9) ?? 4;
  return " ".repeat(fit);
}

/**
 * With wrapping on, a wrapped line continues under its own indent (and a bit
 * further), as in VS Code and IntelliJ, instead of at the left edge.
 */
const hangingIndent = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = this.build(view);
    }
    update(u: ViewUpdate) {
      if (u.docChanged || u.viewportChanged) this.decorations = this.build(u.view);
    }
    build(view: EditorView): DecorationSet {
      const b = new RangeSetBuilder<Decoration>();
      const tab = view.state.tabSize;
      for (const { from, to } of view.visibleRanges) {
        for (let pos = from; pos <= to; ) {
          const line = view.state.doc.lineAt(pos);
          let cols = 0;
          for (const ch of /^[\t ]*/.exec(line.text)?.[0] ?? "") cols += ch === "\t" ? tab : 1;
          // Continuation lines sit two columns past the line's indent.
          const hang = cols + 2;
          b.add(
            line.from,
            line.from,
            Decoration.line({
              attributes: { style: `padding-left: calc(${hang}ch + 4px); text-indent: -${hang}ch` },
            }),
          );
          pos = line.to + 1;
        }
      }
      return b.finish();
    }
  },
  { decorations: (v) => v.decorations },
);

/** Pasted lines stand as far in as the line they come to. */
const pasted = (text: string, state: EditorState) => {
  const { main } = state.selection;
  if (!text.includes("\n") || state.selection.ranges.length > 1) return text;
  const line = state.doc.lineAt(main.from);
  const there = line.text.slice(0, main.from - line.from);
  if (there.trim()) return text;
  const want = indentString(state, getIndentation(state, line.from) ?? 0);
  return fitPaste(unix(text), there, want.startsWith(there) ? want : there);
};

/** What wrapping turns on: soft wrap and the hanging indent. */
const wrapping = [EditorView.lineWrapping, hangingIndent];

/**
 * Indentation for brace languages without a parser in the editor: a new line
 * keeps the previous line's indent, one more after an opening bracket, one
 * less before a closing one.
 */
const braceIndent = indentService.of((ctx, pos) => {
  const unit = getIndentUnit(ctx.state);
  // The text before `pos` on its line (Enter asks before the line is split),
  // else the nearest non-blank line above.
  let line = ctx.lineAt(pos, -1);
  let prev = line.from < pos ? line.text : "";
  while (!prev.trim() && line.from > 0) {
    line = ctx.lineAt(line.from - 1, -1);
    prev = line.text;
  }
  let lead = 0;
  for (const ch of /^[\t ]*/.exec(prev)?.[0] ?? "") lead += ch === "\t" ? ctx.state.tabSize : 1;
  let col = lead;
  if (/[{([]\s*(\/\/.*)?$/.test(prev.trimEnd())) col += unit;
  if (/^\s*[}\])]/.test(ctx.textAfterPos(pos, 1))) col -= unit;
  return Math.max(0, col);
});

/** Editors that were closed and still finish their last save, by file. */
const leaving = new Map<string, Promise<void>>();

export async function openSurface(
  parent: HTMLElement,
  root: string,
  path: string,
  opts: SurfaceOptions = {},
): Promise<EditorSurface> {
  // A tab left a moment ago may still be writing this file.
  await leaving.get(`${root.replace(/[\\/]+$/, "")}/${path}`);
  // A document is a page to write on; its part loads with the first one.
  const pages = isPage(path) ? await import("./page") : null;
  const doc = await DocSession.open(root, path);
  let tokenTimer: ReturnType<typeof setTimeout> | undefined;

  const refreshTokens = () => {
    clearTimeout(tokenTimer);
    tokenTimer = setTimeout(async () => {
      const state = view.state;
      const vr = view.visibleRanges;
      const firstPos = vr[0]?.from ?? 0;
      const lastPos = vr.at(-1)?.to ?? state.doc.length;
      const first = Math.max(0, state.doc.lineAt(firstPos).number - 1 - 40);
      const last = Math.min(state.doc.lines - 1, state.doc.lineAt(lastPos).number - 1 + 40);
      try {
        const r = await doc.tokens(first, last);
        if (r.version !== doc.version) return; // newer edits in flight; they refresh again
        const s = view.state;
        const b = new RangeSetBuilder<Decoration>();
        for (const t of r.tokens) {
          if (t.line >= s.doc.lines) break;
          const line = s.doc.line(t.line + 1);
          const from = line.from + t.col;
          const to = Math.min(from + t.len, line.to);
          const mark = MARKS[t.kind];
          if (mark && from < to) b.add(from, to, mark);
        }
        const from = s.doc.line(first + 1).from;
        const to = s.doc.line(last + 1).to;
        view.dispatch({ effects: setTokens.of({ from, to, set: b.finish() }) });
      } catch {
        // Colours are a convenience; the text is still correct.
      }
    }, 40);
  };

  // Syntax issues (tree-sitter, instant) and server diagnostics (its language server) are shown together.
  const issues = (origin: Origin, list: Issue[]) => {
    showIssues(view, origin, list);
    opts.onIssues?.(currentIssues(view.state));
  };
  const lsp =
    langOf(path) && !isLibrary(root)
      ? new LspFile(
          `${root.replace(/[\\/]+$/, "")}/${path}`,
          (d, current) => {
            issues("server", d);
            setFreshness(view, current ? "current" : "stale");
            if (current) {
              arrows?.refresh();
              uses?.refresh();
              inlays?.refresh();
            }
          },
          () => view.state.doc.toString(),
        )
      : null;

  // Set below, before anything the person does can reach it.
  let surface: EditorSurface;
  const file = `${root.replace(/[\\/]+$/, "")}/${path}`;
  const changes = isLibrary(root) ? null : new ChangeMarks(root, path);
  const who = isLibrary(root) ? null : new Annotations(file, () => saved);
  /** Its model is checked and its names lead somewhere (buildFile.ts). */
  const build = isBuildFile(path) && !isLibrary(root);
  /** Beans, endpoints and settings of a Spring application (spring.ts). */
  const maySpring = (lsp !== null && !build) || (isSpringConfig(path) && !isLibrary(root));
  let spring: import("./spring").Spring | null = null;
  const runs = doc.snap.language === "java" || doc.snap.language === "kotlin";
  /** SQL in the texts of the code, or a file of it (sqlCode.ts). */
  const maySql = (runs || /\.(sql|ddl)$/i.test(path)) && !isLibrary(root);
  let sql: import("./sqlCode").SqlCode | null = null;
  /** Requests of a `.http` file (httpCode.ts), or of an OpenAPI description (apiCode.ts). */
  const mayHttp = isHttp(path);
  let http: import("./httpCode").HttpCode | import("./apiCode").ApiCode | null = null;
  const mayApi = isApi(path, doc.text);
  const boxes = isCompose(path) || isDockerfile(path);
  const clicks = breakClicks(file);
  const guides = indentGuides(doc.snap.language ?? "");
  /** Files with keys that are known: Compose, manifests, workflows, OpenAPI. */
  const keyed = boxes || (/\.ya?ml$/i.test(path) && !isSpringConfig(path));
  const about =
    maySpring || runs || keyed
      ? async (at: number) =>
          (runs && (await valueAt(view.state, file, at))) ||
          (keyed && (await keyAbout(path, view.state, at))) ||
          (await spring?.about(at)) ||
          null
      : undefined;
  const activate = () => {
    setActiveSurface(surface);
    setActiveFile({ root, path });
  };
  /** A problem with its whole message and its fixes. */
  const openIssue = (v: EditorView, at: number) => {
    v.dispatch({ selection: { anchor: at } });
    v.focus();
    void hoverAtCursor(v, lsp, activate, about);
  };
  const ways = waysOf(root, path, () => view);
  const paged = () => !!pages && readPages();
  /** Comments of the code as text, or their source with the way to it. */
  const reading = () =>
    pages
      ? paged()
        ? pages.pageView(ways)
        : []
      : !commented
        ? []
        : readComments()
          ? commentPages({
              kotlin: /\.kts?$/i.test(path),
              web: (url) => ways.open(url),
              go(at, e) {
                activate();
                void follow(at, { x: e.clientX, y: e.clientY });
              },
            })
          : commentSources;
  const commented = /\.(java|kts?|groovy|gradle|scala)$/i.test(path);
  const wrap = () => (paged() ? [] : wrapLines() ? wrapping : []);
  const icons = runs || !!lsp || boxes || commented || mayHttp || mayApi;
  const iconSlot = new Compartment();
  const readSlot = new Compartment();
  const searchSlot = new Compartment();
  const wrapSlot = new Compartment();
  const usesSlot = new Compartment();
  const guideSlot = new Compartment();
  const springSlot = new Compartment();
  const sqlSlot = new Compartment();
  const httpSlot = new Compartment();
  const stickySlot = new Compartment();
  const talkSlot = new Compartment();
  const agentSlot = new Compartment();
  const ghostSlot = new Compartment();
  const completionSlot = new Compartment();
  const indentSlot = new Compartment();
  // Nothing is indented yet: the repository's rules say how, else the setting.
  if (!/^[\t ]+\S/m.test(doc.text) && !isLibrary(root))
    call<{ insertSpaces: boolean; tabSize: number }>("lsp.indent", { path: file })
      .then((o) => {
        if (!view.dom.isConnected || typeof o?.tabSize !== "number") return;
        const unit = o.insertSpaces ? " ".repeat(Math.max(1, o.tabSize)) : "\t";
        view.dispatch({ effects: indentSlot.reconfigure(indentUnit.of(unit)) });
      })
      .catch(() => undefined);
  const looksSlot = new Compartment();
  /** Blanks as signs, and the line at a column. */
  const looks = () => {
    const at = codePref("editor.margin");
    return paged()
      ? []
      : [
          codePref("editor.whitespace") ? highlightWhitespace() : [],
          at
            ? EditorView.contentAttributes.of({
                class: "with-margin",
                style: `--margin-at: ${at}ch`,
              })
            : [],
        ];
  };
  /** Completion loads as its own chunk after the file shows; the index answers until the server is ready. */
  const enableCompletion = async () => {
    const [m, x] = await Promise.all([import("./complete"), import("./expand")]);
    x.templatesIn(view, around);
    const words = x.templateWords(around);
    const behind = x.templatesBehind(around);
    const settings = async (ctx: CompletionContext) => (await spring?.complete(ctx)) ?? null;
    const queries = async (ctx: CompletionContext) => (await sql?.complete(ctx)) ?? null;
    const requests = async (ctx: CompletionContext) => (await http?.complete(ctx)) ?? null;
    const made = keyed
      ? m.boxCompletion(path)
      : build
        ? m.buildCompletion({ root, path })
        : lsp
          ? m.completion(lsp, root, file, [queries, settings, words, behind])
          : mayHttp
            ? m.shown(requests)
            : m.shown(queries, settings, words);
    view.dispatch({
      effects: completionSlot.reconfigure([
        made,
        codePref("editor.close_brackets") ? m.pairs(path) : [],
        m.tabTakes(x.expandWord),
      ]),
    });
  };
  /** What the editing commands and templates know of the code here. */
  const around: HandsOn & CodeHere = {
    root,
    path,
    around: (ranges) => doc.around(ranges),
    outline: () => view.state.field(outlineState),
    inText(at) {
      let found = false;
      view.state.field(tokenField).between(Math.max(0, at - 1), at, (_from, _to, d) => {
        if (/\bt-(string|comment)\b/.test(d.spec.class ?? "")) found = true;
      });
      return found;
    },
    hover: async (p) => (lsp?.ready ? lsp.hover(p.line, p.col) : null),
  };
  let searchLoaded = false;

  let structureTimer: ReturnType<typeof setTimeout> | undefined;
  const refreshStructure = () => {
    clearTimeout(structureTimer);
    structureTimer = setTimeout(async () => {
      try {
        const [outline, folding] = await Promise.all([doc.view("outline"), doc.view("folding")]);
        view.dispatch({ effects: [setFolds.of(folding), setOutline.of(outline)] });
        if (doc.snap.language === "java" || doc.snap.language === "kotlin")
          void refreshRunLenses(view, file);
        opts.onOutline?.(outline);
      } catch {
        // Structure is a convenience; the text is still correct.
      }
    }, 400);
  };

  let saving: Promise<unknown> = Promise.resolve();
  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  /** Saving by itself failed (the file changed outside): it waits for the person to save. */
  let stuck = false;
  const isDirty = () => !view.state.doc.eq(saved);
  /** While it saves by itself, unsaved text is not worth a mark. */
  const tellDirty = () => opts.onDirty?.(isDirty() && (!autoSave() || stuck));
  /** The daemon's document anew: it knows the file's line ends, encoding and version. */
  const reopen = async (text: string) => {
    await doc.reopen(text);
    if (doc.snap.encoding) setEncodings(file, doc.snap.encoding);
  };
  /** One save at a time: the next one must know the version the last one wrote. */
  const saveNow = () => {
    clearTimeout(saveTimer);
    const run = async () => {
      const at = view.state.doc;
      await doc.save();
      saved = at;
      setSavedAt(Date.now());
      stuck = false;
      tellDirty();
    };
    const done = saving.then(run);
    saving = done.catch(() => {});
    return done;
  };
  /** The file and the text here went different ways: the person says which one stays. */
  const askWhich = () => {
    const attempt = (run: () => Promise<unknown>) => () => {
      if (!view.dom.isConnected) return;
      run().catch(failed);
    };
    notify({
      kind: "error",
      text: `${path.split("/").pop()} changed outside while you had unsaved text. Nothing was overwritten.`,
      actions: [
        {
          label: "Keep mine",
          run: attempt(async () => {
            await reopen(view.state.doc.toString());
            await saveNow();
          }),
        },
        {
          label: "Take the file",
          run: attempt(async () => {
            const f = await call<{ text: string | null }>("file.read", { root, path });
            if (f.text != null) await take(unix(f.text), true);
          }),
        },
      ],
    });
  };
  const failed = (e: unknown) => {
    stuck = true;
    tellDirty();
    const m = e instanceof Error ? e.message : String(e);
    if (!/changed on disk/.test(m)) opts.onError?.(m);
    // Its tab was left: it asks when the tab is shown again.
    else if (view.dom.isConnected) askWhich();
  };
  const autoSaveNow = async () => {
    clearTimeout(saveTimer);
    if (!autoSave() || stuck || reloading || !isDirty()) return;
    try {
      await saveNow();
    } catch (e) {
      failed(e);
    }
  };
  const autoSaveSoon = () => {
    clearTimeout(saveTimer);
    if (autoSave()) saveTimer = setTimeout(() => void autoSaveNow(), 1000);
  };
  /** What is to be done before a save that the person asked for. */
  const tidy = async () => {
    const imports = lsp && codePref("editor.save.imports");
    const format = lsp && codePref("editor.save.format");
    if (imports || format) {
      const r = await import("./refactor");
      if (imports) await r.organizeImports();
      if (format) await r.formatFile();
    }
    if (!view.dom.isConnected) return;
    const what = { trim: codePref("editor.save.trim"), newline: codePref("editor.save.newline") };
    if (!what.trim && !what.newline) return;
    // Two blanks at the end of a line mean something in Markdown.
    if (/\.(md|markdown)$/i.test(path)) what.trim = false;
    const { state } = view;
    const changes = trimmed(state.doc.toString(), what, state.selection.main.head);
    if (changes.length) view.dispatch({ changes: changes.reverse(), userEvent: "input.tidy" });
  };
  const save = () => {
    tidy()
      .catch(() => undefined)
      .then(saveNow)
      .catch(failed);
    return true;
  };

  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: doc.text,
      extensions: [
        indentSlot.of(indentUnit.of(detectIndent(doc.text))),
        doc.snap.language === "xml" ? markup : [],
        braceIndent,
        indentOnInput(),
        EditorState.languageData.of(() => [
          { indentOnInput: /^\s*(?:[}\])]|<\/.*>)$/, commentTokens: commentTokens(path) },
        ]),
        lineNumbers({
          domEventHandlers: {
            // The coloured number of a line with a problem opens it, with its fixes.
            click(v, line, e) {
              if (runs) return false;
              const at = issueOnLine(v.state, line.from, line.to);
              if (at === null) return coverMenu(v, line.from, file, e as MouseEvent);
              openIssue(v, at);
              return true;
            },
            mouseover(v, line, e) {
              coverHover(v, line.from, e);
              return false;
            },
            // As in the strip beside it; what the tests ran is asked for by right-click.
            ...(runs
              ? {
                  ...clicks,
                  contextmenu: (v: EditorView, line: { from: number }, e: Event) => {
                    if (!coverMenu(v, line.from, file, e as MouseEvent))
                      return clicks.contextmenu(v, line, e);
                    e.preventDefault();
                    return true;
                  },
                }
              : {}),
          },
        }),
        iconSlot.of(icons || marksOf({ root, path }).length ? iconGutter(runs ? clicks : {}) : []),
        boxes ? containerMarks({ root, path }) : [],
        lsp ? inheritGutter(lsp, activate) : [],
        readSlot.of(reading()),
        usesSlot.of([]),
        lsp ? inlayWords : [],
        springSlot.of([]),
        sqlSlot.of([]),
        httpSlot.of([]),
        runs ? [debugMarks(file), runGutter, coverMarks(file), hotLines(file)] : [],
        who?.extension ?? [],
        talkSlot.of([]),
        agentSlot.of([]),
        ghostSlot.of([]),
        highlightActiveLineGutter(),
        highlightSpecialChars(),
        history(),
        drawSelection(),
        severalCursors,
        bookmarkMarks,
        grownFrom,
        isBraced(path) ? EditorView.clipboardInputFilter.of(pasted) : [],
        highlightActiveLine(),
        tokenField,
        isLibrary(root) ? EditorState.readOnly.of(true) : [],
        issueMarks,
        issueNote(openIssue),
        seekingField,
        foldField,
        daemonFolds,
        codeFolding(),
        foldGutter({ markerDOM: foldMarker }),
        // Last, on the edge the code starts at.
        changes?.extension ?? [],
        guideSlot.of(guideLines() && !pages ? guides : []),
        linkHover,
        searchSlot.of([]),
        wrapSlot.of(wrap()),
        outlineState,
        looksSlot.of(looks()),
        stickySlot.of(stickyLinesOn() && !paged() ? stickyLines : []),
        completionSlot.of([]),
        // ⌘/Ctrl+click goes to the definition.
        EditorView.domEventHandlers({
          contextmenu(e, v) {
            // The menu acts where the pointer is, unless that is inside the selection.
            const pos = v.posAtCoords({ x: e.clientX, y: e.clientY });
            const sel = v.state.selection.main;
            if (pos != null && (pos < sel.from || pos > sel.to))
              v.dispatch({ selection: { anchor: pos } });
            v.focus();
            setActiveSurface(surface);
            setActiveFile({ root, path });
            e.preventDefault();
            const { clientX, clientY } = e;
            void fileInfo({ root, path }).then((info) => {
              if (v.dom.isConnected)
                openContextMenu(
                  clientX,
                  clientY,
                  editorMenu(v, lsp, { root, path }, info, [
                    ...(spring?.data(v.state.selection.main.head) ?? []),
                    ...(sql?.menu(v.state.selection.main.head) ?? []),
                    ...(http?.menu(v.state.selection.main.head) ?? []),
                  ]),
                );
            });
            return true;
          },
          mousedown(e, v) {
            if (
              runs &&
              e.altKey &&
              !e.shiftKey &&
              !e.metaKey &&
              e.button === 0 &&
              peekAt(v, file, e)
            ) {
              e.preventDefault();
              return true;
            }
            if (!(lsp || build || maySpring) || !(e.metaKey || e.ctrlKey) || e.button !== 0)
              return false;
            const pos = v.posAtCoords({ x: e.clientX, y: e.clientY });
            if (pos == null) return false;
            e.preventDefault();
            v.dispatch({ selection: { anchor: pos } });
            setActiveSurface(surface);
            setActiveFile({ root, path });
            void follow(pos, { x: e.clientX, y: e.clientY });
            return true;
          },
        }),
        hover(lsp, activate, about),
        keymap.of([
          { key: "Mod-s", run: save },
          indentWithTab,
          ...foldKeymap,
          ...defaultKeymap.filter((k) => k.key !== "Mod-[" && k.key !== "Mod-]" && notOurs(k)),
          ...historyKeymap,
        ]),
        keepsLine(),
        EditorView.updateListener.of((u) => {
          if (u.docChanged && reloading) {
            // Reloaded from disk: the document reopens instead of taking edits.
            lsp?.changed();
            queueMicrotask(() => !closed && syncBookmarks(view, { root, path }, true));
          } else if (u.docChanged) {
            changes?.changed();
            who?.changed();
            const edits = toEdits(u);
            lsp?.changed();
            model?.soon();
            spring?.soon();
            sql?.soon();
            http?.soon();
            void doc
              .edit(edits, () => view.state.doc.toString())
              .then((found) => {
                issues("syntax", found);
                refreshTokens();
                refreshStructure();
              });
            tellDirty();
            autoSaveSoon();
            if (u.startState.doc.lines !== u.state.doc.lines) followBookmarks(view, { root, path });
            placeSoon();
          } else if (u.viewportChanged) {
            refreshTokens();
          }
          if (u.selectionSet || u.docChanged) {
            const head = u.state.selection.main.head;
            const line = u.state.doc.lineAt(head);
            opts.onCursor?.({ line: line.number, col: head - line.from + 1 });
          }
        }),
      ],
    }),
  });

  /** A pause in typing: this is a place one worked at, and marked lines may read differently. */
  let placeTimer: ReturnType<typeof setTimeout> | undefined;
  const placeSoon = () => {
    clearTimeout(placeTimer);
    placeTimer = setTimeout(() => {
      followBookmarks(view, { root, path });
      const line = view.state.doc.lineAt(view.state.selection.main.head);
      wasAt({ root, path, line: line.number, text: line.text, edited: true });
    }, 900);
  };

  const model = build ? modelProblems(view, { root, path }, (l) => issues("model", l)) : null;
  model?.soon(0);
  if (maySpring)
    void import("./spring").then((m) => {
      if (closed) return;
      spring = new m.Spring(
        view,
        { root, path },
        (l) => issues("spring", l),
        (e) => view.dispatch({ effects: springSlot.reconfigure(e) }),
        activate,
      );
    });
  if (maySql)
    void import("./sqlCode").then((m) => {
      if (closed) return;
      view.dispatch({ effects: sqlSlot.reconfigure(m.sqlColours) });
      sql = new m.SqlCode(view, { root, path }, (l) => issues("sql", l));
    });
  /** Where the name at a position leads. */
  const follow = async (at: number, point: { x: number; y: number } | null) => {
    if (build) return goFromBuild(view, { root, path }, at);
    if (spring?.asks(at) && (await spring.go(at, point))) return;
    if (!lsp) return notify({ kind: "info", text: "Nothing to go to here." });
    const line = view.state.doc.lineAt(at);
    await goToDeclaration(lsp, { line: line.number - 1, col: at - line.from }, point);
  };
  let closed = false;
  /** Lines of an agent, and talking to one beside the code (agentCode.ts). */
  let agent: import("./agentCode").AgentCode | null = null;
  /** Code an agent suggests (ghost.ts): comes when it may be wanted. */
  let ghost: Promise<import("./ghost").Suggestions | null> | null = null;
  let ghostNow: import("./ghost").Suggestions | null = null;
  const withGhost = () => {
    ghost ??= import("./ghost").then((m) => {
      if (closed) return null;
      ghostNow = new m.Suggestions(view, { root, path });
      view.dispatch({ effects: ghostSlot.reconfigure(ghostNow.extension) });
      return ghostNow;
    });
    return ghost;
  };
  /** After a change by a button: saved, unless the person has unsaved text of their own. */
  const saveClean = async (was: string) => {
    if (saved.toString() === was) await saveNow().catch(failed);
  };
  if (mayHttp || mayApi)
    void (async () => {
      const make = mayHttp
        ? (await import("./httpCode")).HttpCode
        : (await import("./apiCode")).ApiCode;
      if (closed) return;
      http = new make(view, { root, path }, (l) => issues("http", l));
      view.dispatch({ effects: httpSlot.reconfigure(http.extension) });
      http.start();
    })();
  const arrows = lsp ? new Inheritance(view, lsp) : null;
  const uses = lsp ? new UsageCounts(view, lsp) : null;
  const inlays = lsp ? new Inlays(view, lsp) : null;
  let saved = view.state.doc;
  let reloading = false;

  /** Shows the file as it is on disk; with `undoable`, one undo brings the own text back. */
  const take = async (disk: string, undoable: boolean) => {
    reloading = true;
    try {
      surface.setText(disk, undoable);
    } finally {
      reloading = false;
    }
    await reopen(disk);
    saved = view.state.doc;
    stuck = false;
    tellDirty();
    refreshTokens();
    refreshStructure();
  };
  /** Takes the file from disk if it changed outside and nothing here is unsaved. */
  const reloadFromDisk = async () => {
    let disk: string | null;
    let version = "";
    try {
      const f = await call<{ text: string | null; version: string }>("file.read", { root, path });
      disk = f.text == null ? null : unix(f.text);
      version = f.version;
      opts.onGone?.(false);
    } catch (e) {
      // Deleted outside the app: say so; the text (saved or not) stays in the editor.
      if (
        /no such file|not found|does not exist|os error 2/i.test(
          String(e instanceof Error ? e.message : e),
        )
      )
        opts.onGone?.(true);
      return;
    }
    if (!view.state.doc.eq(saved)) return;
    const cur = view.state.doc.toString();
    if (disk == null) return;
    // Only its line ends changed: the next save must know them.
    if (disk === cur) {
      if (doc.snap.disk_version && version !== doc.snap.disk_version) await reopen(cur);
      return;
    }
    await take(disk, false);
  };
  const onFocus = () => {
    void reloadFromDisk();
    // A commit or checkout may have been made outside.
    void changes?.reload();
    // A class that implements this one may have been added meanwhile.
    arrows?.refresh(true);
    uses?.refresh();
  };
  // Changed on disk by whoever: shown at once, unless there is unsaved text here.
  let onDisk: Stamp = null;
  const dropDisk = isLibrary(root)
    ? () => {}
    : followDisk(root, {
        paths: () => ({ [path]: onDisk }),
        changed: (_, stamp) => {
          onDisk = stamp;
          void saving.then(() => {
            if (view.dom.isConnected) void reloadFromDisk();
          });
        },
      });
  const onBlur = () => void autoSaveNow();
  const onVisible = () => {
    if (document.visibilityState === "visible") onFocus();
  };
  window.addEventListener("focus", onFocus);
  window.addEventListener("blur", onBlur);
  document.addEventListener("visibilitychange", onVisible);

  // First colours straight from the open snapshot (whole file).
  const first = new RangeSetBuilder<Decoration>();
  {
    const s = view.state;
    for (let i = 0, line = 0, col = 0; i + 3 < doc.snap.tokens.length; i += 4) {
      const dl = doc.snap.tokens[i] ?? 0;
      line += dl;
      col = dl === 0 ? col + (doc.snap.tokens[i + 1] ?? 0) : (doc.snap.tokens[i + 1] ?? 0);
      if (line >= s.doc.lines) break;
      const l = s.doc.line(line + 1);
      const from = l.from + col;
      const to = Math.min(from + (doc.snap.tokens[i + 2] ?? 0), l.to);
      const mark = MARKS[doc.snap.tokens[i + 3] ?? -1];
      if (mark && from < to) first.add(from, to, mark);
    }
    view.dispatch({ effects: setTokens.of({ from: 0, to: s.doc.length, set: first.finish() }) });
  }
  if (doc.snap.encoding) setEncodings(file, doc.snap.encoding);
  opts.onCursor?.({ line: 1, col: 1 });
  // Unsaved text from when this file's tab was last hidden comes back.
  const kept = unsavedText.get(file);
  unsavedText.delete(file);
  if (kept && kept.text !== doc.text) {
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: kept.text } });
    if (kept.saved !== doc.text) {
      // Not by itself: that would lose what was written outside.
      stuck = true;
      tellDirty();
      askWhich();
    }
  }

  view.dispatch({ effects: setFolds.of(doc.snap.folding ?? []) });
  issues("syntax", doc.snap.issues ?? []);
  changes?.attach(view);
  // A review copy: comments beside its lines.
  if (!isLibrary(root))
    void import("./agentCode").then((m) => {
      if (closed) return;
      agent = new m.AgentCode(view, { root, path }, saveClean);
      view.dispatch({ effects: agentSlot.reconfigure(agent.extension) });
      agent.start();
      // Whether it comes by itself here is found out at the first pause.
      if (used() && suggestSet().agent !== "rules" && !paged()) void withGhost();
    });
  if (!isLibrary(root))
    void editorTalk(root, path, () => view).then((more) => {
      if (more && view.dom.isConnected) view.dispatch({ effects: talkSlot.reconfigure(more) });
    });
  who?.attach(view);
  syncBookmarks(view, { root, path }, true);
  const dropGit = createRoot((dispose) => {
    createEffect(
      on(
        bookmarks,
        () => {
          const any = marksOf({ root, path }).length > 0;
          // A file without icons has no room for them until it has a bookmark.
          const now = iconSlot.get(view.state);
          if (!icons && any !== (Array.isArray(now) ? now.length > 0 : !!now))
            view.dispatch({ effects: iconSlot.reconfigure(any ? iconGutter() : []) });
          syncBookmarks(view, { root, path });
        },
        { defer: true },
      ),
    );
    createEffect(on(gitTick, () => void changes?.reload(), { defer: true }));
    createEffect(
      on(
        guideLines,
        (shown) => view.dispatch({ effects: guideSlot.reconfigure(shown && !pages ? guides : []) }),
        { defer: true },
      ),
    );
    createEffect(
      on(
        () =>
          (
            [
              "editor.whitespace",
              "editor.margin",
              "editor.font.family",
              "editor.font.size",
              "editor.font.line_height",
            ] as const
          ).map((k) => codePref(k)),
        () => {
          view.dispatch({ effects: looksSlot.reconfigure(looks()) });
          view.requestMeasure();
        },
        { defer: true },
      ),
    );
    createEffect(
      on(
        [readComments, readPages],
        () => {
          // The line at the top stays there while what is above it changes its height.
          const top = view.lineBlockAtHeight(view.scrollDOM.scrollTop).from;
          view.dispatch({
            effects: [
              readSlot.reconfigure(reading()),
              wrapSlot.reconfigure(wrap()),
              stickySlot.reconfigure(stickyLinesOn() && !paged() ? stickyLines : []),
              EditorView.scrollIntoView(top, { y: "start" }),
            ],
          });
          refreshTokens();
        },
        { defer: true },
      ),
    );
    createEffect(
      on(usageCounts, (shown) => {
        if (!lsp) return;
        view.dispatch({
          effects: usesSlot.reconfigure(shown ? usagesExtension(lsp, activate) : []),
        });
        if (shown) uses?.refresh();
      }),
    );
    createEffect(
      on(inlaysOn, (shown) => (shown ? inlays?.refresh() : inlays?.clear()), { defer: true }),
    );
    createEffect(
      on(
        autoSave,
        () => {
          tellDirty();
          if (isDirty()) autoSaveSoon();
        },
        { defer: true },
      ),
    );
    createEffect(
      on([() => isAnnotated(file), whoAtLine, whoAbove, gitTick], () => void who?.sync()),
    );
    return dispose;
  });
  const dropBuild = createRoot((dispose) => {
    createEffect(() => {
      const list = buildIssues[file] ?? [];
      issues("build", [...list]);
    });
    return dispose;
  });
  if (lsp) void lsp.start(doc.text);
  if (!isLibrary(root)) setTimeout(() => void enableCompletion(), 0);
  view.dispatch({ effects: setOutline.of(doc.snap.outline ?? []) });
  if (doc.snap.language === "java" || doc.snap.language === "kotlin")
    void refreshRunLenses(view, file);
  opts.onOutline?.(doc.snap.outline ?? []);

  surface = {
    file,
    text: () => view.state.doc.toString(),
    comment: (suggest) => commentHere(view, suggest),
    ask: () => agent?.ask() ?? false,
    suggest(step) {
      if (isLibrary(root) || paged()) return false;
      void withGhost().then((g) => g?.run(step));
      return true;
    },
    nextAgentChange: () => agent?.next() ?? false,
    setText(text, history = true) {
      // Replace only what differs, so the cursor and scroll stay where they are.
      const cur = view.state.doc.toString();
      let a = 0;
      while (a < cur.length && a < text.length && cur[a] === text[a]) a++;
      let b = 0;
      while (
        b < cur.length - a &&
        b < text.length - a &&
        cur[cur.length - 1 - b] === text[text.length - 1 - b]
      )
        b++;
      view.dispatch({
        changes: { from: a, to: cur.length - b, insert: text.slice(a, text.length - b) },
        userEvent: history ? "input.refactor" : "reload",
        annotations: Transaction.addToHistory.of(history),
      });
    },
    save: saveNow,
    async reload() {
      const f = await call<{ text: string | null }>("file.read", { root, path });
      if (f.text == null) throw new Error("it is too large or not text any more");
      await take(unix(f.text), true);
    },
    savedText: () => saved.toString(),
    setSticky(on) {
      view.dispatch({ effects: stickySlot.reconfigure(on && !paged() ? stickyLines : []) });
    },
    setWrap() {
      view.dispatch({ effects: wrapSlot.reconfigure(wrap()) });
    },
    selectedText: () => {
      const r = view.state.selection.main;
      return view.state.sliceDoc(r.from, r.to);
    },
    focus: () => view.focus(),
    gotoLine(line, col = 1, to) {
      const l = view.state.doc.line(Math.max(1, Math.min(line, view.state.doc.lines)));
      const pos = Math.min(l.from + col - 1, l.to);
      view.dispatch({
        selection: { anchor: pos },
        effects: to ? [] : intoView(view, pos),
      });
      if (to) showSpot(view, view.state.field(outlineState), line, to);
      view.focus();
    },
    applyEdits(edits) {
      const st = view.state;
      view.dispatch({
        changes: edits.map((e) => ({
          from: offset(st, e.range.start),
          to: offset(st, e.range.end),
          insert: e.text,
        })),
        userEvent: "input.refactor",
      });
    },
    lsp: () => lsp,
    at() {
      const head = view.state.selection.main.head;
      const line = view.state.doc.lineAt(head);
      return { line: line.number - 1, col: head - line.from };
    },
    selection() {
      const pos = (o: number) => {
        const line = view.state.doc.lineAt(o);
        return { line: line.number - 1, col: o - line.from };
      };
      const { from, to } = view.state.selection.main;
      return { start: pos(from), end: pos(to) };
    },
    expression: () => expressionAt(view.state, view.state.selection.main.head, true),
    wordAt() {
      const w = view.state.wordAt(view.state.selection.main.head);
      return w ? view.state.sliceDoc(w.from, w.to) : "";
    },
    seeking(on) {
      const w = on ? view.state.wordAt(view.state.selection.main.head) : null;
      if (!view.dom.isConnected) return;
      view.dispatch({ effects: setSeeking.of(w ? { from: w.from, to: w.to } : null) });
    },
    outline: () => view.state.field(outlineState),
    cursorPoint() {
      const c = view.coordsAtPos(view.state.selection.main.head);
      return c ? { x: c.left, y: c.bottom + 4 } : null;
    },
    hoverCard: () => hoverAtCursor(view, lsp, activate, about),
    async parameterHints() {
      if (!lsp?.ready) return;
      const m = await import("./complete");
      m.showSignature(view, lsp);
    },
    hand(what) {
      if (what === "surround" || what === "template")
        void import("./expand").then((m) => {
          m.templatesIn(view, around);
          if (what === "template") m.pickTemplate(view);
          else void m.surround(view);
        });
      else void handle(view, what, around);
    },
    async find(replace) {
      const m = await import("@codemirror/search");
      if (!searchLoaded) {
        searchLoaded = true;
        view.dispatch({
          effects: searchSlot.reconfigure([
            m.search({ top: true }),
            // Choosing the next one alike is a command of the app, with its own key.
            keymap.of(
              m.searchKeymap.filter(
                (k) => k.run !== m.selectNextOccurrence && k.run !== m.selectSelectionMatches,
              ),
            ),
            EditorState.phrases.of(SEARCH_PHRASES),
          ]),
        });
      }
      m.openSearchPanel(view);
      if (replace) {
        requestAnimationFrame(() =>
          view.dom.querySelector<HTMLInputElement>(".cm-search input[name=replace]")?.focus(),
        );
      }
    },
    async locate(kind) {
      if (!lsp) return [];
      const head = view.state.selection.main.head;
      const line = view.state.doc.lineAt(head);
      return lsp.locate(kind, line.number - 1, head - line.from);
    },
    async measureTyping(n) {
      const frame = () => new Promise<void>((r) => requestAnimationFrame(() => setTimeout(r, 0)));
      const start = view.state.selection.main.head;
      const times: number[] = [];
      for (let i = 0; i < n; i++) {
        const t0 = performance.now();
        view.dispatch({
          changes: { from: start + i, insert: "x" },
          selection: { anchor: start + i + 1 },
          userEvent: "input.type",
        });
        await frame();
        times.push(performance.now() - t0);
      }
      view.dispatch({ changes: { from: start, to: start + n }, userEvent: "delete" });
      return times;
    },
    async convert(encoding) {
      await saving;
      const r = await call<FileInfo>("file.set", { root, path, encoding });
      await reopen(view.state.doc.toString());
      if (isDirty()) await saveNow();
      return r;
    },
    followName:
      build || maySpring
        ? () => {
            const at = view.state.selection.main.head;
            const box = view.coordsAtPos(at);
            void follow(at, box && { x: box.left, y: box.bottom + 4 });
          }
        : undefined,
    destroy() {
      closed = true;
      spring?.destroy();
      sql?.destroy();
      http?.destroy();
      model?.stop();
      dropDisk();
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      clearTimeout(saveTimer);
      clearTimeout(placeTimer);
      document.removeEventListener("visibilitychange", onVisible);
      clearTimeout(tokenTimer);
      clearTimeout(structureTimer);
      dropBuild();
      dropGit();
      changes?.destroy();
      agent?.destroy();
      ghostNow?.destroy();
      who?.destroy();
      arrows?.destroy();
      uses?.destroy();
      inlays?.destroy();
      lsp?.dispose();
      if (openEditors.get(file) === surface) {
        openEditors.delete(file);
        // Keep unsaved text for when the tab is shown again (tabs unmount when hidden).
        if (isDirty()) {
          const mine = { text: view.state.doc.toString(), saved: saved.toString() };
          unsavedText.set(file, mine);
          void autoSaveNow().then(() => {
            if (!isDirty() && unsavedText.get(file) === mine) unsavedText.delete(file);
          });
        }
      }
      view.destroy();
      const last = saving.then(() => {
        doc.close();
        if (leaving.get(file) === last) leaving.delete(file);
      });
      leaving.set(file, last);
    },
  };
  if (!openEditors.has(file)) openEditors.set(file, surface);
  return surface;
}
