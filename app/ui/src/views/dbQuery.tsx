/** The query pane: a text with names of the database at hand, its parameters, and what it gave. */

import type { EditorView } from "@codemirror/view";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  Show,
  untrack,
} from "solid-js";
import {
  ask,
  type Cell,
  type Conn,
  detailOf,
  details,
  infos,
  keyOf,
  locked,
  many,
  mayWrite,
  place,
  plainly,
  roots,
  tables,
} from "../core/db";
import {
  addBook,
  type Book,
  bookOf,
  booksOf,
  clearRan,
  closeBook,
  type Given,
  keepBook,
  type Origin,
  openBook,
  originOf,
  ranOn,
  remember,
  setWanted,
  showBook,
  wanted,
} from "../core/dbDraft";
import { type Asked, given } from "../core/dbEntity";
import { Reader, stopped } from "../core/dbRead";
import { offers, planOf, sorted, spokenOf, textOf } from "../core/dbSql";
import { isMac, keyCaps } from "../core/keymap";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { saveText } from "../core/os";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { has } from "../core/wild";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { Locked } from "./db";
import type { Spot } from "./dbGrid";
import { Export, formOpen, Result, readingOut, sayRows, setFormOpen, Trouble } from "./dbResult";
import { SqlBox } from "./sqlBox";

/** What a parameter takes, in its empty box. */
const hint = (a: Asked | undefined) =>
  !a ? "" : a.many ? `${a.choices[0]?.[0] ?? "a"}, ${a.choices[1]?.[0] ?? "b"}, …` : a.ty;

const RUN = keyCaps("mod+enter")[0]?.join(isMac ? "" : "+");

interface Statement {
  count: number;
  from: number;
  to: number;
  sql: string;
  params: string[];
  kind: string;
  reads: boolean;
  all_rows: boolean;
}

/** What parameters were given, by book: allowing changes opens it anew. Not kept on disk. */
const givenTo: Record<string, Record<string, string | null>> = {};
/** Where the cursor was: it says which statement runs, and must not go to another by itself. */
const cursors: Record<string, { anchor: number; head: number }> = {};

/** The books of a connection, one beside the other; each keeps its rows while another is looked at. */
export function Query(props: { c: Conn }) {
  const id = props.c.id;
  const [seen, setSeen] = createSignal<string[]>([]);
  createEffect(() => {
    const k = openBook(id).key;
    if (!untrack(seen).includes(k)) setSeen([...untrack(seen), k]);
  });
  const keys = createMemo(() => seen().filter((k) => bookOf(id, k)));
  return (
    <div class="db-page">
      <Books c={props.c} />
      <For each={keys()}>{(k) => <Pane c={props.c} book={k} open={openBook(id).key === k} />}</For>
    </div>
  );
}

const close = (id: string, b: Book) => {
  const back = closeBook(id, b.key);
  if (b.text.trim() && b.text !== b.saved)
    notify({
      kind: "info",
      text: `${b.name} was closed.`,
      actions: [{ label: "Open it again", run: back }],
    });
};

