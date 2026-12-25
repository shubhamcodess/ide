/** The tree at the left: all that the database has. A click shows it, the arrow opens it here. */
import { createEffect, createMemo, createSignal, on, Show } from "solid-js";
import {
  type Conn,
  detailOf,
  details,
  infos,
  isView,
  keyOf,
  load,
  lookAt,
  looksOf,
  openTable,
  openThing,
  parts,
  partsOf,
  plainly,
  setSide,
  shown,
  type Table,
  type Thing,
  tables,
  thing,
  thingKey,
  things,
} from "../core/db";
import { toQuery } from "../core/dbDraft";
import { callOf, typed, whole } from "../core/dbSql";
import { linesOf, type Node, turnKey, wayTo } from "../core/dbTree";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";

const ROW = 24;
/** What was opened, by connection, for as long as the window lives. */
const [turnedOf, setTurnedOf] = createSignal<Record<string, ReadonlySet<string>>>({});
const [words, setWords] = createSignal("");
const NONE: ReadonlySet<string> = new Set();

export function Tree(props: { c: Conn; wide: number }) {
  const c = () => props.c;
  const id = () => c().id;
  let box: HTMLDivElement | undefined;
  const info = () => infos()[id()];
  const quote = () => info()?.quote ?? '"';
  const [at, setAt] = createSignal("");
  const [reading, setReading] = createSignal(false);
  /** What could not be read, by node. */
  const [failed, setFailed] = createSignal<Record<string, string>>({});
  const turned = () => turnedOf()[id()] ?? NONE;
  const lines = createMemo(() =>
    linesOf({
      tables: tables()[id()] ?? [],
      things: things()[id()] ?? [],
      schema: info()?.schema ?? null,
      turned: turned(),
      words: words(),
      detail: (t) => details()[`${id()}\n${keyOf(t)}`],
      parts: (t) => parts()[`${id()}\n${keyOf(t)}\nparts`],
      look: (t) => looksOf()[`${id()}\n${thingKey(t)}`],
      failed: (k) => failed()[k],
    }),
  );
  const here = () => lines().findIndex((l) => l.key === at());

  const read = (n: Node) => {
    const all: Promise<unknown>[] = n.table
      ? // The columns do not wait for what fewer databases say.
        [detailOf(id(), n.table), partsOf(id(), n.table).catch(() => {})]
      : n.thing
        ? [lookAt(id(), n.thing)]
        : [];
    const { [n.key]: _, ...rest } = failed();
    setFailed(rest);
    Promise.all(all).catch((e) => setFailed({ ...failed(), [n.key]: plainly(e).text }));
  };
  const turn = (n: Node) => {
    if (n.open === undefined) return;
    const k = turnKey(n, words());
    const next = new Set(turned());
    if (!next.delete(k)) next.add(k);
    setTurnedOf({ ...turnedOf(), [id()]: next });
    if (!n.open && n.reads) read(n);
  };
  const show = (n: Node) => {
    setAt(n.key);
    if (n.table) {
      setSide(n.side ?? "rows");
      openTable(n.table);
    } else if (n.thing) openThing(n.thing);
    else turn(n);
  };
  const go = (i: number) => {
    const to = Math.max(0, Math.min(lines().length - 1, i));
    const n = lines()[to];
    if (!n) return;
    setAt(n.key);
    revealRow(box, to, ROW);
  };
  // What is opened from elsewhere, such as a foreign key, is found here too.
  createEffect(
    on(
      () => [shown()?.table, thing(), tables()[id()], things()[id()]] as const,
      ([table, thing]) => {
        const it = table ? { table } : thing ? { thing } : null;
        if (!it) return;
        const way = wayTo(it);
        // A column or a trigger of it is chosen already.
        if (at() === way.key || at().startsWith(`${way.key}|`)) return;
        for (const k of [way.schema, way.group]) {
          const n = lines().find((l) => l.key === k);
          if (n?.open === false) turn(n);
        }
        setAt(way.key);
        const i = here();
        if (i >= 0) revealRow(box, i, ROW);
      },
    ),
  );
  const again = async () => {
    setReading(true);
    try {
      await load(id());
      // What is open here is read again too.
      for (const n of lines()) if (n.reads && n.open) read(n);
    } catch (e) {
      notify({ kind: "error", text: plainly(e).text });
    } finally {
      setReading(false);
    }
  };

  const tableMenu = (t: Table): MenuEntry[] => {
    const q = quote();
    const on = (side: Parameters<typeof setSide>[0]) => () => {
      setSide(side);
      openTable(t);
    };
    const names = () =>
      detailOf(id(), t).then((d) => d.columns.map((k) => typed(k.name, q, c().engine)));
    const own = () => whole(t, q);
    const later = (make: (columns: string[]) => string) => () =>
      void names()
        .then((n) => toQuery(c(), make(n)))
        .catch((e) => notify({ kind: "error", text: plainly(e).text }));
    return [
      { label: "Rows", run: on("rows") },
      { label: "Columns", run: on("columns") },
      { label: isView(t) ? "Statement of the view" : "Statement", run: on("create") },
      "-",
      {
        label: "New query",
        items: [
          { label: "select * …", run: () => toQuery(c(), `select * from ${own()};`) },
          {
            label: "select with its columns",
            run: later((n) => `select ${n.join(", ")}\nfrom ${own()}\nwhere ;`),
          },
          ...(isView(t)
            ? []
            : [
                {
                  label: "insert",
                  run: later(
                    (n) =>
                      `insert into ${own()} (${n.join(", ")})\nvalues (${n.map((k) => `:${k.replace(/\W/g, "_")}`).join(", ")});`,
                  ),
                },
                {
                  label: "update",
                  run: later(
                    (n) => `update ${own()}\nset ${n[1] ?? n[0]} = :value\nwhere ${n[0]} = :id;`,
                  ),
                },
                {
                  label: "delete",
                  run: later((n) => `delete from ${own()}\nwhere ${n[0]} = :id;`),
                },
              ]),
        ],
      },
      {
        label: "Count its rows",
        run: () => toQuery(c(), `select count(*) from ${own()};`, true),
      },
      "-",
      copyName(t.name),
    ];
  };
  const copyName = (name: string) => ({
    label: "Copy the name",
    run: () => void copyText(typed(name, quote(), c().engine), "Name copied"),
  });
  const thingMenu = (t: Thing): MenuEntry[] => {
    const call = callOf(t, c().engine, quote(), looksOf()[`${id()}\n${thingKey(t)}`]);
    return [
      { label: "Show it", run: () => openThing(t) },
      ...(call
        ? [
            {
              label: t.kind === "sequence" ? "Its next value as a query" : "Call it from a query",
              run: () =>
                void lookAt(id(), t)
                  .catch(() => undefined)
                  .then((l) => toQuery(c(), callOf(t, c().engine, quote(), l))),
            },
          ]
        : []),
      "-",
      copyName(t.name),
    ];
  };
  const menu = (n: Node): MenuEntry[] =>
    n.column
      ? [copyName(n.column)]
      : n.table
        ? tableMenu(n.table)
        : n.thing
          ? thingMenu(n.thing)
          : [
              { label: n.open ? "Close" : "Open", run: () => turn(n) },
              { label: "Read again", run: () => void again() },
            ];
  const key = (e: KeyboardEvent) => {
    const i = here();
    const n = lines()[i];
    if (e.key === "ArrowDown") go(i + 1);
    else if (e.key === "ArrowUp") go(i - 1);
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(lines().length);
    else if (e.key === "ArrowRight" && n) n.open === false ? turn(n) : go(i + 1);
    else if (e.key === "ArrowLeft" && n) {
      if (n.open) turn(n);
      else {
        let up = i - 1;
        while (up > 0 && (lines()[up]?.level ?? 0) >= n.level) up--;
        go(up);
      }
    } else if (e.key === "Enter" && n) show(n);
    else return;
    e.preventDefault();
  };

  return (
    <div class="db-side" style={{ "--wide": `${props.wide}px` }}>
      <div class="db-side-head">
        <label class="fbox grow">
          <Icon name="search" size={13} />
          <input
            aria-label="Find in the database"
            placeholder="Table, view, function…"
            value={words()}
            spellcheck={false}
            onInput={(e) => setWords(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && words()) setWords("");
              else if (e.key === "ArrowDown") {
                go(0);
                box?.focus();
              } else if (e.key === "Enter") {
                const first = lines().find((l) => l.table || l.thing);
                if (first) show(first);
              } else return;
              e.preventDefault();
              e.stopPropagation();
            }}
          />
        </label>
        <button
          type="button"
          class="icon-btn"
          title="Read the database again"
          aria-label="Read the database again"
          disabled={reading()}
          onClick={() => void again()}
        >
          <Icon name="reload" size={13} />
        </button>
      </div>
      <Show
        when={lines().length}
        fallback={<p class="view-empty">{words() ? "Nothing has this name." : "It is empty."}</p>}
      >
        <VirtualList
          items={lines()}
          rowHeight={ROW}
          role="tree"
          class="tree"
          label={`Contents of ${c().name}`}
          activeId={here() >= 0 ? `db-node-${here()}` : undefined}
          ref={(el) => {
            box = el;
          }}
          onKeyDown={key}
        >
          {(n, i) => (
            // biome-ignore lint/a11y/useKeyWithClickEvents: the tree has the keys
            <div
              id={`db-node-${i}`}
              role="treeitem"
              tabIndex={-1}
              aria-level={n.level + 1}
              aria-expanded={n.open}
              aria-selected={n.key === at()}
              class="row tree-row db-node"
              classList={{ on: n.key === at(), at: n.key === at(), quiet: n.quiet }}
              style={{ "padding-left": `${8 + n.level * 14 + (n.open === undefined ? 16 : 0)}px` }}
              title={n.title}
              onClick={() => (n.key.endsWith("…") ? undefined : show(n))}
              onContextMenu={(e) => {
                e.preventDefault();
                setAt(n.key);
                openContextMenu(e.clientX, e.clientY, menu(n));
              }}
            >
              <Show when={n.open !== undefined}>
                <button
                  type="button"
                  class="db-turn"
                  tabIndex={-1}
                  aria-label={`${n.open ? "Close" : "Open"} ${n.text}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    setAt(n.key);
                    turn(n);
                  }}
                >
                  <Icon name="chevron" size={11} class={n.open ? "" : "db-shut"} />
                </button>
              </Show>
              <Show when={n.icon} fallback={n.column && <span class="db-no-icon" />}>
                {(name) => <Icon name={name()} size={13} />}
              </Show>
              <span class="truncate db-node-name">{n.text}</span>
              <span class="meta truncate">{n.meta}</span>
            </div>
          )}
        </VirtualList>
      </Show>
    </div>
  );
}
