/** SQL and rows as text: what the window writes, reads out and puts on the clipboard. */
import type { Cell, Column, Detail, Table } from "./db";

/** Words that no database takes as a plain name; the common ones. */
const TAKEN = new Set(
  "all and any as asc between by case check column create cross current default delete desc distinct drop else end exists from full grant group having in index inner insert into is join key left like limit natural not null offset on or order outer primary references right row rows select set table then to union unique update user using values view when where with".split(
    " ",
  ),
);
/** A name as a statement needs it: always in quotes when it is written for somebody. */
export const quoted = (name: string, quote: string) => {
  const q = quote.trim();
  if (!q) return name;
  return q + name.split(q).join(q + q) + q;
};
/** A name as one would type it: in quotes only when it does not work without. */
export function typed(name: string, quote: string, engine: string | null): string {
  const folds =
    engine === "postgresql"
      ? /^[a-z_][a-z0-9_]*$/
      : engine === "mysql" || engine === "mariadb" || engine === "sqlserver" || engine === "sqlite"
        ? /^[A-Za-z_]\w*$/
        : /^[A-Z][A-Z0-9_]*$/;
  return folds.test(name) && !TAKEN.has(name.toLowerCase()) ? name : quoted(name, quote);
}
export const whole = (t: { schema: string | null; name: string }, quote: string) =>
  (t.schema ? `${quoted(t.schema, quote)}.` : "") + quoted(t.name, quote);

const NUMBER = /^-?\d+(\.\d+)?([eE][+-]?\d+)?$/;
/** A value as a statement needs it. */
export function literal(v: string | null, kind: Column["kind"], engine: string | null): string {
  if (v === null) return "null";
  if ((kind === "number" || kind === "boolean") && NUMBER.test(v)) return v;
  if (kind === "boolean" && /^(true|false|t|f)$/i.test(v)) return /^t/i.test(v) ? "true" : "false";
  if (kind === "bytes" && /^0x([0-9a-f]{2})*$/i.test(v))
    return engine === "postgresql"
      ? `'\\x${v.slice(2)}'`
      : engine === "sqlserver"
        ? v
        : engine === "oracle"
          ? `hextoraw('${v.slice(2)}')`
          : `X'${v.slice(2)}'`;
  const slashes = engine === "mysql" || engine === "mariadb";
  const text = `'${(slashes ? v.replace(/\\/g, "\\\\") : v).replace(/'/g, "''")}'`;
  if (kind === "time" && engine === "oracle" && /^\d{4}-\d\d-\d\d \d/.test(v))
    return `timestamp ${text}`;
  return engine === "sqlserver" && kind === "text" ? `N${text}` : text;
}
export const textOf = (c: Cell | undefined): string | null =>
  c === null || c === undefined ? null : typeof c === "string" ? c : c.text;
export const cut = (c: Cell | undefined): c is { text: string; length: number } =>
  typeof c === "object" && c !== null;

export interface At {
  table: Table;
  quote: string;
  engine: string | null;
  columns: Column[];
  key: string[];
}
/** Only this row, by its key; null when the row does not say its whole key. */
export function thisRow(at: At, row: Cell[]): string | null {
  const parts = at.key.map((k) => {
    const i = at.columns.findIndex((c) => c.name === k);
    const v = row[i];
    if (i < 0 || v === undefined || v === null || cut(v)) return null;
    return `${quoted(k, at.quote)} = ${literal(v, at.columns[i]?.kind ?? "text", at.engine)}`;
  });
  return parts.length && parts.every((p) => p !== null) ? parts.join(" and ") : null;
}

/** What a person changed and did not send yet. */
export interface Edits {
  /** By row, then by column: the new value. */
  cells: Map<Cell[], Map<number, string | null>>;
  gone: Set<Cell[]>;
  /** New rows: what was given; other columns keep their default. */
  added: Map<Cell[], Map<number, string | null>>;
}
export const noEdits = (): Edits => ({ cells: new Map(), gone: new Set(), added: new Map() });
export const countEdits = (e: Edits) =>
  [...e.cells.keys()].filter((r) => !e.gone.has(r)).length + e.gone.size + e.added.size;

