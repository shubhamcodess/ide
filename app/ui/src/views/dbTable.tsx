/** One table: its rows to look at and to change, its columns, and the statement that makes it. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import {
  ask,
  type Cell,
  type Conn,
  type Detail,
  detailOf,
  details,
  infos,
  keyOf,
  locked,
  many,
  mayWrite,
  openTable,
  type Parts,
  parts,
  partsOf,
  plainly,
  type Side,
  setSide,
  side,
  type Table,
  tables,
} from "../core/db";
import { toQuery } from "../core/dbDraft";
import { stopped, TableReader } from "../core/dbRead";
import {
  countEdits,
  countOf,
  cut,
  links,
  noEdits,
  pointed,
  quoted,
  statementsOf,
  textOf,
  thisRow,
  whole,
} from "../core/dbSql";
import { constraintsOf, indexesOf, typeOf } from "../core/dbTree";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { Locked } from "./db";
import type { Spot } from "./dbGrid";
import { Export, formOpen, Result, readingOut, sayRows, setFormOpen, Trouble } from "./dbResult";
import { SqlBox } from "./sqlBox";

export function TableView(props: { c: Conn; table: Table; where: string; back: () => void }) {
  const c = () => props.c;
  const info = () => infos()[c().id];
  const quote = () => info()?.quote ?? '"';
  const detail = (): Detail | undefined => details()[`${c().id}\n${keyOf(props.table)}`];
  const more = () => parts()[`${c().id}\n${keyOf(props.table)}\nparts`];
  const [failed, setFailed] = createSignal<unknown>(null);
  const look = () => {
    setFailed(null);
    detailOf(c().id, props.table).catch(setFailed);
  };
  // Also when the structure was read anew.
  createEffect(on(detail, (d) => !d && !failed() && look()));
  createEffect(() => {
    if (!/^(constraints|triggers|create)$/.test(side()) || more()) return;
    // What a database does not say is left out; the page says so.
    partsOf(c().id, props.table).catch(() => setNoParts(true));
  });
  const [noParts, setNoParts] = createSignal(false);
  /** All rows there are, once somebody wanted to know. */
  const [total, setTotal] = createSignal<string | null>(null);
  const [counting, setCounting] = createSignal(false);
  const count = async () => {
    setCounting(true);
    try {
      const v = await ask<{ value: Cell }>(c().id, "db.query", {
        query: "count",
        peek: true,
        sql: countOf(props.table, quote(), r.where()),
      });
      setTotal(textOf(v.value));
    } catch (e) {
      notify({ kind: "error", text: plainly(e).text });
    } finally {
      setCounting(false);
    }
  };
  // The rows need no key and no columns first: both are asked, in the order of the wish.
  const r = new TableReader(c().id, props.table, quote(), props.where);
  onCleanup(() => void r.stop());
  let read = false;
  createEffect(
    on(side, (p) => {
      if (p !== "rows" || read) return;
      read = true;
      void r.look();
    }),
  );
  const [at, setAt] = createSignal<Spot | null>(null);
  const [edits, setEdits] = createSignal(noEdits(), { equals: false });
  const [editing, setEditing] = createSignal<{ at: Spot; text: string } | null>(null);
  const [plan, setPlan] = createSignal<string[] | null>(null);
  const [saving, setSaving] = createSignal(false);
  const [refused, setRefused] = createSignal<unknown>(null);
  const place = () => ({
    table: props.table,
    quote: quote(),
    engine: c().engine,
    columns: r.columns(),
    key: detail()?.key ?? [],
  });
  const all = createMemo(() => [...edits().added.keys(), ...r.rows()]);
  const changed = () => countEdits(edits());
  const why = (): string =>
    locked(c()) ||
    (/view/i.test(props.table.kind)
      ? "A view shows rows of tables; change them there."
      : detail() && !detail()?.key.length
        ? "This table has no primary key, so its rows cannot be told apart. Change it with a statement."
        : "");
  const drop = () => {
    setEdits(noEdits());
    setPlan(null);
    setRefused(null);
  };
  const again = () => {
    if (changed()) return notify({ kind: "info", text: "Save or drop your changes first." });
    setAt(null);
    setTotal(null);
    void r.look();
  };

  const write = (s: Spot) => {
    const row = all()[s.row];
    const col = r.columns()[s.col];
    if (!row || !col) return;
    if (why()) return setFormOpen(true);
    const old = row[s.col];
    if (col.kind === "bytes")
      return notify({ kind: "info", text: "Bytes are not changed here; use a statement." });
    if (cut(old))
      return notify({ kind: "info", text: "This value is too long for a cell; use a statement." });
    if (edits().gone.has(row)) return;
    const given = (edits().added.get(row) ?? edits().cells.get(row))?.get(s.col);
    setEditing({ at: s, text: (given === undefined ? textOf(old) : given) ?? "" });
  };
  const put = (s: Spot, v: string | null) => {
    const row = all()[s.row];
    if (!row) return;
    const e = edits();
    const fresh = e.added.get(row);
    if (fresh) fresh.set(s.col, v);
    else {
      const given = e.cells.get(row) ?? new Map<number, string | null>();
      if (v === textOf(row[s.col])) given.delete(s.col);
      else given.set(s.col, v);
      if (given.size) e.cells.set(row, given);
      else e.cells.delete(row);
    }
    setEdits(e);
    setPlan(null);
  };
  const edited = (text: string | null) => {
    const w = editing();
    setEditing(null);
    if (!w || text === null || text === w.text) return;
    put(w.at, text);
  };
  const add = () => {
    const e = edits();
    e.added = new Map([[r.columns().map(() => null) as Cell[], new Map()], ...e.added]);
    setEdits(e);
    setPlan(null);
    setAt({ row: 0, col: 0 });
  };
  const remove = (row: Cell[]) => {
    const e = edits();
    if (!e.added.delete(row)) e.gone.has(row) ? e.gone.delete(row) : e.gone.add(row);
    setEdits(e);
    setPlan(null);
  };
  const review = () => {
    const s = statementsOf(place(), edits());
    if (typeof s === "string") return notify({ kind: "error", text: s });
    setRefused(null);
    setPlan(s);
  };
  const apply = async () => {
    const statements = plan();
    if (!statements?.length) return;
    const yes = await mayWrite(c(), {
      what: `run ${many(statements.length, "statement")}`,
      action: "Run",
    });
    if (!yes) return;
    setSaving(true);
    setRefused(null);
    try {
      await ask(c().id, "db.write", { query: "edit", statements, rows: 1, ...yes }, 600_000);
      drop();
      notify({
        kind: "success",
        text: `${many(statements.length, "row")} changed in ${props.table.name}.`,
      });
      void r.keep(place().key[0]);
    } catch (e) {
      setRefused(e);
    } finally {
      setSaving(false);
    }
  };

  const refers = createMemo(() => links(detail()?.refers ?? []));
  const follow = (
    row: Cell[],
    to: { schema: string | null; table: string },
    pairs: [string, string][],
  ) => {
    const where = pointed(place(), row, pairs);
    if (!where) return;
    const t = tables()[c().id]?.find(
      (x) => x.name === to.table && (x.schema ?? "") === (to.schema ?? x.schema ?? ""),
    );
    openTable(t ?? { schema: to.schema, name: to.table, kind: "TABLE", note: null }, where);
  };
  /** Where the value of this cell points to. */
  const linkAt = (row: Cell[] | undefined, col: number) => {
    const name = r.columns()[col]?.name;
    const l = refers().find((x) => x.pairs.some(([own]) => own === name));
    if (!row || !l || edits().added.has(row) || !pointed(place(), row, l.pairs)) return null;
    return { label: `Go to ${l.table}`, run: () => follow(row, l, l.pairs) };
  };
  const menu = (s: Spot, x: number, y: number) => {
    const row = all()[s.row];
    const col = r.columns()[s.col];
    if (!row || !col) return;
    const text = textOf(row[s.col]);
    const only = thisRow(place(), row);
    const link = linkAt(row, s.col);
    const off = !!why();
    const to = (l: { schema: string | null; table: string; pairs: [string, string][] }) => ({
      label: l.table,
      run: () => follow(row, l, l.pairs),
    });
    const back = links(
      (detail()?.referred ?? []).map((k) => ({ ...k, column: k.to, to: k.column })),
    );
    const items: MenuEntry[] = [
      {
        label: "Copy the value",
        disabled: text === null,
        run: () => void copyText(text ?? "", "Value copied"),
      },
      ...readingOut(c(), r, {
        rows: r.rows,
        name: props.table.name,
        into: whole(props.table, quote()),
        one: edits().added.has(row) ? null : { row: s.row - edits().added.size, col: s.col },
      }).slice(0, 1),
      "-",
      ...(link ? [link] : []),
      ...(back.length && !edits().added.has(row)
        ? [{ label: "Rows that point here", items: back.map(to) }]
        : []),
      {
        label:
          text === null ? `Only rows where ${col.name} is null` : `Only rows with this ${col.name}`,
        disabled: cut(row[s.col]) || col.kind === "bytes" || edits().added.has(row),
        run: () => {
          const w =
            pointed(place(), row, [[col.name, col.name]]) ?? `${quoted(col.name, quote())} is null`;
          r.setWhere(r.where().trim() ? `${r.where().trim()} and ${w}` : w);
          again();
        },
      },
      { label: "The row as a form", checked: formOpen(), run: () => setFormOpen(!formOpen()) },
      "-",
      { label: "Change the value", disabled: off, reason: why(), run: () => write(s) },
      {
        label: "Set to null",
        disabled: off || detail()?.columns.find((k) => k.name === col.name)?.null === false,
        reason: why() || `${col.name} is never null`,
        run: () => put(s, null),
      },
      { label: "New row", disabled: off, reason: why(), run: add },
      {
        label: edits().gone.has(row) ? "Keep the row after all" : "Delete the row",
        danger: !edits().gone.has(row),
        disabled: off || (!only && !edits().added.has(row)),
        reason: why() || "Its key is not whole",
        run: () => remove(row),
      },
    ];
    openContextMenu(x, y, items);
  };
  const long = (col: number): Promise<string | null> | null => {
    const s = at();
    const row = s && all()[s.row];
    const only = row && thisRow(place(), row);
    const name = r.columns()[col]?.name;
    if (!only || !name) return null;
    return ask<{ value: Cell }>(c().id, "db.query", {
      query: "peek",
      peek: true,
      sql: `select ${quoted(name, quote())} from ${whole(props.table, quote())} where ${only}`,
    }).then((v) => textOf(v.value));
  };
  const go = (t: string, s: string | null) => {
    const to = tables()[c().id]?.find((x) => x.name === t && (!s || x.schema === s));
    if (to) openTable(to);
  };
  const SIDES: [Side, string][] = [
    ["rows", "Rows"],
    ["columns", "Columns"],
    ["constraints", "Constraints"],
    ["triggers", "Triggers"],
    ["create", "Statement"],
  ];
  const made = () => more()?.made ?? detail()?.create ?? "";

  return (
    <div class="db-page">
      <div class="hier-head">
        <button
          type="button"
          class="icon-btn db-back"
          aria-label="Back to the tree"
          title="Back to the tree"
          onClick={() => props.back()}
        >
          <Icon name="chevron" size={13} class="turn" />
        </button>
        <strong class="truncate db-title" title={keyOf(props.table)}>
          {props.table.name}
        </strong>
        <For each={SIDES}>
          {([id, label]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: side() === id }}
              aria-pressed={side() === id}
              onClick={() => setSide(id)}
            >
              {label}
            </button>
          )}
        </For>
        <span class="grow" />
        <Show when={side() === "rows"}>
          <Show
            when={locked(c())}
            fallback={
              <button
                type="button"
                class="btn ghost sm"
                disabled={!!why()}
                title={why() || "A row with values of yours"}
                onClick={add}
              >
                New row
              </button>
            }
          >
            <Locked c={c()} />
          </Show>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: formOpen() }}
            aria-pressed={formOpen()}
            title="The chosen row as a form"
            onClick={() => setFormOpen(!formOpen())}
          >
            Form
          </button>
        </Show>
      </div>
      <Show when={failed()}>
        <Trouble of={failed()} again={look} />
      </Show>
      <Switch>
        <Match when={side() === "rows"}>
          <form
            class="db-where"
            onSubmit={(e) => {
              e.preventDefault();
              again();
            }}
          >
            <label class="fbox grow">
              <span class="fbox-lead mono">where</span>
              <input
                class="mono"
                aria-label="Only rows where"
                placeholder="status = 'NEW' and total > 100"
                value={r.where()}
                spellcheck={false}
                autocomplete="off"
                onInput={(e) => r.setWhere(e.currentTarget.value)}
              />
              <Show when={r.where()}>
                <button
                  type="button"
                  class="fbox-btn"
                  aria-label="All rows"
                  title="All rows"
                  onClick={() => {
                    r.setWhere("");
                    again();
                  }}
                >
                  <Icon name="close" size={12} />
                </button>
              </Show>
            </label>
            <Show
              when={r.busy()}
              fallback={
                <button type="submit" class="icon-btn" title="Read again" aria-label="Read again">
                  <Icon name="reload" size={14} />
                </button>
              }
            >
              <button
                type="button"
                class="icon-btn"
                title="Stop"
                aria-label="Stop"
                onClick={() => void r.stop()}
              >
                <Icon name="stop" size={14} />
              </button>
            </Show>
          </form>
          <Show when={r.failed() && !stopped(r.failed())}>
            <Trouble of={r.failed()} />
          </Show>
          <Show when={r.asked() || !r.failed()}>
            <Result
              label={`Rows of ${props.table.name}`}
              columns={r.columns()}
              rows={all()}
              at={at()}
              setAt={setAt}
              order={r.order()}
              onOrder={(name) => (changed() ? again() : r.by(name))}
              onEnd={() => void r.next()}
              onMenu={menu}
              onOpen={write}
              editing={editing()}
              onEdited={edited}
              look={(row, col) => {
                const e = edits();
                if (e.gone.has(row)) return { cls: "gone" };
                const fresh = e.added.get(row);
                if (fresh) {
                  const v = fresh.get(col);
                  return v === undefined
                    ? { cls: "new unset", value: "default" }
                    : { cls: "new", value: v };
                }
                const v = e.cells.get(row)?.get(col);
                return v === undefined ? {} : { cls: "changed", value: v };
              }}
              onKey={(e, s) => {
                const text = textOf(all()[s.row]?.[s.col]);
                if ((e.metaKey || e.ctrlKey) && e.key === "c" && text !== null) {
                  void copyText(text, "Value copied");
                  return true;
                }
                return false;
              }}
              whole={long}
              linkOf={(col) => {
                const s = at();
                return linkAt(s ? all()[s.row] : undefined, col);
              }}
            />
          </Show>
          <Show when={plan()}>
            {(list) => (
              <section class="db-plan" aria-label="What will run">
                <div class="scroll">
                  <For each={list()}>{(s) => <pre class="mono selectable">{`${s};`}</pre>}</For>
                </div>
              </section>
            )}
          </Show>
          <Show when={refused()}>
            <Trouble of={refused()} />
          </Show>
          <div class="db-foot" role="status">
            <Show
              when={changed()}
              fallback={
                <>
                  <span class="meta truncate">
                    {r.busy() === "asks"
                      ? "Reading…"
                      : stopped(r.failed()) && r.failed()
                        ? "Stopped."
                        : r.asked()
                          ? sayRows(r, undefined, total())
                          : ""}
                  </span>
                  <Show when={r.asked() && r.more() && !total()}>
                    <button
                      type="button"
                      class="link"
                      disabled={counting()}
                      onClick={() => void count()}
                    >
                      {counting() ? "Counting…" : "Count all"}
                    </button>
                  </Show>
                  <span class="grow" />
                  <Export
                    disabled={!r.rows().length}
                    entries={() =>
                      readingOut(c(), r, {
                        rows: r.rows,
                        name: props.table.name,
                        into: whole(props.table, quote()),
                        one: null,
                      })
                    }
                  />
                </>
              }
            >
              <span>{many(changed(), "row")} changed here, not in the database yet</span>
              <span class="grow" />
              <Show
                when={plan()}
                fallback={
                  <button type="button" class="btn primary sm" onClick={review}>
                    Show the statements
                  </button>
                }
              >
                <button
                  type="button"
                  class="btn primary sm"
                  disabled={saving()}
                  onClick={() => void apply()}
                >
                  {saving() ? "Running…" : `Run ${many(plan()?.length ?? 0, "statement")}`}
                </button>
              </Show>
              <button type="button" class="btn ghost sm" disabled={saving()} onClick={drop}>
                Drop my changes
              </button>
            </Show>
          </div>
        </Match>
        <Match when={!detail()}>
          <div class="view-empty">{failed() ? "" : "Reading…"}</div>
        </Match>
        <Match when={side() === "columns"}>
          <Columns d={detail() as Detail} go={go} />
        </Match>
        <Match when={side() === "constraints"}>
          <Constraints d={detail() as Detail} p={more()} go={go} reading={!more() && !noParts()} />
        </Match>
        <Match when={side() === "triggers"}>
          <Show
            when={more()?.triggers?.length}
            fallback={
              <div class="view-empty">
                {!more() && !noParts()
                  ? "Reading…"
                  : more()?.triggers
                    ? "It has no triggers."
                    : "This database does not say what triggers there are."}
              </div>
            }
          >
            <div class="scroll db-columns">
              <For each={more()?.triggers}>
                {(t) => (
                  <section class="db-trigger">
                    <h3 class="section-label">
                      <span class="mono selectable">{t.name}</span>
                      <span class="meta">{t.note}</span>
                    </h3>
                    <pre class="mono selectable">{t.text}</pre>
                  </section>
                )}
              </For>
            </div>
          </Show>
        </Match>
        <Match when={side() === "create"}>
          <SqlBox label={`Statement that makes ${props.table.name}`} value={made()} />
          <div class="db-foot">
            <span class="meta truncate">
              {more()?.made
                ? "As the database keeps it."
                : "Written from what the database says; checks, triggers and grants are not in it."}
            </span>
            <span class="grow" />
            <button
              type="button"
              class="btn sm"
              onClick={() => void copyText(made(), "Statement copied")}
            >
              Copy
            </button>
            <button
              type="button"
              class="btn sm"
              onClick={() => toQuery(c(), `select * from ${whole(props.table, quote())};`)}
            >
              New query
            </button>
          </div>
        </Match>
      </Switch>
    </div>
  );
}

