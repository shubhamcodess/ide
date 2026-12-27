/**
 * The line one types in a terminal, read off the screen: whatever shell it is,
 * and however the line came there (typed, pasted, from the history, completed).
 * Nothing is asked of the shell, and none of its files are changed (ADR-0109).
 */
import type { IBufferCell, IMarker, Terminal } from "@xterm/xterm";

/** So many blanks after the line are the way to a prompt at the right. */
const GAP = "    ";
const ROWS = 40;

export class LineReader {
  /** Where the cursor stood when the line began: behind the prompt. */
  private mark: IMarker | undefined;
  private x = 0;
  private begun = false;
  /** What was typed, as long as it was only letters; null after other keys. */
  private plain: string | null = "";

  /** Whether the line that was begun before is found on the screen. */
  private found = false;
  /** That line with its last blanks; null with the cursor in the middle of it. */
  private old: string | null = null;
  /** Another line was begun since. */
  private done = false;

  constructor(
    private readonly term: Terminal,
    /** What stood on the line when this terminal was shown last. */
    private readonly before = "",
  ) {
    // Until something is typed the cursor rests where the prompt ends.
    term.onWriteParsed(() => {
      if (!this.begun) this.rest();
    });
  }

  private rest() {
    const b = this.term.buffer.active;
    this.found = !this.done && !!this.before && this.again();
    if (this.found) return;
    if (this.mark?.line === b.baseY + b.cursorY && !this.mark.isDisposed) {
      this.x = b.cursorX;
      return;
    }
    this.mark?.dispose();
    this.mark = this.term.registerMarker(0);
    this.x = b.cursorX;
  }

  /** Marks where the line of before begins, if the cursor rests on it. */
  private again(): boolean {
    const b = this.term.buffer.active;
    const last = b.baseY + b.cursorY;
    let first = last;
    while (first > 0 && last - first < ROWS && b.getLine(first)?.isWrapped) first--;
    let text = "";
    for (let y = first; y < last; y++) text += b.getLine(y)?.translateToString(false) ?? "";
    text += b.getLine(last)?.translateToString(false, 0, b.cursorX) ?? "";
    text = (text + this.after(last, b.cursorX)).trimEnd();
    if (!text.endsWith(this.before)) return false;
    const at = text.length - this.before.length;
    this.mark?.dispose();
    this.mark = this.term.registerMarker(first + Math.floor(at / this.term.cols) - last);
    this.x = at % this.term.cols;
    const blanks = (last - first) * this.term.cols + b.cursorX - text.length;
    this.old = blanks >= 0 ? this.before + " ".repeat(blanks) : null;
    return true;
  }

  private begin() {
    this.begun = true;
    this.plain = this.found ? this.old : "";
    this.found = false;
  }

  /** Before keys go to the shell. */
  keys(data: string) {
    if (!this.begun) {
      this.rest();
      this.begin();
    }
    if (this.plain === null) return;
    if (data === "\u007f") this.plain = this.plain.slice(0, -1);
    else if ([...data].every((c) => c >= " " && c !== "\u007f")) this.plain += data;
    else this.plain = null;
  }

  /** The line went to the shell, or was given up. */
  over() {
    this.done = true;
    this.begun = false;
    this.plain = "";
  }

  /** What was typed, though it may not stand there yet; null after other keys than letters. */
  typed(): string | null {
    return this.begun ? this.plain : null;
  }

  /** The line; null where it cannot be told for sure. */
  read(): string | null {
    if (!this.begun && this.found) this.begin();
    const b = this.term.buffer.active;
    if (!this.begun || b.type !== "normal" || !this.mark || this.mark.isDisposed) return null;
    const last = b.baseY + b.cursorY;
    if (last < this.mark.line || last - this.mark.line > ROWS) return null;
    let text = "";
    for (let y = this.mark.line; y <= last; y++) {
      const from = y === this.mark.line ? this.x : 0;
      const row = b.getLine(y);
      if (!row) return null;
      if (y < last) text += row.translateToString(false, from);
      else text += row.translateToString(false, from, b.cursorX) + this.after(y, b.cursorX);
    }
    const plain = this.plain?.trimEnd() ?? null;
    if (plain !== null && text.trimEnd() !== plain) {
      if (!plain || !text.trimEnd().endsWith(plain)) return null;
      // Typed while something still ran: the prompt came between. Now it is known where.
      const at = this.x + text.trimEnd().length - plain.length;
      const row = this.mark.line + Math.floor(at / this.term.cols);
      this.mark.dispose();
      this.mark = this.term.registerMarker(row - last);
      this.x = at % this.term.cols;
      return plain;
    }
    return text.trimEnd();
  }

  /** What stands behind the cursor, without a shell's own grey suggestion. */
  private after(y: number, x: number): string {
    const row = this.term.buffer.active.getLine(y);
    let text = "";
    for (let i = x; row && i < row.length; i++) {
      const c = row.getCell(i);
      const grey = c?.isDim() || greyish(c);
      if (!c || (grey && c.getChars())) break;
      if (c.getWidth()) text += c.getChars() || " ";
      if (text.endsWith(GAP)) return text.slice(0, -GAP.length);
    }
    return text;
  }
}

/** Grey, as shells write what they only suggest; the colours of a command are not. */
function greyish(c: IBufferCell | undefined): boolean {
  const n = c?.getFgColor() ?? 0;
  if (c?.isFgPalette()) return n === 8 || n >= 232;
  if (!c?.isFgRGB()) return false;
  const parts = [n >> 16, (n >> 8) & 255, n & 255];
  return Math.max(...parts) - Math.min(...parts) < 24;
}
