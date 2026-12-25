import { beforeEach, expect, test, vi } from "vitest";

const asked: [string, Record<string, unknown>][] = [];
let answer: (command: string, p: Record<string, unknown>) => unknown = () => ({});
vi.mock("../core/rpc", async (real) => ({
  ...(await real<object>()),
  call: async (command: string, p: Record<string, unknown> = {}) => {
    asked.push([command, p]);
    return answer(command, p);
  },
}));

import {
  asking,
  type Cell,
  type Column,
  type Conn,
  cannot,
  type Detail,
  locked,
  mayWrite,
  plainly,
  sayFrom,
  type Table,
  type Thing,
} from "../core/db";
import { addBook, booksOf, closeBook, keepBook, openBook } from "../core/dbDraft";
import { Reader, TableReader } from "../core/dbRead";
import {
  type At,
  callOf,
  countEdits,
  type Form,
  isJson,
  links,
  literal,
  noEdits,
  offers,
  pieces,
  pointed,
  quoted,
  rowsOf,
  sorted,
  spokenOf,
  statementsOf,
  typed,
  writeOut,
} from "../core/dbSql";
import { linesOf } from "../core/dbTree";
import { hasPassword, idFor } from "../views/dbConnections";

const conn = (o: Partial<Conn> = {}): Conn => ({
  id: "own|orders",
  name: "orders",
  from: "own",
  of: "",
  profile: null,
  running: false,
  engine: "postgresql",
  engine_name: "PostgreSQL",
  url: "jdbc:postgresql://db.example.com/orders",
  user: "me",
  password: true,
  local: false,
  writes: true,
  writes_locked: false,
  production: false,
  color: null,
  missing: [],
  in_memory: false,
  file: null,
  open: false,
  own: null,
  ...o,
});
const col = (name: string, kind: Column["kind"], type: string = kind): Column => ({
  name,
  kind,
  type,
  table: null,
});
const T = (name: string, schema: string | null = "shop"): Table => ({
  schema,
  name,
  kind: "TABLE",
  note: null,
});
const at = (o: Partial<At> = {}): At => ({
  table: T("orders"),
  quote: '"',
  engine: "postgresql",
  columns: [col("id", "number"), col("note", "text"), col("paid", "boolean")],
  key: ["id"],
  ...o,
});

beforeEach(() => {
  asked.length = 0;
  answer = () => ({});
});

test("names and values are written so that they mean only themselves", () => {
  expect(quoted('a"b', '"')).toBe('"a""b"');
  expect(typed("orders", '"', "postgresql")).toBe("orders");
  expect(typed("Orders", '"', "postgresql")).toBe('"Orders"');
  expect(typed("ORDERS", '"', "h2")).toBe("ORDERS");
  expect(typed("user", "`", "mysql")).toBe("`user`");
  expect(literal("O'Hara", "text", "postgresql")).toBe("'O''Hara'");
  expect(literal("a\\' or 1", "text", "mysql")).toBe("'a\\\\'' or 1'");
  // A number column never gets a text as it is.
  expect(literal("1; drop table x", "number", "postgresql")).toBe("'1; drop table x'");
  expect(literal("90071992547409931", "number", "postgresql")).toBe("90071992547409931");
  expect(literal("t", "boolean", "postgresql")).toBe("true");
  expect(literal("0x00ff", "bytes", "postgresql")).toBe("'\\x00ff'");
  expect(literal(null, "text", null)).toBe("null");
});

test("changes become one statement for a row, by its key", () => {
  const row: Cell[] = ["7", "a", "t"];
  const gone: Cell[] = ["8", "b", "f"];
  const e = noEdits();
  e.cells.set(row, new Map([[1, "it's"]]));
  e.gone.add(gone);
  e.cells.set(gone, new Map([[1, "never"]]));
  e.added.set([null, null, null], new Map([[2, "true"]]));
  expect(countEdits(e)).toBe(3);
  expect(statementsOf(at(), e)).toEqual([
    'delete from "shop"."orders" where "id" = 8',
    `update "shop"."orders" set "note" = 'it''s' where "id" = 7`,
    'insert into "shop"."orders" ("paid") values (true)',
  ]);
  // The old key says which row, also when the key itself changes.
  const k = noEdits();
  k.cells.set(row, new Map([[0, "9"]]));
  expect(statementsOf(at(), k)).toEqual(['update "shop"."orders" set "id" = 9 where "id" = 7']);
});

test("a row that cannot be told apart is not changed", () => {
  for (const [a, row] of [
    [at({ key: [] }), ["7", "a", "t"]],
    [at(), [null, "a", "t"]],
    [at({ key: ["note"] }), ["7", { text: "long", length: 9000 }, "t"]],
    [at({ key: ["other"] }), ["7", "a", "t"]],
  ] as [At, Cell[]][]) {
    const e = noEdits();
    e.gone.add(row);
    expect(typeof statementsOf(a, e)).toBe("string");
  }
});

