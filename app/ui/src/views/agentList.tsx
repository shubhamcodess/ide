/** All sessions as a list: who asks, who works, and the others by day (ADR-0096). */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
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
  setListOver,
  stop,
  trouble,
  watching,
} from "../core/agents";
import { fits, groupsOf, type Session, stateWord } from "../core/agentText";
import { ago } from "../core/estate";
import { openContextMenu } from "../core/menu";
import { say } from "../core/places";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";

/** Old sessions come in portions. */
const FIRST = 60;

function sessionMenu(s: Session, x: number, y: number, back?: HTMLElement) {
  openContextMenu(
    x,
    y,
    [
      { label: "Rename…", icon: "edit", run: () => rename(s) },
      {
        label: "Stop",
        icon: "stop",
        disabled: !s.running,
        reason: "It is not working",
        run: () => void stop(s.chat),
      },
      "-",
      { label: "Delete…", icon: "trash", danger: true, run: () => void remove(s) },
    ],
    { back },
  );
}

/** How a session stands, as one small sign. */
export function StateSign(props: { s: Session }) {
  return (
    <Show
      when={props.s.state === "works" && !props.s.note}
      fallback={
        <i
          class={`state-dot ${props.s.note ? "failed" : props.s.state}`}
          classList={{ news: props.s.files.length > 0 }}
          aria-hidden="true"
        />
      }
    >
      <span class="busy-ring" aria-hidden="true" />
    </Show>
  );
}

const lastOf = (path: string) => path.split(/[\\/]/).pop() ?? path;

export function Sessions(props: { top?: JSX.Element }) {
  let field: HTMLInputElement | undefined;
  let box: HTMLElement | undefined;
  const [query, setQuery] = createSignal("");
  const [everywhere, setEverywhere] = createSignal(false);
  const [most, setMost] = createSignal(FIRST);
  const [now, setNow] = createSignal(Date.now());
  onMount(() => {
    const stopLooking = watching();
    void loadAccounts().catch(() => undefined);
    const tick = window.setInterval(() => {
      if (document.visibilityState === "visible") setNow(Date.now());
    }, 20_000);
    onCleanup(() => {
      stopLooking();
      clearInterval(tick);
    });
  });
  createEffect(
    on(searchTick, (n, before) => {
      // Asked for before this was drawn counts too, an old wish does not.
      if (n && n !== before)
        requestAnimationFrame(() => {
          field?.focus();
          field?.select();
        });
    }),
  );
  const list = createMemo(() => {
    const q = query().trim();
    return sessions().filter(
      (s) => (everywhere() || isHere(s)) && (!q || fits(s, q, nameOf(s.agent))),
    );
  });
  const groups = createMemo(() => groupsOf(list(), now()));
  /** In the order they are drawn. */
  const drawn = createMemo(() => groups().flatMap((g) => g.list));
  const shown = createMemo(() => {
    let left = most();
    return groups()
      .map((g) => {
        const part = g.list.slice(0, Math.max(0, left));
        left -= part.length;
        return { title: g.title, list: part };
      })
      .filter((g) => g.list.length);
  });
  const elsewhere = () => sessions().some((s) => !isHere(s));
  const keys = (e: KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const all = drawn();
    const at = all.findIndex((s) => s.chat === chosen());
    const to = all[Math.max(0, Math.min(all.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))];
    if (!to) return;
    e.preventDefault();
    select(to.chat);
    queueMicrotask(() =>
      box?.querySelector<HTMLElement>(`.session[data-chat="${to.chat}"]`)?.focus(),
    );
  };
  return (
    <section class="sessions" aria-label="Sessions" ref={box}>
      {props.top}
      <div class="sessions-head">
        <div class="sessions-find">
          <Icon name="search" size={13} />
          <input
            ref={field}
            type="search"
            placeholder="Search sessions"
            aria-label="Search sessions"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.stopPropagation();
                if (query()) setQuery("");
                else setListOver(false);
              } else keys(e);
            }}
          />
          <Show when={elsewhere()}>
            <button
              type="button"
              class="find-toggle"
              classList={{ on: everywhere() }}
              aria-pressed={everywhere()}
              title="Sessions of other folders as well"
              onClick={() => setEverywhere(!everywhere())}
            >
              All
            </button>
          </Show>
        </div>
        <button type="button" class="btn sessions-new" onClick={newSession}>
          <Icon name="plus" size={13} /> New
        </button>
      </div>
      <div class="sessions-list" role="listbox" aria-label="Sessions" tabIndex={-1}>
        <Rows
          each={shown()}
          by={(g) => g.title}
          fallback={
            <p class="sessions-none">
              {trouble() || (query() ? "No session has these words." : "No sessions here yet.")}
            </p>
          }
        >
          {(g) => (
            // biome-ignore lint/a11y/useSemanticElements: a fieldset cannot be inside a list box
            <div role="group" aria-label={g().title}>
              <div class="sessions-day" aria-hidden="true">
                {g().title}
              </div>
              <Rows each={g().list} by={(s) => s.chat}>
                {(s) => <Row s={s()} now={now()} move={keys} />}
              </Rows>
            </div>
          )}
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

function Row(props: { s: Session; now: number; move: (e: KeyboardEvent) => void }) {
  const s = () => props.s;
  const on_ = () => chosen() === s().chat;
  return (
    <div
      class="session"
      classList={{ on: on_(), news: s().state === "asks" || s().files.length > 0 }}
      role="option"
      aria-selected={on_()}
      data-chat={s().chat}
      data-state={s().state}
      tabIndex={on_() ? 0 : -1}
      title={s().error ?? undefined}
      onClick={() => select(s().chat)}
      onKeyDown={(e) => {
        if (e.key === "Enter") select(s().chat);
        else props.move(e);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        sessionMenu(s(), e.clientX, e.clientY, e.currentTarget);
      }}
    >
      <span class="session-sign">
        <StateSign s={s()} />
      </span>
      <span class="session-title truncate">{s().title || "New session"}</span>
      <span class="session-time num">{s().running ? "" : ago(s().used / 1000, props.now)}</span>
      <span class="session-about truncate">
        <span class="session-state">{stateWord(s())}</span>
        <span>{nameOf(s().agent)}</span>
        <Show when={s().files.length}>
          <span>{say(s().files.length, "file")} changed</span>
        </Show>
        <Show when={!isHere(s())}>
          <span>{lastOf(s().root)}</span>
        </Show>
      </span>
      <button
        type="button"
        class="icon-btn session-more"
        title="More"
        aria-label={`More for ${s().title || "New session"}`}
        tabIndex={-1}
        onClick={(e) => {
          e.stopPropagation();
          const r = e.currentTarget.getBoundingClientRect();
          sessionMenu(s(), r.left, r.bottom + 3, e.currentTarget);
        }}
      >
        <Icon name="more" size={14} />
      </button>
    </div>
  );
}

/** The latest few, where there is nothing else to see. */
export function Recent() {
  const list = createMemo(() => sessions().filter(isHere).slice(0, 5));
  return (
    <Show when={list().length}>
      <div class="recent">
        <div class="recent-head">
          <span class="grow">Recent sessions</span>
          <button type="button" class="btn ghost sm" onClick={() => setListOver(true)}>
            All
          </button>
        </div>
        <For each={list()}>
          {(s) => (
            <button type="button" class="recent-row" onClick={() => select(s.chat)}>
              <span class="session-sign">
                <StateSign s={s} />
              </span>
              <span class="grow truncate">{s.title || "New session"}</span>
              <span class="meta num">{ago(s.used / 1000)}</span>
            </button>
          )}
        </For>
      </div>
    </Show>
  );
}
