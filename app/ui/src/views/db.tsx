/**
 * The Database window: the databases that the services use, their tables, and a
 * pane for queries. One line on top says which one is meant and what it allows;
 * production is tinted. Nothing is opened before somebody chose it, and nothing
 * is asked while the window is hidden.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onMount,
  Show,
  Switch,
} from "solid-js";
import {
  type Asking,
  asking,
  type Conn,
  cannot,
  choose,
  conns,
  current,
  entity,
  infos,
  keep,
  keyOf,
  load,
  locked,
  many,
  openTable,
  place,
  plainly,
  refresh,
  sayFrom,
  sayWrites,
  setEntity,
  setShown,
  setTab,
  shown,
  type Tab,
  type Table,
  tab,
  tables,
} from "../core/db";
import { toQuery } from "../core/dbDraft";
import { typed, whole } from "../core/dbSql";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { copyText } from "../editor/fileActions";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { Connections, connMenu, editConn } from "./dbConnections";
import { EntityView } from "./dbEntity";
import { Migrations } from "./dbMigrations";
import { Query } from "./dbQuery";
import { Trouble } from "./dbResult";
import { TableView } from "./dbTable";
import "./db.css";

const TABS: [Tab, string][] = [
  ["tables", "Tables"],
  ["query", "Query"],
  ["migrations", "Migrations"],
  ["connections", "Connections"],
];
const [wide, setWide] = remembered("db.tables", 240);
const ROW = 24;

/** The colour somebody gave a connection; it is never the only sign. */
export const Mark = (p: { c: { color?: string | null } }) => (
  <span class="db-mark" style={p.c.color ? { background: p.c.color } : {}} />
);

/** Beside what writes: why it cannot, and the way to change that. */
export function Locked(props: { c: Conn }) {
  return (
    <Show when={locked(props.c)}>
      <span class="db-locked">
        <Icon name="lock" size={13} />
        <span class="truncate" title={locked(props.c)}>
          Read only
        </span>
        <Show when={!props.c.writes_locked}>
          <button
            type="button"
            class="btn ghost sm"
            onClick={() =>
              props.c.local && !props.c.production
                ? void keep(props.c, { writes: true })
                    .then(() => load(props.c.id))
                    .catch((e) => notify({ kind: "error", text: plainly(e).text }))
                : editConn(props.c)
            }
          >
            Allow changes{props.c.local && !props.c.production ? "" : "…"}
          </button>
        </Show>
      </span>
    </Show>
  );
}

/** The question before a change. It stands in the window, below the name of the database. */
function Ask(props: { of: Asking }) {
  const [text, setText] = createSignal("");
  const ready = () => !props.of.word || text() === props.of.word;
  return (
    <form
      class="db-ask"
      classList={{ production: props.of.conn.production }}
      onSubmit={(e) => {
        e.preventDefault();
        if (ready()) props.of.answer(true);
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.stopPropagation();
        props.of.answer(false);
      }}
    >
      <Mark c={props.of.conn} />
      <strong>
        {props.of.conn.name}
        {props.of.conn.production ? ", production" : ""}
      </strong>
      <Show when={props.of.word} fallback={<span class="grow">{`Really ${props.of.what}?`}</span>}>
        <span>
          Type <span class="mono selectable">{props.of.word}</span> to {props.of.what}
        </span>
        <input
          class="input mono grow"
          aria-label={`Type ${props.of.word} to confirm`}
          value={text()}
          spellcheck={false}
          autocomplete="off"
          ref={(el) => queueMicrotask(() => el.focus())}
          onInput={(e) => setText(e.currentTarget.value)}
        />
      </Show>
      <button
        type="submit"
        class={`btn ${props.of.danger || props.of.conn.production ? "danger" : "primary"}`}
        disabled={!ready()}
        ref={(el) => !props.of.word && queueMicrotask(() => el.focus())}
      >
        {props.of.action}
      </button>
      <button type="button" class="btn" onClick={() => props.of.answer(false)}>
        Cancel
      </button>
    </form>
  );
}

type Line = { schema: string } | { table: Table };
const [folded, setFolded] = createSignal<string[]>([]);
const [words, setWords] = createSignal("");

