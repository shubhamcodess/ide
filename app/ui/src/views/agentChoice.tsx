/**
 * How an agent works, told in the box one writes in (docs/ui.md): its mode and what
 * it may do at the left, its model with everything that belongs to it in one
 * button at the right; and how full its memory is, in the strip below.
 */

import { createEffect, createMemo, createSignal, For, onMount, Show, untrack } from "solid-js";
import { askFills, compact } from "../core/agents";
import {
  type Choice,
  extrasOf,
  faceOf,
  freeHand,
  type Session,
  sortOut,
  valuesOf,
} from "../core/agentText";
import { type Filled, sorted } from "../core/fills";
import { locked, savePref } from "../core/prefs";
import { call } from "../core/rpc";
import { has } from "../core/wild";
import { Icon } from "../kit/icons";
import { Popover } from "../kit/Popover";
import { Select } from "../kit/Select";

type Change = (id: string, value: unknown) => void;
const nowOf = (c: Choice) => String(c.currentValue ?? "");
const optionsOf = (c: Choice) =>
  valuesOf(c).map((v) => ({ value: v.value, label: v.name, about: v.description ?? undefined }));
const pickOf = (c: Choice, v: string) => (c.type === "boolean" ? v === "true" : v);

/** What it does by itself and what it asks for. */
export function Modes(props: { list: Choice[]; change: Change }) {
  return (
    <For each={sortOut(props.list).left}>
      {(c) => (
        <Select
          quiet
          class={`say-mode ${c.category === "permissions" ? "allows" : ""} ${freeHand(c) ? "free" : ""}`}
          label={c.name}
          face={faceOf(c)}
          sign={
            c.category === "permissions" || freeHand(c)
              ? () => <Icon name="shield" size={14} />
              : undefined
          }
          value={nowOf(c)}
          options={optionsOf(c)}
          onChange={(v) => props.change(c.id, pickOf(c, v))}
        />
      )}
    </For>
  );
}

/** Its model, and beside it in quiet words what else was chosen for it. */
export function ModelPick(props: { list: Choice[]; change: Change }) {
  let button!: HTMLButtonElement;
  const [open, setOpen] = createSignal(false);
  const parts = createMemo(() => sortOut(props.list));
  const extras = () => extrasOf(parts().rest);
  const face = () => {
    const m = parts().model;
    return m ? faceOf(m) : (extras()[0] ?? "Options");
  };
  const quiet = () => (parts().model ? extras() : extras().slice(1));
  const says = () => [face(), ...quiet()].join(", ");
  return (
    <Show when={parts().model || parts().rest.length}>
      <button
        type="button"
        class="pick say-model"
        ref={button}
        title={`Model: ${says()}`}
        aria-label={`Model: ${says()}`}
        aria-haspopup="dialog"
        aria-expanded={open()}
        onClick={() => setOpen(true)}
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          setOpen(true);
        }}
      >
        <span class="truncate">{face()}</span>
        <Show when={quiet().length}>
          <span class="say-extra">
            <For each={quiet()}>{(x) => <span>{x}</span>}</For>
          </span>
        </Show>
        <Icon name="chevron" size={12} />
      </button>
      <Show when={open()}>
        <Popover label="Model" at={button} width={336} close={() => setOpen(false)}>
          <Show when={parts().model}>
            {(m) => (
              <Models
                c={m()}
                pick={(v) => {
                  setOpen(false);
                  button.focus({ preventScroll: true });
                  if (v !== nowOf(m())) props.change(m().id, v);
                }}
              />
            )}
          </Show>
          <For each={parts().rest}>{(c) => <Extra c={c} change={props.change} />}</For>
        </Popover>
      </Show>
    </Show>
  );
}

