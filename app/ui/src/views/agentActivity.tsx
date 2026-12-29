/**
 * What agents did, over all sessions of the open folder and newest first
 * (ADR-0097): each file, command and question as a row, and what came of the
 * chosen one beside it. The sessions tell it; nothing is kept twice.
 */

import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  lazy,
  onCleanup,
  onMount,
  Show,
  Suspense,
} from "solid-js";
import {
  isHere,
  isHereRoot,
  loadAccounts,
  nameOf,
  openAt,
  openSession,
  session,
  sessions,
  stepsOf,
  trouble,
  wantSteps,
  watching,
} from "../core/agents";
import { type Deed, type Did, deedsOf, type Sort, titleOf } from "../core/agentText";
import {
  asked,
  deedOf,
  type Suggested,
  suggestedCode,
  type TermAsk,
  watchAsked,
} from "../core/termPast";
import { has } from "../core/wild";
import { FileIcon } from "../kit/fileIcons";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { AgentMark } from "./agentMark";
import { Inside, SIGN } from "./agentSteps";
import { fileKind } from "./fileKinds";
import "./agents.css";

const ROW = 26;
/** So many sessions are read at once; older ones on request. */
const PART = 20;
const SORTS: [Sort | "bad", string][] = [
  ["changes", "Changes"],
  ["commands", "Commands"],
  ["reading", "Reading"],
  ["questions", "Questions"],
  ["terminal", "In terminals"],
  ["bad", "Failed"],
];
const [width, setWidth] = remembered("activity.detail", 460);

const CLOCK = new Intl.DateTimeFormat(undefined, { timeStyle: "medium" });
const DAY = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const when = (at: number, today: number) =>
  at >= today ? CLOCK.format(at) : `${DAY.format(at)}, ${CLOCK.format(at)}`;
const fileOf = (d: Deed) =>
  d.step.kind === "did"
    ? (d.step.files[0] ?? d.step.out.find((o) => o.path) ?? undefined)
    : undefined;
const open = (d: Deed) => {
  if (d.asked) return;
  const f = fileOf(d);
  if (f?.path) openAt(d.chat, f.path, "line" in f ? (f.line as number | null) : undefined);
  else openSession(d.chat);
};

/** What is shown: what agents did, or what they are told. */
const [part, setPart] = createSignal<"work" | "rules">("work");
const Rules = lazy(() => import("./agentRules").then((m) => ({ default: m.AgentRules })));

function Parts() {
  return (
    <span class="kafka-tabs">
      <For
        each={
          [
            ["work", "What they did"],
            ["rules", "Instructions"],
          ] as const
        }
      >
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
    </span>
  );
}

export function Activity() {
  return (
    <Show when={part() !== "work"} fallback={<Work head={<Parts />} />}>
      <div class="activity">
        <div class="hier-head spring-head">
          <Parts />
        </div>
        <Suspense>
          <Rules />
        </Suspense>
      </div>
    </Show>
  );
}

