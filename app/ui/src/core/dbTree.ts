/**
 * What a database has, as a tree: schemas, in them tables, views, routines and the rest, and in a
 * table its columns, constraints, indexes and triggers. Only names are read at first; what is in a
 * table or a routine is read when it is opened.
 */

import {
  type Detail,
  isView,
  keyOf,
  type Look,
  type Parts,
  type Side,
  type Table,
  type Thing,
  thingKey,
} from "./db";
import { links } from "./dbSql";
import { has } from "./wild";

export type TreeIcon = "layers" | "grid" | "lens" | "command" | "bolt" | "list" | "class" | "key";
export interface Node {
  key: string;
  level: number;
  text: string;
  /** Quiet text behind it: a type, a count, a table. */
  meta?: string;
  title?: string;
  icon?: TreeIcon;
  /** Undefined for what has nothing below it. */
  open?: boolean;
  /** Quiet: a group, or a note in place of something. */
  quiet?: boolean;
  table?: Table;
  thing?: Thing;
  /** Which side of its table a click shows. */
  side?: Side;
  /** A column. */
  column?: string;
  /** What has to be read for its children. */
  reads?: boolean;
}
export interface Has {
  tables: Table[];
  things: Thing[];
  /** The schema one is in; it comes first and is open. */
  schema: string | null;
  /** What was opened or closed against how it is by itself. */
  turned: ReadonlySet<string>;
  words: string;
  detail: (t: Table) => Detail | undefined;
  parts: (t: Table) => Parts | undefined;
  look: (t: Thing) => Look | undefined;
  failed: (key: string) => string | undefined;
}

const GROUPS: [string, string[], TreeIcon][] = [
  ["Procedures", ["procedure"], "command"],
  ["Functions", ["function", "aggregate"], "command"],
  ["Packages", ["package"], "command"],
  ["Triggers", ["trigger"], "bolt"],
  ["Sequences", ["sequence"], "list"],
  ["Types", ["type"], "class"],
  ["Events", ["event"], "bolt"],
];
const size = (c: Detail["columns"][number]) =>
  /char|numeric|decimal/i.test(c.type) && c.size > 0 && c.size < 1e9 && !c.type.includes("(")
    ? `(${c.size}${/char/i.test(c.type) ? "" : `,${c.scale}`})`
    : "";
/** `varchar(40)`, as one would write it. */
export const typeOf = (c: Detail["columns"][number]) => c.type + size(c);

/** The constraints of a table; from its keys where the database says nothing more. */
export function constraintsOf(d: Detail, p: Parts | undefined) {
  if (p?.constraints) return p.constraints;
  const unique = new Map<string, string[]>();
  for (const i of d.indexes)
    if (i.unique && i.column) unique.set(i.name, [...(unique.get(i.name) ?? []), i.column]);
  return [
    ...(d.key.length ? [{ name: "", kind: "primary key", text: d.key.join(", ") }] : []),
    ...links(d.refers).map((l) => ({
      name: "",
      kind: "foreign key",
      text: `${l.pairs.map((x) => x[0]).join(", ")} → ${l.table} (${l.pairs.map((x) => x[1]).join(", ")})`,
    })),
    ...[...unique]
      .filter(([, c]) => c.join() !== d.key.join())
      .map(([name, c]) => ({ name, kind: "unique", text: c.join(", ") })),
  ];
}
export function indexesOf(d: Detail) {
  const out = new Map<string, { name: string; unique: boolean; columns: string[] }>();
  for (const i of d.indexes) {
    const e = out.get(i.name) ?? { name: i.name, unique: i.unique, columns: [] };
    if (i.column) e.columns.push(i.column);
    out.set(i.name, e);
  }
  return [...out.values()];
}