/** The statements that do it; each changes one row. A row that cannot be told apart stops it. */
export function statementsOf(at: At, e: Edits): string[] | string {
  const table = whole(at.table, at.quote);
  const set = (given: Map<number, string | null>) =>
    [...given].map(([i, v]) => ({
      name: quoted(at.columns[i]?.name ?? "", at.quote),
      value: literal(v, at.columns[i]?.kind ?? "text", at.engine),
    }));
  const out: string[] = [];
  const lost = "One of these rows cannot be told apart from others: its key is not whole.";
  for (const row of e.gone) {
    const only = thisRow(at, row);
    if (!only) return lost;
    out.push(`delete from ${table} where ${only}`);
  }
  for (const [row, given] of e.cells) {
    if (e.gone.has(row) || !given.size) continue;
    const only = thisRow(at, row);
    if (!only) return lost;
    out.push(
      `update ${table} set ${set(given)
        .map((s) => `${s.name} = ${s.value}`)
        .join(", ")} where ${only}`,
    );
  }
  for (const given of e.added.values()) {
    const all = set(given);
    if (!all.length) return "A new row has no value yet.";
    out.push(
      `insert into ${table} (${all.map((s) => s.name).join(", ")}) values (${all.map((s) => s.value).join(", ")})`,
    );
  }
  return out;
}

/** The rows of a table, as asked for in the line above them. */
export function rowsOf(
  t: Table,
  quote: string,
  where: string,
  order: { column: string; down: boolean } | null,
): string {
  // On its own line, so that a comment at its end takes nothing else away.
  const only = where.trim() ? `\nwhere (${where.trim()}\n)` : "";
  const by = order ? `\norder by ${quoted(order.column, quote)}${order.down ? " desc" : ""}` : "";
  return `select * from ${whole(t, quote)}${only}${by}`;
}

export const countOf = (t: Table, quote: string, where: string) =>
  `select count(*) from ${whole(t, quote)}${where.trim() ? `\nwhere (${where.trim()}\n)` : ""}`;

/** The foreign keys of a table, each with all its columns. */
export function links(refs: Detail["refers"]) {
  const out = new Map<
    string,
    { schema: string | null; table: string; pairs: [string, string][] }
  >();
  for (const r of refs) {
    const at = `${r.name ?? r.column}|${r.schema}|${r.table}`;
    const e = out.get(at) ?? { schema: r.schema, table: r.table, pairs: [] };
    e.pairs.push([r.column, r.to]);
    out.set(at, e);
  }
  return [...out.values()];
}
/** The condition for the row that `pairs` point to: own column, column there. */
export function pointed(at: Omit<At, "table" | "key">, row: Cell[], pairs: [string, string][]) {
  const parts = pairs.map(([own, there]) => {
    const i = at.columns.findIndex((c) => c.name === own);
    const v = row[i];
    if (i < 0 || v === null || v === undefined || cut(v)) return null;
    return `${quoted(there, at.quote)} = ${literal(v, at.columns[i]?.kind ?? "text", at.engine)}`;
  });
  return parts.length && parts.every((p) => p !== null) ? parts.join(" and ") : null;
}

// --- reading out -------------------------------------------------------------------

/** The helper writes the same forms for a file (`Out` in `Helper.java`); both have one test text. */
export type Form = "csv" | "tsv" | "json" | "jsonl" | "markdown" | "table" | "insert";
/** Values that were cut would be wrong data: they are named, not written silently. */
export const cutIn = (rows: Cell[][]) => rows.some((r) => r.some(cut));

