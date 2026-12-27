/**
 * A panel (ADR-0124): a small screen that an agent described with parts we
 * have. The daemon checked it; here it is only drawn. What is pressed or
 * filled in goes into the message box, and the person sends it.
 */
import { createMemo, createSignal, For, Index, type JSX, Match, Show, Switch } from "solid-js";
import { draftOf, setDraft, setTalkTick } from "../core/agents";
import type { PanelPart, PanelState, PanelStep } from "../core/agentText";
import { openWeb } from "../core/os";
import { Icon } from "../kit/icons";
import { Markdown } from "../kit/Markdown";
import { Select } from "../kit/Select";
import "./panel.css";

type Of<K extends PanelPart["kind"]> = Extract<PanelPart, { kind: K }>["of"];
type Cell = Of<"table">["rows"][number][number];

const SAYS: Record<PanelState, string> = {
  good: "good",
  warn: "needs a look",
  bad: "bad",
  busy: "at work",
  off: "off",
};
const Dot = (p: { of?: PanelState | null }) => (
  <Show when={p.of}>
    {(s) => <span class={`pn-dot ${s()}`} role="img" aria-label={SAYS[s()]} title={SAYS[s()]} />}
  </Show>
);
export const number = (n: number) => n.toLocaleString(undefined, { maximumFractionDigits: 2 });
const wordOf = (c: Cell) =>
  typeof c === "number" ? number(c) : typeof c === "string" ? c : c.text;

/** Numbers by size, words as people sort them, with what is empty last. */
export function sorted(rows: Cell[][], by: number, down: boolean): Cell[][] {
  const key = (r: Cell[]) => {
    const c = r[by] ?? "";
    return typeof c === "object" ? c.text : c;
  };
  return [...rows].sort((x, y) => {
    const [a, b] = [key(x), key(y)];
    if (a === "" || b === "") return a === b ? 0 : a === "" ? 1 : -1;
    const way =
      typeof a === "number" && typeof b === "number"
        ? a - b
        : String(a).localeCompare(String(b), undefined, { numeric: true });
    return down ? -way : way;
  });
}