export function linesOf(h: Has): Node[] {
  const out: Node[] = [];
  const want = h.words.toLowerCase().split(/\s+/).filter(Boolean);
  const fits = (schema: string | null, name: string) => {
    const all = `${schema ?? ""}.${name}`.toLowerCase();
    return want.every((w) => has(all, w));
  };
  const each = <T>(list: T[], row: (x: T) => void) => {
    for (const x of list) row(x);
  };
  /** Whoever looks for a name sees every group that has it. */
  const isOpen = (key: string, by: boolean) =>
    h.turned.has(want.length ? `?${key}` : key) !== (want.length > 0 || by);
  const turned = (key: string) => h.turned.has(key);

  const inTable = (t: Table, key: string, level: number) => {
    const d = h.detail(t);
    const p = h.parts(t);
    const failed = h.failed(key);
    if (!d) {
      out.push({ key: `${key}|…`, level, quiet: true, text: failed ?? "Reading…" });
      return;
    }
    const points = new Map(links(d.refers).flatMap((l) => l.pairs.map(([own]) => [own, l.table])));
    for (const c of d.columns) {
      const to = points.get(c.name);
      out.push({
        key: `${key}|c|${c.name}`,
        level,
        text: c.name,
        meta: typeOf(c),
        icon: d.key.includes(c.name) ? "key" : undefined,
        title: [
          `${c.name}: ${typeOf(c)}${c.null ? "" : ", never null"}`,
          c.default ? `Default ${c.default}` : "",
          to ? `Points to ${to}` : "",
          c.note ?? "",
        ]
          .filter(Boolean)
          .join("\n"),
        table: t,
        side: "columns",
        column: c.name,
      });
    }
    const group = (
      name: string,
      side: Side,
      list: { name: string; meta: string; title: string }[],
    ) => {
      if (!list.length) return;
      const k = `${key}|${name}`;
      const open = turned(k);
      out.push({ key: k, level, text: name, meta: String(list.length), open, quiet: true });
      if (open)
        for (const [i, x] of list.entries())
          out.push({
            key: `${k}|${i}`,
            level: level + 1,
            text: x.name,
            meta: x.meta,
            title: x.title,
            table: t,
            side,
          });
    };
    group(
      "Constraints",
      "constraints",
      constraintsOf(d, p).map((c) => ({
        name: c.name || c.kind,
        meta: c.name ? c.kind : c.text,
        title: c.text,
      })),
    );
    group(
      "Indexes",
      "constraints",
      indexesOf(d).map((i) => ({
        name: i.name,
        meta: `${i.columns.join(", ")}${i.unique ? ", unique" : ""}`,
        title: i.columns.join(", "),
      })),
    );
    group(
      "Triggers",
      "triggers",
      (p?.triggers ?? []).map((x) => ({ name: x.name, meta: x.note, title: x.text })),
    );
  };
  const tableRow = (t: Table, level: number) => {
    const key = `t|${keyOf(t)}`;
    const open = turned(key);
    out.push({
      key,
      level,
      text: t.name,
      icon: isView(t) ? "lens" : "grid",
      meta: /materialized/i.test(t.kind)
        ? "materialized"
        : /foreign/i.test(t.kind)
          ? "foreign"
          : "",
      title: [keyOf(t).replace(/^\./, ""), t.note].filter(Boolean).join("\n"),
      open,
      table: t,
      reads: true,
    });
    if (open) inTable(t, key, level + 1);
  };
  const thingRow = (t: Thing, icon: TreeIcon, level: number) => {
    const key = `o|${thingKey(t)}`;
    const routine = /^(function|procedure|aggregate)$/.test(t.kind);
    // A routine that takes nothing says so by its brackets.
    const opens = routine && !/^\(\s*\)/.test(t.note ?? "");
    const open = opens && turned(key);
    out.push({
      key,
      level,
      text: t.name,
      icon,
      meta: t.note ?? "",
      title: [t.schema ? `${t.schema}.${t.name}` : t.name, t.note].filter(Boolean).join("\n"),
      open: opens ? open : undefined,
      thing: t,
      reads: opens,
    });
    if (!open) return;
    const l = h.look(t);
    if (!l) {
      const text = h.failed(key) ?? "Reading…";
      out.push({ key: `${key}|…`, level: level + 1, quiet: true, text });
    } else if (!l.parameters?.length)
      out.push({ key: `${key}|0`, level: level + 1, quiet: true, text: "No parameters" });
    else
      for (const [i, p] of l.parameters.entries())
        out.push({
          key: `${key}|${i}`,
          level: level + 1,
          text: p.name || `$${i + 1}`,
          meta: `${p.type}${p.way && p.way !== "in" ? `, ${p.way}` : ""}${p.default ? ` = ${p.default}` : ""}`,
          thing: t,
        });
  };

  const names = new Set([...h.tables, ...h.things].map((x) => x.schema ?? ""));
  const mine = h.schema ?? "";
  const sorted = [...names].sort((a, b) => (a === mine ? -1 : b === mine ? 1 : a.localeCompare(b)));
  const many = sorted.length > 1;
  // Where one's own schema has nothing, the first that has something is open.
  const first = names.has(mine) ? mine : sorted[0];
  for (const s of sorted) {
    const at = many ? 1 : 0;
    const groups: [string, () => void, number, boolean][] = [];
    const own = h.tables.filter((t) => (t.schema ?? "") === s && fits(t.schema, t.name));
    const real = own.filter((t) => !isView(t));
    const views = own.filter(isView);
    const add = (name: string, n: number, rows: () => void, by = false) =>
      groups.push([name, rows, n, by]);
    if (real.length || !want.length)
      add("Tables", real.length, () => each(real, (t) => tableRow(t, at + 1)), true);
    if (views.length) add("Views", views.length, () => each(views, (t) => tableRow(t, at + 1)));
    const rest = h.things.filter((t) => (t.schema ?? "") === s && fits(t.schema, t.name));
    for (const [name, kinds, icon] of GROUPS) {
      const list = rest.filter((t) => kinds.includes(t.kind));
      if (list.length) add(name, list.length, () => each(list, (t) => thingRow(t, icon, at + 1)));
    }
    if (want.length && !groups.length) continue;
    if (many) {
      const key = `s|${s}`;
      const open = isOpen(key, s === first);
      out.push({ key, level: 0, text: s || "Without a schema", icon: "layers", open });
      if (!open) continue;
    }
    for (const [name, rows, n, by] of groups) {
      const key = `g|${s}|${name}`;
      const open = isOpen(key, by);
      out.push({ key, level: at, text: name, meta: String(n), open, quiet: true });
      if (open) rows();
    }
  }
  return out;
}
/** The key under which a node is turned while names are looked for. */
export const turnKey = (n: Node, words: string) =>
  words.trim() && /^[sg]\|/.test(n.key) ? `?${n.key}` : n.key;
/** What has to be open for a table or an object to be in sight. */
export const wayTo = (x: { table?: Table; thing?: Thing }) => {
  const s = (x.table ?? x.thing)?.schema ?? "";
  const group = x.table
    ? isView(x.table)
      ? "Views"
      : "Tables"
    : GROUPS.find(([, k]) => k.includes(x.thing?.kind ?? ""))?.[0];
  return {
    schema: `s|${s}`,
    group: `g|${s}|${group}`,
    key: x.table ? `t|${keyOf(x.table)}` : x.thing ? `o|${thingKey(x.thing)}` : "",
  };
};
