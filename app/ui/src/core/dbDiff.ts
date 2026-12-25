/**
 * An entity against its table (ADR-0083): what the code has and the database lacks, and the
 * statements that would change it. Types are compared by what they hold; what is not known to
 * differ is not said.
 */
import type { Detail } from "./db";
import type { Entity, Field, Named } from "./dbEntity";
import { quoted, typed } from "./dbSql";

export interface Difference {
  /** The property it is about; none for the table itself. */
  field: Field | null;
  text: string;
  /** Nothing breaks by it: an index, a longer column. */
  mild: boolean;
  /** Nothing where the code has to change, or this kind of database cannot do it. */
  sql: string[];
}
/** What is behind a relation to one: the type of its key. */
export type KeyOf = (f: Field) => Field | undefined;

type Family =
  "text" | "int" | "decimal" | "real" | "bool" | "date" | "time" | "stamp" | "uuid" | "bytes";
interface Kind {
  family: Family;
  /** Bytes of a whole number. */
  wide?: number;
}

const CODE: Record<string, Kind> = {
  String: { family: "text" },
  char: { family: "text" },
  Char: { family: "text" },
  Character: { family: "text" },
  byte: { family: "int", wide: 1 },
  Byte: { family: "int", wide: 1 },
  short: { family: "int", wide: 2 },
  Short: { family: "int", wide: 2 },
  int: { family: "int", wide: 4 },
  Int: { family: "int", wide: 4 },
  Integer: { family: "int", wide: 4 },
  long: { family: "int", wide: 8 },
  Long: { family: "int", wide: 8 },
  BigInteger: { family: "decimal" },
  BigDecimal: { family: "decimal" },
  float: { family: "real" },
  Float: { family: "real" },
  double: { family: "real" },
  Double: { family: "real" },
  boolean: { family: "bool" },
  Boolean: { family: "bool" },
  LocalDate: { family: "date" },
  LocalTime: { family: "time" },
  LocalDateTime: { family: "stamp" },
  Instant: { family: "stamp" },
  OffsetDateTime: { family: "stamp" },
  ZonedDateTime: { family: "stamp" },
  Date: { family: "stamp" },
  Timestamp: { family: "stamp" },
  Calendar: { family: "stamp" },
  UUID: { family: "uuid" },
  "byte[]": { family: "bytes" },
  ByteArray: { family: "bytes" },
};
const ZONED = /^(Instant|OffsetDateTime|ZonedDateTime)$/;
const nameOf = (type: string) => type.replace(/\?$/, "").replace(/^(?:\w+\.)+/, "");

/** What the code keeps in the column; nothing where a converter or its own words decide. */
function kindOf(f: Field, key: KeyOf): Kind | null {
  if (f.converted || f.definition) return null;
  if (f.stored === "name") return { family: "text" };
  if (f.stored === "number") return { family: "int", wide: 1 };
  if (f.kind === "one") {
    const k = key(f);
    return k && k.kind === "value" ? kindOf(k, () => undefined) : null;
  }
  return CODE[nameOf(f.type)] ?? null;
}

