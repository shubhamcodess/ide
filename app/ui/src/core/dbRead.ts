/** One question to a database: its rows as they come, more when they are wanted, and a stop. */
import { type Accessor, createSignal, type Setter } from "solid-js";
import { ask, type Cell, type Column, plainly, type Table } from "./db";
import type { Given } from "./dbDraft";
import { rowsOf } from "./dbSql";

/** What a look costs: a hundred rows. Who scrolls gets more at once. */
export const FIRST = 100;
export const PAGE = 500;
/** What is kept of one result at the most; a file gets all of them. */
export const MOST = 50_000;
let ids = 0;

export class Reader {
  readonly columns: Accessor<Column[]>;
  private readonly setColumns: Setter<Column[]>;
  readonly rows: Accessor<Cell[][]>;
  readonly setRows: Setter<Cell[][]>;
  readonly more: Accessor<boolean>;
  private readonly setMore: Setter<boolean>;
  readonly ms: Accessor<number>;
  private readonly setMs: Setter<number>;
  readonly busy: Accessor<"" | "asks" | "more">;
  private readonly setBusy: Setter<"" | "asks" | "more">;
  readonly failed: Accessor<unknown>;
  private readonly setFailed: Setter<unknown>;
  /** Asked at least once. */
  readonly asked: Accessor<boolean>;
  private readonly setAsked: Setter<boolean>;
  private query = "";
  private last: { sql: string; values: Record<string, Given> } = { sql: "", values: {} };

  constructor(readonly id: string) {
    [this.columns, this.setColumns] = createSignal<Column[]>([]);
    [this.rows, this.setRows] = createSignal<Cell[][]>([]);
    [this.more, this.setMore] = createSignal(false);
    [this.ms, this.setMs] = createSignal(0);
    [this.busy, this.setBusy] = createSignal<"" | "asks" | "more">("");
    [this.failed, this.setFailed] = createSignal<unknown>(null);
    [this.asked, this.setAsked] = createSignal(false);
  }

  /** What was asked last, to ask it again for a file. */
  question = () => this.last;

  /** Gives whether rows came; one that was asked anew meanwhile counts for nothing. */
  async read(sql: string, values: Record<string, Given> = {}): Promise<boolean> {
    const mine = `q${++ids}`;
    this.query = mine;
    this.last = { sql, values };
    this.setBusy("asks");
    this.setFailed(null);
    try {
      const r = await ask<{ columns: Column[]; rows: Cell[][]; more: boolean; ms: number }>(
        this.id,
        "db.query",
        { query: mine, sql, limit: FIRST, values },
        3_600_000,
      );
      if (this.query !== mine) return false;
      this.setColumns(r.columns);
      this.setRows(r.rows);
      this.setMore(r.more);
      this.setMs(r.ms);
      this.setAsked(true);
      return true;
    } catch (e) {
      if (this.query === mine) this.setFailed(e);
      return false;
    } finally {
      if (this.query === mine) this.setBusy("");
    }
  }

  /**
   * An open result is let go after a minute, so that it holds nothing in the database. Who scrolls
   * on later gets the same question again, with as many rows as were here and more.
   */
  private async again(mine: string, limit: number): Promise<boolean> {
    const had = this.rows();
    const query = `q${++ids}`;
    try {
      const r = await ask<{ rows: Cell[][]; more: boolean }>(
        this.id,
        "db.query",
        { query, ...this.last, limit: had.length + limit },
        600_000,
      );
      // One answer has 5,000 rows at the most.
      while (r.more && r.rows.length < had.length && this.query === mine) {
        const on = await ask<{ rows: Cell[][]; more: boolean }>(
          this.id,
          "db.more",
          { query, limit: 5000 },
          600_000,
        );
        r.rows.push(...on.rows);
        r.more = on.more;
      }
      if (this.query !== mine || r.rows.length < had.length) return false;
      this.query = query;
      // A row that is as it was stays the same one: changes belong to it.
      this.setRows(
        r.rows.map((row, i) => {
          const old = had[i];
          return old && JSON.stringify(old) === JSON.stringify(row) ? old : row;
        }),
      );
      this.setMore(r.more);
      this.setBusy("");
      return true;
    } catch {
      return false;
    }
  }

  /** Nothing of an earlier question stays beside a new one that gave no rows. */
  clear() {
    this.setColumns([]);
    this.setRows([]);
    this.setMore(false);
    this.setAsked(false);
  }

  async next(limit = PAGE): Promise<boolean> {
    if (!this.more() || this.busy() || this.rows().length >= MOST) return false;
    const mine = this.query;
    this.setBusy("more");
    try {
      const r = await ask<{ rows: Cell[][]; more: boolean }>(
        this.id,
        "db.more",
        { query: mine, limit },
        600_000,
      );
      if (this.query !== mine) return false;
      this.setRows([...this.rows(), ...r.rows]);
      this.setMore(r.more);
      return true;
    } catch (e) {
      if (/result was closed/.test(String(e)) && (await this.again(mine, limit))) return true;
      if (this.query === mine) {
        this.setMore(false);
        this.setFailed(e);
      }
      return false;
    } finally {
      if (this.query === mine) this.setBusy("");
    }
  }

  /** All that is left, up to what is kept at the most. */
  async rest() {
    while (this.more() && this.rows().length < MOST)
      if (!(await this.next(Math.min(5000, MOST - this.rows().length)))) return;
  }

  async stop() {
    if (this.busy()) await ask(this.id, "db.stop", { query: this.query }).catch(() => {});
  }
}

/** What a table is asked for, and its rows. */
export class TableReader extends Reader {
  readonly where: Accessor<string>;
  readonly setWhere: Setter<string>;
  readonly order: Accessor<{ column: string; down: boolean } | null>;
  private readonly setOrder: Setter<{ column: string; down: boolean } | null>;
  constructor(
    id: string,
    readonly table: Table,
    private readonly quote: string,
    where: string,
  ) {
    super(id);
    [this.where, this.setWhere] = createSignal(where);
    [this.order, this.setOrder] = createSignal<{ column: string; down: boolean } | null>(null);
  }
  look = () => this.read(rowsOf(this.table, this.quote, this.where(), this.order()));
  /** A changed row moves to the end in some databases: by its key it stays where it was. */
  keep(column: string | undefined) {
    if (column && !this.order()) this.setOrder({ column, down: false });
    return this.look();
  }
  /** Up, down, and as they come. */
  by(column: string) {
    const o = this.order();
    this.setOrder(
      o?.column !== column ? { column, down: false } : o.down ? null : { column, down: true },
    );
    void this.look();
  }
}

/** Whether it was stopped by hand, which is no failure. */
export const stopped = (e: unknown) => /^stopped$/i.test(plainly(e).text);
