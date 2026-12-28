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
import { call } from "../core/rpc";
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
    return all().filter((v) => words.every((w) => v.name.toLowerCase().includes(w)));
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

const thousands = (n: number) =>
  n >= 1e6
    ? `${(n / 1e6).toFixed(n % 1e6 ? 1 : 0)} M`
    : n >= 1000
      ? `${Math.round(n / 1000)} k`
      : `${n}`;
const ROUND = 2 * Math.PI * 5.5;
const can = (s: Session, name: string) => s.commands.some((c) => c.name === name);
/** The setting for it, in percent; read when somebody looks. */
const [ours, setOurs] = createSignal(0);
/** When it compacts by itself, as far as that is known. */
const byItself = (s: Session, limit?: number) => {
  const u = s.usage;
  if (!u?.size || u.used === undefined) return "";
  const marks = [ours() > 0 ? (u.size * ours()) / 100 : 0, limit ?? 0].filter((n) => n > 0);
  if (!marks.length) return "";
  const at = Math.min(...marks);
  const left = at - u.used;
  return left > 0
    ? `Compacts by itself at ${thousands(at)}, ${thousands(left)} left`
    : "It compacts by itself soon";
};
/** What was asked without a click, so that a refusal is not asked again and again. */
const tried = new Set<string>();

function FilledRows(props: { rows: Filled[]; most: number; label: string }) {
  return (
    <ul class="fills" aria-label={props.label}>
      <For each={props.rows}>
        {(r) => {
          const line = () => (
            <>
              <span class="truncate">
                {r.name}
                <Show when={r.of.length}>
                  {" "}
                  <span class="num">{r.of.length}</span>
                  <Icon name="chevron" size={11} class="fills-open" />
                </Show>
              </span>
              <Show when={props.most} fallback={<span />}>
                <i aria-hidden="true">
                  <i style={{ width: `${(100 * r.tokens) / props.most}%` }} />
                </i>
              </Show>
              <span class="num">{thousands(r.tokens)}</span>
            </>
          );
          return (
            <Show when={r.of.length} fallback={<li class="fills-row">{line()}</li>}>
              <li>
                <details class="fills-more">
                  <summary class="fills-row">{line()}</summary>
                  <PlainRows parts={r.of} />
                </details>
              </li>
            </Show>
          );
        }}
      </For>
    </ul>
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
            <span class="num">{thousands(p.tokens)}</span>
          </li>
        )}
      </For>
    </ul>
  );
}

/** Room again, and what takes it: only what this agent can do. */
export function MemoryDeeds(props: { s: Session }) {
  const [asks, setAsks] = createSignal(false);
  onMount(() => {
    void call<{ value: unknown }>("settings.get", { key: "ai.sessions.compact_at" })
      .then((r) => setOurs(Number(r?.value ?? 0) || 0))
      .catch(() => {});
  });
  const told = createMemo(() =>
    props.s.fills ? sorted(props.s.fills, props.s.usage?.used) : undefined,
  );
  const most = () => Math.max(1, ...(told()?.inside ?? []).map((p) => p.tokens));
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
    <>
      <Show when={byItself(props.s, told()?.limit)}>{(t) => <p class="num">{t()}</p>}</Show>
      <Show when={told()?.inside.length ? told() : undefined}>
        {(t) => (
          <>
            <p class="fills-head">In the session now</p>
            <FilledRows rows={t().inside} most={most()} label="In the session now" />
            <Show when={t().waiting.length}>
              <p
                class="fills-head"
                title="The agent knows their names and reads one when it needs it"
              >
                Available, not loaded
              </p>
              <FilledRows rows={t().waiting} most={0} label="Available, not loaded" />
            </Show>
            <For each={t().more}>
              {(g) => (
                <details class="fills-more">
                  <summary>
                    {g.title || "More"} <span class="num">{g.parts.length}</span>
                  </summary>
                  <PlainRows parts={g.parts} />
                </details>
              )}
            </For>
          </>
        )}
      </Show>
      <Show when={props.s.fills?.text}>
        {(t) => <pre class="fills-text selectable">{t()}</pre>}
      </Show>
      <Show when={asks() && !props.s.fills}>
        <p class="num">Asking the agent what fills it</p>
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
    </>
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
        <Popover label="Its memory" at={button} width={270} close={() => setOpen(false)}>
          <section class="plan">
            <header>
              <span class="strong grow">Memory of this session</span>
              <span class="num fg2">{Math.round(full() ?? 0)} %</span>
            </header>
            <i class={`plan-bar ${(full() ?? 0) >= 80 ? "low" : ""}`} aria-hidden="true">
              <i style={{ width: `${full()}%` }} />
            </i>
            <p class="num">
              {thousands(props.s.usage?.used ?? 0)} of {thousands(props.s.usage?.size ?? 0)} tokens
            </p>
            <MemoryDeeds s={props.s} />
            <Show when={cost()}>
              <p class="num">Worth {cost()} so far, by the agent's own count</p>
            </Show>
          </section>
        </Popover>
      </Show>
    </Show>
  );
}