export function Work(props: { head?: JSX.Element }) {
  let list: HTMLDivElement | undefined;
  const [sort, setSort] = createSignal<Sort | "bad" | "">("");
  const [words, setWords] = createSignal("");
  const [only, setOnly] = createSignal("");
  const [most, setMost] = createSignal(PART);
  const [chosen, setChosen] = createSignal("");
  const [code, setCode] = createSignal<Suggested>({});
  onMount(() => {
    onCleanup(watching());
    onCleanup(watchAsked());
    void suggestedCode().then(setCode, () => undefined);
    void loadAccounts().catch(() => undefined);
  });
  const here = createMemo(() => sessions().filter((s) => isHere(s) && s.turns > 0));
  const looked = createMemo(() => here().slice(0, most()));
  createEffect(() => {
    for (const s of looked()) wantSteps(s.chat);
  });
  // A row that did not change stays the same thing, so the list keeps its element.
  const all = createMemo<Map<string, Deed>>((was) => {
    const next = new Map<string, Deed>();
    for (const s of looked())
      for (const d of deedsOf(s.chat, stepsOf(s.chat) ?? [], s.running)) {
        const old = was.get(d.id);
        const same = old && old.note === d.note && old.live === d.live && old.about === d.about;
        next.set(d.id, same ? old : d);
      }
    for (const a of asked()) {
      if (!isHereRoot(a.root)) continue;
      const d = deedOf(a);
      const old = was.get(d.id);
      next.set(d.id, old && old.note === d.note ? old : d);
    }
    return next;
  }, new Map());
  const newest = createMemo(() => [...all().values()].sort((a, b) => b.at - a.at));
  const fits = (d: Deed, s: Sort | "bad" | "") => !s || (s === "bad" ? d.bad : d.sort === s);
  const found = createMemo(() => {
    const q = words().trim().toLowerCase();
    return newest().filter(
      (d) =>
        (!only() || d.chat === only()) &&
        (!q || has(`${d.verb} ${d.about} ${fromOf(d)}`.toLowerCase(), q)),
    );
  });
  const rows = createMemo(() => found().filter((d) => fits(d, sort())));
  const at = createMemo(() => rows().findIndex((d) => d.id === chosen()));
  const deed = () => rows()[at()];
  const today = () => new Date().setHours(0, 0, 0, 0);
  const move = (i: number) => {
    const d = rows()[Math.max(0, Math.min(rows().length - 1, i))];
    if (!d) return;
    setChosen(d.id);
    revealRow(list, rows().indexOf(d), ROW);
  };
  const keys = (e: KeyboardEvent) => {
    const page = Math.max(1, Math.floor((list?.clientHeight ?? 300) / ROW) - 1);
    const by = { ArrowDown: 1, ArrowUp: -1, PageDown: page, PageUp: -page }[e.key];
    if (by) move(at() + by);
    else if (e.key === "Home") move(0);
    else if (e.key === "End") move(rows().length - 1);
    else if (e.key === "Enter" && deed()) open(deed() as Deed);
    else return;
    e.preventDefault();
  };
  /** Suggested code is counted, not listed: there is too much of it. */
  const wanted = () => {
    const by = Object.entries(code()).filter(([, p]) => p.shown);
    if (!by.length) return "";
    const each = by.map(([id, p]) => `${nameOf(id)} ${p.shown}, ${p.taken} taken`);
    return `Code suggested since the start: ${each.join("; ")}.`;
  };
  const nothing = () =>
    trouble() ||
    (!here().length && !asked().length
      ? "No agent has worked here yet. What agents read, change and run is listed here."
      : words() || sort() || only()
        ? "Nothing matches the filter."
        : looked().some((s) => !stepsOf(s.chat))
          ? "Reading the sessions…"
          : "These sessions only talked.");
  return (
    <div class="activity">
      <div class="hier-head spring-head">
        {props.head}
        <button
          type="button"
          class="find-toggle"
          classList={{ on: !sort() }}
          aria-pressed={!sort()}
          onClick={() => setSort("")}
        >
          All
        </button>
        <For each={SORTS.filter(([s]) => sort() === s || found().some((d) => fits(d, s)))}>
          {([s, name]) => (
            <button
              type="button"
              class="find-toggle num"
              classList={{ on: sort() === s }}
              aria-pressed={sort() === s}
              onClick={() => setSort(sort() === s ? "" : s)}
            >
              {name} {found().filter((d) => fits(d, s)).length}
            </button>
          )}
        </For>
        <input
          class="input grow"
          value={words()}
          placeholder="Filter by file, command or session"
          aria-label="Filter"
          onInput={(e) => setWords(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key !== "ArrowDown" || !rows().length) return;
            e.preventDefault();
            list?.focus();
            move(Math.max(0, at()));
          }}
        />
        <Select
          quiet
          label="Session"
          value={only()}
          options={[
            { value: "", label: "All sessions" },
            ...looked().map((s) => ({
              value: s.chat,
              label: titleOf(s),
              about: nameOf(s.agent),
              sign: () => <AgentMark agent={s.agent} />,
            })),
          ]}
          onChange={setOnly}
        />
        <Show when={here().length > most()}>
          <button type="button" class="btn ghost sm" onClick={() => setMost(most() + PART)}>
            Older sessions
          </button>
        </Show>
      </div>
      <Show when={wanted()}>{(t) => <p class="activity-code">{t()}</p>}</Show>
      <Show when={rows().length} fallback={<div class="view-empty">{nothing()}</div>}>
        <div class="activity-body">
          <VirtualList
            items={rows()}
            rowHeight={ROW}
            class="grow"
            role="listbox"
            label="What the agents did"
            activeId={at() >= 0 ? `deed-${at()}` : undefined}
            ref={(el) => {
              list = el;
            }}
            onKeyDown={keys}
          >
            {(d, i) => (
              <button
                type="button"
                role="option"
                id={`deed-${i}`}
                tabIndex={-1}
                aria-selected={chosen() === d.id}
                class="row deed"
                classList={{ on: chosen() === d.id, bad: d.bad }}
                title={d.step.title}
                onClick={() => setChosen(d.id)}
                onDblClick={() => open(d)}
              >
                <span class="meta num deed-at">{when(d.at, today())}</span>
                <Sign d={d} />
                <span class="deed-verb">{d.verb || "Used"}</span>
                <span class="truncate deed-about" classList={{ mono: d.code }}>
                  {d.about}
                </span>
                <span class="meta num deed-note truncate">{d.note}</span>
                <span class="meta truncate deed-from">{fromOf(d)}</span>
              </button>
            )}
          </VirtualList>
          <Show when={deed()} keyed>
            {(d) => (
              <>
                <Grip
                  label="Width of the details"
                  size={width()}
                  min={260}
                  max={900}
                  grows="left"
                  set={setWidth}
                />
                <Show when={d.asked} fallback={<Detail d={d} width={width()} />}>
                  {(a) => <AskedDetail a={a()} width={width()} />}
                </Show>
              </>
            )}
          </Show>
        </div>
      </Show>
    </div>
  );
}