function Books(props: { c: Conn }) {
  const id = props.c.id;
  const [naming, setNaming] = createSignal("");
  const menu = (b: Book): MenuEntry[] => [
    { label: "Rename…", run: () => setNaming(b.key) },
    {
      label: "Copy into a new one",
      run: () => addBook(id, { name: `${b.name} copy`, text: b.text }),
    },
    "-",
    { label: "Close", run: () => close(id, b) },
    {
      label: "Close the others",
      disabled: booksOf(id).length < 2,
      run: () => {
        for (const x of booksOf(id)) if (x.key !== b.key) close(id, x);
      },
    },
  ];
  const named = (b: Book, name: string) => {
    if (naming() !== b.key) return;
    setNaming("");
    if (name.trim()) keepBook(id, b.key, { name: name.trim().slice(0, 60) });
  };
  return (
    <div class="db-books" role="tablist" aria-label="Queries">
      <For each={booksOf(id).map((b) => b.key)}>
        {(k) => (
          <Show when={bookOf(id, k)}>
            {(b) => (
              <div class="db-book" classList={{ on: openBook(id).key === k }}>
                <Show
                  when={naming() === k}
                  fallback={
                    <button
                      type="button"
                      role="tab"
                      aria-selected={openBook(id).key === k}
                      class="truncate"
                      title={
                        b().file
                          ? `${b().name}: ${b().file?.path}`
                          : `${b().name}, kept on this computer`
                      }
                      onClick={() => showBook(id, k)}
                      onDblClick={() => setNaming(k)}
                      onAuxClick={(e) => e.button === 1 && close(id, b())}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        openContextMenu(e.clientX, e.clientY, menu(b()));
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "F2") setNaming(k);
                        else return;
                        e.preventDefault();
                      }}
                    >
                      {b().name}
                      {b().file && b().saved !== b().text ? " •" : ""}
                    </button>
                  }
                >
                  <input
                    class="input"
                    aria-label="Name of the query"
                    value={b().name}
                    spellcheck={false}
                    ref={(el) =>
                      queueMicrotask(() => {
                        el.focus();
                        el.select();
                      })
                    }
                    onKeyDown={(e) => {
                      if (e.key === "Enter") named(b(), e.currentTarget.value);
                      else if (e.key === "Escape") setNaming("");
                      else return;
                      e.preventDefault();
                      e.stopPropagation();
                    }}
                    onBlur={(e) => named(b(), e.currentTarget.value)}
                  />
                </Show>
                <button
                  type="button"
                  class="db-book-close"
                  aria-label={`Close ${b().name}`}
                  title="Close"
                  onClick={() => close(id, b())}
                >
                  <Icon name="close" size={11} />
                </button>
              </div>
            )}
          </Show>
        )}
      </For>
      <button
        type="button"
        class="icon-btn"
        title="New query"
        aria-label="New query"
        onClick={() => addBook(id)}
      >
        <Icon name="plus" size={13} />
      </button>
    </div>
  );
}

/** Words that begin something one can run. Half a word has no sign yet. */
const RUNS =
  /^(select|with|values|table|show|describe|desc|explain|insert|update|delete|merge|replace|upsert|create|alter|drop|truncate|call|exec|grant|revoke|comment|analyze|vacuum|reindex|refresh|pragma|do|rename|optimize|copy|cluster|check)$/i;

