/** The database from the code: rows of an entity, what a method of a repository asks (ADR-0083). */
import type { Place } from "../editor/springPlaces";
import {
  type Conn,
  choose,
  conns,
  current,
  openDb,
  plainly,
  refresh,
  setConns,
  setEntity,
  setTab,
  type Table,
} from "./db";
import { type Given, toQuery } from "./dbDraft";
import type { Offer } from "./dbSql";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";
import { named, type Sql } from "./sqlText";

export interface Named {
  name: string;
  /** Written with quotes: capitals count. */
  exact: boolean;
}
export interface Field {
  name: string;
  column: Named | null;
  type: string;
  kind: "value" | "embedded" | "one" | "many" | "values" | "formula";
  id: boolean;
  table: number;
  to: Place | null;
  /** For a relation to one: the key at the other end. */
  key: string | null;
  mapped: string | null;
  stored: "" | "name" | "number";
  constants: string[];
  length: number | null;
  precision: number | null;
  scale: number | null;
  required: boolean;
  unique: boolean;
  definition: string | null;
  large: boolean;
  converted: boolean;
  /** How a key gets its value. */
  generated: "" | "identity" | "sequence" | "uuid" | "table";
  line: number;
  source: string | null;
}
export interface Entity {
  name: string;
  schema: Named | null;
  tables: Named[];
  /** Several classes share its table: the column that tells them apart. */
  several: string | null;
  place: Place;
  fields: Field[];
  notes: string[];
  indexes: { columns: string[]; unique: boolean }[];
  module: string | null;
}
export interface Asked {
  name: string;
  ty: string;
  many: boolean;
  text: boolean;
  choices: [string, string][];
}
export interface Made {
  from: "name" | "jpql" | "sql";
  jpql: string | null;
  sql: string;
  params: Asked[];
  notes: string[];
}
export interface At {
  root: string;
  path: string;
  line: number;
}

/** What rows of an entity are asked for, in the words of the code. */
export interface Wish {
  /** Empty for all of them. */
  fields: string;
  where: string;
  order: string;
  limit: string;
  /** They hang on a row of another entity, by its collection. */
  via?: { entity: string; field: string; key: string; value: string } | undefined;
}
export const NO_WISH: Wish = { fields: "", where: "", order: "", limit: "" };

/** The wish as JPQL; `e` is the entity unless the person calls something else so. */
export function jpqlOf(name: string, w: Wish): string {
  const list = w.fields.trim() ? w.fields.replace(/(^|,)\s*\*\s*(?=,|$)/g, "$1 e") : "e";
  const from = w.via
    ? `${w.via.entity} via join via.${w.via.field} e where via.${w.via.key} = ${w.via.value}`
    : `${name} e`;
  const where = w.where.trim();
  return [
    `select ${list.trim()} from ${from}`,
    where ? (w.via ? `and (${where})` : `where ${where}`) : "",
    w.order.trim() ? `order by ${w.order.trim()}` : "",
    w.limit.trim() ? `limit ${w.limit.trim()}` : "",
  ]
    .filter(Boolean)
    .join(" ");
}

export async function sqlOf(of: Entity, w: Wish, engine: string | null): Promise<Made> {
  const r = await call<{ query: Made | null; why: string | null }>(
    "spring.sql",
    { ...place(of.place), jpql: jpqlOf(of.name, w), engine: engine ?? "", keep: true },
    60_000,
  );
  if (!r.query) throw new Error(`${plain(r.why ?? "It is not understood")}.`);
  return r.query;
}

const plain = (s: string) => s.replace(/`/g, "");
const place = (p: At): At => ({ root: p.root, path: p.path, line: p.line });

export async function entityAt(at: At, text?: string): Promise<Entity> {
  const r = await call<{ entity: Entity | null; why: string | null }>(
    "spring.entity",
    { ...place(at), ...(text === undefined ? {} : { text }) },
    60_000,
  );
  if (!r.entity) throw new Error(`${plain(r.why ?? "There is no entity here")}.`);
  return r.entity;
}

/** A value of the key as a condition needs it. */
export const literalOf = (v: string) =>
  /^-?(0|[1-9]\d*)$/.test(v) ? v : `'${v.replace(/'/g, "''")}'`;

/**
 * The database the code of a folder means: the one that is chosen, if it is one of that folder; the
 * only one there is; or the one a person picks. The name of the module comes first.
 */
