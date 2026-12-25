/** What is written in the query pane, by connection, and what ran before. Kept on this computer only. */
import { createSignal } from "solid-js";
import { type Conn, choose, openDb, place } from "./db";
import type { Asked } from "./dbEntity";

/** What a parameter is sent with: a number or a text, always a text, or several. */
export type Given = string | null | { text: string } | { list: string[]; text: boolean };
/** Where a statement came from, and what is known of its parameters. */
export interface Origin {
  name: string;
  asked: Asked[];
  notes: string[];
}

export interface Draft {
  text: string;
  /** The `.sql` file it came from. */
  file?: { root: string; path: string };
  /** The text as the file has it. */
  saved?: string;
}
export interface Ran {
  sql: string;
  at: number;
}
const DRAFTS = "db.drafts";
const RAN = "db.ran";
const KEPT = 60;
const LONG = 100_000;

const read = <T>(key: string, none: T): T => {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "null") as T | null) ?? none;
  } catch {
    return none;
  }
};
const write = (key: string, value: unknown) => {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // No room: it stays for this session.
  }
};
const at = (id: string) => `${place()}\n${id}`;

const [drafts, setDrafts] = createSignal(read<Record<string, Draft>>(DRAFTS, {}));
export const draftOf = (id: string): Draft => drafts()[at(id)] ?? { text: "" };
export function keepDraft(id: string, d: Draft) {
  const { [at(id)]: _, ...rest } = drafts();
  // The latest last; the oldest go first when there are many.
  const next = { ...rest, ...(d.text || d.file ? { [at(id)]: d } : {}) };
  setDrafts(next);
  write(
    DRAFTS,
    Object.fromEntries(
      Object.entries(next)
        .filter(([, x]) => x.text.length < LONG)
        .slice(-40),
    ),
  );
}

const [ran, setRan] = createSignal(read<Record<string, Ran[]>>(RAN, {}));
export const ranOn = (id: string): Ran[] => ran()[at(id)] ?? [];
export function remember(id: string, sql: string) {
  if (sql.length > 20_000) return;
  const list = [{ sql, at: Date.now() }, ...ranOn(id).filter((r) => r.sql !== sql)].slice(0, KEPT);
  setRan({ ...ran(), [at(id)]: list });
  write(RAN, ran());
}
export function clearRan(id: string) {
  const { [at(id)]: _, ...rest } = ran();
  setRan(rest);
  write(RAN, rest);
}

/** Text to put at the end of the pane, and whether it runs at once. */
export const [wanted, setWanted] = createSignal<{ id: string; sql: string; run: boolean } | null>(
  null,
);
const origins = new Map<string, Origin>();
const key = (sql: string) => sql.trim().replace(/;\s*$/, "");
export const originOf = (sql: string): Origin | undefined => origins.get(key(sql));
export function toQuery(c: Pick<Conn, "id">, sql: string, run = false, origin?: Origin) {
  if (origin) origins.set(key(sql), origin);
  choose(c.id);
  setWanted({ id: c.id, sql, run });
  openDb("query");
}
