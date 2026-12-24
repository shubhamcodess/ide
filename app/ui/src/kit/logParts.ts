/** What of an output is copied or saved: all of it, or a part. */
import { plain } from "../editor/logPaint";
import type { OutLine } from "./Output";

export interface Part {
  label: string;
  lines: OutLine[];
}
const RECENT_MS = 5 * 60_000;

/** The text of lines: no colour codes, and who wrote each when there are several. */
export const textOf = (lines: OutLine[]) =>
  lines.map((l) => (l.from ? `${l.from.text} | ` : "") + plain(l.text)).join("\n");

/** A stack trace printed by itself has no level, or that of the line before: its head, its frames, its causes. */
const TRACE =
  /^(Exception in thread |Caused by: |\s+at [\w$./<>]+\(|\s+\.\.\. \d+|\s*Suppressed: |([\w$]+\.)+\w*(Exception|Error|Throwable)(:|$))/;
const bad = (l: OutLine) =>
  /^(error|fatal|severe)$/i.test(l.level ?? "") ||
  (!/^(warn|debug|trace)/i.test(l.level ?? "") && TRACE.test(plain(l.text)));

/** The parts one may want; one that is the same as all, or empty, is not offered. */
export function partsOf(o: {
  all: OutLine[];
  /** What a filter leaves. */
  shown: OutLine[];
  picked: OutLine[];
}): Part[] {
  const { all } = o;
  const end = all[all.length - 1]?.at_ms;
  const recent = end ? all.filter((l) => (l.at_ms ?? end) >= end - RECENT_MS) : all;
  const less = (label: string, lines: OutLine[]) =>
    lines.length && lines.length < all.length ? [{ label, lines }] : [];
  return [
    ...(o.picked.length ? [{ label: "Selected lines", lines: o.picked }] : []),
    ...less("What the filter shows", o.shown),
    { label: "Everything", lines: all },
    ...less("Errors with stack traces", all.filter(bad)),
    ...less("The last 5 minutes", recent),
  ];
}

/** `pet-clinic 2026-12-24 21.05.09.log`, in the time of this computer. */
export function fileNameOf(name: string, now = new Date()) {
  const two = (n: number) => String(n).padStart(2, "0");
  const day = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
  const time = [now.getHours(), now.getMinutes(), now.getSeconds()].map(two).join(".");
  return `${name.replace(/[^\p{L}\p{N}._ -]+/gu, "-") || "output"} ${day} ${time}.log`;
}