type Go = (table: string, schema: string | null) => void;
const Link = (p: { l: ReturnType<typeof links>[number]; go: Go }) => (
  <button type="button" class="link mono" onClick={() => p.go(p.l.table, p.l.schema)}>
    {`${p.l.table} (${p.l.pairs.map((x) => x[1]).join(", ")})`}
  </button>
);

function Columns(props: { d: Detail; go: Go }) {
  const refs = createMemo(() => links(props.d.refers));
  return (
    <div class="scroll db-columns">
      <table>
        <thead>
          <tr>
            <th scope="col">Column</th>
            <th scope="col">Type</th>
            <th scope="col">Null</th>
            <th scope="col">Default</th>
            <th scope="col">Points to</th>
            <th scope="col">Note</th>
          </tr>
        </thead>
        <tbody>
          <For each={props.d.columns}>
            {(k) => (
              <tr>
                <td class="mono selectable">
                  {k.name}
                  <Show when={props.d.key.includes(k.name)}>
                    <Icon name="key" size={11} class="db-key" />
                  </Show>
                </td>
                <td class="mono">{typeOf(k)}</td>
                <td class="quiet">{k.null ? "may be null" : "never"}</td>
                <td class="mono selectable">{k.default ?? ""}</td>
                <td>
                  <For each={refs().filter((l) => l.pairs[0]?.[0] === k.name)}>
                    {(l) => <Link l={l} go={props.go} />}
                  </For>
                </td>
                <td class="quiet wrap">{k.note ?? ""}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}

/** What holds the rows together: constraints, indexes, and who points here. */
function Constraints(props: { d: Detail; p: Parts | undefined; go: Go; reading: boolean }) {
  const back = createMemo(() =>
    links(props.d.referred.map((k) => ({ ...k, column: k.to, to: k.column }))),
  );
  const list = () => constraintsOf(props.d, props.p);
  const indexes = () => indexesOf(props.d);
  return (
    <div class="scroll db-columns">
      <Show
        when={list().length || indexes().length || back().length}
        fallback={<div class="view-empty">{props.reading ? "Reading…" : "It has none."}</div>}
      >
        <Show when={list().length}>
          <table>
            <thead>
              <tr>
                <th scope="col">Constraint</th>
                <th scope="col">Kind</th>
                <th scope="col">Definition</th>
              </tr>
            </thead>
            <tbody>
              <For each={list()}>
                {(k) => (
                  <tr>
                    <td class="mono selectable">{k.name}</td>
                    <td class="quiet">{k.kind}</td>
                    <td class="mono selectable wrap">{k.text}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>
        <Show when={indexes().length}>
          <table>
            <thead>
              <tr>
                <th scope="col">Index</th>
                <th scope="col">Unique</th>
                <th scope="col">Columns</th>
              </tr>
            </thead>
            <tbody>
              <For each={indexes()}>
                {(i) => (
                  <tr>
                    <td class="mono selectable">{i.name}</td>
                    <td class="quiet">{i.unique ? "unique" : ""}</td>
                    <td class="mono selectable">{i.columns.join(", ")}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>
        <Show when={back().length}>
          <h3 class="section-label">Tables that point here</h3>
          <For each={back()}>
            {(l) => (
              <p class="db-index">
                <Link l={l} go={props.go} />
              </p>
            )}
          </For>
        </Show>
      </Show>
    </div>
  );
}
