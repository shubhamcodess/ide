/** Agents in the status line: who works, who asks, and what is used of the plans. */
import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { agentPrefs } from "../core/agentPrefs";
import {
  type Account,
  accountFor,
  accounts,
  current,
  draftOf,
  folderHere,
  loadAccounts,
  look,
  openSession,
  ready,
  sessions,
} from "../core/agents";
import { projectsOf, sayProjects, titleOf } from "../core/agentText";
import {
  anewAt,
  asking,
  isOld,
  levelOf,
  type Meter,
  readUsage,
  sayWhen,
  silent,
  tightest,
  type Usage,
  used,
} from "../core/agentUsage";
import { openContextMenu } from "../core/menu";
import { costs, sayNumber } from "../core/ownText";
import { Icon } from "../kit/icons";
import { Popover } from "../kit/Popover";
import { AgentMark, UsageMark } from "./agentMark";
import "./agents.css";

export function AgentStatus() {
  const [now, setNow] = createSignal(Date.now());
  onMount(() => {
    look();
    void loadAccounts().catch(() => undefined);
    const t = setInterval(() => setNow(Date.now()), 30_000);
    onCleanup(() => clearInterval(t));
  });
  return (
    <>
      <Working />
      <Show when={agentPrefs().usage}>
        <Left now={now()} />
      </Show>
    </>
  );
}

/** A click goes to the one there is, or lets one choose. */
function Working() {
  const asks = () => sessions().filter((s) => s.state === "asks");
  const works = () => sessions().filter((s) => s.running && s.state !== "asks");
  const says = () =>
    [
      asks().length && (asks().length === 1 ? "An agent asks you" : `${asks().length} ask you`),
      works().length && `${works().length} at work`,
    ]
      .filter(Boolean)
      .join(", ");
  const go = (el: HTMLElement) => {
    const all = [...asks(), ...works()];
    const [one] = all;
    if (one && all.length === 1) return openSession(one.chat);
    const r = el.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom,
      all.map((s) => ({
        label: titleOf(s),
        sign: () => <AgentMark agent={s.agent} />,
        about: `${sayProjects(projectsOf(s))}, ${s.state === "asks" ? "asks you" : "at work"}`,
        run: () => openSession(s.chat),
      })),
      { above: r.top - 4, back: el },
    );
  };
  return (
    <Show when={says()}>
      <button
        type="button"
        class="st st-btn"
        classList={{ "s-warn": asks().length > 0 }}
        title="Go to the session"
        onClick={(e) => go(e.currentTarget)}
      >
        <Show when={!asks().length} fallback={<Icon name="agent" size={13} />}>
          <span class="busy-ring" aria-hidden="true" />
        </Show>
        {says()}
      </button>
    </Show>
  );
}

const shortName = (a: Account) => a.name.replace(/ Code\b/, "");

function Left(props: { now: number }) {
  let button!: HTMLButtonElement;
  const [open, setOpen] = createSignal(false);
  const list = () => (accounts() ?? []).filter(ready);
  /** The account one works with now, else the one that is nearest its end. */
  const front = () => {
    const id = current()?.agent ?? draftOf("").agent ?? accountFor(folderHere())?.id;
    const mine = list().find((a) => a.id === id);
    if (mine) return mine;
    const by = (a: Account) => tightest(used()[a.id], props.now)?.percent ?? -1;
    return list().reduce<Account | undefined>((a, b) => (a && by(a) >= by(b) ? a : b), undefined);
  };
  const meter = () => {
    const a = front();
    return a && tightest(used()[a.id], props.now);
  };
  const says = () => {
    const m = meter();
    const of = front()?.name ?? "";
    return m
      ? `${of}: ${Math.round(m.percent ?? 0)} % of the ${m.label ?? "plan"} is used`
      : `What is used of ${of}`;
  };
  return (
    <Show when={front()}>
      {(a) => (
        <>
          <button
            type="button"
            class="st st-btn plan-left"
            ref={button}
            aria-haspopup="dialog"
            aria-expanded={open()}
            title={says()}
            aria-label={says()}
            onClick={() => {
              setOpen(true);
              for (const x of list()) void readUsage(x.id, true);
            }}
          >
            <UsageMark agent={a().id} percent={meter()?.percent} />
          </button>
          <Show when={open()}>
            <Popover
              label="What is used of your plans"
              at={button}
              width={440}
              close={() => setOpen(false)}
            >
              <Plans list={list()} first={a().id} now={props.now} />
            </Popover>
          </Show>
        </>
      )}
    </Show>
  );
}

function Bar(props: { percent: number }) {
  return (
    <i class={`plan-bar ${levelOf(props.percent)}`} aria-hidden="true">
      <i style={{ width: `${Math.min(100, props.percent)}%` }} />
    </i>
  );
}

