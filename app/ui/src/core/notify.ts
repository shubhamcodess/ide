/**
 * Notifications (northstar §24.3 item 19): grouped, actionable, never a storm.
 * Toasts show at most three at a time; errors stay until dismissed; everything
 * is kept in a quiet history the status line opens.
 */
import { createSignal } from "solid-js";

export type NoteKind = "info" | "success" | "error";
export interface NoteAction {
  label: string;
  run: () => void;
}
export interface Note {
  id: number;
  kind: NoteKind;
  text: string;
  at: Date;
  actions?: NoteAction[];
}

const MAX_SHOWN = 3;
const HISTORY = 50;
/** Notices with an action stay this long. */
const ACTION_HIDE_MS = 12_000;
const AUTO_HIDE_MS = 5000;
let next = 1;

const [shown, setShown] = createSignal<Note[]>([]);
const [history, setHistory] = createSignal<Note[]>([]);
const [unread, setUnread] = createSignal(0);

export { history, shown, unread };

export function dismiss(id: number) {
  setShown((list) => list.filter((n) => n.id !== id));
}

/** Adds the way out to an error that has one, wherever it was shown from. */
export const repair: { of?: (text: string) => NoteAction | null } = {};

export function notify(n: { kind?: NoteKind; text: string; actions?: NoteAction[] }): number {
  const fix = n.kind === "error" && !n.actions?.length ? repair.of?.(n.text) : null;
  if (fix) n = { ...n, actions: [fix] };
  const last = shown().at(-1);
  // The same message twice in a row is one notification; with actions the newer one
  // takes its place, so its button acts on what just happened.
  if (last && last.text === n.text) {
    if (!n.actions?.length) return last.id;
    dismiss(last.id);
  }
  const note: Note = {
    id: next++,
    kind: n.kind ?? "info",
    text: n.text,
    at: new Date(),
    actions: n.actions,
  };
  setShown((list) => [...list, note].slice(-MAX_SHOWN));
  setHistory((list) => [note, ...list].slice(0, HISTORY));
  setUnread((u) => u + 1);
  // A notice with an action (Undo, Restore) stays long enough to use it.
  if (note.kind !== "error")
    setTimeout(() => dismiss(note.id), note.actions?.length ? ACTION_HIDE_MS : AUTO_HIDE_MS);
  return note.id;
}

export function markRead() {
  setUnread(0);
}
