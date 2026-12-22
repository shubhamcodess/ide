/** Commits over time, in even steps that suit how long the time is. */
export interface Moment {
  sha: string;
  time: number;
  subject: string;
  who: number;
  files: number;
  added: number;
  removed: number;
}
export interface Step {
  /** Local start, and the start of the next one, in ms. */
  from: number;
  to: number;
  commits: number;
  added: number;
  removed: number;
}
export type StepSize = "day" | "week" | "month" | "quarter" | "year";

const DAY = 86_400_000;
export function stepFor(ms: number): StepSize {
  if (ms <= 45 * DAY) return "day";
  if (ms <= 400 * DAY) return "week";
  if (ms <= 6 * 366 * DAY) return "month";
  return ms <= 20 * 366 * DAY ? "quarter" : "year";
}

/** The start of the step that holds a moment, in local time; weeks start on Monday. */
export function startOf(size: StepSize, ms: number): Date {
  const d = new Date(ms);
  const [y, m, day] = [d.getFullYear(), d.getMonth(), d.getDate()];
  if (size === "day") return new Date(y, m, day);
  if (size === "week") return new Date(y, m, day - ((d.getDay() + 6) % 7));
  if (size === "month") return new Date(y, m, 1);
  if (size === "quarter") return new Date(y, m - (m % 3), 1);
  return new Date(y, 0, 1);
}
/** By the calendar, so a day with a change of the clock is one step too. */
function after(size: StepSize, d: Date): Date {
  const [y, m, day] = [d.getFullYear(), d.getMonth(), d.getDate()];
  if (size === "day") return new Date(y, m, day + 1);
  if (size === "week") return new Date(y, m, day + 7);
  if (size === "month") return new Date(y, m + 1, 1);
  if (size === "quarter") return new Date(y, m + 3, 1);
  return new Date(y + 1, 0, 1);
}

/** Every step from the first commit to now, the empty ones too. */
export function stepsOf(
  list: Pick<Moment, "time" | "added" | "removed">[],
  now = Date.now(),
): { size: StepSize; steps: Step[] } {
  if (!list.length) return { size: "day", steps: [] };
  const times = list.map((c) => c.time * 1000);
  const first = times.reduce((a, b) => Math.min(a, b));
  // A commit can be dated ahead of this computer's clock.
  const last = times.reduce((a, b) => Math.max(a, b), now);
  const size = stepFor(last - first);
  const steps: Step[] = [];
  for (let d = startOf(size, first); d.getTime() <= last; ) {
    const next = after(size, d);
    steps.push({ from: d.getTime(), to: next.getTime(), commits: 0, added: 0, removed: 0 });
    d = next;
  }
  const at = new Map(steps.map((s) => [s.from, s]));
  for (const c of list) {
    const s = at.get(startOf(size, c.time * 1000).getTime());
    if (!s) continue;
    s.commits++;
    s.added += c.added;
    s.removed += c.removed;
  }
  return { size, steps };
}

export function stepName(size: StepSize, s: Step): string {
  const d = new Date(s.from);
  const day = (x: Date, year: boolean) =>
    x.toLocaleDateString(undefined, {
      day: "numeric",
      month: "short",
      ...(year ? { year: "numeric" } : {}),
    });
  if (size === "day") return day(d, true);
  if (size === "week") return `${day(d, false)} – ${day(new Date(s.to - DAY / 2), true)}`;
  if (size === "month") return d.toLocaleDateString(undefined, { month: "long", year: "numeric" });
  if (size === "quarter") return `Q${Math.floor(d.getMonth() / 3) + 1} ${d.getFullYear()}`;
  return String(d.getFullYear());
}

/** A round number at or above `n`, for the top of the scale. */
export function niceTop(n: number): number {
  if (n <= 4) return 4;
  const ten = 10 ** Math.floor(Math.log10(n));
  return ([1, 2, 4, 5, 10].find((k) => k * ten >= n) ?? 10) * ten;
}
