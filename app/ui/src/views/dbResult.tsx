/** What a table and a query show alike: the grid, one row as a form, a line below, reading out. */
import { createMemo, createSignal, For, type JSX, Show } from "solid-js";
import { askEntry } from "../core/askAgent";
import { type Cell, type Column, type Conn, infos, many, place, plainly } from "../core/db";
import { saveAll } from "../core/dbOut";
import { MOST, type Reader } from "../core/dbRead";
import { cut, cutIn, type Form, isJson, textOf, writeOut } from "../core/dbSql";
import { pretty } from "../core/httpText";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, saveText, showFile } from "../core/os";
import { trust } from "../core/trust";
import { copyText } from "../editor/fileActions";
import { partsOf } from "../kit/CodeBox";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Grid, type GridProps, type Spot } from "./dbGrid";

const [formOpen, setFormOpen] = remembered("db.form", false);
const [formWide, setFormWide] = remembered("db.formWide", 340);

export { formOpen, setFormOpen };

/**
 * What went wrong and what to do. With a title it is the whole page, as nothing could be opened;
 * without one a line above what is still there. The driver's own words wait below.
 */
export function Trouble(props: {
  of: unknown;
  title?: string;
  again?: () => void;
  children?: JSX.Element;
}) {
  const said = () => plainly(props.of);
  const [open, setOpen] = createSignal(false);
  return (
    <div class="db-trouble" classList={{ whole: !!props.title }} role="alert">
      <Icon name="error" size={props.title ? 18 : 14} />
      <div class="db-trouble-text">
        <Show when={props.title}>
          <h2>{props.title}</h2>
        </Show>
        <p class="selectable">{said().text}</p>
        <Show when={said().detail}>
          <button
            type="button"
            class="db-trouble-more"
            aria-expanded={open()}
            onClick={() => setOpen(!open())}
          >
            <Icon name="chevron" size={11} class={open() ? "" : "db-shut"} />
            Details
          </button>
          <Show when={open()}>
            <div class="db-trouble-own">
              <pre class="mono selectable">{said().detail}</pre>
              <button
                type="button"
                class="btn icon ghost"
                aria-label="Copy the details"
                title="Copy"
                onClick={() => void copyText(said().detail, "Copied the details.")}
              >
                <Icon name="copy" size={13} />
              </button>
            </div>
          </Show>
        </Show>
        <div class="db-buttons">
          <Show when={/is not trusted/.test(said().text)}>
            <button
              type="button"
              class="btn primary sm"
              onClick={() => void trust(place()).then((ok) => ok && props.again?.())}
            >
              Trust this folder
            </button>
          </Show>
          <Show when={props.again}>
            <button type="button" class="btn sm" onClick={() => props.again?.()}>
              Try again
            </button>
          </Show>
          {props.children}
        </div>
      </div>
    </div>
  );
}

/** A value to read: JSON on lines of its own, with its colours. */
function Whole(props: { text: string }) {
  const json = createMemo(() => props.text.length < 400_000 && isJson(props.text));
  const text = createMemo(() => (json() ? pretty(props.text) : props.text));
  const parts = createMemo(() => {
    if (!json() || text().length > 60_000) return [{ text: text(), cls: "" }];
    const out: { text: string; cls: string }[] = [];
    let at = 0;
    for (const p of partsOf("json", text())) {
      out.push({ text: text().slice(at, p.from), cls: "" });
      out.push({ text: text().slice(p.from, p.to), cls: p.cls });
      at = p.to;
    }
    return [...out, { text: text().slice(at), cls: "" }];
  });
  return (
    <pre class="db-value mono selectable">
      <For each={parts()}>{(p) => <span class={p.cls}>{p.text}</span>}</For>
    </pre>
  );
}