/** What a column of a database holds. */
function heldBy(type: string, size: number, scale: number): Kind | null {
  const t = type
    .toLowerCase()
    .replace(/\(.*?\)/g, "")
    .trim();
  if (
    /^(n?varchar2?|n?char|bpchar|character( varying)?|(tiny|medium|long)?text|citext|n?text|n?clob|string|varchar_ignorecase|character large object)$/.test(
      t,
    )
  )
    return { family: "text" };
  if (/^(int8|bigint|bigserial)( unsigned)?$/.test(t)) return { family: "int", wide: 8 };
  if (/^(int4|int|integer|serial|mediumint)( unsigned| identity)?$/.test(t))
    return { family: "int", wide: 4 };
  if (/^(int2|smallint|smallserial)( unsigned| identity)?$/.test(t))
    return { family: "int", wide: 2 };
  if (/^tinyint( unsigned)?$/.test(t)) return { family: "int", wide: 1 };
  if (/^(numeric|decimal|dec|number|money)$/.test(t))
    return scale === 0 && size > 0
      ? { family: "decimal", wide: size > 18 ? 8 : size > 9 ? 4 : 2 }
      : { family: "decimal" };
  if (/^(float4?|float8|real|double|double precision|binary_(float|double))$/.test(t))
    return { family: "real" };
  if (/^(bool|boolean|bit)$/.test(t)) return { family: "bool" };
  if (t === "date") return { family: "date" };
  if (/^(time|timetz|time with(out)? time zone)$/.test(t)) return { family: "time" };
  if (/^(timestamp|datetime|smalldatetime)/.test(t)) return { family: "stamp" };
  if (/^(uuid|uniqueidentifier)$/.test(t)) return { family: "uuid" };
  if (
    /^(bytea|(tiny|medium|long)?blob|(long )?raw|(var)?binary|binary (varying|large object)|image)$/.test(
      t,
    )
  )
    return { family: "bytes" };
  return null;
}

/** Whether the one can be kept in the other, as drivers do it. */
function fits(code: Kind, held: Kind, engine: string | null): boolean {
  if (code.family === held.family) return !code.wide || !held.wide || held.wide >= code.wide;
  const pair = `${code.family} ${held.family}`;
  // Oracle has one type for every number and none for yes and no; its `date` has the time too.
  if (engine === "oracle")
    return /^(int|decimal|real|bool) (decimal|real)$|^stamp date$|^uuid bytes$/.test(pair);
  return (
    /^(int decimal|decimal int|real decimal|decimal real|bool int|uuid bytes)$/.test(pair) ||
    // `java.util.Date` says by an annotation which part it means.
    (pair === "stamp date" && engine !== "postgresql") ||
    (pair === "uuid text" && engine !== "postgresql") ||
    engine === "sqlite"
  );
}

const plural = (n: number) => (n === 1 ? "1 character" : `${n} characters`);

/** The type a new column gets. */
export function columnType(f: Field, engine: string | null, key: KeyOf): string | null {
  if (f.definition) return f.definition;
  const of = f.kind === "one" ? key(f) : f;
  if (!of) return null;
  if (of !== f) return columnType({ ...of, generated: "" }, engine, () => undefined);
  const k = kindOf(f, key);
  if (!k) return null;
  const e = engine ?? "";
  const my = e === "mysql" || e === "mariadb";
  const length = f.length ?? 255;
  const [p, s] = [f.precision ?? 38, f.scale ?? 2];
  switch (k.family) {
    case "text": {
      if (f.large)
        return my
          ? "longtext"
          : e === "postgresql" || e === "sqlite"
            ? "text"
            : e === "sqlserver"
              ? "varchar(max)"
              : "clob";
      const one = /^(char|Char|Character)$/.test(nameOf(f.type));
      return `${e === "oracle" ? "varchar2" : "varchar"}(${one ? 1 : length}${e === "oracle" ? " char" : ""})`;
    }
    case "int":
      if (e === "oracle") return `number(${{ 1: 3, 2: 5, 4: 10, 8: 19 }[k.wide ?? 8]},0)`;
      return k.wide === 8 ? "bigint" : k.wide === 4 ? "integer" : "smallint";
    case "decimal": {
      const scale = nameOf(f.type) === "BigInteger" ? 0 : s;
      return `${e === "oracle" ? "number" : "numeric"}(${p},${scale})`;
    }
    case "real": {
      const small = /^float$/i.test(nameOf(f.type));
      if (e === "oracle") return small ? "binary_float" : "binary_double";
      return small ? (my ? "float" : "real") : e === "sqlserver" ? "float" : "double precision";
    }
    case "bool":
      return e === "oracle" ? "number(1,0)" : e === "sqlserver" ? "bit" : "boolean";
    case "date":
      return "date";
    case "time":
      return e === "oracle" ? "timestamp" : "time";
    case "stamp":
      if (my) return "datetime(6)";
      if (e === "sqlserver")
        return ZONED.test(nameOf(f.type)) ? "datetimeoffset(6)" : "datetime2(6)";
      if (e === "db2" || e === "sqlite") return "timestamp";
      return ZONED.test(nameOf(f.type)) ? "timestamp(6) with time zone" : "timestamp(6)";
    case "uuid":
      return my
        ? "binary(16)"
        : e === "sqlserver"
          ? "uniqueidentifier"
          : e === "oracle"
            ? "raw(16)"
            : e === "db2"
              ? "char(16) for bit data"
              : "uuid";
    case "bytes":
      if (e === "postgresql") return "bytea";
      if (e === "sqlserver") return "varbinary(max)";
      return my ? "longblob" : "blob";
  }
}

