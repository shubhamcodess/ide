/** The passes of a conversation: each message of the person and what came of it. */
import type { Step } from "./agentText";

export interface Pass {
  n: number;
  words: string;
  /** How the answer begins. */
  answer: string;
}
/** The first words of a text, on one line and without its marks. */
const start = (t: string) =>
  t
    .slice(0, 600)
    .replace(/```[^\n]*\n?/g, " ")
    .replace(/^\s*(#{1,6}|[-*>]|\d+\.)\s+/gm, "")
    .replace(/\*\*|`/g, "")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 220);

export function passesOf(steps: readonly Step[]): Pass[] {
  const out: Pass[] = [];
  for (const s of steps) {
    if (s.kind !== "said") continue;
    const last = out.at(-1);
    if (s.who === "person") {
      const with_ = s.pieces?.length || s.pictures?.length ? "What you attached" : "Your message";
      out.push({ n: s.n, words: start(s.text) || with_, answer: "" });
    } else if (s.who === "agent" && last && !last.answer) last.answer = start(s.text);
  }
  return out;
}
/** Which pass one reads: the last that begins above the line `at`. */
export function passAt(tops: readonly { n: number; top: number }[], at: number) {
  return (tops.findLast((t) => t.top <= at) ?? tops[0])?.n;
}