/** One account at a time, each behind its tab. */
function Plans(props: { list: Account[]; first: string; now: number }) {
  const [at, setAt] = createSignal(props.first);
  const now = () => props.list.find((a) => a.id === at()) ?? props.list[0];
  const step = (e: KeyboardEvent & { currentTarget: HTMLElement }) => {
    const by = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!by) return;
    e.preventDefault();
    const i = props.list.findIndex((a) => a.id === now()?.id);
    const next = props.list[(i + by + props.list.length) % props.list.length];
    if (!next) return;
    setAt(next.id);
    e.currentTarget.querySelector<HTMLElement>(`[data-account="${next.id}"]`)?.focus();
  };
  return (
    <>
      <Show when={props.list.length > 1}>
        <div
          class="plan-tabs"
          ref={(el) =>
            requestAnimationFrame(() =>
              el.querySelector("[aria-selected=true]")?.scrollIntoView({ inline: "nearest" }),
            )
          }
          role="tablist"
          aria-label="Accounts"
          tabIndex={-1}
          onKeyDown={step}
        >
          <For each={props.list}>
            {(a) => {
              const most = () => tightest(used()[a.id], props.now)?.percent;
              return (
                <button
                  type="button"
                  role="tab"
                  data-account={a.id}
                  aria-selected={a.id === now()?.id}
                  tabIndex={a.id === now()?.id ? 0 : -1}
                  title={a.name}
                  onClick={() => setAt(a.id)}
                >
                  <AgentMark agent={a.id} size={14} />
                  <span class="truncate">{shortName(a)}</span>
                  <Show when={most() !== undefined && most() !== null}>
                    <span class={`num plan-most ${levelOf(most() ?? 0)}`}>
                      {Math.round(most() ?? 0)} %
                    </span>
                  </Show>
                </button>
              );
            }}
          </For>
        </div>
      </Show>
      <Show when={now()}>{(a) => <Plan a={a()} u={used()[a().id]} now={props.now} />}</Show>
    </>
  );
}

function Plan(props: { a: Account; u?: Usage; now: number }) {
  const meters = () => (props.u?.pools ?? []).flatMap((p) => p.meters);
  const busy = () => asking().includes(props.a.id);
  return (
    <section class="plan" aria-label={props.a.name}>
      <header>
        <span class="strong grow truncate">{props.a.name}</span>
        <Show when={busy() && !meters().length} fallback={<Read u={props.u} now={props.now} />}>
          <span class="busy-ring" role="status" aria-label="Asking" />
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="Read it again"
          aria-label="Read it again"
          disabled={busy()}
          onClick={() => void readUsage(props.a.id, true)}
        >
          <Icon name="reload" size={13} />
        </button>
      </header>
      <For each={meters()}>{(m) => <Line m={m} now={props.now} />}</For>
      <Show when={props.u?.own && costs(props.u.today, props.u.price)}>
        {(c) => <p class="num">{c()} today, by the price you typed in.</p>}
      </Show>
      <Show when={!meters().length && !busy()}>
        <p>
          {silent()[props.a.id] ||
            (props.u && !props.u.says
              ? "Its program does not tell what is used."
              : props.u
                ? "It names no limit for this account."
                : "Not read yet.")}
        </p>
      </Show>
    </section>
  );
}
const Read = (props: { u?: Usage; now: number }) => (
  <Show when={props.u}>{(u) => <span class="meta num">{sayWhen(u().at, props.now)}</span>}</Show>
);
function Line(props: { m: Meter; now: number }) {
  const old = () => isOld(props.m, props.now);
  const at = () => anewAt(props.m);
  const says = () => {
    if (props.m.unlimited) return "no limit";
    if (old()) return "has reset";
    if (props.m.percent === null && typeof props.m.used === "number")
      return `${sayNumber(props.m.used)}, no limit`;
    if (props.m.percent === null) return "not told";
    const of = props.m.limit
      ? `${sayNumber(props.m.used ?? 0)} of ${sayNumber(props.m.limit)}, `
      : "";
    return `${of}${Math.round(props.m.percent)} %`;
  };
  return (
    <div class="plan-line">
      <span class="truncate">{props.m.label ?? "Limit"}</span>
      <span class="num fg2">{says()}</span>
      <Show when={!props.m.unlimited && props.m.percent !== null && !old()}>
        <Bar percent={props.m.percent ?? 0} />
      </Show>
      <Show when={!old() && at()}>
        {(t) => <span class="meta num">Resets {sayWhen(t(), props.now)}</span>}
      </Show>
    </div>
  );
}
