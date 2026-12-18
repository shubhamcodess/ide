/**
 * Parameter hints from the language server: a small card above the cursor
 * while it is inside a call. Opens on `(` or `,` (or on demand), follows the
 * cursor, and closes when the cursor leaves the call or on Escape.
 * Ships in the completion chunk, loaded once the server is ready (D-122).
 */
import {
  type EditorState,
  Prec,
  StateEffect,
  StateField,
  type Transaction,
} from "@codemirror/state";
import {
  type EditorView,
  keymap,
  showTooltip,
  type Tooltip,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import type { LspFile, SignatureHelp } from "./lsp";

interface Hint {
  pos: number;
  help: SignatureHelp;
}

const setHint = StateEffect.define<Hint | null>();

const hintField = StateField.define<Hint | null>({
  create: () => null,
  update(v, tr) {
    for (const e of tr.effects) if (e.is(setHint)) return e.value;
    return v && tr.docChanged ? { ...v, pos: tr.changes.mapPos(v.pos) } : v;
  },
  provide: (f) => showTooltip.from(f, (h) => (h ? tooltip(h) : null)),
});

function tooltip(h: Hint): Tooltip {
  return {
    pos: h.pos,
    above: true,
    strictSide: false,
    arrow: false,
    create: () => ({ dom: render(h.help) }),
  };
}

function render(help: SignatureHelp): HTMLElement {
  const total = help.signatures.length;
  const index = Math.min(help.active_signature ?? 0, total - 1);
  const sig = help.signatures[index] ?? { label: "", parameters: [] };
  const dom = document.createElement("div");
  dom.className = "sig-card";
  const line = document.createElement("div");
  line.className = "sig-label";
  const active = sig.active_parameter ?? help.active_parameter;
  const span = active == null ? null : sig.parameters[active]?.span;
  if (span) {
    const strong = document.createElement("strong");
    strong.className = "sig-active";
    strong.textContent = sig.label.slice(span[0], span[1]);
    line.append(sig.label.slice(0, span[0]), strong, sig.label.slice(span[1]));
  } else {
    line.textContent = sig.label;
  }
  dom.append(line);
  if (total > 1) {
    const count = document.createElement("div");
    count.className = "sig-count";
    count.textContent = `${index + 1} of ${total}`;
    dom.append(count);
  }
  return dom;
}

const position = (state: EditorState) => {
  const head = state.selection.main.head;
  const line = state.doc.lineAt(head);
  return { head, line: line.number - 1, col: head - line.from };
};

/** Ask the server at the cursor; show the card, or close it when not in a call. */
async function refresh(view: EditorView, lsp: LspFile, seq: { n: number }) {
  const n = ++seq.n;
  const at = position(view.state);
  const help = await lsp.signature(at.line, at.col);
  if (n !== seq.n || !view.dom.isConnected) return;
  view.dispatch({ effects: setHint.of(help ? { pos: at.head, help } : null) });
}

const sequences = new WeakMap<EditorView, { n: number }>();
const seqOf = (view: EditorView) => {
  let s = sequences.get(view);
  if (!s) {
    s = { n: 0 };
    sequences.set(view, s);
  }
  return s;
};

/** Open the card on demand (the "parameter info" command). */
export function showSignature(view: EditorView, lsp: LspFile) {
  void refresh(view, lsp, seqOf(view));
}

export function signatures(lsp: LspFile) {
  const plugin = ViewPlugin.fromClass(
    class {
      timer: ReturnType<typeof setTimeout> | undefined;
      constructor(readonly view: EditorView) {}
      update(u: ViewUpdate) {
        const open = u.state.field(hintField) !== null;
        const typedTrigger = u.transactions.some(
          (tr) => tr.isUserEvent("input.type") && /[(,]/.test(insertedText(tr)),
        );
        if (!typedTrigger && !(open && (u.docChanged || u.selectionSet))) return;
        clearTimeout(this.timer);
        this.timer = setTimeout(() => void refresh(this.view, lsp, seqOf(this.view)), 120);
      }
      destroy() {
        clearTimeout(this.timer);
        seqOf(this.view).n++;
      }
    },
  );
  const close = (view: EditorView) => {
    if (view.state.field(hintField) === null) return false;
    seqOf(view).n++;
    view.dispatch({ effects: setHint.of(null) });
    return true;
  };
  return [hintField, plugin, Prec.high(keymap.of([{ key: "Escape", run: close }]))];
}

function insertedText(tr: Transaction) {
  let s = "";
  tr.changes.iterChanges((_a, _b, _c, _d, text) => {
    s += text.toString();
  });
  return s;
}