function Tables(props: { c: Conn }) {
  const c = () => props.c;
  let list: HTMLDivElement | undefined;
  const all = () => tables()[c().id];
  const info = () => infos()[c().id];
  const lines = createMemo<Line[]>(() => {
    const want = words().toLowerCase().split(/\s+/).filter(Boolean);
    const by = new Map<string, Table[]>();
    for (const t of all() ?? []) {
      const s = t.schema ?? "";
      if (!want.every((w) => keyOf(t).toLowerCase().includes(w))) continue;
      by.set(s, [...(by.get(s) ?? []), t]);
    }
    // The schema one is in comes first.
    const mine = info()?.schema ?? "";
    const names = [...by.keys()].sort((a, b) =>
      a === mine ? -1 : b === mine ? 1 : a.localeCompare(b),
    );
    const some = names.length > 1;
    return names.flatMap((s) => [
      ...(some ? [{ schema: s }] : []),
      ...(some && !want.length && folded().includes(`${c().id}\n${s}`)
        ? []
        : (by.get(s) ?? []).map((table) => ({ table }))),
    ]);
  });
  const at = () => {
    const s = shown();
    return s ? lines().findIndex((l) => "table" in l && keyOf(l.table) === keyOf(s.table)) : -1;
  };
  const go = (to: number, way: number) => {
    let i = Math.max(0, Math.min(lines().length - 1, to));
    while (lines()[i] && !("table" in (lines()[i] as Line))) i += way;
    const l = lines()[i];
    if (!l || !("table" in l)) return;
    openTable(l.table);
    revealRow(list, i, ROW);
  };
  const fold = (s: string) => {
    const k = `${c().id}\n${s}`;
    setFolded(folded().includes(k) ? folded().filter((x) => x !== k) : [...folded(), k]);
  };
  const menu = (t: Table): MenuEntry[] => {
    const q = info()?.quote ?? '"';
    return [
      { label: "Rows", run: () => openTable(t) },
      {
        label: "New query on it",
        run: () => toQuery(c(), `select * from ${whole(t, q)};`),
      },
      {
        label: "Count its rows",
        run: () => toQuery(c(), `select count(*) from ${whole(t, q)};`, true),
      },
      "-",
      {
        label: "Copy the name",
        run: () => void copyText(typed(t.name, q, c().engine), "Name copied"),
      },
    ];
  };
  return (
    <div class="db-side" style={{ "--wide": `${wide()}px` }}>
      <label class="fbox db-search">
        <Icon name="search" size={13} />
        <input
          aria-label="Name of a table"
          placeholder="Name of a table"
          value={words()}
          spellcheck={false}
          onInput={(e) => setWords(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && words()) setWords("");
            else if (e.key === "Enter" || e.key === "ArrowDown") {
              go(0, 1);
              if (e.key === "ArrowDown") list?.focus();
            } else return;
            e.preventDefault();
            e.stopPropagation();
          }}
        />
      </label>
      <Show
        when={lines().length}
        fallback={
          <p class="view-empty">{words() ? "No table with this name." : "It has no tables."}</p>
        }
      >
        <VirtualList
          items={lines()}
          rowHeight={ROW}
          role="listbox"
          label={`Tables of ${c().name}`}
          activeId={at() >= 0 ? `db-table-${at()}` : undefined}
          ref={(el) => {
            list = el;
          }}
          onKeyDown={(e) => {
            const i = at();
            if (e.key === "ArrowDown") go(i + 1, 1);
            else if (e.key === "ArrowUp") go(i - 1, -1);
            else if (e.key === "Home") go(0, 1);
            else if (e.key === "End") go(lines().length, -1);
            else return;
            e.preventDefault();
          }}
        >
          {(l, i) =>
            "table" in l ? (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the list has the keys
              <div
                id={`db-table-${i}`}
                role="option"
                tabIndex={-1}
                aria-selected={i === at()}
                class="row db-table"
                classList={{ on: i === at() }}
                title={[keyOf(l.table).replace(/^\./, ""), l.table.note].filter(Boolean).join("\n")}
                onClick={() => openTable(l.table)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  openContextMenu(e.clientX, e.clientY, menu(l.table));
                }}
              >
                <span class="truncate grow">{l.table.name}</span>
                <span class="meta">{/view/i.test(l.table.kind) ? "view" : ""}</span>
              </div>
            ) : (
              <button
                type="button"
                class="row db-schema"
                aria-expanded={!folded().includes(`${c().id}\n${l.schema}`)}
                onClick={() => fold(l.schema)}
              >
                <Icon
                  name="chevron"
                  size={11}
                  class={folded().includes(`${c().id}\n${l.schema}`) ? "db-shut" : ""}
                />
                <span class="truncate">{l.schema || "without a schema"}</span>
              </button>
            )
          }
        </VirtualList>
      </Show>
    </div>
  );
}

