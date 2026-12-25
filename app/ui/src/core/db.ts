/** Databases as the window needs them: connections, what may be changed, failures in plain words. */
import { createSignal } from "solid-js";
import type { Entity, Wish } from "./dbEntity";
import { place, roots } from "./kafka";
import { openView } from "./layout";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";

export { many, message, place, roots } from "./kafka";

/** What is kept of a connection; never a password. */
export interface Saved {
  id: string;
  name: string;
  url: string;
  user?: string;
  driver?: string;
  jar?: string;
  /** The project whose libraries have the driver. */
  root?: string;
  writes: boolean;
  production?: boolean;
  color?: string;
}
export interface Conn {
  id: string;
  name: string;
  from: "run" | "file" | "container" | "own";
  /** The service, the module or the container. */
  of: string;
  profile: string | null;
  running: boolean;
  engine: string | null;
  engine_name: string | null;
  url: string;
  user: string;
  password: boolean;
  local: boolean;
  writes: boolean;
  /** Writing to other machines is off for all. */
  writes_locked: boolean;
  production: boolean;
  color: string | null;
  missing: string[];
  in_memory: boolean;
  file: string | null;
  open: boolean;
  own: Saved | null;
}
export interface Table {
  schema: string | null;
  name: string;
  kind: string;
  note: string | null;
}
export interface Ref {
  name: string | null;
  schema: string | null;
  table: string;
  column: string;
  to: string;
}
export interface Detail {
  columns: {
    name: string;
    type: string;
    size: number;
    scale: number;
    null: boolean;
    default: string | null;
    note: string | null;
  }[];
  key: string[];
  refers: Ref[];
  referred: Ref[];
  indexes: { name: string; column: string | null; unique: boolean }[];
  create: string;
}
export interface Info {
  product: string;
  version: string;
  driver: string;
  schema: string | null;
  catalog: string | null;
  quote: string;
  engine: string | null;
}
/** A value as text, null, or the beginning of a long one. */
export type Cell = string | null | { text: string; length: number };
export interface Column {
  name: string;
  type: string;
  kind: "number" | "time" | "boolean" | "bytes" | "text";
  table: string | null;
}
/** A routine, sequence, trigger, type or event. */
export interface Thing {
  schema: string | null;
  kind: string;
  name: string;
  /** The table of a trigger. */
  of: string | null;
  note: string | null;
  key: string | null;
}
export interface Look {
  parameters: { name: string; way: string; type: string; default: string }[] | null;
  facts: [string, string][];
  made: string | null;
  refused: string[];
}
/** What a table has that is not in `Detail`; null where this database does not say it. */
export interface Parts {
  constraints: { name: string; kind: string; text: string }[] | null;
  triggers: { name: string; note: string; text: string }[] | null;
  made: string | null;
}
export type Tab = "tables" | "query" | "migrations" | "connections";

// --- which one is looked at -------------------------------------------------------

export const [conns, setConns] = createSignal<Conn[] | null>(null);
export const [notes, setNotes] = createSignal<string[]>([]);
export const [tab, setTab] = createSignal<Tab>("tables");
export const keyOf = (t: { schema: string | null; name: string }) => `${t.schema ?? ""}.${t.name}`;
/** The table that is shown, and what its rows are asked for. */
export const [shown, setShown] = createSignal<{ table: Table; where: string } | null>(null);
/** The entity whose rows are shown in place of a table. */
export const [entity, setEntity] = createSignal<{
  of: Entity;
  wish: Wish;
  against?: boolean;
} | null>(null);
/** The routine, sequence or the like that is shown in place of a table. */
export const [thing, setThing] = createSignal<Thing | null>(null);
/** Which side of a table is shown. */
export type Side = "rows" | "columns" | "constraints" | "triggers" | "create";
export const [side, setSide] = createSignal<Side>("rows");
/** What each open connection says about itself, its tables and what was read of them. */
export const [infos, setInfos] = createSignal<Record<string, Info>>({});
export const [tables, setTables] = createSignal<Record<string, Table[]>>({});
export const [details, setDetails] = createSignal<Record<string, Detail>>({});
export const [things, setThings] = createSignal<Record<string, Thing[]>>({});
export const [parts, setParts] = createSignal<Record<string, Parts>>({});
export const [looksOf, setLooksOf] = createSignal<Record<string, Look>>({});

const LAST = "db.last";
const readLast = (): Record<string, string> => {
  try {
    return JSON.parse(localStorage.getItem(LAST) ?? "{}") as Record<string, string>;
  } catch {
    return {};
  }
};
const [last, setLast] = createSignal(readLast());
/** Nothing is opened by itself: only what one chose here, now or before. */
export const current = (): Conn | undefined => conns()?.find((c) => c.id === last()[place()]);

export function choose(id: string) {
  if (current()?.id !== id) {
    setShown(null);
    setEntity(null);
    setThing(null);
  }
  const next = { ...last(), [place()]: id };
  setLast(next);
  localStorage.setItem(LAST, JSON.stringify(next));
}