function RowForm(props: {
  columns: Column[];
  row: Cell[] | undefined;
  look?: GridProps["look"];
  /** Reads a long value whole; null when this result cannot. */
  whole?: (col: number) => Promise<string | null> | null;
  linkOf?: (col: number) => { label: string; run: () => void } | null;
}) {
  return (
    <div class="scroll db-form">
      <Show when={props.row} fallback={<p class="meta">Choose a row.</p>}>
        {(row) => (
          <For each={props.columns}>
            {(c, i) => {
              const [full, setFull] = createSignal<{ of: Cell | undefined; text: string }>();
              const cell = () => row()[i()];
              const value = () => {
                const l = props.look?.(row(), i());
                if (l && l.value !== undefined) return l.value;
                const f = full();
                return f && f.of === cell() ? f.text : textOf(cell());
              };
              const short = () => {
                const v = cell();
                return cut(v) && full()?.of !== v ? v : null;
              };
              const read = () => {
                const of = cell();
                void props
                  .whole?.(i())
                  ?.then((text) => text !== null && setFull({ of, text }))
                  .catch((e) => notify({ kind: "error", text: plainly(e).text }));
              };
              return (
                <div class="db-field">
                  <div class="db-field-name">
                    <span class="selectable">{c.name}</span>
                    <span class="meta">{c.type}</span>
                    <span class="grow" />
                    <Show when={props.linkOf?.(i())}>
                      {(l) => (
                        <button type="button" class="link" onClick={() => l().run()}>
                          {l().label}
                        </button>
                      )}
                    </Show>
                  </div>
                  <Show when={value() !== null} fallback={<span class="meta">null</span>}>
                    <Whole text={value() ?? ""} />
                  </Show>
                  <Show when={short()}>
                    {(v) => (
                      <p class="meta">
                        {c.kind === "bytes"
                          ? "Only its first 64 bytes."
                          : `The first ${v().text.length.toLocaleString("en-US")} of ${v().length.toLocaleString("en-US")} characters.`}{" "}
                        <Show when={c.kind !== "bytes" && props.whole}>
                          <button type="button" class="link" onClick={read}>
                            Show all
                          </button>
                        </Show>
                      </p>
                    )}
                  </Show>
                </div>
              );
            }}
          </For>
        )}
      </Show>
    </div>
  );
}

/** The grid, and the chosen row beside it when that is wanted. */
export function Result(
  props: GridProps & {
    whole?: (col: number) => Promise<string | null> | null;
    linkOf?: (col: number) => { label: string; run: () => void } | null;
  },
) {
  return (
    <div class="db-both">
      <Grid {...props} />
      <Show when={formOpen()}>
        <Grip
          label="Width of the row's form"
          size={formWide()}
          min={200}
          max={900}
          grows="left"
          set={setFormWide}
        />
        <div class="db-side-form" style={{ "--wide": `${formWide()}px` }}>
          <RowForm
            columns={props.columns}
            row={props.at ? props.rows[props.at.row] : undefined}
            look={props.look}
            whole={props.whole}
            linkOf={props.linkOf}
          />
        </div>
      </Show>
    </div>
  );
}

/** How many rows there are here, and how long the database took. `total` when they were counted. */
export const sayRows = (r: Reader, seen = r.rows().length, total?: string | null) => {
  const all = r.rows().length;
  const some = seen < all ? `${seen.toLocaleString("en-US")} of ` : "";
  if (total && r.more())
    return `${some}${all.toLocaleString("en-US")} of ${Number(total).toLocaleString("en-US")} rows, ${r.ms()} ms`;
  const more =
    r.more() && all >= MOST
      ? `; there are more, ${MOST.toLocaleString("en-US")} is the most here`
      : r.more()
        ? "; more as you scroll"
        : "";
  return `${some}${many(all, "row")}, ${r.ms()} ms${more}`;
};

/** The forms, in the order of the menus: what it is called and how its file ends. */
const FORMS: [Form, string, string][] = [
  ["csv", "CSV", "csv"],
  ["tsv", "TSV, for a spreadsheet", "tsv"],
  ["json", "JSON", "json"],
  ["jsonl", "JSON, a line for each row", "jsonl"],
  ["markdown", "Markdown table", "md"],
  ["table", "Text table", "txt"],
  ["insert", "INSERT statements", "sql"],
];
const nameOf = (f: Form) => (FORMS.find(([x]) => x === f)?.[1] ?? f).split(",")[0];

