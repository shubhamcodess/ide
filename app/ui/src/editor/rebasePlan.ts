/** The rebase being planned: rows newest first, as in the log, and what comes out of them. */
export type Action = "pick" | "reword" | "squash" | "fixup" | "edit" | "drop";

export interface PlanRow {
  sha: string;
  subject: string;
  author: string;
  date: string;
  action: Action;
  /** The new message, for `reword`. */
  message?: string;
}
export interface Coming {
  sha: string;
  subject: string;
  /** How many commits become this one. */
  of: number;
  /** The rebase waits here, to split or change it. */
  stops: boolean;
}

export const ACTIONS: { id: Action; key: string; label: string; short: string; about: string }[] = [
  { id: "pick", key: "k", label: "Keep", short: "Keep", about: "The commit as it is" },
  { id: "reword", key: "r", label: "New message", short: "Reword", about: "The same changes" },
  {
    id: "squash",
    key: "s",
    label: "Join with the one below",
    short: "Join",
    about: "Both messages are kept",
  },
  {
    id: "fixup",
    key: "f",
    label: "Join, drop its message",
    short: "Fix up",
    about: "For a small repair of the one below",
  },
  {
    id: "edit",
    key: "e",
    label: "Stop here, to split or change it",
    short: "Stop",
    about: "The rebase waits until you go on",
  },
  { id: "drop", key: "d", label: "Leave it out", short: "Drop", about: "Its changes go too" },
];

/** What git is given: oldest first. */
export const todoOf = (rows: PlanRow[]) =>
  [...rows].reverse().map((r) => ({
    action: r.action,
    sha: r.sha,
    message: r.action === "reword" ? r.message : undefined,
  }));

/** Why it cannot run yet, if so. */
export function problemOf(rows: PlanRow[]): string {
  const kept = rows.filter((r) => r.action !== "drop");
  const first = kept.at(-1);
  if (!first) return "Every commit is left out.";
  if (first.action === "squash" || first.action === "fixup")
    return "The oldest commit has none below it to join.";
  if (rows.some((r) => r.action === "reword" && !r.message?.trim()))
    return "A commit has no message.";
  return "";
}

export const changedFrom = (rows: PlanRow[], before: string[]) =>
  rows.some((r, i) => r.action !== "pick" || r.sha !== before[i]);

/** The commits as they will be, newest first. */
export function comingOf(rows: PlanRow[]): Coming[] {
  const out: Coming[] = [];
  for (const r of [...rows].reverse()) {
    if (r.action === "drop") continue;
    const below = out[0];
    if ((r.action === "squash" || r.action === "fixup") && below) {
      below.of++;
      continue;
    }
    const subject = r.action === "reword" ? r.message?.trim().split("\n")[0] : r.subject;
    out.unshift({ sha: r.sha, subject: subject || r.subject, of: 1, stops: r.action === "edit" });
  }
  return out;
}

export function moveRow<T>(rows: T[], from: number, to: number): T[] {
  if (from === to || to < 0 || to >= rows.length || !rows[from]) return rows;
  const next = [...rows];
  const [x] = next.splice(from, 1);
  next.splice(to, 0, x as T);
  return next;
}