/** A name of the code as Hibernate writes it: in quotes only where the code has them, or has to. */
export const written = (n: Named, quote: string) =>
  n.exact ? quoted(n.name, quote) : typed(n.name, quote, "mysql");

/** The words of one kind of database for a change. */
function changes(table: string, engine: string | null) {
  const e = engine ?? "";
  const my = e === "mysql" || e === "mariadb";
  // Columns come as a statement needs them; only names made here are written here.
  const q = (n: string) => n;
  return {
    add: (c: string, type: string) =>
      `alter table ${table} add ${e === "oracle" || e === "sqlserver" ? "" : "column "}${q(c)} ${type};`,
    /** `must`: whether it has to have a value afterwards; MySQL and SQL Server forget it otherwise. */
    type: (c: string, type: string, must: boolean) =>
      my
        ? `alter table ${table} modify column ${q(c)} ${type}${must ? " not null" : ""};`
        : e === "oracle"
          ? `alter table ${table} modify (${q(c)} ${type});`
          : e === "sqlserver"
            ? `alter table ${table} alter column ${q(c)} ${type}${must ? " not null" : ""};`
            : `alter table ${table} alter column ${q(c)} ${e === "postgresql" ? "type" : "set data type"} ${type};`,
    must: (c: string, type: string) =>
      my
        ? `alter table ${table} modify column ${q(c)} ${type} not null;`
        : e === "oracle"
          ? `alter table ${table} modify (${q(c)} not null);`
          : e === "sqlserver"
            ? `alter table ${table} alter column ${q(c)} ${type} not null;`
            : `alter table ${table} alter column ${q(c)} set not null;`,
    index: (columns: string[], unique: boolean) => {
      const bare = table.replace(/^.*\./, "").replace(/\W/g, "");
      const name = `${unique ? "ux" : "ix"}_${bare}_${columns.join("_").replace(/\W/g, "")}`;
      // PostgreSQL keeps 63 characters of a name.
      return `create ${unique ? "unique " : ""}index ${q(name.slice(0, 60))} on ${table} (${columns.map(q).join(", ")});`;
    },
  };
}

