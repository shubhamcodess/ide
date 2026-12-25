/** What a running service asks its database: by request, with the values, equal ones together. */
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { many, plainly } from "../core/db";
import { toQuery } from "../core/dbDraft";
import { databaseOf } from "../core/dbEntity";
import { pieces } from "../core/dbSql";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { alive, configs, preparing, runs, start } from "../core/running";
import {
  filled,
  inShort,
  type LogLine,
  laidOut,
  oneByOne,
  type Request,
  type Sent,
  SqlLog,
  sayAlso,
  saysSql,
  type Told,
  together,
} from "../core/sqlLog";
import { named } from "../core/sqlText";
import { session } from "../editor/debug";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import "./db.css";

const PART = 2000;
const time = (ms: number) =>
  ms ? new Date(ms).toLocaleTimeString(undefined, { hour12: false }) : "";

export function SqlSent(props: { run: string }) {
  const config = () => configs().find((c) => c.run === props.run);
  const run = () => runs().find((r) => r.run === props.run);
  const [requests, setRequests] = createSignal<Request[]>([]);
  const [open, setOpen] = createSignal("");
  const which = createMemo(() => `${props.run} ${run()?.started_ms ?? ""}`);
  createEffect(
    on([which, () => session()?.stops], ([now], was) => {
      if (was?.[0] !== now) begin();
      soon();
    }),
  );
  let log = new SqlLog();
  let after = 0;
  let turn = 0;
  let wait = 0;
  function begin() {
    turn++;
    log = new SqlLog();
    after = run()?.began ?? 0;
    setRequests([]);
  }
  function soon() {
    clearTimeout(wait);
    if (props.run && run()?.started_ms) wait = window.setTimeout(() => void read(turn), 40);
  }
  async function read(mine: number) {
    try {
      const r = await call<{ status: string; lines: LogLine[] }>("run.logs", {
        run: props.run,
        after,
        limit: PART,
        next: true,
      });
      if (mine !== turn) return;
      after = r.lines.at(-1)?.n ?? after;
      if (log.feed(r.lines))
        setRequests(log.requests.filter((x) => x.sent.length).map((x) => ({ ...x })));
      clearTimeout(wait);
      if (r.lines.length >= PART) wait = window.setTimeout(() => void read(mine));
      else if (alive(r)) wait = window.setTimeout(() => void read(mine), 700);
    } catch {
      // It has not run yet.
    }
  }
  onCleanup(() => {
    turn++;
    clearTimeout(wait);
  });

  const again = () => {
    const c = config();
    if (!c) return;
    sayAlso(c.run, true);
    void start(c, !!run()?.debug_port);
  };
  const take = async (s: Sent) => {
    const c = config();
    if (!c) return;
    try {
      const db = await databaseOf(c.root, null);
      if (db) toQuery(db, `${named(laidOut(filled(s)))};`);
    } catch (e) {
      notify({ kind: "error", text: plainly(e).text });
    }
  };
  const menu = (e: MouseEvent, s: Sent) => {
    e.preventDefault();
    openContextMenu(e.clientX, e.clientY, [
      { label: "Open as a query", run: () => void take(s) },
      { label: "Copy with its values", run: () => void copyText(filled(s), "SQL copied") },
      { label: "Copy as it was sent", run: () => void copyText(s.sql, "SQL copied") },
    ]);
  };
  const One = (p: { r: Request; t: Told }) => {
    const key = () => `${p.r.id} ${p.t.sql}`;
    const last = () => p.t.all.at(-1) as Sent;
    const times = () => p.t.all.length;
    return (
      <li>
        <button
          type="button"
          class="row sql-sent"
          aria-expanded={open() === key()}
          title={open() === key() ? "" : "Show all of it"}
          onClick={() => setOpen(open() === key() ? "" : key())}
          onDblClick={() => void take(last())}
          onContextMenu={(e) => menu(e, last())}
        >
          <Icon name="chevron" size={11} class={open() === key() ? "" : "db-shut"} />
          <span class="mono truncate grow">{inShort(filled(last()))}</span>
          <Show when={last().sets > 1}>
            <span class="meta">{many(last().sets, "row")} in one go</span>
          </Show>
          <Show when={times() > 1}>
            <span classList={{ meta: !oneByOne(p.t), "sql-often": oneByOne(p.t) }}>
              {`${times()} times`}
            </span>
          </Show>
        </button>
        <Show when={open() === key()}>
          <div class="sql-whole">
            <Show when={oneByOne(p.t)}>
              <p>
                {`This request asks the same ${times()} times with other values: it reads rows one by one (N+1). A join fetch, an @EntityGraph or a batch size reads them together.`}
              </p>
            </Show>
            <SqlText text={laidOut(filled(last()))} />
            <span class="db-buttons">
              <button type="button" class="btn sm" onClick={() => void take(last())}>
                Open as a query
              </button>
              <button
                type="button"
                class="btn ghost sm"
                onClick={() => void copyText(filled(last()), "SQL copied")}
              >
                Copy
              </button>
            </span>
          </div>
        </Show>
      </li>
    );
  };
  /** Also when the one that runs was started without it, such as by a group. */
  const off = () => {
    const how = alive(run()) ? run()?.command : undefined;
    return !saysSql(props.run) || !!(how && !how.some((a) => a.includes("org.hibernate.SQL")));
  };
  return (
    <Show
      when={config()}
      fallback={
        <div class="view-empty">SQL is shown for what is started here with a run setting.</div>
      }
    >
      <Show
        when={requests().length}
        fallback={
          <div class="view-empty db-none">
            <Show
              when={off()}
              fallback={
                <p>
                  {alive(run())
                    ? "No SQL yet. It is here once the service asks its database."
                    : "SQL is here once it runs."}
                </p>
              }
            >
              <p>The service can say what it asks its database: every statement with its values.</p>
              <p class="meta">
                Only the log levels of Hibernate and Spring are set, for its starts from here.
                Values are then in its log too. Nothing is written into the project.
              </p>
              <button
                type="button"
                class="btn sm"
                disabled={!!preparing()[props.run]}
                onClick={again}
              >
                {alive(run()) ? "Start again with SQL" : "Start with SQL"}
              </button>
            </Show>
          </div>
        }
      >
        <div class="sql-list scroll">
          <For each={[...requests()].reverse()}>
            {(r) => (
              <section aria-label={r.name}>
                <div class="sql-request">
                  <strong class="truncate">
                    {r.own ? `By itself, on ${r.thread || "its own"}` : r.name}
                  </strong>
                  <span class="meta">
                    {[
                      time(r.at),
                      r.status,
                      `${r.sent.length} ${r.sent.length === 1 ? "query" : "queries"}`,
                    ]
                      .filter(Boolean)
                      .join(", ")}
                  </span>
                </div>
                <ul>
                  <For each={together(r)}>{(t) => <One r={r} t={t} />}</For>
                </ul>
              </section>
            )}
          </For>
          <Show when={saysSql(props.run)}>
            <button type="button" class="link sql-off" onClick={() => sayAlso(props.run, false)}>
              Without SQL from the next start on
            </button>
          </Show>
        </div>
      </Show>
    </Show>
  );
}

/** SQL to read, in its colours. */
function SqlText(props: { text: string }) {
  const runs = () => {
    let at = 0;
    const out: { text: string; cls: string }[] = [];
    for (const p of pieces(props.text)) {
      if (p.from > at) out.push({ text: props.text.slice(at, p.from), cls: "" });
      out.push({ text: p.text, cls: p.cls });
      at = p.to;
    }
    out.push({ text: props.text.slice(at), cls: "" });
    return out;
  };
  return (
    <pre class="mono selectable">
      <For each={runs()}>{(r) => <span class={r.cls}>{r.text}</span>}</For>
    </pre>
  );
}