/** What stands beside the tables once the connection is open. */
function Opened(props: { c: Conn }) {
  const c = () => props.c;
  const [failed, setFailed] = createSignal<unknown>(null);
  const look = async () => {
    setFailed(null);
    try {
      await load(c().id);
    } catch (e) {
      setFailed(e);
    }
  };
  // Asked when it is shown the first time, when it was forgotten, and when it is another address.
  // The list is read anew all the time: that alone is no reason to try one that failed again.
  const wanted = createMemo(() =>
    tables()[c().id] || cannot(c()) ? "" : [c().url, c().user, c().missing.join()].join("\n"),
  );
  createEffect(on(wanted, (w) => w && void look()));
  return (
    <Switch>
      <Match when={cannot(c())}>
        <Trouble title={`${c().name} cannot be opened`} of={new Error(`${cannot(c())}.`)}>
          <Show when={c().in_memory}>
            <p class="meta">
              With an address such as{" "}
              <span class="mono selectable">jdbc:h2:file:./data/app;AUTO_SERVER=TRUE</span> the
              service and this window can use it together.
            </p>
          </Show>
          <button type="button" class="btn sm" onClick={() => setTab("connections")}>
            Other connections
          </button>
        </Trouble>
      </Match>
      <Match when={failed()}>
        <Trouble title={`${c().name} cannot be opened`} of={failed()} again={() => void look()}>
          <button type="button" class="btn ghost sm" onClick={() => editConn(c())}>
            Settings of the connection
          </button>
        </Trouble>
      </Match>
      <Match when={!tables()[c().id]}>
        <div class="view-empty">Opening {c().name}…</div>
      </Match>
      <Match when={tab() === "migrations"}>
        <Show when={c().id} keyed>
          <Migrations c={c()} />
        </Show>
      </Match>
      <Match when={true}>
        <div class="db-body" classList={{ inside: tab() === "query" || !!shown() || !!entity() }}>
          <Tables c={c()} />
          <Grip
            label="Width of the tables"
            size={wide()}
            min={140}
            max={560}
            grows="right"
            set={setWide}
          />
          <div class="db-main">
            <Show
              when={tab() === "tables"}
              fallback={
                <Show when={c().id} keyed>
                  <Query c={c()} />
                </Show>
              }
            >
              <Show
                when={entity() ?? shown()}
                keyed
                fallback={
                  <div class="view-empty db-none">
                    <p>Choose a table.</p>
                    <p class="meta selectable">
                      {`${infos()[c().id]?.product ?? ""} ${infos()[c().id]?.version ?? ""}, ${many(tables()[c().id]?.length ?? 0, "table")}`}
                    </p>
                  </div>
                }
              >
                {(s) =>
                  "of" in s ? (
                    <EntityView
                      c={c()}
                      of={s.of}
                      wish={s.wish}
                      against={s.against}
                      back={() => setEntity(null)}
                    />
                  ) : (
                    <TableView
                      c={c()}
                      table={s.table}
                      where={s.where}
                      back={() => setShown(null)}
                    />
                  )
                }
              </Show>
            </Show>
          </div>
        </div>
      </Match>
    </Switch>
  );
}

export function Database() {
  const [failed, setFailed] = createSignal<unknown>(null);
  const look = async () => {
    setFailed(null);
    try {
      await refresh();
    } catch (e) {
      setFailed(e);
    }
  };
  onMount(() => {
    createEffect(on(place, () => void look()));
  });
  // Another database, or another part: a question that stood there is off.
  createEffect(on([() => current()?.id, tab], () => asking()?.answer(false), { defer: true }));
  const choice = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        ...(conns() ?? []).map((c) => ({
          label: c.name,
          meta: [sayFrom(c), c.production ? "production" : ""].filter(Boolean).join(", "),
          checked: c.id === current()?.id,
          disabled: !!cannot(c),
          reason: cannot(c),
          run: () => {
            choose(c.id);
            if (tab() === "connections") setTab("tables");
          },
        })),
        "-",
        { label: "Write a connection by hand…", run: () => editConn() },
      ],
      { width: r.width, back: el },
    );
  };
  return (
    <div class="tests-view db-view">
      <div class="hier-head db-head" classList={{ production: !!current()?.production }}>
        <Show when={conns()?.length}>
          <button
            type="button"
            class="select db-which"
            aria-haspopup="menu"
            aria-label={current() ? `Database: ${current()?.name}` : "Choose a database"}
            onClick={(e) => choice(e.currentTarget)}
          >
            <Show when={current()} fallback={<span class="grow">Choose a database</span>}>
              {(c) => (
                <>
                  <Mark c={c()} />
                  <span class="truncate grow">{c().name}</span>
                </>
              )}
            </Show>
            <Icon name="chevron" size={12} />
          </button>
        </Show>
        <Show when={current()}>
          {(c) => (
            <>
              <Show when={c().production}>
                <strong class="db-prod">Production</strong>
              </Show>
              <span
                class="meta db-may truncate"
                title={c().url}
              >{`${sayFrom(c())}, ${sayWrites(c())}`}</span>
            </>
          )}
        </Show>
        <span class="db-tabs">
          <For each={TABS}>
            {([id, label]) => (
              <button
                type="button"
                class="find-toggle"
                classList={{ on: tab() === id }}
                aria-pressed={tab() === id}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            )}
          </For>
        </span>
        <span class="grow" />
        <Show when={current()}>
          {(c) => (
            <button
              type="button"
              class="icon-btn"
              title="More for this database"
              aria-label="More for this database"
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                openContextMenu(r.left, r.bottom + 3, connMenu(c()), { back: e.currentTarget });
              }}
            >
              <Icon name="more" size={14} />
            </button>
          )}
        </Show>
      </div>
      <Show when={asking()} keyed>
        {(q) => <Ask of={q} />}
      </Show>
      <Switch>
        <Match when={failed()}>
          <Trouble
            title="The databases could not be listed"
            of={failed()}
            again={() => void look()}
          />
        </Match>
        <Match when={!conns()}>
          <div class="view-empty">Looking for databases…</div>
        </Match>
        <Match when={tab() === "connections" || !current()}>
          <Connections />
        </Match>
        <Match when={current()?.id} keyed>
          <Opened c={current() as Conn} />
        </Match>
      </Switch>
    </div>
  );
}
