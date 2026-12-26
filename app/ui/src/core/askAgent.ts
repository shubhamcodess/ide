/** "Ask an agent" in the menus of other tools: a log, a failed test, a message, a row. */
import type { Piece } from "./agentText";
import type { MenuEntry } from "./menu";
import { isOn } from "./tools";

export interface About {
  piece: Piece;
  /** Words to begin with; the person changes them as they like. */
  text?: string;
  /** The project it is of. */
  root?: string;
}
/** Longer things are cut in the middle: the beginning and the end say most. */
const MOST = 60_000;
export const cutMiddle = (t: string, most = MOST) =>
  t.length <= most
    ? t
    : `${t.slice(0, most / 2)}\n… ${t.length - most} characters left out …\n${t.slice(-most / 2)}`;

export function askNow(q: About) {
  const piece = { ...q.piece, text: cutMiddle(q.piece.text) };
  void import("./agents").then((a) => a.askAgent({ ...q, piece }));
}
/** The entry for a menu, with a line before it; nothing when agents are switched off. */
export const askEntry = (label: string, q: () => About): MenuEntry[] =>
  isOn("agents") ? ["-", { label, run: () => askNow(q()) }] : [];
