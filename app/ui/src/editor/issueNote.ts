/**
 * The worst problem of the cursor's line, in words: in the bottom bar, or beside
 * the code where the person wants it there. Never while one types. The note is a
 * box of its own over the empty space right of the code, never part of the
 * line: it wraps downwards only as far as the lines below leave room, so it
 * neither covers code nor moves it. The whole message is in the hover card,
 * which a click on the note opens.
 */

import { type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { createEffect, createRoot, on } from "solid-js";
import { iconElement } from "../kit/icons";
import { isChecked, issuesTouched, type OnLine, worstOn } from "./issues";
import { issueHere, issueWords, setIssueHere } from "./state";

/** Typing is over when the keys rested so long and no list is open. */
const REST = 900;

/** Short messages stay as the server wrote them. */
const LONG = 72;

/** The Java compiler's longest sentences, by what they come down to; the code beside says the rest. */
const PLAIN: [RegExp, string][] = [
  [/^The method .+ must override or implement a supertype method$/, "Overrides nothing"],
  [/^The type \S+ must implement the inherited abstract method (.+)$/, "Must implement $1"],
  [/^The method (.+) is undefined for the type (.+)$/, "$1 is undefined for $2"],
  [
    /^The method (.+) in the type (\S+) is not applicable for the arguments (\(.*\))$/,
    "$2.$1 does not take $3",
  ],
];

/**
 * A long message in fewer words: classes without their package, methods
 * without their parameters. Where the types are the point (a call that does
 * not fit), they stay.
 */
export function brief(message: string): string {
  let text = message.replace(/\s+/g, " ").trim();
  if (text.length <= LONG) return text;
  if (!/^The import /.test(text)) text = text.replace(/\b(?:[a-z_]\w*\.)+(?=[A-Z])/g, "");
  if (!/not applicable|undefined/.test(text))
    text = text.replace(/([\w$>])\([^()]*,[^()]*\)/g, "$1(…)");
  for (const [long, plain] of PLAIN) if (long.test(text)) return text.replace(long, plain);
  return text;
}

/** Free space beside the code: from `left`, over `rows` rows. */
export interface Room {
  left: number;
  width: number;
  rows: number;
}

/**
 * Where the note goes. `ends` are the right edges of the rows from the
 * cursor's line down. Starting further right clears more rows; the first
 * place where the whole text fits wins, else the one with the most room.
 */
export function placeNote(
  ends: number[],
  limit: number,
  textWidth: number,
  gap: number,
  widest: number,
): Room | null {
  let best: Room | null = null;
  let left = 0;
  for (let i = 0; i < ends.length; i++) {
    const next = Math.max(left, (ends[i] ?? 0) + gap);
    if (i > 0 && next === left) continue;
    left = next;
    const width = Math.min(limit - left, widest);
    if (width < Math.min(160, textWidth)) break;
    let rows = 0;
    while (rows < ends.length && (ends[rows] ?? 0) + gap <= left) rows++;
    // Words never fill a row to its end.
    const need = textWidth <= width ? 1 : Math.ceil((textWidth * 1.12) / width);
    if (need <= rows) return { left, width, rows: need };
    if (!best || width * rows > best.width * best.rows) best = { left, width, rows };
  }
  // Two or three words of a sentence say nothing: the sign alone is better.
  return best && best.width * best.rows >= textWidth * 0.7 ? best : null;
}

const MAX_ROWS = 4;
const ROW = 18;
/** Padding, icon and its gap. */
const EXTRA = 36;
const WIDEST = 460;

type Placed = { x: number; y: number; h: number; room: Room | null } | null;

export const issueNote = (open: (view: EditorView, at: number) => void) =>
  ViewPlugin.fromClass(
    class {
      dom = document.createElement("div");
      words = document.createElement("span");
      now: OnLine | null = null;
      textWidth = 0;
      scrolled = 0;
      typing: ReturnType<typeof setTimeout> | undefined;
      /** What it told the bottom bar, to take back only that. */
      told: ReturnType<typeof issueHere> = null;
      unwatch: () => void;
      constructor(readonly view: EditorView) {
        this.dom.className = "cm-issue-note";
        this.dom.setAttribute("aria-hidden", "true");
        this.dom.hidden = true;
        this.dom.addEventListener("mousedown", (e) => {
          e.preventDefault();
          if (this.now) open(view, this.now.from);
        });
        this.onScroll = this.onScroll.bind(this);
        this.unwatch = createRoot((end) => {
          createEffect(on(issueWords, () => this.pick(), { defer: true }));
          return end;
        });
        view.scrollDOM.append(this.dom);
        view.scrollDOM.addEventListener("scroll", this.onScroll, { passive: true });
      }
      /** Sideways, the room changes; up and down the note moves with the text. */
      onScroll() {
        if (this.view.scrollDOM.scrollLeft === this.scrolled) return;
        this.scrolled = this.view.scrollDOM.scrollLeft;
        this.place();
      }
      /** The word one is at is not finished: its line keeps quiet until the keys rest. */
      rest() {
        clearTimeout(this.typing);
        this.view.dom.classList.add("cm-typing");
        this.typing = setTimeout(() => {
          if (this.view.dom.ownerDocument.querySelector(".cm-tooltip-autocomplete"))
            return this.rest();
          this.rested();
          this.pick();
        }, REST);
      }
      rested() {
        clearTimeout(this.typing);
        this.typing = undefined;
        this.view.dom.classList.remove("cm-typing");
      }
      update(u: ViewUpdate) {
        if (
          u.docChanged &&
          u.transactions.some((t) => t.isUserEvent("input") || t.isUserEvent("delete"))
        )
          this.rest();
        else if (
          this.typing &&
          u.selectionSet &&
          !u.docChanged &&
          u.state.doc.lineAt(u.state.selection.main.head).number !==
            u.state.doc.lineAt(u.startState.selection.main.head).number
        )
          this.rested();
        if (u.focusChanged && u.view.hasFocus) this.pick();
        else if (u.docChanged || u.selectionSet || issuesTouched(u.transactions)) this.pick();
        else if (this.now && (u.geometryChanged || u.viewportChanged)) this.place();
      }
      pick() {
        const { state } = this.view;
        // Only once the check is done: nothing to draw or lay out while typing.
        const found =
          issueWords() !== "off" && !this.typing && isChecked(state)
            ? worstOn(state, state.doc.lineAt(state.selection.main.head))
            : null;
        const had = this.now;
        this.now = found;
        const bar = issueWords() === "bar";
        this.tell(bar ? found : null);
        if (!found || bar) {
          this.dom.hidden = true;
          this.now = bar ? null : found;
          return;
        }
        if (had?.message !== found.message || had.severity !== found.severity) {
          this.words.textContent = brief(found.message);
          this.dom.className = `cm-issue-note ${found.severity}`;
          this.dom.replaceChildren(
            iconElement(found.severity === "error" ? "error" : "warning", 12),
            this.words,
          );
          this.textWidth = 0;
        }
        this.place();
      }
      /** Only the editor one is in speaks in the bottom bar. */
      tell(found: OnLine | null) {
        if (!found) {
          if (this.told && issueHere() === this.told) setIssueHere(null);
          this.told = null;
          return;
        }
        if (!this.view.hasFocus && issueHere() !== this.told) return;
        this.told = {
          text: brief(found.message),
          full: found.message,
          severity: found.severity,
          open: () => open(this.view, found.from),
        };
        setIssueHere(this.told);
      }
      place() {
        this.view.requestMeasure({
          key: this,
          read: (v) => this.read(v),
          write: (p) => this.write(p),
        });
      }
      read(v: EditorView): Placed {
        if (!this.now || this.now.from > v.state.doc.length) return null;
        const line = v.state.doc.lineAt(this.now.from);
        let end: { left: number; right: number; top: number; bottom: number } | null =
          v.coordsAtPos(line.to, -1) ?? v.coordsAtPos(line.to);
        const at = v.domAtPos(line.from).node;
        const el = (at instanceof HTMLElement ? at : at.parentElement)?.closest(".cm-line");
        if (!end || !el) return null;
        // It goes after the usage count at the line's end.
        const uses = el.querySelector(".cm-uses")?.getBoundingClientRect();
        if (uses) end = { ...end, right: uses.right };
        if (!this.textWidth) {
          const ctx = document.createElement("canvas").getContext("2d");
          if (ctx) {
            const css = getComputedStyle(this.dom);
            ctx.font = `${css.fontWeight} ${css.fontSize} ${css.fontFamily}`;
            this.textWidth = ctx.measureText(this.words.textContent ?? "").width;
          }
        }
        const box = v.scrollDOM.getBoundingClientRect();
        const h = end.bottom - end.top;
        // The floating tools of the editor lie over its top right corner.
        const tools = v.dom
          .closest(".editor")
          ?.querySelector(".editor-tools")
          ?.getBoundingClientRect();
        const beside = tools && end.top < tools.bottom && end.top + ROW * MAX_ROWS > tools.top;
        const limit = (beside ? tools.left : box.left + v.scrollDOM.clientWidth) - 14;
        // Right edges by note row: what each row of the note would lie on.
        const ends = Array<number>(MAX_ROWS).fill(end.right);
        const range = document.createRange();
        const bottom = end.top + MAX_ROWS * ROW + 4;
        for (let next = el.nextElementSibling; next; next = next.nextElementSibling) {
          const lies = next.getBoundingClientRect();
          if (lies.top >= bottom) break;
          range.selectNodeContents(next);
          const right = next.textContent ? range.getBoundingClientRect().right : 0;
          for (let i = 1; i < MAX_ROWS; i++)
            if (end.top + (i + 1) * ROW + 4 > lies.top && end.top + i * ROW < lies.bottom)
              ends[i] = Math.max(ends[i] ?? 0, right);
        }
        const room = placeNote(ends, limit, this.textWidth + EXTRA, 22, WIDEST);
        const { scrollLeft, scrollTop } = v.scrollDOM;
        // The line fills the view: its red number says it, and opens the card too.
        if (!room && end.right + 8 > limit - 20) return null;
        const x = (room?.left ?? end.right + 8) - box.left + scrollLeft;
        return { x, y: end.top - box.top + scrollTop, h, room };
      }
      write(p: Placed) {
        const { dom, words } = this;
        // Out of sight, folded, or the line runs past the edge.
        dom.hidden = !p;
        if (!p) return;
        dom.classList.toggle("small", !p.room);
        dom.style.left = `${Math.round(p.x)}px`;
        dom.style.top = `${Math.round(p.y + (p.h - ROW - 2) / 2)}px`;
        dom.style.maxWidth = p.room ? `${Math.floor(p.room.width)}px` : "";
        words.style.webkitLineClamp = String(p.room?.rows ?? 1);
      }
      destroy() {
        this.rested();
        this.unwatch();
        this.tell(null);
        this.view.scrollDOM.removeEventListener("scroll", this.onScroll);
        this.dom.remove();
      }
    },
  );
