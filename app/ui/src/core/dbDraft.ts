/** The query books of each connection, and what ran before. Kept on this computer only. */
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

/** One text of a connection, with a name. It is kept by itself; as a file when one wants that. */
export interface Book {
  key: string;
  name: string;
  text: string;
  /** The `.sql` file it came from or was saved as. */
  file?: { root: string; path: string };
  /** The text as the file has it. */
  saved?: string;
}
interface Shelf {
  open: string;
  books: Book[];
}
export interface Ran {
  sql: string;
  at: number;
}
const BOOKS = "db.books";
/** From before there were several to a connection. */
const DRAFTS = "db.drafts";
const RAN = "db.ran";
const KEPT = 60;
const LONG = 400_000;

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

const fromDrafts = (): Record<string, Shelf> =>
  Object.fromEntries(
    Object.entries(read<Record<string, Omit<Book, "key" | "name">>>(DRAFTS, {})).map(([k, d]) => [
      k,
      { open: "1", books: [{ ...d, key: "1", name: "Query 1" }] },
    ]),
  );
const [shelves, setShelves] = createSignal<Record<string, Shelf>>(
  read(BOOKS, null) ?? fromDrafts(),
);
const EMPTY: Shelf = { open: "1", books: [{ key: "1", name: "Query 1", text: "" }] };
const shelf = (id: string): Shelf => shelves()[at(id)] ?? EMPTY;
function put(id: string, s: Shelf) {
  const { [at(id)]: _, ...rest } = shelves();
  // The latest last; the oldest go first when there are many.
  const next = { ...rest, [at(id)]: s };
  setShelves(next);
  write(
    BOOKS,
    Object.fromEntries(
      Object.entries(next)
        .slice(-40)
        .map(([k, v]) => [k, { ...v, books: v.books.filter((b) => b.text.length < LONG) }]),
    ),
  );
}

export const booksOf = (id: string) => shelf(id).books;
export const openBook = (id: string): Book => {
  const s = shelf(id);
  return s.books.find((b) => b.key === s.open) ?? s.books[0] ?? (EMPTY.books[0] as Book);
};
export const bookOf = (id: string, key: string) => shelf(id).books.find((b) => b.key === key);
export const showBook = (id: string, key: string) => put(id, { ...shelf(id), open: key });
export const keepBook = (id: string, key: string, change: Partial<Book>) =>
  put(id, {
    ...shelf(id),
    books: shelf(id).books.map((b) => (b.key === key ? { ...b, ...change } : b)),
  });
const freeName = (books: Book[]) => {
  let n = 1;
  while (books.some((b) => b.name === `Query ${n}`)) n++;
  return `Query ${n}`;
};
export function addBook(id: string, given: Partial<Omit<Book, "key">> = {}): string {
  const s = shelf(id);
  const key = String(Math.max(0, ...s.books.map((b) => Number(b.key))) + 1);
  put(id, { open: key, books: [...s.books, { name: freeName(s.books), text: "", ...given, key }] });
  return key;
}
/** Gives the way back. The last one leaves an empty one behind. */
export function closeBook(id: string, key: string): () => void {
  const was = shelf(id);
  const i = was.books.findIndex((b) => b.key === key);
  const gone = was.books[i];
  const books = was.books.filter((b) => b.key !== key);
  const next = books[Math.min(i, books.length - 1)];
  put(id, next ? { open: was.open === key ? next.key : was.open, books } : EMPTY);
  return () => {
    if (!gone) return;
    const now = shelf(id).books.filter((b) => b.text || b.name !== "Query 1" || books.length);
    // Its number may be somebody else's by now.
    const own = now.some((b) => b.key === key)
      ? String(Math.max(...now.map((b) => Number(b.key))) + 1)
      : key;
    const name =
      /^Query \d+$/.test(gone.name) && now.some((b) => b.name === gone.name)
        ? freeName(now)
        : gone.name;
    put(id, {
      open: own,
      books: [...now.slice(0, i), { ...gone, key: own, name }, ...now.slice(i)],
    });
  };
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