/** How a column is written that is there: `varchar(20)`. */
function said(c: Detail["columns"][number]): string {
  if (/char/i.test(c.type) && c.size > 0 && c.size < 1e8 && !/\(/.test(c.type))
    return `${c.type}(${c.size})`;
  if (/^(numeric|decimal|number)$/i.test(c.type) && c.size > 0 && c.size < 1000)
    return `${c.type}(${c.size},${c.scale})`;
  return c.type;
}

const own = (e: Entity, table: number) =>
  e.fields.filter(
    (f) =>
      f.column &&
      f.kind !== "values" &&
      f.kind !== "many" &&
      f.kind !== "formula" &&
      (f.table === table || (f.id && table > 0)),
  );

/** What differs between the properties that are in one table and that table. */
export function compare(
  e: Entity,
  table: number,
  d: Detail,
  db: { engine: string | null; quote: string; name: string },
  key: KeyOf,
): Difference[] {
  const out: Difference[] = [];
  const sql = changes(db.name, db.engine);
  const lite = db.engine === "sqlite";
  const by = new Map(d.columns.map((c) => [c.name.toLowerCase(), c]));
  /** The first columns of every index, in their order. */
  const indexes = new Map<string, { columns: string[]; unique: boolean }>();
  for (const i of d.indexes) {
    const one = indexes.get(i.name) ?? { columns: [], unique: i.unique };
    one.columns.push((i.column ?? "").toLowerCase().replace(/^["`]|["`]$/g, ""));
    indexes.set(i.name, one);
  }
  const led = (columns: string[]) =>
    [d.key.map((k) => k.toLowerCase()), ...[...indexes.values()].map((i) => i.columns)].some((i) =>
      columns.every((c, k) => i[k] === c.toLowerCase()),
    );
  /** A column as a statement needs it: as it is there, else as the code means it. */
  const at = (n: Named) => {
    const c = by.get(n.name.toLowerCase());
    return c ? typed(c.name, db.quote, db.engine) : written(n, db.quote);
  };
  const uses = new Set<string>();
  const missing: string[] = [];
  const fields = own(e, table);
  for (const f of fields) {
    const name = f.column?.name ?? "";
    const col = at(f.column ?? { name, exact: false });
    uses.add(name.toLowerCase());
    const c = by.get(name.toLowerCase());
    const want = columnType(f, db.engine, key);
    if (!c) {
      missing.push(name.toLowerCase());
      out.push({
        field: f,
        mild: false,
        text: `The table has no column ${name} for ${f.name}`,
        sql: !want
          ? [`-- ${name}: the type of ${f.name} is not known here`]
          : [
              sql.add(col, want),
              ...(f.required && !lite
                ? [`-- Rows that are there need a value first:\n-- ${sql.must(col, want)}`]
                : []),
            ],
      });
      continue;
    }
    const code = kindOf(f, key);
    const held = heldBy(c.type, c.size, c.scale);
    let type = false;
    if (code && held && !fits(code, held, db.engine)) {
      type = true;
      const says = f.stored
        ? `an enum by its ${f.stored}`
        : nameOf(f.kind === "one" ? (key(f)?.type ?? f.type) : f.type);
      out.push({
        field: f,
        mild: false,
        text: `${name} is ${said(c)}, but ${f.name} is ${says}`,
        sql: want && !lite ? [sql.type(col, want, !c.null)] : [],
      });
    } else if (
      code?.family === "text" &&
      f.length &&
      !f.large &&
      c.size > 0 &&
      c.size < 1e8 &&
      c.size !== f.length
    ) {
      type = true;
      out.push({
        field: f,
        mild: c.size > f.length,
        text: `${name} holds ${plural(c.size)}, ${f.name} may have ${f.length}`,
        // Nothing is made shorter by itself: rows may be longer.
        sql: want && !lite && c.size < f.length ? [sql.type(col, want, !c.null)] : [],
      });
    } else if (
      code?.family === "decimal" &&
      held?.family === "decimal" &&
      ((f.precision && c.size > 0 && f.precision !== c.size) ||
        (f.scale !== null && f.scale !== c.scale))
    ) {
      type = true;
      const less = (f.precision ?? 0) < c.size || (f.scale ?? 0) < c.scale;
      out.push({
        field: f,
        mild: less,
        text: `${name} is ${said(c)}, ${f.name} has ${f.precision ?? c.size} digits, ${f.scale ?? c.scale} of them after the point`,
        sql: want && !lite && !less ? [sql.type(col, want, !c.null)] : [],
      });
    }
    if (f.required && c.null && !f.id)
      out.push({
        field: f,
        mild: true,
        text: `${name} may be empty, ${f.name} may not`,
        sql: lite ? [] : [sql.must(col, type && want ? want : said(c))],
      });
    if (
      f.unique &&
      !d.indexes.some((i) => i.unique && indexes.get(i.name)?.columns.join() === name.toLowerCase())
    )
      out.push({
        field: f,
        mild: true,
        text: `${f.name} is unique in the code only`,
        sql: [sql.index([col], true)],
      });
  }
  for (const i of e.indexes)
    if (
      table === 0 &&
      !led(i.columns) &&
      i.columns.every((c) => by.has(c.toLowerCase()) || missing.includes(c.toLowerCase()))
    )
      out.push({
        field: null,
        mild: true,
        text: `There is no index on ${i.columns.join(", ")}, which the code asks for`,
        sql: [
          sql.index(
            i.columns.map((c) => at({ name: c, exact: false })),
            i.unique,
          ),
        ],
      });
  const keys = new Set([
    ...fields.filter((f) => f.kind === "one").map((f) => f.column?.name ?? ""),
    ...d.refers.map((r) => r.column),
  ]);
  const seen = new Set<string>();
  for (const k of keys) {
    const low = k.toLowerCase();
    if (seen.has(low) || missing.includes(low) || !by.has(low) || led([k])) continue;
    seen.add(low);
    const f = fields.find((f) => f.column?.name.toLowerCase() === low) ?? null;
    if (f?.unique) continue;
    out.push({
      field: f,
      mild: true,
      text: `${k} leads to another table and has no index`,
      sql: [sql.index([at({ name: k, exact: false })], false)],
    });
  }
  // Several classes of one table: the column may be another one's.
  for (const c of d.columns)
    if (!uses.has(c.name.toLowerCase()) && !c.null && c.default === null && !e.several)
      if (!/serial|identity/i.test(c.type) && !d.key.includes(c.name))
        out.push({
          field: null,
          mild: false,
          text: `${c.name} needs a value, but ${e.name} has no property for it: new rows are refused`,
          sql: [],
        });
  return out;
}

/** The statement that makes the table of an entity. */
export function createTable(
  e: Entity,
  table: number,
  db: { engine: string | null; quote: string; name: string },
  key: KeyOf,
): string[] {
  const q = (n: Named) => written(n, db.quote);
  const plain = (name: string): Named => ({ name, exact: false });
  const fields = own(e, table);
  const my = db.engine === "mysql" || db.engine === "mariadb";
  const lines = fields.map((f) => {
    const type = columnType(f, db.engine, key);
    const auto =
      f.generated !== "identity" || table > 0
        ? ""
        : my
          ? " auto_increment"
          : db.engine === "sqlserver"
            ? " identity"
            : db.engine === "sqlite"
              ? ""
              : " generated by default as identity";
    return type
      ? `  ${q(f.column ?? plain(f.name))} ${type}${auto}${f.required || f.id ? " not null" : ""}${f.unique && !f.id ? " unique" : ""}`
      : `  -- ${f.column?.name}: the type of ${f.name} is not known here`;
  });
  if (e.several && table === 0) lines.push(`  ${q(plain(e.several))} varchar(31) not null`);
  const ids = fields.filter((f) => f.id).map((f) => q(f.column ?? plain(f.name)));
  if (ids.length) lines.push(`  primary key (${ids.join(", ")})`);
  const last = lines.map((l) => !l.startsWith("  --")).lastIndexOf(true);
  const body = lines.map((l, i) => (i < last && !l.startsWith("  --") ? `${l},` : l)).join("\n");
  const sql = changes(db.name, db.engine);
  const out = [`create table ${db.name} (\n${body}\n);`];
  if (
    table === 0 &&
    fields.some((f) => f.id && f.generated === "sequence") &&
    !my &&
    db.engine !== "sqlite"
  )
    out.unshift(
      `-- The sequence Hibernate 6 asks for new keys; another name or step is in @SequenceGenerator.\ncreate sequence ${db.name.replace(/"?$/, (m) => `_seq${m}`)} start with 1 increment by 50;`,
    );
  if (table === 0)
    for (const i of e.indexes)
      out.push(
        sql.index(
          i.columns.map((c) => q(plain(c))),
          i.unique,
        ),
      );
  for (const f of fields)
    if (f.kind === "one" && !f.unique && !e.indexes.some((i) => i.columns[0] === f.column?.name))
      out.push(sql.index([q(f.column ?? plain(f.name))], false));
  return out;
}