let looks = 0;
export async function refresh() {
  const mine = ++looks;
  const r = await call<{ connections: Conn[]; notes: string[] }>(
    "db.list",
    { roots: roots(), keep: last()[place()] ?? "" },
    60_000,
  );
  if (mine !== looks) return;
  setConns(r.connections);
  setNotes(r.notes);
}

export const ask = <T>(id: string, command: string, params: object = {}, timeoutMs = 120_000) =>
  call<T>(command, { id, ...params }, timeoutMs);

const without = <T>(id: string, all: Record<string, T>) =>
  Object.fromEntries(Object.entries(all).filter(([k]) => k !== id && !k.startsWith(`${id}\n`)));
/** What was read of single tables and objects. */
function forgetParts(id: string) {
  setDetails(without(id, details()));
  setParts(without(id, parts()));
  setLooksOf(without(id, looksOf()));
}
/** Forgets what was read, so that the next look asks again. */
export function forget(id: string) {
  setTables(without(id, tables()));
  setThings(without(id, things()));
  forgetParts(id);
  setInfos(without(id, infos()));
}
/** Opens it and reads the names of its tables. */
export async function load(id: string) {
  const info = await ask<Info>(id, "db.open");
  setInfos({ ...infos(), [id]: info });
  setConns(conns()?.map((c) => (c.id === id ? { ...c, open: true } : c)) ?? null);
  const r = await ask<{ tables: Table[] }>(id, "db.tables");
  // After a change of the structure nothing old may stay beside it.
  forgetParts(id);
  setTables({ ...tables(), [id]: r.tables });
  // The tables do not wait for the rest; where it is refused the tree has less.
  void ask<{ objects: Thing[] }>(id, "db.objects")
    .then((o) => setThings({ ...things(), [id]: o.objects }))
    .catch(() => {});
}
/** Asked once at a time: a tree and a page may want the same. */
const asked = new Map<string, Promise<unknown>>();
function once<T>(
  at: string,
  all: () => Record<string, T>,
  set: (all: Record<string, T>) => void,
  read: () => Promise<T>,
): Promise<T> {
  const known = all()[at];
  if (known) return Promise.resolve(known);
  const runs = asked.get(at) as Promise<T> | undefined;
  if (runs) return runs;
  const p = read()
    .then((v) => {
      set({ ...all(), [at]: v });
      return v;
    })
    .finally(() => asked.delete(at));
  asked.set(at, p);
  return p;
}
export const isView = (t: Table) => /view/i.test(t.kind);
export const partsOf = (id: string, t: Table) =>
  once(`${id}\n${keyOf(t)}\nparts`, parts, setParts, () =>
    ask<Parts>(id, "db.parts", { schema: t.schema ?? "", table: t.name, view: isView(t) }),
  );
export const thingKey = (t: Thing) =>
  [t.schema ?? "", t.kind, t.name, t.of ?? "", t.key ?? ""].join("\u0001");
export const lookAt = (id: string, t: Thing) =>
  once(`${id}\n${thingKey(t)}`, looksOf, setLooksOf, () => ask<Look>(id, "db.object", t));
export const detailOf = (id: string, t: Table) =>
  once(`${id}\n${keyOf(t)}`, details, setDetails, () =>
    ask<Detail>(id, "db.table", { schema: t.schema ?? "", table: t.name }),
  );
export async function shut(id: string) {
  await ask(id, "db.close");
  forget(id);
  setConns(conns()?.map((c) => (c.id === id ? { ...c, open: false } : c)) ?? null);
}

export function openDb(at?: Tab) {
  if (at) setTab(at);
  openView("database", { singleton: true, where: "bottom" });
}
export function openTable(table: Table, where = "") {
  setEntity(null);
  setThing(null);
  setShown({ table, where });
  openDb("tables");
}

export function openThing(t: Thing) {
  setEntity(null);
  setShown(null);
  setThing(t);
  openDb("tables");
}

/** Shows the database that a run setting names, or that its service has open. */
export async function openOf(run: string, name: string) {
  const use = async (c: Conn) => {
    // Chosen first: of two services with one database, the list then names this one.
    choose(c.id);
    openDb("tables");
    await refresh().catch(() => {});
    if (!current()) setConns([c, ...(conns() ?? [])]);
  };
  try {
    const r = await call<{ connections: Conn[] }>("db.list", { run }, 60_000);
    const only = r.connections[0];
    if (!only) return notify({ kind: "info", text: `${name} names no database in its settings.` });
    if (r.connections.length === 1) return void (await use(only));
    openPicker({
      title: `Databases of ${name}`,
      placeholder: "Which one",
      items: () =>
        r.connections.map((c) => ({
          id: c.id,
          label: c.name,
          description: c.url,
          icon: "database" as const,
          run: () => void use(c),
        })),
    });
  } catch (e) {
    notify({ kind: "error", text: plainly(e).text });
  }
}

// --- changing ----------------------------------------------------------------------

/** Why nothing can be changed here; empty when it can. */
export const locked = (c: Pick<Conn, "writes" | "writes_locked" | "name">): string =>
  c.writes_locked
    ? "Changing databases on other computers is turned off in the settings."
    : c.writes
      ? ""
      : `${c.name} is read only.`;