export async function databaseOf(
  root: string,
  module: string | null,
  /** The file it is asked from: settings beside it are meant first. */
  file = "",
): Promise<Conn | null> {
  const r = await call<{ connections: Conn[] }>("db.list", { roots: [root] }, 60_000);
  const own = r.connections.filter((c) => c.from !== "own");
  // What the service of the module has open is meant before what stands elsewhere in the folder.
  const near = own.filter((c) => {
    const dir = c.file?.replace(/[\\/]src[\\/].*$/, "");
    return c.of === module || (file && dir && dir !== c.file && file.startsWith(`${dir}/`));
  });
  const list = near.length ? near : own.length ? own : r.connections;
  const now = current();
  // One written by hand for this folder may be the same database with more rights.
  const mine = (c: Conn) =>
    list.some(
      (x) => x.id === c.id || (c.from === "own" && (x.url === c.url || c.own?.root === root)),
    );
  if (now && mine(now)) return now;
  const known = async (c: Conn) => {
    choose(c.id);
    await refresh().catch(() => {});
    if (!current()) setConns([c, ...(conns() ?? [])]);
    return current() ?? c;
  };
  const running = list.filter((c) => c.running);
  const one =
    list.length === 1
      ? list[0]
      : running.length === 1
        ? running[0]
        : new Set(list.map((c) => c.url)).size === 1
          ? list[0]
          : null;
  if (one) return known(one);
  if (!list.length) {
    openDb("connections");
    notify({
      kind: "info",
      text: "No database is named here. Write its connection, then try again.",
    });
    return null;
  }
  return new Promise((done) => {
    openPicker({
      title: "Which database",
      placeholder: "Name of a connection",
      items: () =>
        list.map((c) => ({
          id: c.id,
          label: c.name,
          description: c.url,
          icon: "database" as const,
          run: () => void known(c).then(done),
        })),
    });
  });
}

const fails = (e: unknown) => notify({ kind: "error", text: plainly(e).text });

/** Shows the rows of the entity a place is in. */
export async function showRows(
  at: At,
  wish: Partial<Wish> = {},
  text?: string,
  /** With what differs from its table opened. */
  against = false,
) {
  try {
    const of = await entityAt(at, text);
    if (!(await databaseOf(at.root, of.module))) return;
    setEntity({ of, wish: { ...NO_WISH, ...wish }, against });
    setTab("tables");
    openDb("tables");
  } catch (e) {
    fails(e);
  }
}

/** Runs what a method of a repository asks; its parameters are asked first. */
export async function runMethod(at: At, text?: string): Promise<void> {
  try {
    const ask = (engine: string) =>
      call<{ name: string; query: Made | null; why: string | null; module?: string | null }>(
        "spring.method",
        { ...place(at), engine, ...(text === undefined ? {} : { text }) },
        60_000,
      );
    let r = await ask("");
    // The SQL is another one for each kind of database.
    const c = r.query && (await databaseOf(at.root, r.module ?? null));
    if (r.query && !c) return;
    if (c) r = await ask(c.engine ?? "");
    if (!r.query || !c) {
      notify({
        kind: "info",
        text: `${r.name ? `${r.name} cannot be run here. ` : ""}${plain(r.why ?? "")}.`,
      });
      return;
    }
    toQuery(c, `${r.query.sql};`, true, {
      name: r.name,
      asked: r.query.params,
      notes: r.query.notes.map(plain),
    });
  } catch (e) {
    fails(e);
  }
}

/** Without the room that the code gives every line but the first. */
const dedent = (t: string) => {
  const lines = t.replace(/^\s*\n/, "").split("\n");
  const least = Math.min(
    ...lines.filter((l) => l.trim()).map((l) => /^\s*/.exec(l)?.[0].length ?? 0),
  );
  return lines.map((l) => l.slice(least)).join("\n");
};
/** Takes the SQL or JPQL of a text in the code to the query pane. */
export async function openText(at: At, s: Sql): Promise<void> {
  try {
    const c = await databaseOf(at.root, null, `${at.root}/${at.path}`);
    if (!c) return;
    if (!s.jpql) return toQuery(c, `${named(dedent(s.text)).trim().replace(/;$/, "")};`);
    const r = await call<{ query: Made | null; why: string | null }>(
      "spring.sql",
      { ...place(at), jpql: s.text, engine: c.engine ?? "" },
      60_000,
    );
    if (r.query) toQuery(c, `${r.query.sql};`);
    else notify({ kind: "info", text: `It cannot be run here. ${plain(r.why ?? "")}.` });
  } catch (e) {
    fails(e);
  }
}