test("the rows of a table: a comment in the condition takes nothing away", () => {
  expect(rowsOf(T("orders"), '"', "a = 1 -- b", { column: "id", down: true })).toBe(
    'select * from "shop"."orders"\nwhere (a = 1 -- b\n)\norder by "id" desc',
  );
  expect(rowsOf(T("orders", null), "`", " ", null)).toBe("select * from `orders`");
});

test("a foreign key of two columns is one way", () => {
  const ref = (column: string, to: string) => ({
    name: "fk",
    schema: "shop",
    table: "line",
    column,
    to,
  });
  const l = links([ref("a", "x"), ref("b", "y")]);
  expect(l).toHaveLength(1);
  const w = { quote: '"', engine: null, columns: [col("a", "number"), col("b", "text")] };
  expect(pointed(w, ["1", "k"], l[0]?.pairs ?? [])).toBe(`"x" = 1 and "y" = 'k'`);
  expect(pointed(w, ["1", null], l[0]?.pairs ?? [])).toBeNull();
});

test("rows read out as CSV, JSON and statements keep what they say", () => {
  const columns = [
    col("n", "number"),
    col("t", "text"),
    col("j", "text", "jsonb"),
    col("b", "boolean"),
  ];
  const rows: Cell[][] = [
    ["12345678901234567890", 'say "x", y', '{"a":1}', "t"],
    [null, "", null, "f"],
  ];
  const into = { name: "x", quote: '"', engine: "postgresql" };
  // Nothing and an empty text are two things.
  expect(writeOut("csv", columns, rows, into)).toBe(
    'n,t,j,b\n12345678901234567890,"say ""x"", y","{""a"":1}",t\n,"",,f\n',
  );
  expect(writeOut("json", columns, rows, into)).toBe(
    '[\n  {"n": 12345678901234567890, "t": "say \\"x\\", y", "j": {"a":1}, "b": true},\n  {"n": null, "t": "", "j": null, "b": false}\n]\n',
  );
  expect(writeOut("insert", columns, rows.slice(1), into)).toBe(
    `insert into x ("n", "t", "j", "b") values (null, '', null, false);\n`,
  );
  expect(isJson("{oops}")).toBe(false);
});

test("the other forms are the same text as the helper writes to a file", () => {
  // The same two rows and texts as in `crates/mod-db/tests/databases.rs`.
  const columns = [col("ID", "number"), col("NAME", "text")];
  const rows: Cell[][] = [
    ["1", "a|b 1"],
    ["2", "a|b 2"],
  ];
  const into = { name: "t", quote: '"', engine: "h2" };
  const as = (f: Form) => writeOut(f, columns, rows, into);
  expect(as("tsv")).toBe("ID\tNAME\n1\ta|b 1\n2\ta|b 2\n");
  expect(as("jsonl")).toBe('{"ID": 1, "NAME": "a|b 1"}\n{"ID": 2, "NAME": "a|b 2"}\n');
  expect(as("markdown")).toBe(
    "|  ID | NAME   |\n| --: | ------ |\n|   1 | a\\|b 1 |\n|   2 | a\\|b 2 |\n",
  );
  expect(as("table")).toBe(" ID | NAME\n----+------\n  1 | a|b 1\n  2 | a|b 2\n");
});

test("a routine is called by its parameters", () => {
  const t = (kind: string) => ({ schema: "stock", kind, name: "left_of" });
  const look = {
    parameters: [
      { name: "p_item", way: "in" },
      { name: "p_n", way: "out" },
    ],
  };
  expect(callOf(t("function"), "postgresql", '"', look)).toBe("select stock.left_of(:p_item);");
  expect(callOf(t("procedure"), "postgresql", '"', look)).toBe(
    "call stock.left_of(:p_item, null);",
  );
  expect(callOf(t("sequence"), "postgresql", '"')).toBe("select nextval('stock.left_of');");
  expect(callOf(t("trigger"), "postgresql", '"')).toBe("");
});

