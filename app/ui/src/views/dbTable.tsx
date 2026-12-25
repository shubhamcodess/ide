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
  type Table,
  tables,
} from "../core/db";
import { toQuery } from "../core/dbDraft";
import { stopped, TableReader } from "../core/dbRead";
import {
  countEdits,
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
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { Locked } from "./db";
import type { Spot } from "./dbGrid";
import { formOpen, Result, readingOut, sayRows, setFormOpen, Trouble } from "./dbResult";
import { SqlBox } from "./sqlBox";

type Part = "rows" | "columns" | "create";
const [part, setPart] = createSignal<Part>("rows");

export function TableView(props: { c: Conn; table: Table; where: string; back: () => void }) {
  const c = () => props.c;
  const info = () => infos()[c().id];
  const quote = () => info()?.quote ?? '"';
  const detail = (): Detail | undefined => details()[`${c().id}\n${keyOf(props.table)}`];
  const [failed, setFailed] = createSignal<unknown>(null);
  const look = () => {
    setFailed(null);
    detailOf(c().id, props.table).catch(setFailed);
  };
  look();
  // The rows need no key and no columns first: both are asked, in the order of the wish.
  const r = new TableReader(c().id, props.table, quote(), props.where);
  onCleanup(() => void r.stop());
  let read = false;
  createEffect(
    on(part, (p) => {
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
  const PARTS: [Part, string][] = [
    ["rows", "Rows"],
    ["columns", "Columns"],
    ["create", "Statement"],
  ];

  return (
    <div class="db-page">
      <div class="hier-head">
        <button
          type="button"
          class="icon-btn db-back"
          aria-label="Back to the tables"
          title="Back to the tables"
          onClick={() => props.back()}
        >
          <Icon name="chevron" size={13} class="turn" />
        </button>
        <strong class="truncate db-title" title={keyOf(props.table)}>
          {props.table.name}
        </strong>
        <For each={PARTS}>
          {([id, label]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: part() === id }}
              aria-pressed={part() === id}
              onClick={() => setPart(id)}
            >
              {label}
            </button>
          )}
        </For>
        <span class="grow" />
        <Show when={part() === "rows"}>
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
          <button
            type="button"
            class="icon-btn"
            title="Copy or save the rows"
            aria-label="Copy or save the rows"
            onClick={(e) => {
              const b = e.currentTarget.getBoundingClientRect();
              openContextMenu(
                b.left,
                b.bottom + 3,
                readingOut(c(), r, {
                  rows: r.rows,
                  name: props.table.name,
                  into: whole(props.table, quote()),
                  one: null,
                }),
                { back: e.currentTarget },
              );
            }}
          >
            <Icon name="more" size={14} />
          </button>
        </Show>
      </div>
      <Show when={failed()}>
        <Trouble of={failed()} again={look} />
      </Show>
      <Switch>
        <Match when={part() === "rows"}>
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
                <span class="meta">
                  {r.busy() === "asks"
                    ? "Reading…"
                    : stopped(r.failed()) && r.failed()
                      ? "Stopped."
                      : r.asked()
                        ? sayRows(r)
                        : ""}
                </span>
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
        <Match when={part() === "columns"}>
          <Columns
            d={detail() as Detail}
            go={(t, s) => {
              const to = tables()[c().id]?.find((x) => x.name === t && (!s || x.schema === s));
              if (to) openTable(to);
            }}
          />
        </Match>
        <Match when={part() === "create"}>
          <SqlBox
            label={`Statement that makes ${props.table.name}`}
            value={detail()?.create ?? ""}
          />
          <div class="db-foot">
            <span class="meta">
              Written from what the database says; checks, triggers and grants are not in it.
            </span>
            <span class="grow" />
            <button
              type="button"
              class="btn sm"
              onClick={() => void copyText(detail()?.create ?? "", "Statement copied")}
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

function Columns(props: { d: Detail; go: (table: string, schema: string | null) => void }) {
  const refs = createMemo(() => links(props.d.refers));
  const back = createMemo(() =>
    links(props.d.referred.map((k) => ({ ...k, column: k.to, to: k.column }))),
  );
  const size = (k: Detail["columns"][number]) =>
    /char|numeric|decimal/i.test(k.type) && k.size > 0 && k.size < 1e9 && !k.type.includes("(")
      ? `(${k.size}${/char/i.test(k.type) ? "" : `,${k.scale}`})`
      : "";
  const indexes = createMemo(() => {
    const out = new Map<string, { unique: boolean; columns: string[] }>();
    for (const i of props.d.indexes) {
      const e = out.get(i.name) ?? { unique: i.unique, columns: [] };
      if (i.column) e.columns.push(i.column);
      out.set(i.name, e);
    }
    return [...out];
  });
  const Link = (p: { l: ReturnType<typeof links>[number]; far?: boolean }) => (
    <button type="button" class="link mono" onClick={() => props.go(p.l.table, p.l.schema)}>
      {`${p.l.table} (${p.l.pairs.map((x) => x[1]).join(", ")})`}
    </button>
  );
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
                <td class="mono">{k.type + size(k)}</td>
                <td class="quiet">{k.null ? "may be null" : "never"}</td>
                <td class="mono selectable">{k.default ?? ""}</td>
                <td>
                  <For each={refs().filter((l) => l.pairs[0]?.[0] === k.name)}>
                    {(l) => <Link l={l} />}
                  </For>
                </td>
                <td class="quiet wrap">{k.note ?? ""}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <Show when={indexes().length}>
        <h3 class="section-label">Indexes</h3>
        <For each={indexes()}>
          {([name, i]) => (
            <p class="db-index">
              <span class="mono selectable">{name}</span>
              <span class="mono">{i.columns.join(", ")}</span>
              <span class="meta">{i.unique ? "unique" : ""}</span>
            </p>
          )}
        </For>
      </Show>
      <Show when={back().length}>
        <h3 class="section-label">Tables that point here</h3>
        <For each={back()}>
          {(l) => (
            <p class="db-index">
              <Link l={l} />
            </p>
          )}
        </For>
      </Show>
    </div>
  );
}