export function writeOut(
  form: Form,
  columns: Column[],
  rows: Cell[][],
  into: { name: string; quote: string; engine: string | null },
): string {
  if (form === "csv" || form === "tsv") {
    const odd = form === "csv" ? /[",\r\n]|^\s|\s$/ : /["\t\r\n]|^\s|\s$/;
    const field = (v: string | null) =>
      v === null ? "" : v === "" || odd.test(v) ? `"${v.replace(/"/g, '""')}"` : v;
    return `${[columns.map((c) => c.name), ...rows.map((r) => r.map(textOf))]
      .map((r) => r.map(field).join(form === "csv" ? "," : "\t"))
      .join("\n")}\n`;
  }
  if (form === "markdown" || form === "table") return lined(form === "markdown", columns, rows);
  if (form === "json" || form === "jsonl") {
    const value = (v: string | null, c: Column | undefined) => {
      if (v === null) return "null";
      // As it stands: a long number would lose its end as a number of this program.
      if (c?.kind === "number" && /^-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?$/.test(v)) return v;
      if (c?.kind === "boolean" && /^(true|false|t|f|0|1)$/i.test(v))
        return /^(t|1)/i.test(v) ? "true" : "false";
      if (/^jsonb?$/i.test(c?.type ?? "") && isJson(v)) return v.replace(/\n/g, " ");
      return JSON.stringify(v);
    };
    const line = (r: Cell[]) =>
      `{${columns.map((c, i) => `${JSON.stringify(c.name)}: ${value(textOf(r[i]), c)}`).join(", ")}}`;
    if (form === "jsonl") return rows.map((r) => `${line(r)}\n`).join("");
    return rows.length ? `[\n${rows.map((r) => `  ${line(r)}`).join(",\n")}\n]\n` : "[]\n";
  }
  const names = columns.map((c) => quoted(c.name, into.quote)).join(", ");
  return rows
    .map(
      (r) =>
        `insert into ${into.name} (${names}) values (${columns
          .map((c, i) => literal(textOf(r[i]), c.kind, into.engine))
          .join(", ")});\n`,
    )
    .join("");
}
/** Columns under each other: a table of Markdown, or one to read as it is. */
function lined(md: boolean, columns: Column[], rows: Cell[][]): string {
  const flat = (v: string | null) => {
    if (v === null) return md ? "" : "null";
    const one = v.replace(/\r\n?/g, "\n");
    return md ? one.replace(/\|/g, "\\|").replace(/\n/g, "<br>") : one.replace(/\n/g, " ");
  };
  const text = rows.map((r) => columns.map((_, i) => flat(textOf(r[i]))));
  const wide = columns.map((c, i) =>
    Math.min(
      60,
      Math.max(3, flat(c.name).length, ...text.slice(0, 200).map((r) => r[i]?.length ?? 0)),
    ),
  );
  const line = (cells: string[] | null) => {
    const parts = columns.map((c, i) => {
      const w = wide[i] ?? 3;
      const right = c.kind === "number";
      if (!cells) return md && right ? `${"-".repeat(w - 1)}:` : "-".repeat(w);
      return right ? (cells[i] ?? "").padStart(w) : (cells[i] ?? "").padEnd(w);
    });
    return (md ? `| ${parts.join(" | ")} |` : parts.join(cells ? " | " : "-+-")).trimEnd();
  };
  return `${[line(columns.map((c) => flat(c.name))), line(null), ...text.map(line)].join("\n")}\n`;
}
export function isJson(v: string): boolean {
  if (!/^\s*[[{]/.test(v)) return false;
  try {
    JSON.parse(v);
    return true;
  } catch {
    return false;
  }
}

/** Rows in the order of a column: numbers by size, nothing at the end. */
export function sorted(rows: Cell[][], column: number, kind: Column["kind"], down: boolean) {
  const way = down ? -1 : 1;
  return [...rows].sort((a, b) => {
    const [x, y] = [textOf(a[column]), textOf(b[column])];
    if (x === null || y === null) return x === y ? 0 : x === null ? 1 : -1;
    if (kind === "number") {
      const n = Number(x) - Number(y);
      if (n) return n * way;
    }
    return x < y ? -way : x > y ? way : 0;
  });
}

// --- the text of a query -----------------------------------------------------------

const WORDS =
  "add all alter analyze and any as asc begin between by cascade case cast check column commit constraint create cross current_date current_timestamp default delete desc distinct drop else end except exists explain false fetch first foreign from full function grant group having if ilike in index inner insert intersect interval into is join key left like limit materialized merge natural next not null nulls offset on only or order outer over partition primary references returning revoke right rollback row rows select sequence set table then to true truncate union unique update using values view when where window with";
const KNOWN = new Set(WORDS.split(" "));
const PARTS =
  /(--[^\n]*|\/\*[\s\S]*?(?:\*\/|$))|('(?:[^']|'')*(?:'|$)|\$([A-Za-z_]\w*)?\$[\s\S]*?(?:\$\3\$|$))|("(?:[^"]|"")*(?:"|$)|`[^`]*(?:`|$)|\[[^\]\n]*\])|(::|:[A-Za-z_]\w*|#\{[^}]*\})|(\b\d+(?:\.\d+)?\b)|([A-Za-z_][\w$]*)/g;
export interface Piece {
  from: number;
  to: number;
  cls: string;
  text: string;
}
/** Comments, texts, names, parameters, numbers and words, one after the other. */
export function pieces(sql: string): Piece[] {
  return [...sql.matchAll(PARTS)].map((m) => {
    const cls = m[1]
      ? "t-comment"
      : m[2]
        ? "t-string"
        : m[4]
          ? "t-property"
          : m[5]
            ? m[5] === "::"
              ? ""
              : "t-param"
            : m[6]
              ? "t-number"
              : KNOWN.has(m[7]?.toLowerCase() ?? "")
                ? "t-keyword"
                : "";
    return { from: m.index, to: m.index + m[0].length, cls, text: m[0] };
  });
}
const bare = (s: string) => s.replace(/^["`[]|["`\]]$/g, "");

export interface Offer {
  label: string;
  detail: string;
  kind: "column" | "table" | "view" | "keyword";
  insert: string;
  boost: number;
}
/** The tables a statement speaks of, with the short names it gives them. */
export function spokenOf(sql: string, all: Table[]): { table: Table; alias: string }[] {
  const p = pieces(sql).filter((x) => x.cls !== "t-comment" && x.cls !== "t-string");
  const names = new Map<string, Table>();
  for (const t of all) {
    const n = t.name.toLowerCase();
    if (!names.has(n)) names.set(n, t);
    if (t.schema) names.set(`${t.schema}.${t.name}`.toLowerCase(), t);
  }
  const out: { table: Table; alias: string }[] = [];
  for (let i = 0; i < p.length; i++) {
    const word = p[i];
    if (!word || word.cls === "t-keyword" || !/^["`[A-Za-z_]/.test(word.text)) continue;
    const next = p[i + 1];
    let name = bare(word.text).toLowerCase();
    let end = i;
    if (next && sql.slice(word.to, next.from).trim() === ".") {
      name = `${name}.${bare(next.text).toLowerCase()}`;
      end = i + 1;
    }
    const before = p[i - 1]?.text.toLowerCase() ?? "";
    const listed =
      /^(from|join|update|into|table|only)$/.test(before) || sql[(word.from || 1) - 1] === ",";
    const t = names.get(name);
    if (!t || !(listed || /,\s*$/.test(sql.slice(0, word.from)))) continue;
    let a = p[end + 1];
    if (a?.text.toLowerCase() === "as") a = p[end + 2];
    const from = p[end]?.to ?? 0;
    const near = a && /^\s+(as\s+)?$/i.test(sql.slice(from, a.from));
    out.push({ table: t, alias: near && a && a.cls !== "t-keyword" ? bare(a.text) : "" });
    i = end;
  }
  return out;
}

/** What can stand at `at`: columns of the tables spoken of, tables, words. */
export function offers(
  sql: string,
  at: number,
  db: {
    tables: Table[];
    detail: (t: Table) => Detail | undefined;
    quote: string;
    engine: string | null;
    schema: string | null;
  },
): { from: number; offers: Offer[] } | null {
  const inside = pieces(sql).find((p) => p.from < at && p.to >= at);
  if (inside && (inside.cls === "t-comment" || (inside.cls === "t-string" && inside.to > at)))
    return null;
  const word = /[\w$]*$/.exec(sql.slice(0, at))?.[0] ?? "";
  const from = at - word.length;
  const before = sql.slice(0, from);
  const name = (n: string) => typed(n, db.quote, db.engine);
  // The statement the cursor is in; a `;` in a text is rare enough here.
  const begin = Math.max(0, before.lastIndexOf(";") + 1);
  const after = sql.indexOf(";", at);
  const spoken = spokenOf(sql.slice(begin, after < 0 ? undefined : after), db.tables);
  const columns = (t: Table, boost: number): Offer[] =>
    (db.detail(t)?.columns ?? []).map((c) => ({
      label: c.name,
      detail: `${c.type} · ${t.name}`,
      kind: "column",
      insert: name(c.name),
      boost,
    }));
  const tablesOf = (list: Table[], boost: number): Offer[] =>
    list.map((t) => ({
      label: t.name,
      detail: t.schema ?? "",
      kind: /view/i.test(t.kind) ? "view" : "table",
      insert:
        t.schema && db.schema && t.schema !== db.schema
          ? `${name(t.schema)}.${name(t.name)}`
          : name(t.name),
      boost,
    }));
  const owner = /(["`[]?[\w$]+["`\]]?)\.$/.exec(before)?.[1];
  if (owner) {
    const o = bare(owner).toLowerCase();
    const t = spoken.find((s) => s.alias.toLowerCase() === o || s.table.name.toLowerCase() === o);
    if (t) return { from, offers: columns(t.table, 1) };
    const list = db.tables.filter((x) => x.schema?.toLowerCase() === o);
    return list.length
      ? { from, offers: tablesOf(list, 1).map((x) => ({ ...x, insert: name(x.label) })) }
      : null;
  }
  const lead = [...pieces(before.slice(begin))].reverse().find((p) => p.cls === "t-keyword");
  const wantsTable = /^(from|join|update|into|table|only)$/i.test(lead?.text ?? "");
  return {
    from,
    offers: [
      ...spoken.flatMap((s) => columns(s.table, wantsTable ? 0 : 3)),
      ...spoken
        .filter((s) => s.alias)
        .map((s) => ({
          label: s.alias,
          detail: s.table.name,
          kind: "table" as const,
          insert: s.alias,
          boost: 2,
        })),
      ...tablesOf(db.tables, wantsTable ? 3 : 1),
      ...WORDS.split(" ").map((w) => ({
        label: w,
        detail: "",
        kind: "keyword" as const,
        insert: w,
        boost: 0,
      })),
    ],
  };
}

/** How this database is asked for the plan of a query; empty when no simple way is known. */
export const planOf = (engine: string | null): string =>
  engine === "sqlite"
    ? "explain query plan "
    : /^(postgresql|mysql|mariadb|h2)$/.test(engine ?? "")
      ? "explain "
      : "";

/** A statement that uses a routine or a sequence; empty where no simple one is known. */
export function callOf(
  t: { schema: string | null; kind: string; name: string },
  engine: string | null,
  quote: string,
  look?: { parameters: { name: string; way: string }[] | null },
): string {
  const name =
    (t.schema ? `${typed(t.schema, quote, engine)}.` : "") + typed(t.name, quote, engine);
  // What it only gives back is not asked for; PostgreSQL wants a place for it in a call.
  const given = (look?.parameters ?? []).filter((p) => p.way !== "gives" && p.way !== "column");
  const args = given
    .filter((p) => t.kind === "procedure" || p.way !== "out")
    .map((p, i) =>
      p.way === "out" && engine === "postgresql"
        ? "null"
        : `:${p.name.replace(/^@/, "").replace(/\W/g, "_") || `p${i + 1}`}`,
    )
    .join(", ");
  if (t.kind === "function" || t.kind === "aggregate")
    return `select ${name}(${args})${engine === "oracle" ? " from dual" : ""};`;
  if (t.kind === "procedure")
    return engine === "sqlserver"
      ? `exec ${name} ${args};`.replace(" ;", ";")
      : `call ${name}(${args});`;
  if (t.kind !== "sequence") return "";
  return engine === "postgresql"
    ? `select nextval('${name.replace(/'/g, "''")}');`
    : engine === "oracle"
      ? `select ${name}.nextval from dual;`
      : engine === "sqlserver" || engine === "h2" || engine === "mariadb"
        ? `select next value for ${name};`
        : "";
}