test("query books keep their names, and a closed one comes back", () => {
  const id = "own|books";
  expect(booksOf(id).map((b) => b.name)).toEqual(["Query 1"]);
  keepBook(id, "1", { text: "select 1" });
  const two = addBook(id, { text: "select 2" });
  expect(openBook(id).name).toBe("Query 2");
  const back = closeBook(id, "1");
  expect(booksOf(id).map((b) => b.name)).toEqual(["Query 2"]);
  // The free number is used again; the closed one still finds its place.
  addBook(id);
  back();
  expect(booksOf(id).map((b) => [b.name, b.text])).toEqual([
    ["Query 3", "select 1"],
    ["Query 2", "select 2"],
    ["Query 1", ""],
  ]);
  expect(new Set(booksOf(id).map((b) => b.key)).size).toBe(3);
  for (const b of booksOf(id)) closeBook(id, b.key);
  expect(booksOf(id)).toMatchObject([{ name: "Query 1", text: "" }]);
  expect(two).toBe("2");
});

test("the tree shows the own schema first, and only what there is", () => {
  const thing = (kind: string, name: string, schema = "shop"): Thing => ({
    schema,
    kind,
    name,
    of: null,
    note: null,
    key: null,
  });
  const has = (words: string, turned: string[] = []) =>
    linesOf({
      tables: [T("orders"), { ...T("open_orders"), kind: "VIEW" }, T("log", "audit")],
      things: [thing("function", "left_of"), thing("sequence", "orders_seq")],
      schema: "shop",
      turned: new Set(turned),
      words,
      detail: () => undefined,
      parts: () => undefined,
      look: () => undefined,
      failed: () => undefined,
    }).map((n) => `${"  ".repeat(n.level)}${n.text}`);
  expect(has("")).toEqual([
    "shop",
    "  Tables",
    "    orders",
    "  Views",
    "  Functions",
    "  Sequences",
    "audit",
  ]);
  // Who looks for a name sees it wherever it is.
  expect(has("ord")).toEqual([
    "shop",
    "  Tables",
    "    orders",
    "  Views",
    "    open_orders",
    "  Sequences",
    "    orders_seq",
  ]);
  expect(has("", ["t|shop.orders"])).toContain("      Reading…");
});

test("numbers are put in order by size, nothing at the end", () => {
  const rows: Cell[][] = [["10"], [null], ["9"]];
  expect(sorted(rows, 0, "number", false).map((r) => r[0])).toEqual(["9", "10", null]);
  expect(sorted(rows, 0, "number", true).map((r) => r[0])).toEqual(["10", "9", null]);
});

test("the text of a query falls into its parts", () => {
  const cls = (s: string) => pieces(s).map((p) => [p.text, p.cls]);
  expect(cls("select 'a;--b' -- c\nfrom x where y = :id and z::text = 3")).toEqual([
    ["select", "t-keyword"],
    ["'a;--b'", "t-string"],
    ["-- c", "t-comment"],
    ["from", "t-keyword"],
    ["x", ""],
    ["where", "t-keyword"],
    ["y", ""],
    [":id", "t-param"],
    ["and", "t-keyword"],
    ["z", ""],
    ["::", ""],
    ["text", ""],
    ["3", "t-number"],
  ]);
});

const tables = [T("orders"), T("customer"), T("Odd Name")];
const detail = (...names: string[]) =>
  ({ columns: names.map((name) => ({ name, type: "text" })) }) as unknown as Detail;
const db = {
  tables,
  detail: (t: Table) => (t.name === "orders" ? detail("id", "customer_id") : detail("name")),
  quote: '"',
  engine: "postgresql",
  schema: "shop",
};
const offered = (sql: string) => {
  const p = sql.indexOf("|");
  const o = offers(sql.replace("|", ""), p, db);
  return o?.offers.sort((a, b) => b.boost - a.boost).map((x) => x.insert) ?? [];
};

test("the tables of a statement and their short names are known", () => {
  const s = (q: string) => spokenOf(q, tables).map((x) => [x.table.name, x.alias]);
  expect(s("select * from orders o join shop.customer as c on true")).toEqual([
    ["orders", "o"],
    ["customer", "c"],
  ]);
  expect(s('select * from orders, "Odd Name" where 1=1')).toEqual([
    ["orders", ""],
    ["Odd Name", ""],
  ]);
  expect(s("select 'from orders' -- from customer")).toEqual([]);
});

test("columns are offered where columns stand, tables where tables stand", () => {
  expect(offered("select o.| from orders o")).toEqual(["id", "customer_id"]);
  expect(offered("select | from customer")[0]).toBe("name");
  expect(offered("select * from |").slice(0, 3)).toEqual(["orders", "customer", '"Odd Name"']);
  expect(offered("select * from shop.|")).toEqual(["orders", "customer", '"Odd Name"']);
  // Another statement's tables are none of this one's.
  expect(offered("select * from orders; select x.| from customer x")).toEqual(["name"]);
  expect(offered("select 'a|b'")).toEqual([]);
  expect(offered("-- to|")).toEqual([]);
});

