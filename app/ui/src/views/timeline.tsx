/**
 * The timeline of a file, a folder or a repository (northstar §9.5): when it
 * changed and how much, by whom, and which files change the most.
 */

import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { ago } from "../core/estate";
import { setViewProps } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { openLog, said, short } from "../editor/branches";
import { openHistory } from "../editor/history";
import { gitTick } from "../editor/state";
import { type Moment, niceTop, type Step, stepName, stepsOf } from "../editor/timeline";
import { Mid } from "../kit/Mid";
import { VirtualList } from "../kit/VirtualList";
import { DiffStat } from "./diff";
import { Chip, pickTime, timeLabel } from "./logBar";
import type { ViewProps } from "./registry";

interface Person {
  name: string;
  emails: string[];
  commits: number;
  added: number;
  removed: number;
  first: number;
  last: number;
}
interface Part {
  path: string;
  commits: number;
  added: number;
  removed: number;
  by: [number, number][];
  last: number;
}
interface Reply {
  key: string;
  commits: Moment[];
  people: Person[];
  files: Part[];
  more: boolean;
}
type Measure = "commits" | "lines";
const ROW = 24;
const many = (n: number, one: string) => `${n.toLocaleString()} ${one}${n === 1 ? "" : "s"}`;

export function Timeline(props: ViewProps) {
  const p = () => props.view.props ?? {};
  const root = () => p().root ?? "";
  const path = () => p().path ?? "";
  const [since, setSince] = createSignal("1 year ago");
  const [measure, setMeasure] = createSignal<Measure>("commits");
  const [who, setWho] = createSignal<string | null>(null);
  const [step, setStep] = createSignal<number | null>(null);
  const key = () => `${root()}\n${path()}\n${since()}`;
  createEffect(on(key, () => setStep(null)));
  createEffect(on([root, path], () => setWho(null)));

  const [read] = createRead(
    () => ({ key: key(), tick: gitTick() }),
    async (q): Promise<Reply> => ({
      key: q.key,
      ...(await call<Omit<Reply, "key">>(
        "git.timeline",
        { root: root(), path: path(), since: since() || undefined },
        180_000,
      )),
    }),
  );
  /** The last answer stays until the next is there, so choosing a time or a folder never blanks. */
  const data = () => (read.error ? undefined : read.latest);
  const late = () => read.loading && data()?.key !== key();
  const person = () => data()?.people.findIndex((x) => x.name === who()) ?? -1;
  /** The chosen person's commits, or everybody's. */
  const theirs = createMemo(() => {
    const all = data()?.commits ?? [];
    const i = person();
    return who() ? all.filter((c) => c.who === i) : all;
  });
  // The steps come from everybody's commits, so choosing a person keeps the scale of time.
  const time = createMemo(() => {
    const all = stepsOf(data()?.commits ?? []);
    if (!who()) return all;
    const at = new Map(all.steps.map((s) => [s.from, { ...s, commits: 0, added: 0, removed: 0 }]));
    const list = [...at.values()];
    for (const c of theirs()) {
      const s = list.find((x) => x.from <= c.time * 1000 && c.time * 1000 < x.to);
      if (!s) continue;
      s.commits++;
      s.added += c.added;
      s.removed += c.removed;
    }
    return { size: all.size, steps: list };
  });
  const chosen = () => time().steps.find((s) => s.from === step());
  const commits = createMemo(() => {
    const s = chosen();
    return s ? theirs().filter((c) => s.from <= c.time * 1000 && c.time * 1000 < s.to) : theirs();
  });
  const people = createMemo(() =>
    [...(data()?.people ?? [])].sort((a, b) => b.commits - a.commits || b.last - a.last),
  );
  const files = createMemo(() => {
    const all = data()?.files ?? [];
    const i = person();
    if (!who()) return all.map((f) => ({ ...f, mine: f.commits }));
    return all
      .map((f) => ({ ...f, mine: f.by.find(([w]) => w === i)?.[1] ?? 0 }))
      .filter((f) => f.mine)
      .sort((a, b) => b.mine - a.mine);
  });
  /** A file is its own only file. */
  const single = () => data()?.files.length === 1 && data()?.files[0]?.path === path();
  const crumbs = () => {
    const parts = path().split("/").filter(Boolean);
    return parts.map((name, i) => ({ name, path: parts.slice(0, i + 1).join("/") }));
  };
  const to = (at: string) =>
    setViewProps(props.view.id, {
      path: at,
      title: `${(at || root()).split(/[\\/]/).filter(Boolean).pop() ?? ""} (timeline)`,
    });

  return (
    <div class="tl">
      <div class="log-bar">
        <nav class="tl-crumbs" aria-label="Where">
          <button
            type="button"
            classList={{ strong: !path() }}
            title={root()}
            onClick={() => to("")}
          >
            {short(root())}
          </button>
          <For each={crumbs()}>
            {(c, i) => (
              <>
                <span class="fg3">/</span>
                <button
                  type="button"
                  class="truncate"
                  classList={{ strong: i() === crumbs().length - 1 }}
                  onClick={() => to(c.path)}
                >
                  {c.name}
                </button>
              </>
            )}
          </For>
        </nav>
        <Chip
          name="Date"
          value={since() ? timeLabel(since()) : "Any time"}
          set={!!since()}
          title="How far back. Click to choose."
          pick={() => pickTime(setSince)}
          clear={() => setSince("")}
        />
        <Show when={who()}>
          {(w) => (
            <Chip
              name="Person"
              value={w()}
              set={true}
              title={`Only commits by ${w()}`}
              clear={() => setWho(null)}
            />
          )}
        </Show>
        <Show when={chosen()}>
          {(s) => (
            <Chip
              name="Period"
              value={stepName(time().size, s())}
              set={true}
              title="The commits listed below are from this period"
              clear={() => setStep(null)}
            />
          )}
        </Show>
        <span class="grow" />
        <Show when={data()?.commits.length}>
          <span class="fg3 num">
            {late() ? "Reading… " : ""}
            {many(theirs().length, "commit")}
            {who() ? "" : ` by ${people().length === 1 ? "1 person" : `${people().length} people`}`}
          </span>
          <div class="segmented">
            <For
              each={
                [
                  ["commits", "Commits"],
                  ["lines", "Lines changed"],
                ] as [Measure, string][]
              }
            >
              {([m, label]) => (
                <button
                  type="button"
                  class="btn sm"
                  classList={{ on: measure() === m }}
                  aria-pressed={measure() === m}
                  onClick={() => setMeasure(m)}
                >
                  {label}
                </button>
              )}
            </For>
          </div>
        </Show>
      </div>
      <Show
        when={data()?.commits.length}
        fallback={
          <div class="view-empty">
            {read.error
              ? said(read.error)
              : data()
                ? since()
                  ? "Nothing changed here in this time."
                  : "No commit changed this yet."
                : "Reading the history…"}
          </div>
        }
      >
        <Columns
          steps={time().steps}
          name={(s) => stepName(time().size, s)}
          measure={measure()}
          on={step()}
          pick={(s) => setStep(step() === s ? null : s)}
        />
        <Show when={data()?.more}>
          <div class="tl-note fg3">
            Only the last {(data()?.commits.length ?? 0).toLocaleString()} commits are read. Choose
            a shorter time or a folder to see all of it.
          </div>
        </Show>
        <div class="tl-lists">
          <section aria-label="People">
            <h3 class="tl-head">
              <span class="grow">Who</span>
              <span class="tl-n">Commits</span>
              <span class="tl-stat">Lines</span>
              <span class="tl-when">Last</span>
            </h3>
            <div class="tl-rows scroll">
              <For each={people()}>
                {(x) => (
                  <button
                    type="button"
                    class="row tree-row tl-row"
                    classList={{ on: who() === x.name }}
                    aria-pressed={who() === x.name}
                    title={`${x.name}\n${x.emails.join("\n")}\nClick to show only this person`}
                    onClick={() => setWho(who() === x.name ? null : x.name)}
                  >
                    <span class="grow truncate">{x.name}</span>
                    <span class="tl-n num">{x.commits.toLocaleString()}</span>
                    <span class="tl-stat">
                      <DiffStat added={x.added} removed={x.removed} />
                    </span>
                    <span class="tl-when num">{ago(x.last)}</span>
                  </button>
                )}
              </For>
            </div>
          </section>
          <Show when={!single()}>
            <section aria-label="Most changed files">
              <h3 class="tl-head">
                <span class="grow">Most changed files</span>
                <span class="tl-n">Commits</span>
                <span class="tl-stat">Lines</span>
              </h3>
              <div class="tl-rows">
                <VirtualList items={files()} rowHeight={ROW} label="Most changed files">
                  {(f) => (
                    <button
                      type="button"
                      class="row tree-row tl-row"
                      title={`${f.path}\nLast changed ${ago(f.last)}, by ${f.by.length === 1 ? "1 person" : `${f.by.length} people`} in all\nClick for its timeline`}
                      onClick={() => to(f.path)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        openContextMenu(e.clientX, e.clientY, [
                          { label: "Timeline of this file", run: () => to(f.path) },
                          {
                            label: "History of this file",
                            run: () => void openHistory(`${root()}/${f.path}`),
                          },
                        ]);
                      }}
                    >
                      <Mid
                        text={path() ? f.path.slice(path().length + 1) || f.path : f.path}
                        class="grow"
                      />
                      <span class="tl-n num">{f.mine.toLocaleString()}</span>
                      <span class="tl-stat">
                        <DiffStat added={f.added} removed={f.removed} />
                      </span>
                    </button>
                  )}
                </VirtualList>
              </div>
            </section>
          </Show>
          <section aria-label="Commits">
            <h3 class="tl-head">
              <span class="grow truncate">
                {chosen() ? `Commits, ${stepName(time().size, chosen() as Step)}` : "Commits"}
              </span>
              <span class="tl-when">When</span>
            </h3>
            <div class="tl-rows">
              <VirtualList items={commits()} rowHeight={ROW} label="Commits">
                {(c) => (
                  <button
                    type="button"
                    class="row tree-row tl-row"
                    title={`${c.subject}\n${data()?.people[c.who]?.name ?? ""}, ${new Date(c.time * 1000).toLocaleString()}\nClick to show the commit`}
                    onClick={() => openLog(root(), c.sha)}
                  >
                    <span class="grow truncate">{c.subject}</span>
                    <span class="tl-when num">{ago(c.time)}</span>
                  </button>
                )}
              </VirtualList>
            </div>
          </section>
        </div>
      </Show>
    </div>
  );
}