export const sayWrites = (c: Conn) => (locked(c) ? "read only" : "changes allowed");

export interface Asking {
  conn: Conn;
  /** What happens, as the end of "Type x to …". */
  what: string;
  action: string;
  word: string;
  danger: boolean;
  answer: (yes: boolean) => void;
}
export const [asking, setAsking] = createSignal<Asking | null>(null);
/**
 * Asks before anything is changed, as the connection wants it: its name typed in
 * production, a yes elsewhere. On this computer only what hits every row is
 * asked. Gives what the daemon wants as `confirm`, or null.
 */
export function mayWrite(
  c: Conn,
  q: { what: string; action: string; danger?: boolean },
): Promise<{ confirm?: string | boolean } | null> {
  asking()?.answer(false);
  if (locked(c)) return Promise.resolve(null);
  if (c.local && !c.production && !q.danger) return Promise.resolve({});
  const word = c.production ? c.name : "";
  return new Promise((done) =>
    setAsking({
      conn: c,
      ...q,
      word,
      danger: !!q.danger,
      answer: (yes) => {
        setAsking(null);
        done(yes ? { confirm: word || true } : null);
      },
    }),
  );
}

/** Keeps what was decided about a connection, and shows it. */
export async function keep(c: Conn, change: Partial<Saved>) {
  const was: Saved = c.own ?? { id: c.id, name: c.name, url: "", writes: c.writes };
  const saved = {
    ...was,
    ...(c.own ? {} : { production: c.production, ...(c.color ? { color: c.color } : {}) }),
    ...change,
  };
  await call("db.save", { connection: saved });
  forget(c.id);
  await refresh();
}

// --- in words ----------------------------------------------------------------------

const WHY: [RegExp, string][] = [
  [
    /this folder is not trusted/i,
    "This folder is not trusted yet, so its addresses and drivers are not used.",
  ],
  [
    /password authentication failed|access denied for user|login failed|invalid (username|password)|wrong user name or password|ORA-01017/i,
    "The database did not accept the user or the password.",
  ],
  [
    /no password was provided|requested authentication|password.*(required|missing)/i,
    "The database wants a password, and none was found.",
  ],
  [
    /database .* does not exist|unknown database|cannot open database|ORA-125(05|14)/i,
    "The server answers, but has no database of this name.",
  ],
  [
    /unknownhost|unknown host|nodename nor servname|ORA-(12545|17868)/i,
    "This computer does not know the address. Is it written right, and is the VPN on?",
  ],
  [
    /connection .*refused|communications link failure|ORA-12541/i,
    "Nothing answers at this address. Does the database run, and is the port right?",
  ],
  [
    /connect(ion)? timed out|timeout.*connect|connection attempt failed/i,
    "The database did not answer in time. Is the address right, and is the VPN on?",
  ],
  [
    /no database file/i,
    "There is no database file at this place. A service may make it when it starts, or may run in another folder.",
  ],
  [/database is locked|SQLITE_BUSY/i, "The service is writing to this file right now. Try again."],
  [/not a database|SQLITE_NOTADB/i, "This file is not a SQLite database, or it is encrypted."],
  [
    /result was closed/i,
    "The rest of the rows was let go, as nobody read on for a minute. Read again to go on.",
  ],
  [
    /read-only transaction|READ ONLY transaction/i,
    "This would change something, and a query here only reads.",
  ],
  [/permission denied|command denied/i, "This user may not do that."],
  [
    /database may be already in use|locked by another process/i,
    "The service holds this file for itself. With AUTO_SERVER=TRUE in its address both can use it.",
  ],
];
/** What went wrong and what to do, and the database's own words when they say more. */
export function plainly(e: unknown): { text: string; detail: string } {
  const own = (e instanceof Error ? e.message : String(e))
    .replace(/^plugin [^:]*: /i, "")
    .replace(/`/g, "");
  const known = WHY.find(([at]) => at.test(own))?.[1];
  if (known) return { text: known, detail: own };
  // PostgreSQL says ERROR before, and hints and the place on lines after it.
  // SQLite says in brackets at the end what it is about.
  const [head = "", ...rest] = own
    .replace(/^ERROR: /, "")
    .replace(/^\[SQLITE_\w+\] [^(]*\(([\s\S]+)\)$/, "$1")
    .split("\n");
  return {
    text: head.charAt(0).toUpperCase() + head.slice(1),
    detail: rest
      .map((l) => l.trim())
      .filter((l) => l && !/^Position: \d+$/.test(l))
      .join("\n"),
  };
}
/** Where a connection was found, in a word or two. */
export const sayFrom = (c: Conn): string =>
  ({
    run: `${c.running ? "" : "run setting "}${c.of}${c.running ? ", running" : ""}`,
    file: `settings of ${c.of}${c.profile ? `, ${c.profile}` : ""}`,
    container: `container ${c.of}`,
    own: "written here",
  })[c.from];
/** Why it cannot be opened at all; empty when it can be tried. */
export const cannot = (c: Conn): string =>
  c.in_memory
    ? "it is in the memory of the service, and nobody else can reach it"
    : c.missing.length
      ? `no value for ${c.missing.join(", ")}`
      : "";
