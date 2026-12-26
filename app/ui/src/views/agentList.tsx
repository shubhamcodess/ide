/** All sessions as a list: who asks, who works, and the others by day (ADR-0096). */
import {
  createEffect,
  createMemo,
  createSignal,
  type JSX,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { awake, saveAwake } from "../core/agentPrefs";
import {
  by,
  chosen,
  current,
  details,
  draftOf,
  fold,
  folderHere,
  inList,
  isHere,
  isShut,
  loadAccounts,
  nameOf,
  newSession,
  pin,
  pinned,
  remove,
  rename,
  searchTick,
  select,
  sessions,
  setBy,
  setDetails,
  setListOver,
  stop,
  trouble,
  watching,
} from "../core/agents";
import {
  fits,
  projectsOf,
  rootsOf,
  type Session,
  sayProjects,
  shortAgo,
  stateWord,
} from "../core/agentText";
import { openSettings, runCommand } from "../core/commands";
import { ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { say, tidy } from "../core/places";
import { locked } from "../core/prefs";
import { call } from "../core/rpc";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { Rows } from "../kit/Rows";

/** Old sessions come in portions. */
const FIRST = 60;

function sessionMenu(s: Session, x: number, y: number, back?: HTMLElement) {
  openContextMenu(
    x,
    y,
    [
      {
        label: pinned().includes(s.chat) ? "Do not pin it" : "Pin it to the top",
        icon: "pin",
        run: () => pin(s.chat, !pinned().includes(s.chat)),
      },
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
  const groups = createMemo(() => inList(list(), now()));
  /** While one searches, nothing is folded. */
  const closed = (title: string) => !query().trim() && isShut(title);
  /** In the order they are drawn. */
  const drawn = createMemo(() => groups().flatMap((g) => (closed(g.title) ? [] : g.list)));
  const shown = createMemo(() => {
    let left = most();
    return groups()
      .map((g) => {
        const part = closed(g.title) ? [] : g.list.slice(0, Math.max(0, left));
        left -= part.length;
        return { title: g.title, count: g.list.length, open: !closed(g.title), list: part };
      })
      .filter((g) => g.list.length || !g.open);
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
      <button
        type="button"
        class="rail-row"
        classList={{ on: !chosen() }}
        aria-current={!chosen() ? "page" : undefined}
        title="Begin one, and see all that are at work"
        onClick={newSession}
      >
        <Icon name="plus" size={15} />
        <span class="grow">New session</span>
        <Keys command="agents.new" />
      </button>
      <div class="sessions-find">
        <Icon name="search" size={14} />
        <input
          ref={field}
          type="search"
          placeholder="Search"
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
        <button
          type="button"
          class="icon-btn"
          classList={{ on: everywhere() }}
          title="How the list is put together"
          aria-label="How the list is put together"
          aria-haspopup="menu"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            openContextMenu(
              r.left,
              r.bottom + 3,
              [
                { label: "Put together", heading: true },
                { label: "By day", checked: by() === "day", run: () => setBy("day") },
                { label: "By project", checked: by() === "project", run: () => setBy("project") },
                { label: "By agent", checked: by() === "agent", run: () => setBy("agent") },
                "-",
                {
                  label: "Details under the title",
                  checked: details(),
                  run: () => setDetails(!details()),
                },
                {
                  label: "Sessions of other folders as well",
                  checked: everywhere(),
                  disabled: !elsewhere(),
                  reason: "There are none",
                  run: () => setEverywhere(!everywhere()),
                },
              ],
              { back: e.currentTarget },
            );
          }}
        >
          <Icon name="filter" size={14} />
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
              <button
                type="button"
                class="sessions-group"
                aria-expanded={g().open}
                tabIndex={-1}
                onClick={() => fold(g().title, g().open)}
              >
                <Icon name="chevron" size={12} class={g().open ? "" : "turn-right"} />
                <span class="truncate">{g().title}</span>
                <span class="num">{g().count}</span>
              </button>
              <Rows each={g().list} by={(s) => s.chat}>
                {(s) => <Row s={s()} now={now()} move={keys} />}
              </Rows>
            </div>
          )}
        </Rows>
        <Show when={drawn().length > most()}>
          <button type="button" class="btn ghost sm" onClick={() => setMost(most() + 100)}>
            {drawn().length - most()} older ones
          </button>
        </Show>
      </div>
      <Foot />
    </section>
  );
}

const LEVEL: Record<string, string> = {
  org: "of the organisation",
  workspace: "of all projects here",
  repo: "of the project",
};
/** What every agent here works with. */
function Foot() {
  const instructions = async (el: HTMLElement) => {
    const s = current();
    const d = draftOf("");
    const first = d.root ?? folderHere();
    const roots = s ? rootsOf(s) : [first, ...(d.also ?? [])];
    const all = await Promise.all(
      roots.map((repo) =>
        call<{ sources: { level: string; path: string | null }[] }>("ai.instructions", {
          repo: repo || undefined,
          workspace: ws()?.root,
        }).catch(() => ({ sources: [] })),
      ),
    );
    const files = all
      .flatMap((r) => r.sources)
      .flatMap((x) => (x.path ? [{ ...x, path: x.path }] : []))
      .filter((x, i, list) => list.findIndex((y) => y.path === x.path) === i);
    const items: MenuEntry[] = files.map((f) => {
      const at = relative(f.path);
      return {
        label: f.path.split(/[\\/]/).pop() ?? f.path,
        about: `${tidy(f.path)}, ${LEVEL[f.level] ?? f.level}`,
        disabled: !at,
        reason: "It is not in the open folder",
        run: () => at && goTo(at.root, at.path, 1),
      };
    });
    const b = el.getBoundingClientRect();
    openContextMenu(
      b.left,
      b.bottom,
      [
        { label: "Given to the agents of this session", heading: true },
        ...(items.length
          ? items
          : [{ label: "No instruction file yet", disabled: true, reason: "AGENTS.md is one" }]),
      ],
      { above: b.top - 3, back: el },
    );
  };
  return (
    <div class="rail-foot">
      <button
        type="button"
        class="icon-btn"
        title="Accounts and rules"
        aria-label="Accounts and rules"
        onClick={() => openSettings("Agents")}
      >
        <Icon name="user" size={15} />
      </button>
      <button
        type="button"
        class="icon-btn"
        title="Instructions given to the agents"
        aria-label="Instructions given to the agents"
        aria-haspopup="menu"
        onClick={(e) => void instructions(e.currentTarget)}
      >
        <Icon name="page" size={15} />
      </button>
      <button
        type="button"
        class="icon-btn"
        title="What they did"
        aria-label="What they did"
        onClick={() => runCommand("agents.activity")}
      >
        <Icon name="activity" size={15} />
      </button>
      <span class="grow" />
      <button
        type="button"
        class="icon-btn"
        classList={{ on: awake() }}
        aria-pressed={awake()}
        disabled={locked().includes("ai.sessions.awake")}
        title={
          awake()
            ? "The computer stays awake while an agent works. Press to let it sleep."
            : "Keep the computer awake while an agent works"
        }
        aria-label="Keep the computer awake while an agent works"
        onClick={() => void saveAwake(!awake())}
      >
        <Icon name="awake" size={15} />
      </button>
    </div>
  );
}

function Row(props: { s: Session; now: number; move: (e: KeyboardEvent) => void }) {
  const s = () => props.s;
  const on_ = () => chosen() === s().chat;
  return (
    <div
      class="session"
      classList={{ on: on_(), tall: details(), news: s().state === "asks" || s().files.length > 0 }}
      role="option"
      aria-selected={on_()}
      data-chat={s().chat}
      data-state={s().state}
      tabIndex={on_() ? 0 : -1}
      title={
        s().error ??
        [s().title, `${sayProjects(projectsOf(s()))}, ${nameOf(s().agent)}`, stateWord(s())].join(
          "\n",
        )
      }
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
      <span class="session-time num">
        {s().state === "asks" ? "asks you" : s().running ? "" : shortAgo(s().used, props.now)}
      </span>
      <Show when={details()}>
        <span class="session-about truncate">
          <span class="session-state">{stateWord(s())}</span>
          <span>{sayProjects(projectsOf(s()))}</span>
          <span>{nameOf(s().agent)}</span>
          <Show when={s().files.length}>
            <span>{say(s().files.length, "file")} changed</span>
          </Show>
        </span>
      </Show>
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