/** The session it was in, or the account that answered in a terminal. */
const fromOf = (d: Deed) => (d.asked ? nameOf(d.asked.agent) : (session(d.chat)?.title ?? ""));

function AskedDetail(props: { a: TermAsk; width: number }) {
  const a = () => props.a;
  return (
    <aside class="activity-detail" style={{ width: `${props.width}px` }} aria-label="Details">
      <div class="activity-detail-head">
        <span class="strong grow">{a().say}</span>
      </div>
      <p class="meta">
        <AgentMark agent={a().agent} size={13} /> {nameOf(a().agent)},{" "}
        {a().model || "its usual model"}, {deedOf(a()).note}
      </p>
      <Show when={a().command}>
        <pre class="act-out command selectable">{a().command}</pre>
      </Show>
      <Show when={a().about || a().says}>
        <p class="act-note selectable">{a().about || a().says}</p>
      </Show>
      <Show when={a().ran && a().ran !== a().command}>
        <p class="meta">You ran</p>
        <pre class="act-out command selectable">{a().ran}</pre>
      </Show>
      <p class="meta">
        In {a().root}. {a().output ? "The last output of the terminal went along." : ""}
      </p>
    </aside>
  );
}

function Sign(props: { d: Deed }) {
  const f = () => (props.d.sort === "changes" ? fileOf(props.d)?.path : undefined);
  const tool = () => (props.d.step.kind === "did" ? props.d.step.tool : "");
  return (
    <Show when={!props.d.live} fallback={<span class="busy-ring" aria-hidden="true" />}>
      <Show
        when={!props.d.bad && f()}
        fallback={
          <Icon
            name={
              props.d.bad
                ? "error"
                : props.d.sort === "questions"
                  ? "shield"
                  : props.d.sort === "terminal"
                    ? "terminal"
                    : (SIGN[tool()] ?? "evaluate")
            }
            size={14}
          />
        }
      >
        {(p) => <FileIcon kind={fileKind(p().split(/[\\/]/).pop() ?? "")} />}
      </Show>
    </Show>
  );
}

function Detail(props: { d: Deed; width: number }) {
  const d = () => props.d;
  const did = (): Did | undefined => {
    // The newest version: its output may have come since.
    const s = stepsOf(d().chat)?.find((x) => x.n === d().step.n);
    return s?.kind === "did" ? s : undefined;
  };
  const from = () => session(d().chat);
  return (
    <aside class="activity-detail" style={{ width: `${props.width}px` }} aria-label="Details">
      <div class="activity-detail-head">
        <span class="strong truncate grow">
          {d().verb} {d().about}
        </span>
        <Show when={fileOf(d())}>
          <button type="button" class="btn sm" onClick={() => open(d())}>
            Open the file
          </button>
        </Show>
        <button type="button" class="btn sm" onClick={() => openSession(d().chat)}>
          Show the session
        </button>
      </div>
      <p class="meta">
        <AgentMark agent={from()?.agent} size={13} /> {from()?.title}, {nameOf(from()?.agent ?? "")}
        {d().note ? `, ${d().note}` : ""}
      </p>
      <Show when={did()}>
        {(s) => (
          <Show
            when={s().out.length || typeof s().input?.command === "string"}
            fallback={
              <p class="act-note">
                {s()
                  .files.map((f) => f.path)
                  .join("\n") || "It told nothing more."}
              </p>
            }
          >
            <Inside s={s()} />
          </Show>
        )}
      </Show>
    </aside>
  );
}