/** Copying and saving, each in every form. What is here is quick; all rows of a big one go on their own. */
export function readingOut(
  c: Conn,
  r: Reader,
  q: { rows: () => Cell[][]; name: string; into: string; one: Spot | null },
): MenuEntry[] {
  const as = (form: Form, rows: Cell[][]) =>
    writeOut(form, r.columns(), rows, {
      name: q.into,
      quote: infos()[c.id]?.quote ?? '"',
      engine: c.engine,
    });
  const said = (rows: Cell[][]) =>
    cutIn(rows) ? " Some long values are not whole: only their beginning was read." : "";
  const failed = (e: unknown) => notify({ kind: "error", text: plainly(e).text });
  const copy = (form: Form, rows: Cell[][], what: string) =>
    copyText(as(form, rows), `${what} copied as ${nameOf(form)}.${said(rows)}`);
  const copyAll = async (form: Form) => {
    await r.rest();
    const rows = q.rows();
    await copy(form, rows, many(rows.length, "row"));
    if (r.more())
      notify({
        kind: "info",
        text: `The clipboard has the first ${rows.length.toLocaleString("en-US")} rows. Save to a file to get all.`,
      });
  };
  const save = async (form: Form, end: string) => {
    const file = `${q.name.replace(/[\\/:]/g, "-")}.${end}`;
    // What is not all here, or not whole, is read again on the side, row by row into the file.
    if (inShell() && (r.more() || cutIn(r.rows())) && q.rows().length === r.rows().length)
      return saveAll(c, { ...r.question(), form, file, into: q.into });
    await r.rest();
    const rows = q.rows();
    const at = await saveText(file, as(form, rows));
    if (at === null) return;
    notify({
      kind: cutIn(rows) ? "info" : "success",
      text: `${many(rows.length, "row")} saved${at ? ` to ${at}` : ""}.${r.more() ? " There are more; the app saves all of them." : ""}${said(rows)}`,
      actions:
        at && inShell() ? [{ label: "Show the file", run: () => void showFile(at) }] : undefined,
    });
  };
  const none = !q.rows().length;
  const row = q.one ? q.rows()[q.one.row] : undefined;
  const forms = (run: (f: Form, end: string) => Promise<unknown>) =>
    FORMS.map(([f, label, end]) => ({ label, run: () => void run(f, end).catch(failed) }));
  const n = many(q.rows().length, "row");
  const some = q.rows().length < r.rows().length;
  return [
    ...(row ? [{ label: "Copy the row", items: forms((f) => copy(f, [row], "The row")) }] : []),
    {
      label: r.more() ? `Copy the ${n} that are here` : `Copy ${n}`,
      disabled: none,
      items: forms((f) => copy(f, q.rows(), n)),
    },
    ...(r.more() && !some
      ? [{ label: "Copy all rows", disabled: none, items: forms((f) => copyAll(f)) }]
      : []),
    {
      label: some ? `Save ${n} to a file` : "Save all rows to a file",
      disabled: none,
      items: forms((f, end) => save(f, end)),
    },
    ...askEntry(row ? "Ask an agent about the row" : "Ask an agent about the rows", () => ({
      piece: {
        title: `${row ? "A row" : many(Math.min(200, q.rows().length), "row")} of ${q.name}`,
        text: as("json", row ? [row] : q.rows().slice(0, 200)),
      },
    })),
  ];
}

/** The button below a result: every form, to the clipboard or to a file. */
export function Export(props: { entries: () => MenuEntry[]; disabled?: boolean }) {
  return (
    <button
      type="button"
      class="btn ghost sm db-export"
      aria-haspopup="menu"
      disabled={props.disabled}
      title="Copy or save the rows: CSV, JSON, Markdown, INSERT and more"
      onClick={(e) => {
        const b = e.currentTarget.getBoundingClientRect();
        openContextMenu(b.left, b.bottom + 3, props.entries(), { back: e.currentTarget });
      }}
    >
      Export
      <Icon name="chevron" size={11} />
    </button>
  );
}
