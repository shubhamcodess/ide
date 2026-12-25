/**
 * SQL in the texts of a program and in `.sql` files: where it stands, and names in it that the
 * open database does not have (ADR-0083). What is not surely wrong is left alone.
 */
import type { Detail, Table } from "./db";
import { type Piece, pieces } from "./dbSql";

export interface Sql {
  /** The first and the last place in the file. */
  from: number;
  to: number;
  text: string;
  /** Pieces of the file one after the other: where each begins in the file and in `text`. */
  parts: { doc: number; at: number; length: number }[];
  /** The query language of entities, not of the database. */
  jpql: boolean;
  /** Something is put in when the program runs: it is not all here. */
  open: boolean;
}
export interface Wrong {
  from: number;
  to: number;
  message: string;
}

const STRINGS =
  /\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|"""([\s\S]*?)"""|"((?:\\.|[^"\\\n])*)"|'(?:\\.|[^'\\\n])*'/g;
const STARTS =
  /^\s*(?:--[^\n]*\n\s*)*(?:select\s|insert\s+into\s|update\s+[\w."`[\]]+\s+(?:\w+\s+)?set\s|delete\s+from\s|with\s+(?:recursive\s+)?\w+\s*(?:\([^)]*\)\s*)?as\s|merge\s+into\s|create\s+(?:or\s+replace\s+)?(?:unique\s+)?(?:temp(?:orary)?\s+)?(?:table|index|view|sequence|schema)\s|alter\s+table\s|drop\s+(?:table|index|view|schema)\s|truncate\s+table\s)/i;
const JPQL = /(?:@Query|@NamedQuery|\bcreateQuery)\s*\([^()"]*$/;

/** The SQL in Java or Kotlin, texts that are put together with `+` as one. */
export function sqlIn(code: string, kotlin: boolean): Sql[] {
  const out: Sql[] = [];
  let run: { from: number; to: number; inner: [number, string][]; open: boolean } | null = null;
  const done = () => {
    const r = run;
    run = null;
    if (!r) return;
    const all = r.inner.map((x) => x[1]).join("");
    const before = code.slice(Math.max(0, r.from - 200), r.from);
    const written =
      JPQL.test(before) && !/nativeQuery\s*=\s*true/.test(before.slice(before.lastIndexOf("@")));
    const jpql = written && !/^\s*,\s*nativeQuery\s*=\s*true/.test(code.slice(r.to, r.to + 60));
    // A sentence for people begins with a capital: "Select a file".
    if (
      jpql
        ? !all.trim()
        : !STARTS.test(all) || /^\s*(?:Select|Update|Delete|With|Create|Drop)\s/.test(all)
    )
      return;
    let at = 0;
    const parts = r.inner.map(([doc, t]) => {
      const p = { doc, at, length: t.length };
      at += t.length;
      return p;
    });
    out.push({
      from: r.from,
      to: r.to,
      parts,
      jpql,
      open: r.open || /^\s*\+/.test(code.slice(r.to, r.to + 40)) || /\+\s*$/.test(before),
      // What is escaped stays as long as it is, so that places are right.
      text: all.replace(/\\(.)/g, (_, c: string) => ` ${/[ntr]/.test(c) ? " " : c}`),
    });
  };
  for (const m of code.matchAll(STRINGS)) {
    const block = m[1] !== undefined;
    const inner = m[1] ?? m[2];
    if (inner === undefined) continue;
    const end = m.index + m[0].length;
    const part: [number, string] = [m.index + (block ? 3 : 1), inner];
    const open = kotlin && /(?<!\\)\$(?:\{|[A-Za-z_])/.test(inner);
    if (run && /^\s*\+\s*$/.test(code.slice(run.to, m.index))) {
      run.inner.push(part);
      run.to = end;
      run.open ||= open;
      continue;
    }
    done();
    run = { from: m.index, to: end, inner: [part], open };
  }
  done();
  return out;
}

/** A whole file of SQL. */
export const sqlFile = (text: string): Sql => ({
  from: 0,
  to: text.length,
  text,
  parts: [{ doc: 0, at: 0, length: text.length }],
  jpql: false,
  open: false,
});

/** Where a stretch of the SQL is in the file: more than one where the text is written in parts. */
export function inFile(s: Sql, from: number, to: number): [number, number][] {
  return s.parts.flatMap((p): [number, number][] => {
    const a = Math.max(from, p.at);
    const b = Math.min(to, p.at + p.length);
    return a < b ? [[p.doc + a - p.at, p.doc + b - p.at]] : [];
  });
}
/** Where a place of the file is in the SQL, if it is in it. */
export function inSql(s: Sql, doc: number): number | null {
  const p = s.parts.find((p) => p.doc <= doc && doc <= p.doc + p.length);
  return p ? p.at + doc - p.doc : null;
}

/** `?` gets a name, as a form asks for it; not in texts, names and comments. */
export function named(sql: string): string {
  let n = 0;
  return sql.replace(/--[^\n]*|\/\*[\s\S]*?\*\/|'(?:[^']|'')*'|"[^"]*"|\?(\d+)?/g, (m, d) =>
    m[0] === "?" ? `:p${d ?? ++n}` : m,
  );
}

const bare = (s: string) => s.replace(/^["`[]|["`\]]$/g, "").toLowerCase();
const isName = (p: Piece | undefined): p is Piece =>
  !!p && (p.cls === "" || p.cls === "t-property") && p.text !== "::";
/** Words and columns that every table seems to have, by one database or another. */
const NO_COLUMN = new Set(
  "ctid xmin xmax cmin cmax oid tableoid rowid rownum level sysdate systimestamp localtime localtimestamp current_time current_user session_user user now date time timestamp timestamptz int integer bigint smallint text varchar char numeric decimal real double precision boolean uuid json jsonb year month day hour minute second week quarter epoch century decade dow doy nothing conflict excluded do lock skip locked nowait share percent ties top separator collate escape both leading trailing similar regexp rlike div mod binary zone at preceding following unbounded current range last ignore duplicate force straight_join for of any some value array lateral sounds xor out go use next prior".split(
    " ",
  ),
);

/** The parts between `;`. */
function statements(p: Piece[], sql: string): Piece[][] {
  const out: Piece[][] = [[]];
  let last = 0;
  for (const x of p) {
    if (sql.slice(last, x.from).includes(";")) out.push([]);
    out.at(-1)?.push(x);
    last = x.to;
  }
  return out.filter((s) => s.length);
}

/** Tables and columns that the database does not have. */
export function wrongIn(
  sql: string,
  db: { name: string; tables: Table[]; detail: (t: Table) => Detail | undefined },
): { wrong: Wrong[]; spoken: Table[] } {
  const wrong: Wrong[] = [];
  const spoken: Table[] = [];
  const schemas = new Set(db.tables.map((t) => t.schema?.toLowerCase() ?? ""));
  const made = new Set<string>();
  const all = pieces(sql).filter((p) => p.cls !== "t-comment");
  for (const p of statements(all, sql)) {
    const low = p.map((x) => x.text.toLowerCase());
    const gap = (i: number) =>
      sql.slice(p[i - 1]?.to ?? p[i]?.from ?? 0, p[i]?.from).replace(/\s+/g, "");
    const verb = low[0] ?? "";
    if (!/^(select|insert|update|delete|with|merge)$/.test(verb)) {
      const k = low.findIndex((w) => w === "table" || w === "view");
      for (let i = k + 1; k >= 0 && i < p.length; i++)
        if (p[i]?.cls !== "t-keyword") {
          made.add(bare(gap(i + 1) === "." ? (p[i + 1]?.text ?? "") : (p[i]?.text ?? "")));
          break;
        }
      continue;
    }
    // What the statement itself gives a name: `x as (select …)`, `(select …) x`, `sum(a) as x`.
    const own = new Set<string>();
    low.forEach((w, i) => {
      if (w === "as" && isName(p[i - 1]) && gap(i + 1).startsWith("("))
        own.add(bare(low[i - 1] ?? ""));
      if (w === "as" && isName(p[i + 1])) own.add(bare(low[i + 1] ?? ""));
      if (isName(p[i]) && /\)$/.test(gap(i))) own.add(bare(w));
      // Columns named after a `with x (a, b) as`.
      if (verb === "with" && w === "as" && /^\)/.test(gap(i)))
        for (let k = i - 1; k > 0; k--) {
          own.add(bare(low[k] ?? ""));
          if (gap(k).includes("(")) {
            own.add(bare(low[k - 1] ?? ""));
            break;
          }
        }
    });
    /** `price p`, `end kind`: a name of the list without `as`. */
    const said = (i: number) =>
      gap(i) === ")" ||
      (gap(i) === "" &&
        i > 0 &&
        (p[i - 1]?.cls !== "t-keyword" || /^(end|null|true|false)$/.test(low[i - 1] ?? "")));
    const given = new Set(p.flatMap((x, i) => (isName(x) && said(i) ? [bare(x.text)] : [])));
    const by = new Map<string, Table[]>();
    const names = new Set<number>();
    let unsure = false;
    /** What the innermost bracket is: a `from` counts in a query only, not in `extract(…)`. */
    const frames = [verb];
    let listed = false;
    const inserts: { t: Table; i: number }[] = [];
    for (let i = 0; i < p.length; i++) {
      const g = gap(i);
      for (const c of g) {
        if (c === "(") {
          frames.push(low[i] ?? "");
          listed = false;
        } else if (c === ")") {
          frames.pop();
          listed = false;
        }
      }
      const w = low[i] ?? "";
      if (/^(where|group|order|on|set|having|limit|union|select|values|using|returning)$/.test(w))
        listed = false;
      const inQuery = /^(select|with|insert|update|delete|merge)$/.test(frames.at(-1) ?? "");
      const begins =
        (w === "from" && inQuery && low[i - 1] !== "distinct") ||
        w === "join" ||
        w === "into" ||
        (w === "update" && (i === 0 || (gap(i) === ")" && verb === "with")));
      if (w === "from" && begins) listed = true;
      const comma = listed && g === "," && isName(p[i]);
      if (!begins && !comma) continue;
      let k = comma ? i : i + 1;
      if (low[k] === "only") k++;
      if (gap(k).includes("(") || !isName(p[k])) {
        if (k > i && gap(k) === "" && p[k]?.cls === "t-keyword") unsure = true;
        if (gap(k).includes("(")) unsure = true;
        continue;
      }
      const first = p[k] as Piece;
      const dots: Piece[] = [first];
      while (gap(k + 1) === "." && p[k + 1]) dots.push(p[++k] as Piece);
      dots.forEach((_, d) => {
        names.add(k - d);
      });
      const last = dots.at(-1) as Piece;
      const name = bare(last.text);
      const schema = dots.length > 1 ? bare(dots.at(-2)?.text ?? "") : null;
      if (/^\(/.test(gap(k + 1)) && w !== "into") {
        // A function that gives rows.
        unsure = true;
        continue;
      }
      if (!schema && own.has(name)) {
        unsure = true;
        continue;
      }
      if (made.has(name) || (schema && !schemas.has(schema)) || /^(pg_|dual$|sqlite_)/.test(name)) {
        unsure = true;
        continue;
      }
      const t = db.tables.find(
        (t) => t.name.toLowerCase() === name && (!schema || t.schema?.toLowerCase() === schema),
      );
      if (!t) {
        unsure = true;
        wrong.push({
          from: first.from,
          to: last.to,
          message: `There is no table ${dots.map((d) => d.text).join(".")} in ${db.name}`,
        });
        continue;
      }
      if (!spoken.includes(t)) spoken.push(t);
      if (w === "into") inserts.push({ t, i: k + 1 });
      const as = low[k + 1] === "as" && gap(k + 1) === "" ? k + 2 : k + 1;
      if (isName(p[as]) && gap(as) === "") {
        names.add(as);
        by.set(bare(p[as]?.text ?? ""), [...(by.get(bare(p[as]?.text ?? "")) ?? []), t]);
      }
      by.set(name, [...(by.get(name) ?? []), t]);
    }
    const lacks = (t: Table, column: string) => {
      const d = db.detail(t);
      return !!d?.columns.length && !d.columns.some((c) => c.name.toLowerCase() === column);
    };
    const miss = (x: Piece, t: Table) => {
      // One that another table of the same short name has is fine.
      wrong.push({ from: x.from, to: x.to, message: `${t.name} has no column ${x.text}` });
    };
    for (const { t, i } of inserts) {
      if (!gap(i).startsWith("(") || low[i] === "select" || low[i] === "with") continue;
      for (let k = i; k < p.length && (k === i || gap(k) === ","); k++) {
        const x = p[k] as Piece;
        names.add(k);
        if (isName(x) && lacks(t, bare(x.text))) miss(x, t);
      }
    }
    const simple =
      !unsure &&
      by.size > 0 &&
      new Set([...by.values()].flat()).size === 1 &&
      low.filter((w) => w === "select").length <= 1 &&
      !/^(with|merge|insert)$/.test(verb);
    const only = [...by.values()][0]?.[0];
    for (let i = 0; i < p.length; i++) {
      const x = p[i] as Piece;
      if (names.has(i) || !isName(x)) continue;
      const word = bare(x.text);
      const next = gap(i + 1);
      if (gap(i) === ".") {
        const before = p[i - 1];
        const list = isName(before) && gap(i - 1) !== "." ? by.get(bare(before.text)) : undefined;
        if (!list || own.has(bare(before?.text ?? "")) || next.startsWith("(") || next === ".")
          continue;
        if (!NO_COLUMN.has(word) && list.every((t) => lacks(t, word)) && list[0]) miss(x, list[0]);
        continue;
      }
      if (!simple || !only || NO_COLUMN.has(word) || own.has(word) || by.has(word)) continue;
      if (next.startsWith("(") || next === "." || x.text.startsWith('"')) continue;
      // `count(*) n`, `price p`, `date '2026-01-01'`, `x::int`, `@name`.
      if (given.has(word)) continue;
      if (/[)@$#?:*]$/.test(gap(i)) && !/^(<|>|=|\+|-|\/|\*|\|)+$/.test(gap(i))) continue;
      if (/^(as|interval|collate|cast)$/.test(low[i - 1] ?? "") && gap(i) === "") continue;
      if (p[i + 1]?.cls === "t-string" && next === "") continue;
      if (lacks(only, word)) miss(x, only);
    }
  }
  return { wrong, spoken };
}