function Table(p: { of: Of<"table"> }) {
  const [by, setBy] = createSignal<[number, boolean] | null>(null);
  const rows = createMemo(() => {
    const b = by();
    return b ? sorted(p.of.rows, b[0], b[1]) : p.of.rows;
  });
  const right = (i: number) => p.of.rows.some((r) => typeof r[i] === "number");
  const next = (i: number) => {
    const b = by();
    setBy(b?.[0] !== i ? [i, false] : b[1] ? null : [i, true]);
  };
  return (
    <div class="pn-table scroll">
      <table>
        <thead>
          <tr>
            <For each={p.of.columns}>
              {(c, i) => (
                <th
                  classList={{ right: right(i()) }}
                  aria-sort={by()?.[0] === i() ? (by()?.[1] ? "descending" : "ascending") : "none"}
                >
                  <button type="button" onClick={() => next(i())}>
                    {c}
                    <Show when={by()?.[0] === i()}>
                      <Icon name={by()?.[1] ? "arrowDown" : "arrowUp"} size={11} />
                    </Show>
                  </button>
                </th>
              )}
            </For>
          </tr>
        </thead>
        <tbody>
          <For each={rows()}>
            {(r) => (
              <tr>
                <For each={r}>
                  {(c) => (
                    <td classList={{ right: typeof c === "number" }}>
                      <Dot of={typeof c === "object" ? c.state : null} />
                      {wordOf(c)}
                    </td>
                  )}
                </For>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}

const [W, H] = [600, 150];
/** The bounds of the values, with zero always among them. */
export function bounds(series: { values: (number | null)[] }[]): [number, number] {
  const all = series.flatMap((s) => s.values.filter((v) => v !== null));
  const low = Math.min(0, ...all);
  const high = Math.max(0, ...all);
  return low === high ? [0, 1] : [low, high];
}

function Chart(p: { of: Of<"chart"> }) {
  const [at, setAt] = createSignal<number | null>(null);
  const [plain, setPlain] = createSignal(false);
  const box = createMemo(() => bounds(p.of.series));
  const y = (v: number) => H - ((v - box()[0]) / (box()[1] - box()[0])) * H;
  const wide = () => W / p.of.x.length;
  const mid = (i: number) => (i + 0.5) * wide();
  const say = (v: number | null | undefined) =>
    v === null || v === undefined ? "none" : `${number(v)}${p.of.unit ? ` ${p.of.unit}` : ""}`;
  /** Pieces of a line, broken where a value is missing. */
  const runs = (values: (number | null)[]) => {
    const out: string[][] = [[]];
    values.forEach((v, i) => {
      if (v === null) out.push([]);
      else out.at(-1)?.push(`${mid(i)},${y(v)}`);
    });
    return out.filter((r) => r.length);
  };
  const some = () => {
    const n = p.of.x.length;
    const each = Math.max(1, Math.ceil(n / 8));
    return p.of.x.map((x, i) => (i % each === 0 ? x : ""));
  };
  const table = (): Of<"table"> => ({
    columns: ["", ...p.of.series.map((s) => (p.of.unit ? `${s.name} (${p.of.unit})` : s.name))],
    rows: p.of.x.map((x, i) => [x, ...p.of.series.map((s) => s.values[i] ?? "")]),
  });
  return (
    <div class="pn-chart">
      <div class="pn-legend">
        <Index each={p.of.series}>
          {(s, i) => (
            <span>
              <i class={`pn-key s${i + 1}`} />
              {s().name}
              <Show when={at() !== null}>
                <b class="num">{say(s().values[at() ?? 0])}</b>
              </Show>
            </span>
          )}
        </Index>
        <span class="grow meta">{at() === null ? "" : p.of.x[at() ?? 0]}</span>
        <button
          type="button"
          class="icon-btn"
          aria-pressed={plain()}
          aria-label="As a table"
          title="As a table"
          onClick={() => setPlain(!plain())}
        >
          <Icon name="list" size={13} />
        </button>
      </div>
      <Show when={!plain()} fallback={<Table of={table()} />}>
        <div class="pn-plot">
          <span class="pn-most meta num">{say(box()[1])}</span>
          <svg
            viewBox={`0 0 ${W} ${H}`}
            preserveAspectRatio="none"
            role="img"
            aria-label={`${p.of.series.map((s) => s.name).join(", ")}: from ${say(box()[0])} to ${say(box()[1])}`}
            onPointerMove={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              const i = Math.floor(((e.clientX - r.left) / r.width) * p.of.x.length);
              setAt(Math.max(0, Math.min(p.of.x.length - 1, i)));
            }}
            onPointerLeave={() => setAt(null)}
          >
            <line class="pn-grid" x1="0" x2={W} y1={0} y2={0} />
            <Show when={at() !== null}>
              <rect class="pn-at" x={(at() ?? 0) * wide()} y="0" width={wide()} height={H} />
            </Show>
            <Index each={p.of.series}>
              {(s, i) => (
                <Show
                  when={p.of.kind === "line"}
                  fallback={
                    <Index each={s().values}>
                      {(v, x) => {
                        const each = () => Math.min((wide() * 0.7) / p.of.series.length, 26);
                        return (
                          <rect
                            class={`pn-bar s${i + 1}`}
                            x={mid(x) + (i - p.of.series.length / 2) * each()}
                            width={each() * 0.92}
                            y={Math.min(y(v() ?? 0), y(0))}
                            height={Math.abs(y(v() ?? 0) - y(0))}
                          />
                        );
                      }}
                    </Index>
                  }
                >
                  <For each={runs(s().values)}>
                    {(r) => (
                      <polyline
                        class={`pn-line s${i + 1}`}
                        // One value alone is still a mark.
                        points={(r.length > 1 ? r : [r[0], r[0]]).join(" ")}
                      />
                    )}
                  </For>
                </Show>
              )}
            </Index>
            <line class="pn-zero" x1="0" x2={W} y1={y(0)} y2={y(0)} />
          </svg>
          <div class="pn-x meta" aria-hidden="true">
            <Index each={some()}>{(x) => <span title={x()}>{x()}</span>}</Index>
          </div>
        </div>
      </Show>
    </div>
  );
}

const lines = (label: string, value: string) => `${label}: ${value}`;
/** What the person says with a form: its words, and each value that is there. */
export const saidWith = (say: string, values: [string, string][]) =>
  [say, ...values.filter(([, v]) => v.trim()).map(([l, v]) => lines(l, v.trim()))].join("\n");

function Form(p: { of: Of<"form">; put: (text: string) => void }) {
  const [set, setSet] = createSignal<Record<number, string>>({});
  const value = (i: number) => {
    const f = p.of.fields[i];
    return set()[i] ?? f?.value ?? (f?.kind === "yes" ? "no" : (f?.options[0] ?? ""));
  };
  const change = (i: number, v: string) => setSet({ ...set(), [i]: v });
  return (
    <form
      class="pn-form"
      onSubmit={(e) => {
        e.preventDefault();
        p.put(
          saidWith(
            p.of.say,
            p.of.fields.map((f, i) => [f.label, value(i)]),
          ),
        );
      }}
    >
      <Index each={p.of.fields}>
        {(f, i) => (
          <div class="pn-field">
            <span class="fg2">{f().label}</span>
            <Switch
              fallback={
                <input
                  class="input"
                  aria-label={f().label}
                  inputmode={f().kind === "number" ? "decimal" : "text"}
                  value={value(i)}
                  onInput={(e) => change(i, e.currentTarget.value)}
                />
              }
            >
              <Match when={f().kind === "choice"}>
                <Select
                  label={f().label}
                  value={value(i)}
                  options={f().options.map((o) => ({ value: o, label: o }))}
                  onChange={(v) => change(i, v)}
                />
              </Match>
              <Match when={f().kind === "yes"}>
                <input
                  type="checkbox"
                  aria-label={f().label}
                  checked={value(i) === "yes"}
                  onChange={(e) => change(i, e.currentTarget.checked ? "yes" : "no")}
                />
              </Match>
            </Switch>
          </div>
        )}
      </Index>
      <button type="submit" class="btn sm" title={`Puts it into the message box:\n${p.of.say}`}>
        Fill in the message
      </button>
    </form>
  );
}

export function Panel(props: { s: PanelStep; chat: string }) {
  const put = (text: string) => {
    const was = draftOf(props.chat).text.trimEnd();
    setDraft(props.chat, { text: was ? `${was}\n${text}` : text });
    setTalkTick((n) => n + 1);
  };
  const one = (p: PanelPart): JSX.Element => {
    switch (p.kind) {
      case "text":
        return <Markdown text={p.of} open={(url) => void openWeb(url)} />;
      case "figures":
        return (
          <dl class="pn-figures">
            <For each={p.of}>
              {(f) => (
                <div>
                  <dt class="meta">{f.label}</dt>
                  <dd class="num">
                    <Dot of={f.state} />
                    {f.value}
                  </dd>
                  <Show when={f.note}>
                    <dd class="meta">{f.note}</dd>
                  </Show>
                </div>
              )}
            </For>
          </dl>
        );
      case "table":
        return <Table of={p.of} />;
      case "chart":
        return <Chart of={p.of} />;
      case "states":
        return (
          <ul class="pn-states">
            <For each={p.of}>
              {(s) => (
                <li>
                  <Dot of={s.state} />
                  <span class="truncate">{s.name}</span>
                  <span class="meta truncate">{s.note}</span>
                </li>
              )}
            </For>
          </ul>
        );
      case "steps":
        return (
          <ol class="pn-steps">
            <For each={p.of}>
              {(s, i) => (
                <li>
                  <Show when={s.state} fallback={<span class="pn-n num">{i() + 1}</span>}>
                    <Dot of={s.state} />
                  </Show>
                  <span>{s.text}</span>
                </li>
              )}
            </For>
          </ol>
        );
      case "buttons":
        return (
          <div class="pn-buttons">
            <For each={p.of}>
              {(b) => (
                <button
                  type="button"
                  class="btn sm"
                  title={`Puts it into the message box:\n${b.say}`}
                  onClick={() => put(b.say)}
                >
                  {b.label}
                </button>
              )}
            </For>
          </div>
        );
      case "form":
        return <Form of={p.of} put={put} />;
      default:
        return null;
    }
  };
  return (
    <section class="pn" aria-label={props.s.title}>
      <h4>{props.s.title}</h4>
      <For each={props.s.parts}>{one}</For>
    </section>
  );
}