function Pane(props: { c: Conn; book: string; open: boolean }) {
  const c = () => props.c;
  const id = c().id;
  const own = `${id}\n${props.book}`;
  const book = (): Book => bookOf(id, props.book) ?? { key: props.book, name: "Query", text: "" };
  const r = new Reader(id);
  onCleanup(() => void r.stop());
  let view: EditorView | undefined;
  onCleanup(() => {
    const at = view?.state.selection.main;
    if (at) cursors[own] = { anchor: at.anchor, head: at.head };
  });
  const [text, setText] = createSignal(book().text);
  const [at, setAt] = createSignal<Spot | null>(null);
  const [order, setOrder] = createSignal<{ column: string; down: boolean; i: number } | null>(null);
  const [words, setWords] = createSignal("");
  /** The parameters of the statement that waits for them, and what was given before. */
  const [params, setParams] = createSignal<string[]>([]);
  const [values, setValues] = createSignal<Record<string, string | null>>(givenTo[own] ?? {});
  createEffect(() => {
    givenTo[own] = values();
  });
  const [failed, setFailed] = createSignal<unknown>(null);
  const [said, setSaid] = createSignal("");
  const [plan, setPlan] = createSignal(false);
  const [writing, setWriting] = createSignal(false);
  const info = () => infos()[id];
  const input = (t: string) => {
    setText(t);
    keepBook(id, props.book, { text: t });
  };
  const starts = async (sql: string) => {
    if (!sql.trim()) return [];
    const all = await call<{ statements: { from: number; kind: string; runs: boolean }[] }>(
      "db.statements",
      { sql, engine: c().engine ?? "" },
    );
    return all.statements.filter((s) => s.runs && RUNS.test(s.kind)).map((s) => s.from);
  };

  // The columns of the tables that are spoken of are read once, while one writes.
  let soon: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on([text, () => tables()[id]], ([t, list]) => {
      clearTimeout(soon);
      if (!list?.length || t.length > 100_000) return;
      soon = setTimeout(() => {
        for (const s of spokenOf(t, list).slice(0, 12))
          if (!details()[`${id}\n${keyOf(s.table)}`]) detailOf(id, s.table).catch(() => {});
      }, 250);
    }),
  );
  onCleanup(() => clearTimeout(soon));

  const chosen = async (): Promise<Statement | null> => {
    const s = view?.state.selection.main;
    const some = s && !s.empty ? view?.state.sliceDoc(s.from, s.to) : undefined;
    const one = await call<Statement>("db.statement", {
      sql: some ?? text(),
      ...(some === undefined ? { at: s?.head ?? 0 } : {}),
      engine: c().engine ?? "",
    });
    if (!one.count) return null;
    if (some !== undefined && s) one.from += s.from;
    if (some !== undefined && one.count > 1)
      throw new Error(
        "Several statements are selected. Select one, or none: then the one at the cursor runs.",
      );
    return one;
  };
  /** PostgreSQL counts characters, from one, and says where it stopped to understand. */
  const goTo = (e: unknown, s: Statement, before: number) => {
    const n = /\bPosition: (\d+)/.exec(e instanceof Error ? e.message : "")?.[1];
    if (!n || !view) return;
    const own = [...s.sql].slice(0, Math.max(0, Number(n) - 1 - before)).join("").length;
    view.dispatch({
      selection: { anchor: Math.min(s.from + own, view.state.doc.length) },
      scrollIntoView: true,
    });
    view.focus();
  };
  let waits: { sql: string; explain: boolean } | null = null;
  /** What the code says of the statement that waits: types, constants of an enum. */
  const [origin, setOrigin] = createSignal<Origin | undefined>();
  const askedOf = (p: string) => origin()?.asked.find((a) => a.name === p);
  const run = async (explain = false) => {
    if (r.busy() || writing()) return;
    setFailed(null);
    setSaid("");
    try {
      const s = await chosen();
      if (!s) return setSaid("There is no statement here.");
      if (s.params.length && !(params().length && waits?.sql === s.sql)) {
        // The rows of another statement would pass for this one's.
        r.clear();
        waits = { sql: s.sql, explain };
        setOrigin(originOf(s.sql));
        setParams(s.params);
        setValues(
          Object.fromEntries(s.params.map((p) => [p, p in values() ? (values()[p] ?? null) : ""])),
        );
        queueMicrotask(() => first?.focus());
        // The line of parameters takes room: what it is for stays in sight.
        requestAnimationFrame(() => view?.dispatch({ scrollIntoView: true }));
        return;
      }
      if (waits) waits.explain = explain;
      const with_: Record<string, Given> = Object.fromEntries(
        s.params.map((p) => [p, given(askedOf(p), values()[p] ?? null)]),
      );
      if (!s.params.length) setOrigin(originOf(s.sql));
      if (!s.params.length) setParams([]);
      if (!explain && !s.reads) return await change(s, with_);
      setPlan(explain);
      setAt(null);
      setOrder(null);
      setWords("");
      if (await r.read(explain ? `${planOf(c().engine)}${s.sql}` : s.sql, with_)) {
        if (!explain) remember(id, s.sql);
      } else {
        r.clear();
        if (!s.params.length) goTo(r.failed(), s, explain ? planOf(c().engine).length : 0);
      }
    } catch (e) {
      setFailed(e);
    }
  };
  const change = async (s: Statement, given: Record<string, Given>) => {
    if (locked(c()))
      throw new Error(`This ${s.kind.toUpperCase()} changes something, and ${locked(c())}`);
    const yes = await mayWrite(c(), {
      what: s.all_rows
        ? `${s.kind} every row, as there is no where`
        : `run this ${s.kind.toUpperCase()}`,
      action: "Run",
      danger: s.all_rows || /^(drop|truncate|alter)$/i.test(s.kind),
    });
    if (!yes) return;
    r.clear();
    setWriting(true);
    try {
      const d = await ask<{ changed: number[]; ms: number }>(
        id,
        "db.write",
        { query: "change", statements: [s.sql], all_rows: s.all_rows, values: given, ...yes },
        3_600_000,
      );
      remember(id, s.sql);
      const n = d.changed[0] ?? 0;
      setSaid(n >= 0 ? `Done: ${many(n, "row")} changed, ${d.ms} ms.` : `Done, ${d.ms} ms.`);
      if (/^(create|drop|alter|rename)$/i.test(s.kind)) {
        const { load } = await import("../core/db");
        void load(id).catch(() => {});
      }
    } finally {
      setWriting(false);
    }
  };
  const stop = () => {
    if (writing()) void ask(id, "db.stop", { query: "change" }).catch(() => {});
    void r.stop();
  };
  let first: HTMLElement | undefined;

  // A text from elsewhere goes to the end of what is here, and is chosen.
  const take = () => {
    const w = wanted();
    if (!view || w?.id !== id || !props.open) return;
    setWanted(null);
    const doc = view.state.doc;
    // What is here already is not written again.
    const same = doc.toString().indexOf(w.sql);
    if (same >= 0) {
      view.dispatch({ selection: { anchor: same + w.sql.length }, scrollIntoView: true });
      view.focus();
      if (w.run) void run();
      return;
    }
    const lead = doc.toString().trim() ? `${/\n\s*$/.test(doc.toString()) ? "" : "\n"}\n` : "";
    const from = lead ? doc.length : 0;
    view.dispatch({
      changes: { from, to: doc.length, insert: lead + w.sql },
      selection: { anchor: from + lead.length + w.sql.length },
      scrollIntoView: true,
    });
    view.focus();
    if (w.run) void run();
  };
  createEffect(on([wanted, () => props.open], take, { defer: true }));
  /** The sign beside a statement: the cursor goes there, so that all that follows means this one. */
  const runAt = (at?: number) => {
    if (at !== undefined && view) view.dispatch({ selection: { anchor: at } });
    void run();
  };

  const rows = createMemo(() => {
    const w = words().trim().toLowerCase();
    const o = order();
    const col = o && r.columns()[o.i];
    const some = w
      ? r.rows().filter((row) => row.some((v) => has(textOf(v)?.toLowerCase(), w)))
      : r.rows();
    return o && col ? sorted(some, o.i, col.kind, o.down) : some;
  });
  const by = (column: string, i: number) => {
    const o = order();
    setOrder(o?.i !== i ? { column, i, down: false } : o.down ? null : { column, i, down: true });
  };
  const planText = () =>
    r
      .rows()
      .map((row) => row.map((v) => textOf(v) ?? "").join("  "))
      .join("\n");
  const flat = () => plan() && r.columns().length === 1;
  const into = () => {
    const names = new Set(r.columns().map((k) => k.table ?? ""));
    return names.size === 1 && [...names][0] ? `"${[...names][0]}"` : "result";
  };
  const menu = (s: Spot, x: number, y: number) => {
    const v = textOf(rows()[s.row]?.[s.col]);
    openContextMenu(x, y, [
      {
        label: "Copy the value",
        disabled: v === null,
        run: () => void copyText(v ?? "", "Value copied"),
      },
      ...out(s),
      "-",
      { label: "The row as a form", checked: formOpen(), run: () => setFormOpen(!formOpen()) },
    ]);
  };
  const out = (one: Spot | null): MenuEntry[] =>
    readingOut(c(), r, { rows, name: book().name, into: into(), one });

  // --- files ---------------------------------------------------------------
  const file = () => book().file;
  const unsaved = () => !!file() && book().saved !== text();
  const short = (path: string) => (path.split("/").pop() ?? path).replace(/\.sql$/i, "");
  const openSql = () => {
    const use = async (f: { root: string; path: string }) => {
      try {
        const got = await call<{ text: string | null }>("file.read", f);
        const t = got.text ?? "";
        const has = booksOf(id).find((b) => b.file?.root === f.root && b.file.path === f.path);
        if (has) showBook(id, has.key);
        else addBook(id, { name: short(f.path), text: t, file: f, saved: t });
      } catch (e) {
        notify({ kind: "error", text: plainly(e).text });
      }
    };
    void call<{ files: { root: string; path: string }[] }>("search.files", {
      query: ".sql",
      limit: 200,
      roots: roots(),
    })
      .then((got) => {
        const files = got.files.filter((f) => /\.sql$/i.test(f.path));
        if (!files.length) return notify({ kind: "info", text: "There is no .sql file here." });
        openPicker({
          title: "Open a .sql file as a query",
          placeholder: "Name of a file",
          items: () =>
            files.map((f) => ({
              id: `${f.root}/${f.path}`,
              label: f.path,
              file: f.path,
              run: () => void use(f),
            })),
        });
      })
      .catch((e) => notify({ kind: "error", text: plainly(e).text }));
  };
  const saveSql = async (as: boolean) => {
    const f = file();
    if (f && !as) {
      try {
        const now = await call<{ text: string | null; version: string }>("file.read", f);
        if (now.text !== book().saved)
          return notify({
            kind: "error",
            text: `${f.path} was changed elsewhere since you opened it. Save under another name.`,
          });
        await call("file.write", {
          ...f,
          text: text(),
          expected_version: now.version,
          keep_eol: true,
        });
        keepBook(id, props.book, { saved: text() });
        notify({ kind: "success", text: `Saved ${f.path}` });
      } catch (e) {
        notify({ kind: "error", text: plainly(e).text });
      }
      return;
    }
    const root = roots()[0] ?? place();
    openPicker({
      title: "Save the query as a file",
      placeholder: "Path in the project",
      initial:
        f?.path ??
        `queries/${book()
          .name.toLowerCase()
          .replace(/[^\p{L}\p{N}]+/gu, "-")}.sql`,
      asTyped: true,
      items: (typed) => {
        const path = typed.trim().replace(/^[\\/]+/, "");
        const name = /\.sql$/i.test(path) ? path : `${path}.sql`;
        return path
          ? [
              {
                id: "save",
                label: `Save as ${name}`,
                run: () =>
                  void call("file.create", { root, path: name, text: text() })
                    .then(() => {
                      keepBook(id, props.book, {
                        name: /^Query \d+$/.test(book().name) ? short(name) : book().name,
                        file: { root, path: name },
                        saved: text(),
                      });
                      notify({ kind: "success", text: `Saved ${name}` });
                    })
                    .catch((e) => notify({ kind: "error", text: plainly(e).text })),
              },
            ]
          : [];
      },
    });
  };
  const before = () =>
    openPicker({
      title: `Ran before on ${c().name}`,
      placeholder: "Words of a statement",
      items: () => [
        ...ranOn(id).map((h, i) => ({
          id: String(i),
          label: h.sql.replace(/\s+/g, " ").slice(0, 200),
          description: new Date(h.at).toLocaleString(),
          run: () => setWanted({ id, sql: `${h.sql.replace(/;\s*$/, "")};`, run: false }),
        })),
        ...(ranOn(id).length
          ? [{ id: "clear", label: "Forget them all", run: () => clearRan(id) }]
          : []),
      ],
    });
  const more = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const b = e.currentTarget.getBoundingClientRect();
    openContextMenu(
      b.left,
      b.bottom + 3,
      [
        { label: "Open a .sql file…", run: openSql },
        "-",
        {
          label: "Save under another name…",
          disabled: !text().trim(),
          run: () => void saveSql(true),
        },
        {
          label: "Save a copy outside the project…",
          disabled: !text().trim(),
          run: () =>
            void saveText(`${book().name}.sql`, text())
              .then(
                (at) =>
                  at !== null &&
                  notify({ kind: "success", text: `Saved${at ? ` to ${at}` : ""}.` }),
              )
              .catch((e) => notify({ kind: "error", text: plainly(e).text })),
        },
        ...(file()
          ? [
              {
                label: `Let go of ${file()?.path}`,
                run: () => keepBook(id, props.book, { file: undefined, saved: undefined }),
              },
            ]
          : []),
      ],
      { back: e.currentTarget },
    );
  };
  const busy = () => writing() || r.busy() === "asks";

  return (
    <div class="db-page" classList={{ "db-hidden": !props.open }}>
      <div class="hier-head">
        <Show
          when={busy()}
          fallback={
            <button
              type="button"
              class="btn primary sm"
              title={`Run the statement at the cursor, or the selected one (${RUN})`}
              onClick={() => void run()}
            >
              <Icon name="play" size={12} />
              Run
            </button>
          }
        >
          <button type="button" class="btn sm" onClick={stop}>
            <Icon name="stop" size={12} />
            Stop
          </button>
        </Show>
        <Show when={planOf(c().engine)}>
          <button
            type="button"
            class="btn ghost sm"
            disabled={busy()}
            title="How the database would do it"
            onClick={() => void run(true)}
          >
            Plan
          </button>
        </Show>
        <button type="button" class="btn ghost sm" disabled={!ranOn(id).length} onClick={before}>
          Ran before
        </button>
        <button
          type="button"
          class="btn ghost sm"
          disabled={!text().trim() || (!!file() && !unsaved())}
          title={
            file()
              ? `Save ${file()?.path}`
              : "Save as a .sql file of the project. The text itself is kept on this computer anyway."
          }
          onClick={() => void saveSql(!file())}
        >
          {file() ? "Save" : "Save…"}
        </button>
        <Show when={file()}>
          {(f) => (
            <span class="meta truncate db-file" title={`${f().root}/${f().path}`}>
              {f().path}
              {unsaved() ? ", not saved" : ""}
            </span>
          )}
        </Show>
        <span class="grow" />
        <Locked c={c()} />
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
        <button type="button" class="icon-btn" title="Files" aria-label="Files" onClick={more}>
          <Icon name="more" size={14} />
        </button>
      </div>
      <div class="db-text">
        <SqlBox
          label={`${book().name} on ${c().name}`}
          value={text()}
          onInput={input}
          onRun={runAt}
          starts={starts}
          onSave={() => text().trim() && void saveSql(!file())}
          ready={(v) => {
            view = v;
            const was = cursors[own];
            if (was && Math.max(was.anchor, was.head) <= v.state.doc.length)
              v.dispatch({ selection: was, scrollIntoView: true });
            queueMicrotask(take);
          }}
          offers={(sql, pos) =>
            offers(sql, pos, {
              tables: tables()[id] ?? [],
              detail: (t) => details()[`${id}\n${keyOf(t)}`],
              quote: info()?.quote ?? '"',
              engine: c().engine,
              schema: info()?.schema ?? null,
            })
          }
        />
      </div>
      <Show when={params().length}>
        <form
          class="db-params"
          aria-label="Parameters"
          onSubmit={(e) => {
            e.preventDefault();
            void run(waits?.explain ?? false);
          }}
        >
          <For each={params()}>
            {(p, i) => (
              <div class="db-param">
                <span class="mono" title={askedOf(p)?.ty}>
                  {p}
                </span>
                <Show
                  when={askedOf(p)?.choices.length && !askedOf(p)?.many}
                  fallback={
                    <input
                      class="input mono"
                      aria-label={p}
                      value={values()[p] ?? ""}
                      placeholder={values()[p] === null ? "null" : hint(askedOf(p))}
                      title={
                        askedOf(p)?.many ? "Several, with a comma between them" : askedOf(p)?.ty
                      }
                      spellcheck={false}
                      autocomplete="off"
                      ref={(el) => {
                        if (i() === 0) first = el;
                      }}
                      onInput={(e) => setValues({ ...values(), [p]: e.currentTarget.value })}
                    />
                  }
                >
                  <button
                    type="button"
                    class="select mono"
                    aria-haspopup="menu"
                    aria-label={`${p}: ${values()[p] || askedOf(p)?.ty}`}
                    ref={(el) => {
                      if (i() === 0) first = el;
                    }}
                    onClick={(e) => {
                      const el = e.currentTarget;
                      const r = el.getBoundingClientRect();
                      openContextMenu(
                        r.left,
                        r.bottom + 3,
                        (askedOf(p)?.choices ?? []).map(([n]) => ({
                          label: n,
                          checked: values()[p] === n,
                          run: () => setValues({ ...values(), [p]: n }),
                        })),
                        { width: r.width, back: el },
                      );
                    }}
                  >
                    <span class="truncate grow" classList={{ meta: !values()[p] }}>
                      {values()[p] === null ? "null" : values()[p] || hint(askedOf(p))}
                    </span>
                    <Icon name="chevron" size={12} />
                  </button>
                </Show>
                <button
                  type="button"
                  class="find-toggle"
                  classList={{ on: values()[p] === null }}
                  aria-pressed={values()[p] === null}
                  title={`${p} is null`}
                  onClick={() => setValues({ ...values(), [p]: values()[p] === null ? "" : null })}
                >
                  null
                </button>
              </div>
            )}
          </For>
          <button type="submit" class="btn sm" disabled={busy()}>
            Run with these
          </button>
        </form>
      </Show>
      <Show when={origin()}>
        {(o) => (
          <Show when={o().notes.length}>
            <p class="meta db-said selectable">{`${o().name}: ${o().notes.join(". ")}.`}</p>
          </Show>
        )}
      </Show>
      <Show when={failed() ?? (stopped(r.failed()) ? null : r.failed())}>
        {(e) => <Trouble of={e()} />}
      </Show>
      <Show when={r.asked()}>
        <Show
          when={!flat()}
          fallback={<pre class="scroll db-plan-text mono selectable">{planText()}</pre>}
        >
          <Result
            label={`Result on ${c().name}`}
            columns={r.columns()}
            rows={rows()}
            at={at()}
            setAt={setAt}
            order={order()}
            onOrder={by}
            onEnd={() => void r.next()}
            onMenu={menu}
            onOpen={() => setFormOpen(true)}
            onKey={(e, s) => {
              const v = textOf(rows()[s.row]?.[s.col] as Cell);
              if (!(e.metaKey || e.ctrlKey) || e.key !== "c" || v === null) return false;
              void copyText(v, "Value copied");
              return true;
            }}
          />
        </Show>
      </Show>
      <div class="db-foot" role="status">
        <span class="meta truncate">
          {busy()
            ? "Running…"
            : said() ||
              (r.failed() && stopped(r.failed())
                ? "Stopped."
                : r.asked()
                  ? `${sayRows(r, rows().length)}${order() && r.more() ? "; the order counts for the rows that are here" : ""}`
                  : `${locked(c()) ? "Reads only, however it is written. " : ""}${RUN} runs the statement at the cursor.`)}
        </span>
        <span class="grow" />
        <Show when={r.asked() && !flat()}>
          <label class="fbox db-find">
            <Icon name="filter" size={12} />
            <input
              aria-label="Only rows with these words"
              placeholder="Only rows with…"
              value={words()}
              spellcheck={false}
              onInput={(e) => {
                setWords(e.currentTarget.value);
                setAt(null);
              }}
            />
          </label>
          <Export disabled={!rows().length} entries={() => out(null)} />
        </Show>
      </div>
    </div>
  );
}
