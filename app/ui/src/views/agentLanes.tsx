/**
 * Sessions as lanes: what each did when. All of the last while share one time,
 * so one sees who works, who waits and who is done at a glance; an older one
 * shows its own time (ADR-0095).
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { agentPrefs, SPANS, saveAgentPref, wide } from "../core/agentPrefs";
import {
  chosen,
  isHere,
  loadAccounts,
  nameOf,
  newSession,
  remove,
  rename,
  searchTick,
  select,
  sessions,
  stop,
  trouble,
  watching,
} from "../core/agents";
import {
  barsOf,
  beginOf,
  fits,
  KINDS,
  lasted,
  type Session,
  stateWord,
  windowOf,
} from "../core/agentText";
import { ago } from "../core/estate";
import { openContextMenu } from "../core/menu";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Select } from "../kit/Select";
import "./agents.css";

const SPAN_NAME: Record<number, string> = {
  15: "Last 15 min",
  60: "Last hour",
  240: "Last 4 hours",
  1440: "Last day",
};
/** Old sessions come in portions. */
const FIRST = 40;

export function sessionMenu(s: Session, e: MouseEvent, back?: HTMLElement) {
  openContextMenu(
    e.clientX,
    e.clientY,
    [
      { label: "Rename…", run: () => rename(s) },
      {
        label: "Stop",
        disabled: !s.running,
        reason: "It is not working",
        run: () => void stop(s.chat),
      },
      "-",
      { label: "Delete…", danger: true, run: () => void remove(s) },
    ],
    { back },
  );
}

const clock = (t: number) => new Date(t).toLocaleTimeString([], { timeStyle: "short" });

export function Lanes() {
  let field: HTMLInputElement | undefined;
  const [query, setQuery] = createSignal("");
  const [everywhere, setEverywhere] = createSignal(false);
  const [most, setMost] = createSignal(FIRST);
  const [now, setNow] = createSignal(Date.now());
  onMount(() => {
    const stopLooking = watching();
    void loadAccounts().catch(() => undefined);
    const tick = window.setInterval(() => {
      if (document.visibilityState === "visible") setNow(Date.now());
    }, 2000);
    onCleanup(() => {
      stopLooking();
      clearInterval(tick);
    });
  });
  createEffect(
    on(
      searchTick,
      () => {
        field?.focus();
        field?.select();
      },
      { defer: true },
    ),
  );
  const list = createMemo(() => {
    const q = query().trim();
    return sessions().filter(
      (s) => (everywhere() || isHere(s)) && (!q || fits(s, q, nameOf(s.agent))),
    );
  });
  const from = createMemo(() => beginOf(list(), now(), agentPrefs().span));
  const elsewhere = () => sessions().filter((s) => !isHere(s)).length;
  const keys = (e: KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const all = list();
    const at = all.findIndex((s) => s.chat === chosen());
    const to = all[Math.max(0, Math.min(all.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))];
    if (!to) return;
    e.preventDefault();
    select(to.chat);
    queueMicrotask(() =>
      document.querySelector<HTMLElement>(`.lane[data-chat="${to.chat}"]`)?.focus(),
    );
  };
  return (
    <section class="lanes" aria-label="Sessions">
      <div class="lanes-head">
        <Show when={wide()}>
          <button type="button" class="btn sm" onClick={newSession}>
            <Icon name="plus" size={14} /> New session
          </button>
        </Show>
        <input
          ref={field}
          class="input sm lanes-find"
          type="search"
          placeholder="Search sessions"
          aria-label="Search sessions"
          value={query()}
          onInput={(e) => setQuery(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query()) {
              e.stopPropagation();
              setQuery("");
            } else keys(e);
          }}
        />
        <Show when={elsewhere() > 0}>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: everywhere() }}
            aria-pressed={everywhere()}
            title="Sessions of other folders as well"
            onClick={() => setEverywhere(!everywhere())}
          >
            All folders
          </button>
        </Show>
        <span class="grow" />
        <span class="lanes-key" aria-hidden="true">
          <span>since {clock(from())}</span>
          <For each={["read", "edit", "run", "test", "ask"]}>
            {(k) => (
              <span>
                <i class={`lane-bar ${k}`} />
                {k === "ask" ? "asks you" : k}
              </span>
            )}
          </For>
        </span>
        <Select
          label="Time shown"
          class="lanes-span"
          value={String(agentPrefs().span)}
          options={SPANS.map((s) => ({ value: String(s), label: SPAN_NAME[s] ?? String(s) }))}
          onChange={(v) => void saveAgentPref("span", Number(v))}
        />
      </div>
      <div class="lanes-list" role="listbox" aria-label="Sessions" tabIndex={-1}>
        <Rows
          each={list().slice(0, most())}
          by={(s) => s.chat}
          fallback={
            <p class="lanes-none">
              {trouble() || (query() ? "No session has these words." : "No sessions here yet.")}
            </p>
          }
        >
          {(s) => <Lane s={s()} now={now()} from={from()} move={keys} />}
        </Rows>
        <Show when={list().length > most()}>
          <button type="button" class="btn ghost sm" onClick={() => setMost(most() + 100)}>
            {list().length - most()} older ones
          </button>
        </Show>
      </div>
    </section>
  );
}

function Lane(props: { s: Session; now: number; from: number; move: (e: KeyboardEvent) => void }) {
  const s = () => props.s;
  const time = createMemo(() => windowOf(s(), props.now, props.from));
  const bars = createMemo(() => barsOf(s().line, time().from, time().to));
  return (
    <div
      class="lane"
      classList={{ on: chosen() === s().chat, [s().state]: true }}
      role="option"
      aria-selected={chosen() === s().chat}
      data-chat={s().chat}
      tabIndex={chosen() === s().chat ? 0 : -1}
      onClick={() => select(s().chat)}
      onKeyDown={(e) => {
        if (e.key === "Enter") select(s().chat);
        else props.move(e);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        sessionMenu(s(), e, e.currentTarget);
      }}
      onDblClick={() => rename(s())}
    >
      <span class="lane-name">
        <span class="truncate">{s().title || "New session"}</span>
        <span class="meta truncate" title={s().root}>
          {nameOf(s().agent)}
          {s().at ? `, ${s().at?.path.split("/").pop()}` : ""}
        </span>
      </span>
      <span class="lane-line" classList={{ own: time().own }}>
        <For each={bars()}>
          {(b) => (
            <i
              class={`lane-bar ${b.kind}`}
              style={{ left: `${b.left}%`, width: `${b.width}%` }}
              title={`${KINDS[b.kind] ?? b.kind}, ${clock(b.from)}, ${lasted(b.to - b.from)}`}
            />
          )}
        </For>
      </span>
      <span class="lane-state" title={s().error ?? undefined}>
        <span class="lane-word">{stateWord(s())}</span>
        <Show when={time().own}>
          <span class="meta">{ago(s().used / 1000, props.now)}</span>
        </Show>
      </span>
    </div>
  );
}