const MANY = 8;
function Models(props: { c: Choice; pick: (value: string) => void }) {
  let list!: HTMLDivElement;
  const [text, setText] = createSignal("");
  const all = createMemo(() => valuesOf(props.c));
  const shown = () => {
    const words = text().toLowerCase().split(/\s+/).filter(Boolean);
    return all().filter((v) => words.every((w) => has(v.name.toLowerCase(), w)));
  };
  /** The maker says the name again before the rest. */
  const about = (name: string, says?: string) => {
    const s = (says ?? "").trim();
    const rest = s.startsWith(name) ? s.slice(name.length).replace(/^[\s·:,–-]+/, "") : s;
    return rest === name ? "" : rest;
  };
  const rows = () => [...list.querySelectorAll<HTMLButtonElement>("button")];
  const move = (e: KeyboardEvent) => {
    const at = rows().indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows().length - 1 }[e.key];
    if (to === undefined || (e.target instanceof HTMLInputElement && e.key !== "ArrowDown")) return;
    e.preventDefault();
    if (to < 0) return list.parentElement?.querySelector("input")?.focus();
    rows()[Math.min(to, rows().length - 1)]?.focus();
  };
  onMount(() => {
    const on = list.querySelector<HTMLElement>('[aria-checked="true"]');
    on?.scrollIntoView({ block: "nearest" });
    const box = list.parentElement?.querySelector("input");
    (box ?? on)?.focus({ preventScroll: true });
  });
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: arrows move between the rows inside
    <div class="models" onKeyDown={move}>
      <Show when={all().length > MANY}>
        <input
          class="input"
          placeholder="Name of a model"
          aria-label="Name of a model"
          spellcheck={false}
          value={text()}
          onInput={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            const [first] = shown();
            if (e.key === "Enter" && first) props.pick(first.value);
          }}
        />
      </Show>
      <div class="models-list" role="radiogroup" aria-label={props.c.name} ref={list}>
        <For each={shown()} fallback={<p class="meta">No model has this name.</p>}>
          {(v) => {
            const on = () => v.value === nowOf(props.c);
            const says = about(v.name, v.description);
            return (
              // biome-ignore lint/a11y/useSemanticElements: a row with two lines, moved over with the arrows
              <button
                type="button"
                role="radio"
                aria-checked={on()}
                tabIndex={on() ? 0 : -1}
                onClick={() => props.pick(v.value)}
              >
                <span class="grow">
                  <span class="truncate">{v.name}</span>
                  <Show when={says}>
                    <span class="meta truncate" title={says}>
                      {says}
                    </span>
                  </Show>
                </span>
                <Show when={on()}>
                  <Icon name="check" size={14} />
                </Show>
              </button>
            );
          }}
        </For>
      </div>
    </div>
  );
}

/** As many words as fit one beside the other; more become a list. */
const WIDE = 34;
function Extra(props: { c: Choice; change: Change }) {
  const values = () => valuesOf(props.c);
  const fits = () =>
    values().length <= 6 &&
    values()
      .map((v) => v.name)
      .join("").length <= WIDE;
  const set = (v: string) => props.change(props.c.id, pickOf(props.c, v));
  return (
    <section class="model-extra" classList={{ beside: !fits() || values().length === 2 }}>
      <h4>{props.c.name}</h4>
      <Show
        when={fits()}
        fallback={
          <Select
            label={props.c.name}
            value={nowOf(props.c)}
            options={optionsOf(props.c)}
            onChange={set}
          />
        }
      >
        <fieldset class="segmented" aria-label={props.c.name}>
          <For each={values()}>
            {(v) => (
              <button
                type="button"
                class="btn sm"
                classList={{ on: v.value === nowOf(props.c) }}
                aria-pressed={v.value === nowOf(props.c)}
                title={v.description || undefined}
                onClick={() => set(v.value)}
              >
                {v.name}
              </button>
            )}
          </For>
        </fieldset>
      </Show>
    </section>
  );
}

/** Tokens, short. */
const exact = (n: number) =>
  n >= 1e6 ? `${+(n / 1e6).toFixed(2)}M` : n >= 1000 ? `${+(n / 1000).toFixed(1)}k` : `${n}`;
const share = (n: number, of: number) => (of ? `${((100 * n) / of).toFixed(1)} %` : "");
const ROUND = 2 * Math.PI * 5.5;
const can = (s: Session, name: string) => s.commands.some((c) => c.name === name);
const COMPACT_AT = "ai.sessions.compact_at";
/** The setting for it, in percent; read when somebody looks. */
const [ours, setOurs] = createSignal(0);
/** What was asked without a click, so that a refusal is not asked again and again. */
const tried = new Set<string>();

/** The same kind has the same colour in every session; what is small and still is grey. */
const HUES: [RegExp, string][] = [
  [/^mcp tools/i, "tools"],
  [/^messages/i, "said"],
  [/^(system|built-?in) tools/i, "own"],
  [/^system prompt/i, "prompt"],
];
const hueOf = (name: string) => HUES.find(([r]) => r.test(name))?.[1] ?? "rest";

