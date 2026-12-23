/** What was done, day by day, and the words for a daily update (northstar §9.4). */

export interface Entry {
  seq: number;
  ts: string;
  type: string;
  repo: string | null;
  branch: string | null;
  ticket: string | null;
  summary: string;
}
export type NoteKind = "note" | "next" | "blocker";
export interface Note {
  id: number;
  ts: string;
  repo: string | null;
  ticket: string | null;
  kind: NoteKind;
  body: string;
}

const two = (n: number) => String(n).padStart(2, "0");
/** The day on this computer's calendar, `YYYY-MM-DD`. */
export const dayOf = (t: Date) => `${t.getFullYear()}-${two(t.getMonth() + 1)}-${two(t.getDate())}`;
/** Noon keeps the day the same when the clocks change. */
export const noon = (day: string) => new Date(`${day}T12:00:00`);
export function shift(day: string, by: number): string {
  const t = noon(day);
  t.setDate(t.getDate() + by);
  return dayOf(t);
}
export function dayName(day: string, today = dayOf(new Date())): string {
  if (day === today) return "Today";
  if (day === shift(today, -1)) return "Yesterday";
  const t = noon(day);
  return t.toLocaleDateString([], {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: t.getFullYear() === noon(today).getFullYear() ? undefined : "numeric",
  });
}
/** Minutes ahead of UTC on that day, which may differ from today's. */
export const offsetOf = (day: string) => -noon(day).getTimezoneOffset();

/** Newest first, put under their days. */
export function byDay<T extends { ts: string }>(list: T[]): { day: string; rows: T[] }[] {
  const out: { day: string; rows: T[] }[] = [];
  for (const e of list) {
    const day = dayOf(new Date(e.ts));
    const last = out[out.length - 1];
    if (last?.day === day) last.rows.push(e);
    else out.push({ day, rows: [e] });
  }
  return out;
}