/** One measure over time as columns on zero; a column is a button for its period. */
function Columns(props: {
  steps: Step[];
  name: (s: Step) => string;
  measure: Measure;
  on: number | null;
  pick: (from: number) => void;
}) {
  const [over, setOver] = createSignal<number | null>(null);
  const value = (s: Step) => (props.measure === "commits" ? s.commits : s.added + s.removed);
  const top = createMemo(() => niceTop(props.steps.reduce((m, s) => Math.max(m, value(s)), 0)));
  const said = (s: Step) =>
    `${props.name(s)}: ${many(s.commits, "commit")}, +${s.added.toLocaleString()} −${s.removed.toLocaleString()} lines`;
  /** Some names below the chart, evenly apart and never too many. */
  const ticks = createMemo(() => {
    const n = props.steps.length;
    const every = Math.max(1, Math.ceil(n / 6));
    return props.steps.flatMap((s, i) =>
      i % every === 0 && (i === 0 || n - i >= every / 2) ? [{ s, at: (i / n) * 100 }] : [],
    );
  });
  const day = (s: Step) =>
    new Date(s.from).toLocaleDateString(undefined, {
      month: "short",
      ...(s.to - s.from < 20 * 86_400_000 ? { day: "numeric" } : { year: "numeric" }),
    });
  const shown = () => props.steps[over() ?? -1];
  return (
    <div class="tl-chart">
      <div class="tl-scale num" aria-hidden="true">
        <span>{top().toLocaleString()}</span>
        <span>{(top() / 2).toLocaleString()}</span>
        <span>0</span>
      </div>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: leaving the plot puts the hint away */}
      <div class="tl-plot" onMouseLeave={() => setOver(null)}>
        <div class="tl-bars">
          <For each={props.steps}>
            {(s, i) => (
              <button
                type="button"
                class="tl-bar"
                classList={{
                  on: props.on === s.from,
                  off: props.on !== null && props.on !== s.from,
                }}
                aria-label={said(s)}
                aria-pressed={props.on === s.from}
                disabled={!s.commits}
                onMouseEnter={() => setOver(i())}
                onFocus={() => setOver(i())}
                onBlur={() => setOver(null)}
                onClick={() => props.pick(s.from)}
              >
                <span
                  style={{
                    height: `${(value(s) / top()) * 100}%`,
                    "min-height": value(s) ? "2px" : "0",
                  }}
                />
              </button>
            )}
          </For>
        </div>
        <Show when={shown()}>
          {(s) => {
            const at = () => (((over() ?? 0) + 0.5) / props.steps.length) * 100;
            return (
              <div
                class="tl-tip pop"
                role="tooltip"
                style={at() > 50 ? { right: `${100 - at()}%` } : { left: `${at()}%` }}
              >
                <span class="fg3">{props.name(s())}</span>
                <span class="strong num">{many(s().commits, "commit")}</span>
                <DiffStat added={s().added} removed={s().removed} />
              </div>
            );
          }}
        </Show>
        <div class="tl-ticks num" aria-hidden="true">
          <For each={ticks()}>{(t) => <span style={{ left: `${t.at}%` }}>{day(t.s)}</span>}</For>
        </div>
      </div>
    </div>
  );
}
