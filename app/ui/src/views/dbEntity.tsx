/**
 * Rows of an entity in the words of the code: its properties as columns, conditions and order with
 * their names, and the SQL that comes of it, which can be taken to the query pane.
 */
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { type Conn, entity, infos, openTable, plainly, tables } from "../core/db";
import { toQuery } from "../core/dbDraft";
import {
  type Entity,
  type Field,
  fieldOffers,
  jpqlOf,
  literalOf,
  type Made,
  showRows,
  sqlOf,
  tableOf,
  type Wish,
} from "../core/dbEntity";
import { Reader, stopped } from "../core/dbRead";
import { cut, textOf } from "../core/dbSql";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { copyText } from "../editor/fileActions";
import { openPlace } from "../editor/springPlaces";
import { remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Against } from "./dbAgainst";
import type { Spot } from "./dbGrid";
import { formOpen, Result, readingOut, sayRows, setFormOpen, Trouble } from "./dbResult";
import { SqlBox } from "./sqlBox";

const [sqlOpen, setSqlOpen] = remembered("db.entitySql", true);

export function EntityView(props: {
  c: Conn;
  of: Entity;
  wish: Wish;
  /** What differs from the table is asked for: it is opened. */
  against?: boolean | undefined;
  back: () => void;
}) {
  const c = () => props.c;
  const of = () => props.of;
  const r = new Reader(c().id);
  onCleanup(() => void r.stop());
  const [wish, setWish] = createSignal(props.wish);
  const [made, setMade] = createSignal<Made | null>(null);
  /** Why the wish is no SQL: a word below while one writes, a message once the rows are asked for. */
  const [wrong, setWrong] = createSignal<unknown>(null);
  const [told, setTold] = createSignal(false);
  const [at, setAt] = createSignal<Spot | null>(null);
  /** What the rows that are here were asked with. */
  const [read, setRead] = createSignal(props.wish);

  let turn = 0;
  const make = async (): Promise<Made | null> => {
    const mine = ++turn;
    try {
      const m = await sqlOf(of(), wish(), c().engine);
      if (mine !== turn) return null;
      setWrong(null);
      setMade(m);
      return m;
    } catch (e) {
      if (mine === turn) setWrong(e);
      return null;
    }
  };
  // The SQL grows while one writes; nothing is sent for it.
  let soon: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      () => jpqlOf(of().name, wish()),
      () => {
        clearTimeout(soon);
        setTold(false);
        soon = setTimeout(() => void make(), 200);
      },
      { defer: true },
    ),
  );
  onCleanup(() => clearTimeout(soon));

  const look = async () => {
    clearTimeout(soon);
    const w = wish();
    const m = await make();
    if (!m) return setTold(true);
    setAt(null);
    if (await r.read(m.sql)) setRead(w);
    else if (!stopped(r.failed())) r.clear();
    // The wish stays when one comes back from another part of the window.
    const e = entity();
    if (e && e.of === of()) e.wish = w;
  };
  void look();

  /** The property that a column of the result is; by its place when they were chosen. */
  const fields = createMemo((): (Field | undefined)[] => {
    const list = read().fields.trim();
    if (!list || list === "*") {
      const by = new Map(
        of()
          .fields.filter((f) => f.column && f.kind !== "values")
          .map((f) => [f.column?.name.toLowerCase(), f]),
      );
      return r.columns().map((k) => by.get(k.name.toLowerCase()));
    }
    const names = list.split(",").map((n) => n.trim().replace(/^e\./, ""));
    return names.length === r.columns().length
      ? names.map((n) => of().fields.find((f) => f.name === n))
      : [];
  });
  const value = (row: number, name: string): string | null => {
    const i = fields().findIndex((f) => f?.name === name);
    const v = r.rows()[row]?.[i];
    return i < 0 || cut(v) ? null : textOf(v);
  };
  const key = () => of().fields.filter((f) => f.id && f.column);

  /** The one behind a relation. */
  const link = (row: number, col: number) => {
    const f = fields()[col];
    const v = textOf(r.rows()[row]?.[col]);
    if (f?.kind !== "one" || !f.to || !f.key || v === null) return null;
    const to = f.to;
    const where = `${f.key} = ${literalOf(v)}`;
    return { label: `Go to ${f.to.label} ${v}`, run: () => void showRows(to, { where }) };
  };
  /** What hangs on this row: its collections. */
  const below = (row: number): MenuEntry[] => {
    const [k, more] = key();
    const v = k && value(row, k.name);
    if (!k || more || v === null || v === undefined) return [];
    return of()
      .fields.filter((f) => f.kind === "many" && f.to)
      .map((f) => ({
        label: f.name,
        meta: f.to?.label,
        run: () =>
          void showRows(f.to as NonNullable<Field["to"]>, {
            via: { entity: of().name, field: f.name, key: k.name, value: literalOf(v) },
          }),
      }));
  };
  const menu = (s: Spot, x: number, y: number) => {
    const text = textOf(r.rows()[s.row]?.[s.col]);
    const f = fields()[s.col];
    const l = link(s.row, s.col);
    const many = below(s.row);
    openContextMenu(x, y, [
      {
        label: "Copy the value",
        disabled: text === null,
        run: () => void copyText(text ?? "", "Value copied"),
      },
      ...out(s).slice(0, 1),
      "-",
      ...(l ? [l] : []),
      ...(many.length ? [{ label: "What hangs on this row", items: many }] : []),
      ...(f
        ? [
            {
              label:
                text === null
                  ? `Only rows where ${f.name} is null`
                  : `Only rows with this ${f.name}`,
              disabled: cut(r.rows()[s.row]?.[s.col]),
              run: () => {
                const w = text === null ? `${f.name} is null` : `${f.name} = ${literalOf(text)}`;
                const before = wish().where.trim();
                setWish({ ...wish(), where: before ? `${before} and ${w}` : w });
                void look();
              },
            },
            ...(f.source
              ? [
                  {
                    label: `Go to ${f.name} in the code`,
                    run: () =>
                      openPlace({
                        root: of().place.root,
                        path: f.source ?? "",
                        line: f.line,
                        col: 0,
                      }),
                  },
                ]
              : []),
          ]
        : []),
      "-",
      { label: "The row as a form", checked: formOpen(), run: () => setFormOpen(!formOpen()) },
    ]);
  };
  const out = (one: Spot | null) =>
    readingOut(c(), r, {
      rows: r.rows,
      name: of().name,
      into: of().tables[0]?.name ?? of().name,
      one,
    });
  const order = () => {
    const m = /^([\w.]+)(\s+desc)?$/i.exec(read().order.trim());
    const i = m ? fields().findIndex((f) => f?.name === m[1]) : -1;
    return m && i >= 0 ? { column: r.columns()[i]?.name ?? "", down: !!m[2] } : null;
  };
  const by = (_: string, i: number) => {
    const f = fields()[i];
    if (!f) return;
    const now = wish().order.trim();
    setWish({
      ...wish(),
      order: now === f.name ? `${f.name} desc` : now === `${f.name} desc` ? "" : f.name,
    });
    void look();
  };
  const table = () => tableOf(of(), tables()[c().id] ?? [], infos()[c().id]?.schema ?? null);
  const LINES: [keyof Wish & ("fields" | "where" | "order"), string, string][] = [
    ["fields", "fields", `all, or some: ${sample(of())}`],
    ["where", "where", condition(of())],
    ["order", "order by", key()[0]?.name ? `${key()[0]?.name} desc` : ""],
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
        <button
          type="button"
          class="link db-title truncate"
          title={`Go to ${of().name} in the code`}
          onClick={() => openPlace(of().place)}
        >
          {of().name}
        </button>
        <Show when={table()} fallback={<span class="meta truncate">{of().tables[0]?.name}</span>}>
          {(t) => (
            <button
              type="button"
              class="link truncate"
              title="Open the table, to change rows"
              onClick={() => openTable(t())}
            >
              {t().name}
            </button>
          )}
        </Show>
        <span class="grow" />
        <button
          type="button"
          class="find-toggle"
          classList={{ on: sqlOpen() }}
          aria-pressed={sqlOpen()}
          title="The SQL it becomes"
          onClick={() => setSqlOpen(!sqlOpen())}
        >
          SQL
        </button>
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
            openContextMenu(b.left, b.bottom + 3, out(null), { back: e.currentTarget });
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </div>
      <div class="db-wish">
        <Show when={wish().via}>
          {(v) => (
            <div class="db-via">
              <span class="truncate">{`${v().field} of ${v().entity} ${v().value}`}</span>
              <button
                type="button"
                class="fbox-btn"
                title={`Every ${of().name}`}
                aria-label={`Every ${of().name}`}
                onClick={() => {
                  setWish({ ...wish(), via: undefined });
                  void look();
                }}
              >
                <Icon name="close" size={12} />
              </button>
            </div>
          )}
        </Show>
        <For each={LINES}>
          {([id, label, hint]) => (
            <div class={`fbox db-line-box ${id}`}>
              <span class="fbox-lead mono">{label}</span>
              <SqlBox
                label={`${label} of ${of().name}`}
                line={hint}
                value={wish()[id]}
                onInput={(t) => setWish({ ...wish(), [id]: t })}
                onRun={() => void look()}
                offers={(t, pos) => fieldOffers(of(), t, pos)}
              />
            </div>
          )}
        </For>
        <label class="fbox db-limit">
          <span class="fbox-lead mono">limit</span>
          <input
            class="mono"
            inputmode="numeric"
            aria-label="Rows at the most"
            placeholder="none"
            value={wish().limit}
            onInput={(e) => setWish({ ...wish(), limit: e.currentTarget.value.replace(/\D/g, "") })}
            onKeyDown={(e) => e.key === "Enter" && void look()}
          />
        </label>
        <Show
          when={r.busy()}
          fallback={
            <button
              type="button"
              class="icon-btn"
              title="Read the rows"
              aria-label="Read the rows"
              onClick={() => void look()}
            >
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
      </div>
      <Against c={c()} of={of()} open={!!props.against} />
      <Show when={told() && wrong()}>{(e) => <Trouble of={e()} />}</Show>
      <Show when={sqlOpen() && made() && !(told() && wrong())}>
        <div class="db-made" classList={{ old: !!wrong() }}>
          <SqlBox label={`SQL for ${of().name}`} value={made()?.sql ?? ""} />
          <span class="db-buttons">
            <button
              type="button"
              class="icon-btn"
              title="Copy the SQL"
              aria-label="Copy the SQL"
              onClick={() => void copyText(made()?.sql ?? "", "SQL copied")}
            >
              <Icon name="copy" size={13} />
            </button>
            <button
              type="button"
              class="btn ghost sm"
              onClick={() => toQuery(c(), `${made()?.sql ?? ""};`)}
            >
              Open as a query
            </button>
          </span>
        </div>
      </Show>
      <For each={of().notes}>{(n) => <p class="meta db-said">{`${n.replace(/`/g, "")}.`}</p>}</For>
      <Show when={r.failed() && !stopped(r.failed())}>
        <Trouble of={r.failed()} />
      </Show>
      <Show when={r.asked()}>
        <Result
          label={`Rows of ${of().name}`}
          columns={r.columns()}
          rows={r.rows()}
          at={at()}
          setAt={setAt}
          order={order()}
          onOrder={by}
          onEnd={() => void r.next()}
          onMenu={menu}
          onOpen={() => setFormOpen(true)}
          look={(row, col) => {
            // An enum that is kept as a number says its name too.
            const f = fields()[col];
            const v = textOf(row[col]);
            const name = f?.stored === "number" && v !== null ? f.constants[Number(v)] : undefined;
            return name ? { value: `${v} ${name}` } : {};
          }}
          onKey={(e, s) => {
            const v = textOf(r.rows()[s.row]?.[s.col]);
            if (!(e.metaKey || e.ctrlKey) || e.key !== "c" || v === null) return false;
            void copyText(v, "Value copied");
            return true;
          }}
          linkOf={(col) => {
            const s = at();
            return s ? link(s.row, col) : null;
          }}
        />
      </Show>
      <div class="db-foot" role="status">
        <span class="meta truncate">
          {r.busy() === "asks"
            ? "Reading…"
            : r.failed() && stopped(r.failed())
              ? "Stopped."
              : wrong() && !told()
                ? plainly(wrong()).text
                : r.asked()
                  ? sayRows(r)
                  : ""}
        </span>
      </div>
    </div>
  );
}

/** Some of its properties, as an example of what can be written. */
const sample = (e: Entity) =>
  e.fields
    .filter((f) => f.kind === "value" && !f.id && f.name !== "version")
    .slice(0, 2)
    .map((f) => f.name)
    .join(", ") || "id";
function condition(e: Entity): string {
  const f = e.fields.find((f) => f.kind === "value" && f.type === "String");
  const other = e.fields.find((f) => f.kind === "one" && f.key);
  return [f && `${f.name} like 'A%'`, other && `${other.name}.${other.key} = 1`]
    .filter(Boolean)
    .join(" and ");
}