test("a change asks as much as the connection wants", async () => {
  const q = { what: "change it", action: "Change" };
  expect(await mayWrite(conn({ writes: false }), q)).toBeNull();
  expect(await mayWrite(conn({ local: true }), q)).toEqual({});
  const every = mayWrite(conn({ local: true }), { ...q, danger: true });
  asking()?.answer(false);
  expect(await every).toBeNull();
  const far = mayWrite(conn(), q);
  expect(asking()?.word).toBe("");
  asking()?.answer(true);
  expect(await far).toEqual({ confirm: true });
  // Production wants its name, also on this computer.
  const live = mayWrite(conn({ local: true, production: true }), q);
  expect(asking()?.word).toBe("orders");
  asking()?.answer(true);
  expect(await live).toEqual({ confirm: "orders" });
  expect(locked(conn({ writes_locked: true }))).toContain("settings");
});

test("rows of a question that was asked before do not come into the next", async () => {
  const wait: ((v: unknown) => void)[] = [];
  answer = (c) =>
    c === "db.query" ? new Promise((done) => wait.push(done)) : { rows: [["2"]], more: false };
  const r = new Reader("x");
  const a = r.read("select 1");
  const b = r.read("select 2");
  const page = (v: string) => ({ columns: [col("a", "number")], rows: [[v]], more: true, ms: 1 });
  wait[1]?.(page("b"));
  expect(await b).toBe(true);
  wait[0]?.(page("a"));
  expect(await a).toBe(false);
  expect(r.rows()).toEqual([["b"]]);
  const first = r.rows()[0];
  await r.next();
  // What was there is the same row: changes belong to it.
  expect(r.rows()[0]).toBe(first);
  expect(r.rows()).toHaveLength(2);
  expect(await r.next()).toBe(false);
});

test("rows that were let go are asked for again, and those that are here stay", async () => {
  let calls = 0;
  answer = (c, p) => {
    if (c === "db.more") throw new Error("the result was closed; run the query again");
    calls++;
    const n = calls === 1 ? 2 : Number(p.limit);
    return {
      columns: [col("a", "number")],
      rows: Array.from({ length: n }, (_, i) => [String(i)]),
      more: true,
      ms: 1,
    };
  };
  const r = new Reader("x");
  await r.read("select 1", { a: "5" });
  const first = r.rows()[0];
  expect(await r.next(3)).toBe(true);
  expect(r.rows()).toHaveLength(5);
  expect(r.rows()[0]).toBe(first);
  expect(asked.at(-1)?.[1]).toMatchObject({ sql: "select 1", values: { a: "5" }, limit: 5 });
  expect(r.failed()).toBeNull();
  expect(r.busy()).toBe("");
});

test("a click on a name sorts up, down and not at all", async () => {
  answer = () => ({ columns: [], rows: [], more: false, ms: 0 });
  const r = new TableReader("x", T("orders"), '"', "");
  for (const _ of [1, 2, 3]) r.by("id");
  await Promise.resolve();
  expect(asked.map(([, p]) => /order by.*/.exec(String(p.sql))?.[0])).toEqual([
    'order by "id"',
    'order by "id" desc',
    undefined,
  ]);
});

test("failures and places in plain words", () => {
  expect(plainly(new Error("plugin dev.core.db: FATAL: password authentication failed")).text).toBe(
    "The database did not accept the user or the password.",
  );
  expect(plainly(new Error('relation "x" does not exist'))).toEqual({
    text: 'Relation "x" does not exist',
    detail: "",
  });
  expect(
    plainly(new Error("[SQLITE_ERROR] SQL error or missing database (no such table: nope)")).text,
  ).toBe("No such table: nope");
  expect(plainly(new Error("there is no database file `a.db` in /x"))).toEqual({
    text: "There is no database file at this place. A service may make it when it starts, or may run in another folder.",
    detail: "there is no database file a.db in /x",
  });
  expect(sayFrom(conn({ from: "run", of: "shop", running: true }))).toBe("shop, running");
  expect(sayFrom(conn({ from: "file", of: "shop", profile: "dev" }))).toBe("settings of shop, dev");
  expect(cannot(conn({ missing: ["DB_URL"] }))).toBe("no value for DB_URL");
});

test("a new connection gets an id the keychain takes, and no password in its address", () => {
  expect(idFor("Orders (Test)", [])).toBe("own|orders-test");
  expect(idFor("Orders", ["own|orders"])).toBe("own|orders-2");
  expect(idFor("日本", [])).toBe("own|database");
  expect(hasPassword("jdbc:postgresql://h/db?user=a&password=b")).toBe(true);
  expect(hasPassword("jdbc:mysql://a:b@h/db")).toBe(true);
  expect(hasPassword("jdbc:postgresql://h:5432/db")).toBe(false);
});