function FillRow(props: { r: Filled; size: number; waits?: boolean }) {
  const line = () => (
    <>
      <i class={`fill-sign ${props.waits ? "waits" : hueOf(props.r.name)}`} aria-hidden="true" />
      <span class="truncate">
        {props.r.name}
        <Show when={props.r.of.length}>
          <span class="fill-count num">{props.r.of.length}</span>
          <Icon name="chevron" size={11} class="fills-open" />
        </Show>
      </span>
      <span class="num">{exact(props.r.tokens)}</span>
      <span class="num fill-share">{props.waits ? "–" : share(props.r.tokens, props.size)}</span>
    </>
  );
  return (
    <Show when={props.r.of.length} fallback={<li class="fills-row">{line()}</li>}>
      <li>
        <details class="fills-more">
          <summary class="fills-row">{line()}</summary>
          <PlainRows parts={props.r.of} />
        </details>
      </li>
    </Show>
  );
}
function PlainRows(props: { parts: { name: string; tokens: number }[] }) {
  return (
    <ul class="fills plain">
      <For each={props.parts}>
        {(p) => (
          <li class="fills-row">
            <span class="truncate" title={p.name}>
              {p.name}
            </span>
            <span class="num">{exact(p.tokens)}</span>
          </li>
        )}
      </For>
    </ul>
  );
}

