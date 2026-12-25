/**
 * SQL in an open file, as its own chunk (ADR-0083): its colours inside the texts of the code and in
 * `.sql` files, the names of the open database while one writes, and names it does not have.
 * Nothing opens a database for it: without one that is open there are only the colours.
 */
import type { CompletionContext, CompletionResult } from "@codemirror/autocomplete";
import { type Extension, Prec, type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import { createEffect, createRoot, on } from "solid-js";
import type { Conn, Table } from "../core/db";
import { offers, pieces } from "../core/dbSql";
import type { MenuEntry } from "../core/menu";
import { inFile, inSql, type Sql, sqlFile, sqlIn, wrongIn } from "../core/sqlText";
import type { Issue } from "./doc";

type Db = typeof import("../core/db");
const MOST = 400_000;
const REST = 180;
export const isSql = (path: string) => /\.(sql|ddl)$/i.test(path);
/** Where a migration stands on its own way: the database may be before or after it. */
const MIGRATION = /(^|\/)(migrations?|changelogs?|changes)\/|(^|\/)[VUR][\d._]*__/i;

const setColours = StateEffect.define<DecorationSet>();
const colours = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(set, tr) {
    let next = tr.docChanged ? set.map(tr.changes) : set;
    for (const e of tr.effects) if (e.is(setColours)) next = e.value;
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});
/** Before the colours of the code, which makes these the inner ones. */
export const sqlColours: Extension = Prec.high(colours);

export class SqlCode {
  private found: Sql[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;
  private db: Db | undefined;
  private stop: (() => void) | undefined;
  private gone = false;
  private readonly file: string;

  constructor(
    private readonly view: EditorView,
    private readonly f: { root: string; path: string },
    private readonly show: (list: Issue[]) => void,
  ) {
    this.file = `${f.root.replace(/[\\/]+$/, "")}/${f.path}`;
    this.read();
  }

  soon() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.read(), REST);
  }

  private look() {
    const { doc } = this.view.state;
    if (doc.length > MOST) return [];
    const text = doc.toString();
    return isSql(this.f.path) ? [sqlFile(text)] : sqlIn(text, /\.kts?$/i.test(this.f.path));
  }

  private read() {
    if (this.gone) return;
    const had = this.found.length;
    this.found = this.look();
    if (!had && !this.found.length) return;
    const out: Range<Decoration>[] = [];
    const mark = (from: number, to: number, cls: string) =>
      out.push(Decoration.mark({ class: cls }).range(from, to));
    for (const s of this.found) {
      if (!isSql(this.f.path))
        for (const p of s.parts) if (p.length) mark(p.doc, p.doc + p.length, "cm-sql");
      for (const p of pieces(s.text))
        if (p.cls) for (const [a, b] of inFile(s, p.from, p.to)) mark(a, b, p.cls);
    }
    this.view.dispatch({ effects: setColours.of(Decoration.set(out, true)) });
    if (this.db) this.check();
    else if (this.found.length) void this.follow();
  }

  /** From now on the names are looked at again when a database is opened or closed. */
  private async follow() {
    const db = await import("../core/db");
    if (this.gone || this.db) return;
    this.db = db;
    this.stop = createRoot((dispose) => {
      createEffect(
        on([db.current, db.tables, db.details], () => queueMicrotask(() => this.check())),
      );
      return dispose;
    });
  }

  /** The open database this file means: the chosen one, if the service of the file has it. */
  private open(): { c: Conn; tables: Table[] } | null {
    const c = this.db?.current();
    const tables = c && this.db?.tables()[c.id];
    if (!c || !tables) return null;
    const dir = c.file?.replace(/[\\/]src[\\/].*$|[\\/][^\\/]*$/, "") ?? c.own?.root;
    return !dir || this.file.startsWith(dir) ? { c, tables } : null;
  }

  private check() {
    if (this.gone) return;
    const o = this.open();
    const { doc } = this.view.state;
    const pos = (at: number) => {
      const line = doc.lineAt(Math.min(at, doc.length));
      return { line: line.number - 1, col: Math.min(at, doc.length) - line.from };
    };
    const list: Issue[] = [];
    if (o && this.db && !MIGRATION.test(this.f.path)) {
      const { c, tables } = o;
      const all = this.db.details();
      const key = this.db.keyOf;
      for (const s of this.found) {
        if (s.jpql || s.open) continue;
        const r = wrongIn(s.text, {
          name: c.name,
          tables,
          detail: (t) => all[`${c.id}\n${key(t)}`],
        });
        // Columns are read once for each table that is spoken of.
        for (const t of r.spoken.slice(0, 20))
          if (!all[`${c.id}\n${key(t)}`]) void this.db.detailOf(c.id, t).catch(() => {});
        for (const w of r.wrong)
          for (const [a, b] of inFile(s, w.from, w.to))
            list.push({
              range: { start: pos(a), end: pos(b) },
              message: w.message,
              severity: "warning",
              source: "Database",
            });
      }
    }
    this.show(list);
  }

  private at(doc: number): { s: Sql; at: number } | null {
    for (const s of this.look()) {
      const at = inSql(s, doc);
      if (at !== null) return { s, at };
    }
    return null;
  }

  readonly complete = async (ctx: CompletionContext): Promise<CompletionResult | null> => {
    const word = ctx.matchBefore(/[\w$]+$/);
    if (!ctx.explicit && !word && !ctx.matchBefore(/[\w"`\]]\.$/)) return null;
    const hit = this.found.length || isSql(this.f.path) ? this.at(ctx.pos) : null;
    if (!hit || hit.s.jpql) return null;
    const o = this.open();
    const info = o && this.db?.infos()[o.c.id];
    const all = this.db?.details() ?? {};
    const r = offers(hit.s.text, hit.at, {
      tables: o?.tables ?? [],
      detail: (t) => (o && this.db ? all[`${o.c.id}\n${this.db.keyOf(t)}`] : undefined),
      quote: info?.quote ?? '"',
      engine: o?.c.engine ?? null,
      schema: info?.schema ?? null,
    });
    if (!r) return null;
    return {
      from: ctx.pos - (hit.at - r.from),
      options: r.offers.map((x) => ({
        label: x.label,
        detail: x.detail,
        type: x.kind,
        // In a text of the code a quote would end it.
        apply:
          isSql(this.f.path) || !x.insert.includes('"') ? x.insert : x.insert.replace(/"/g, '\\"'),
        boost: x.boost,
      })),
      validFor: /^[\w$]*$/,
    };
  };

  /** For the right-click menu, on SQL that is all here. */
  menu(doc: number): MenuEntry[] {
    if (isSql(this.f.path)) return [];
    const hit = this.at(doc);
    if (!hit) return [];
    const { s } = hit;
    const line = this.view.state.doc.lineAt(s.from).number - 1;
    return [
      {
        label: "Open as a query",
        disabled: s.open,
        reason: "Its text is put together when the program runs",
        run: () => void import("../core/dbEntity").then((d) => d.openText({ ...this.f, line }, s)),
      },
    ];
  }

  destroy() {
    this.gone = true;
    clearTimeout(this.timer);
    this.stop?.();
  }
}