/** Every entity of the open folders, to pick one. */
export async function pickEntity(roots: string[]): Promise<void> {
  type One = At & { name: string; table: string; schema: string | null };
  try {
    const all = await Promise.all(
      roots.map((root) =>
        call<{ entities: One[] }>("spring.entities", { root }, 120_000).then((r) => r.entities),
      ),
    );
    const list = all.flat();
    if (!list.length) {
      notify({ kind: "info", text: "There is no entity in the Spring projects here." });
      return;
    }
    openPicker({
      title: "Rows of an entity",
      placeholder: "Name of an entity or its table",
      items: () =>
        list.map((e) => ({
          id: `${e.root}/${e.path}:${e.line}`,
          label: e.name,
          description: e.table,
          icon: "class" as const,
          run: () => void showRows(e),
        })),
    });
  } catch (e) {
    fails(e);
  }
}

/** The value a parameter is sent with, from what stands in its box. */
export function given(a: Asked | undefined, v: string | null): Given {
  if (v === null || !a) return v;
  // A constant of an enum by its name, however the column keeps it.
  const kept = (x: string) => a.choices.find(([n]) => n === x)?.[1] ?? x;
  if (a.many) {
    const list = v
      .split(",")
      .map((x) => kept(x.trim()))
      .filter(Boolean);
    return { list, text: a.text };
  }
  return a.text ? { text: kept(v) } : kept(v);
}

// --- names while one writes ----------------------------------------------------

const known = new Map<string, Promise<Entity | null>>();
const behind = (p: Place) => {
  const key = `${p.root}\n${p.path}\n${p.line}`;
  let e = known.get(key);
  if (!e) {
    e = entityAt(p).catch(() => null);
    known.set(key, e);
    // Read again soon: the class may be changed.
    setTimeout(() => known.delete(key), 20_000);
  }
  return e;
};

/** The properties that can stand at `at`, also behind a relation: `customer.name`. */
export async function fieldOffers(
  of: Entity,
  text: string,
  at: number,
): Promise<{ from: number; offers: Offer[] } | null> {
  const before = text.slice(0, at);
  if ((before.match(/'/g)?.length ?? 0) % 2) return null;
  // After `status =` and in `status in (…` its constants come first.
  const asked = /([\w$.]+)\s*(?:=|<>|!=|not\s+in\s*\(|in\s*\()\s*(?:[\w$]+\s*,\s*)*[\w$]*$/i.exec(
    before,
  );
  const constants = of.fields.find((f) => f.name === asked?.[1]?.replace(/^e\./, ""))?.constants;
  const path = /[\w$]+(\.[\w$]*)*$/.exec(before)?.[0] ?? "";
  const parts = path.split(".");
  const word = parts.pop() ?? "";
  let e: Entity | null = of;
  let lead = "";
  for (const p of parts) {
    if (!e) return null;
    const f: Field | undefined = e.fields.find((x) => x.name === `${lead}${p}`);
    if (!f && p === "e" && !lead) continue;
    if (!f) return null;
    if (f.kind === "embedded") lead = `${f.name}.`;
    else {
      e = f.to && f.kind === "one" ? await behind(f.to) : null;
      lead = "";
    }
  }
  if (!e) return null;
  const table = e.tables[0]?.name ?? "";
  return {
    from: at - word.length,
    offers: [
      ...(constants ?? []).map((k, i) => ({
        label: k,
        detail: "",
        kind: "keyword" as const,
        insert: k,
        boost: 20 - Math.min(i, 10),
      })),
      ...e.fields
        .filter((f) => f.name.startsWith(lead) && !f.name.slice(lead.length).includes("."))
        .filter((f) => f.kind !== "formula")
        .map((f) => ({
          label: f.name.slice(lead.length),
          detail: `${plain(f.type)}${f.column ? ` · ${f.column.name}` : ""}`,
          kind: "column" as const,
          insert: f.name.slice(lead.length),
          boost: f.kind === "many" || f.kind === "values" ? 0 : 2,
        })),
      ...(path.includes(".")
        ? []
        : "and or not like in between is null desc asc true false".split(" ").map((w) => ({
            label: w,
            detail: "",
            kind: "keyword" as const,
            insert: w,
            boost: -1,
          }))),
    ].map((o) => (o.kind === "column" && !table ? { ...o, detail: "" } : o)),
  };
}

/** The table of an entity in the list of its connection. */
export function tableOf(
  of: Entity,
  all: Table[],
  schema: string | null,
  /** Which of its tables, where a class it extends has one too. */
  nth = 0,
): Table | undefined {
  const t = of.tables[nth];
  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
  const list = all.filter((x) => t && same(x.name, t.name));
  const want = of.schema?.name ?? schema;
  return list.find((x) => want && x.schema && same(x.schema, want)) ?? list[0];
}