/** How full a session is, of what, and when it is made shorter: only what its agent tells. */
export function ContextOf(props: { s: Session }) {
  const [asks, setAsks] = createSignal(false);
  onMount(() => {
    void call<{ value: unknown }>("settings.get", { key: COMPACT_AT })
      .then((r) => setOurs(Number(r?.value ?? 0) || 0))
      .catch(() => {});
  });
  const used = () => props.s.usage?.used ?? 0;
  const size = () => props.s.usage?.size ?? 0;
  const full = () => (size() ? Math.min(100, (100 * used()) / size()) : 0);
  const told = createMemo(() =>
    props.s.fills ? sorted(props.s.fills, props.s.usage?.used) : undefined,
  );
  const parts = () => told()?.inside ?? [];
  const sum = () => parts().reduce((n, p) => n + p.tokens, 0);
  const buffer = () => told()?.buffer ?? 0;
  const free = () => Math.max(0, size() - Math.max(sum(), used()) - buffer());
  /** Where it is made shorter by itself, as far as that is known. */
  const mark = () => {
    const all = [(size() * ours()) / 100, told()?.limit ?? 0].filter((n) => n > 0);
    return all.length ? Math.min(...all) : 0;
  };
  const says = () => {
    if (!mark()) return "";
    const left = mark() - used();
    return left > 0
      ? `Compacts by itself at ${exact(mark())}, ${exact(left)} left.`
      : "It compacts by itself soon.";
  };
  const setAt = async (v: string) => {
    if (await savePref(COMPACT_AT, Number(v))) setOurs(Number(v));
  };
  const steps = () => [...new Set([0, 50, 60, 70, 80, 90, ours()])].sort((a, b) => a - b);
  const look = async (quiet = false) => {
    setAsks(true);
    await askFills(props.s.chat, quiet);
    setAsks(false);
  };
  // Once, and again after a compaction: the answer stays in the conversation.
  createEffect(() => {
    const s = props.s;
    if (s.fills || s.running || !s.turns || !can(s, "context")) return;
    const key = `${s.chat} ${s.turns}`;
    if (tried.has(key)) return;
    tried.add(key);
    void untrack(() => look(true));
  });
  return (
    <div class="context-of">
      <Show when={size()}>
        <p class="context-full">
          <span class="strong" classList={{ "sp-warn": full() >= 80 }}>
            {Math.round(full())} % used
          </span>
          <span class="num fg2">
            {exact(used())} / {exact(size())}
          </span>
        </p>
        <div class="context-bar" aria-hidden="true">
          <Show when={parts().length} fallback={<i class="one" style={{ width: `${full()}%` }} />}>
            <For each={parts().filter((p) => p.tokens / size() >= 0.002)}>
              {(p) => (
                <i
                  class={hueOf(p.name)}
                  style={{ width: `${(100 * p.tokens) / Math.max(size(), sum())}%` }}
                />
              )}
            </For>
            <Show when={buffer()}>
              <i class="buffer" style={{ width: `${(100 * buffer()) / size()}%` }} />
            </Show>
          </Show>
        </div>
      </Show>
      <Show when={can(props.s, "compact")}>
        <div class="context-line">
          <span class="grow">Compact at</span>
          <Select
            quiet
            label="Compact a session when it is this full"
            off={locked().includes(COMPACT_AT)}
            value={String(ours())}
            options={steps().map((n) => ({
              value: String(n),
              label: n ? `${n} %` : "Auto",
              about: n ? undefined : "The agent decides",
            }))}
            onChange={(v) => void setAt(v)}
          />
        </div>
      </Show>
      <Show when={says()}>
        <p class="context-says num">{says()}</p>
      </Show>
      <Show when={parts().length}>
        <ul class="fills" aria-label="In the session now">
          <For each={parts()}>{(r) => <FillRow r={r} size={size() || sum()} />}</For>
        </ul>
        <Show when={size()}>
          <ul class="fills" aria-label="Not used">
            <Show when={buffer()}>
              <li class="fills-row" title="The agent keeps it to write the summary">
                <i class="fill-sign buffer" aria-hidden="true" />
                <span class="truncate">Kept for compacting</span>
                <span class="num">{exact(buffer())}</span>
                <span class="num fill-share">{share(buffer(), size())}</span>
              </li>
            </Show>
            <li class="fills-row">
              <i class="fill-sign free" aria-hidden="true" />
              <span class="truncate">Free</span>
              <span class="num">{exact(free())}</span>
              <span class="num fill-share">{share(free(), size())}</span>
            </li>
          </ul>
        </Show>
        <Show when={told()?.waiting.length}>
          <p
            class="fills-head"
            title="The agent knows their names and reads one when it needs it. They take no room now"
          >
            Available, not loaded
          </p>
          <ul class="fills" aria-label="Available, not loaded">
            <For each={told()?.waiting}>{(r) => <FillRow r={r} size={0} waits />}</For>
          </ul>
        </Show>
        <For each={told()?.more}>
          {(g) => (
            <details class="fills-more">
              <summary class="fills-row">
                <i class="fill-sign waits" aria-hidden="true" />
                <span class="truncate">
                  {g.title || "More"}
                  <span class="fill-count num">{g.parts.length}</span>
                  <Icon name="chevron" size={11} class="fills-open" />
                </span>
              </summary>
              <PlainRows parts={g.parts} />
            </details>
          )}
        </For>
      </Show>
      <Show when={props.s.fills?.text}>
        {(t) => <pre class="fills-text selectable">{t()}</pre>}
      </Show>
      <Show when={asks() && !props.s.fills}>
        <p class="context-says">Asking the agent what fills it</p>
      </Show>
      <Show when={props.s.turns > 0 && (can(props.s, "context") || can(props.s, "compact"))}>
        <p class="fills-deeds">
          <Show when={can(props.s, "compact")}>
            <button
              type="button"
              class="btn ghost sm"
              title="The agent puts what was said into a summary and goes on from it"
              disabled={props.s.running || asks()}
              onClick={() => void compact(props.s.chat)}
            >
              Compact now
            </button>
          </Show>
          <Show when={can(props.s, "context") && !asks()}>
            <button
              type="button"
              class="btn ghost sm"
              title="Asks the agent. Its answer stays in the conversation, about 1 k tokens"
              disabled={props.s.running}
              onClick={() => void look()}
            >
              {props.s.fills ? "Count again" : "What fills it"}
            </button>
          </Show>
        </p>
      </Show>
    </div>
  );
}
/** How full the agent's memory of the session is, as a ring; more on a click. */
export function Memory(props: { s: Session }) {
  let button!: HTMLButtonElement;
  const [open, setOpen] = createSignal(false);
  const full = () => {
    const u = props.s.usage;
    return u?.used !== undefined && u.size ? Math.min(100, (u.used / u.size) * 100) : null;
  };
  const cost = () => {
    const c = props.s.usage?.cost;
    if (!c?.amount) return "";
    const currency = c.currency ?? "USD";
    return c.amount.toLocaleString([], { style: "currency", currency });
  };
  return (
    <Show when={full() !== null}>
      <button
        type="button"
        class="pick memory"
        ref={button}
        classList={{ low: (full() ?? 0) >= 80 }}
        title="How full its memory of this session is"
        aria-label={`Its memory is ${Math.round(full() ?? 0)} % full`}
        aria-haspopup="dialog"
        onClick={() => setOpen(true)}
      >
        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
          <circle cx="7" cy="7" r="5.5" />
          <circle
            class="is"
            cx="7"
            cy="7"
            r="5.5"
            stroke-dasharray={`${(ROUND * (full() ?? 0)) / 100} ${ROUND}`}
          />
        </svg>
        <span class="num">{Math.round(full() ?? 0)} %</span>
      </button>
      <Show when={open()}>
        <Popover label="Context" at={button} width={360} close={() => setOpen(false)}>
          <section class="context-pop">
            <h3>Context</h3>
            <ContextOf s={props.s} />
            <Show when={cost()}>
              <p class="context-says num">Worth {cost()} so far, by the agent's own count</p>
            </Show>
          </section>
        </Popover>
      </Show>
    </Show>
  );
}
