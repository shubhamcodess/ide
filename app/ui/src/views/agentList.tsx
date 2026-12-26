/** All sessions as a list: who asks, who works, and the others by day (ADR-0096). */
import {
  createEffect,
  createMemo,
  createSignal,
  type JSX,
  Match,
  on,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import { awake, saveAwake } from "../core/agentPrefs";
import {
  by,
  chosen,
  current,
  dense,
  details,
  draftOf,
  endGroup,
  fold,
  folderHere,
  groupsIn,
  inList,
  isHere,
  isShut,
  loadAccounts,
  moveTo,
  nameOf,
  newGroup,
  newSession,
  openBeside,
  panes,
  pin,
  pinned,
  remove,
  rename,
  renameGroup,
  searchTick,
  select,
  session,
  sessions,
  setBy,
  setDense,
  setDetails,
  setListOver,
  stop,
  trouble,
  watching,
} from "../core/agents";
import {
  fits,
  type Group,
  projectsOf,
  rootsOf,
  type Session,
  sayProjects,
  shortAgo,
  stateWord,
  titleOf,
  upIn,
} from "../core/agentText";
import { openSettings, runCommand } from "../core/commands";
import { dragFrom, dropTarget } from "../core/drag";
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
import { AgentMark } from "./agentMark";

/** Old sessions come in portions. */
const FIRST = 60;

/** The person's own groups of the project a session is in. */
function groupItems(s: Session): MenuEntry[] {
  return [
    ...groupsIn(s.root).map((g) => ({
      label: g,
      checked: s.group === g,
      run: () => void moveTo(s, s.group === g ? null : g),
    })),
    "-",
    { label: "New group…", run: () => newGroup(s) },
    ...(s.group ? [{ label: "Take it out", run: () => void moveTo(s, null) }] : []),
  ];
}
function sessionMenu(s: Session, x: number, y: number, back?: HTMLElement) {
  const from = s.parent ? session(s.parent) : undefined;
  openContextMenu(
    x,
    y,
    [
      {
        label: "Open beside",
        icon: "split",
        disabled: panes().includes(s.chat),
        reason: "It is open",
        run: () => openBeside(s.chat),
      },
      ...(from
        ? [{ label: "Go to the one it came from", run: () => select(from.chat) } as MenuEntry]
        : []),
      "-",
      {
        label: pinned().includes(s.chat) ? "Do not pin it" : "Pin it to the top",
        icon: "pin",
        run: () => pin(s.chat, !pinned().includes(s.chat)),
      },
      { label: "Group", icon: "folder", items: groupItems(s) },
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

interface Line {
  s: Session;
  /** How many it hangs below. */
  deep: number;
  kids: number;
}
interface Part extends Group {
  count: number;
  open: boolean;
  /** The person's own groups in it, before its rows. */
  inside: Part[];
  rows: Line[];
}
/** What hangs on a session folds by itself. */
const kidsOf = (chat: string) => `kids ${chat}`;

/** The title of a group; one the person made can be named anew and be taken apart. */
function Head(props: { g: Part }) {
  const menu = (x: number, y: number, back: HTMLElement) => {
    const own = props.g.own;
    if (!own) return;
    openContextMenu(
      x,
      y,
      [
        { label: "Rename the group…", icon: "edit", run: () => renameGroup(own) },
        {
          label: "Take the group apart",
          about: "Its sessions stay",
          icon: "close",
          run: () => void endGroup(own),
        },
      ],
      { back },
    );
  };
  return (
    <div class="sessions-head">
      <button
        type="button"
        class="sessions-group"
        aria-expanded={props.g.open}
        tabIndex={-1}
        onClick={() => fold(props.g.key, props.g.open)}
        onContextMenu={(e) => {
          if (!props.g.own) return;
          e.preventDefault();
          menu(e.clientX, e.clientY, e.currentTarget);
        }}
      >
        <Icon name="chevron" size={12} class={props.g.open ? "" : "turn-right"} />
        <Show when={props.g.own}>
          <Icon name="folder" size={14} />
        </Show>
        <span class="truncate">{props.g.title}</span>
        <span class="num">{props.g.count}</span>
      </button>
      <Show when={props.g.own}>
        <button
          type="button"
          class="icon-btn session-more"
          title="More"
          aria-label={`More for the group ${props.g.title}`}
          aria-haspopup="menu"
          tabIndex={-1}
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            menu(r.left, r.bottom + 3, e.currentTarget);
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </Show>
    </div>
  );
}

/** A group with those inside it, and its sessions. A session can be dropped on it. */
function Section(props: { g: Part; now: number; move: (e: KeyboardEvent) => void }) {
  const own = () => props.g.own;
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset cannot be inside a list box
    <div
      role="group"
      aria-label={props.g.title}
      classList={{ inside: !!props.g.under }}
      ref={(el) =>
        onCleanup(
          dropTarget(el, {
            kind: "session",
            hint: (d) => {
              const s = session(d.path);
              const to = own()?.name;
              if (!s || (s.group ?? undefined) === to) return null;
              if (to && own()?.root !== s.root) return null;
              return to ? `Put it into ${to}` : "Take it out of its group";
            },
            drop: (d) => {
              const s = session(d.path);
              if (s) void moveTo(s, own()?.name ?? null);
            },
          }),
        )
      }
    >
      <Head g={props.g} />
      <Rows each={props.g.inside} by={(g) => g.key}>
        {(g) => <Section g={g()} now={props.now} move={props.move} />}
      </Rows>
      <Rows each={props.g.rows} by={(r) => r.s.chat}>
        {(r) => <Row line={r()} now={props.now} move={props.move} />}
      </Rows>
    </div>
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
  const closed = (key: string) => !query().trim() && isShut(key);
  /** Every group with its rows as they are drawn: what is folded is left out. */
  const open = createMemo(() => {
    const all = groups();
    const up = upIn(list(), pinned());
    const part = (g: Group): Part => {
      const rows: Line[] = [];
      const deep = new Map<string, number>();
      const kids = new Map<string, number>();
      for (const s of g.list) {
        const p = up(s)?.chat;
        if (p) kids.set(p, (kids.get(p) ?? 0) + 1);
      }
      for (const s of closed(g.key) ? [] : g.list) {
        const p = up(s)?.chat;
        const at = p === undefined ? 0 : (deep.get(p) ?? -1) + 1;
        // Below one that is folded nothing is drawn, nor below that.
        if (p !== undefined && (!deep.has(p) || closed(kidsOf(p)))) continue;
        deep.set(s.chat, at);
        rows.push({ s, deep: at, kids: kids.get(s.chat) ?? 0 });
      }
      const inside = all.filter((x) => x.under === g.key).map(part);
      const count = inside.reduce((n, x) => n + x.count, g.list.length);
      const is = !closed(g.key);
      return { ...g, count, open: is, inside: is ? inside : [], rows };
    };
    return all.filter((g) => !g.under).map(part);
  });
  /** In the order they are drawn. */
  const drawn = createMemo(() => {
    const rowsOf = (g: Part): Line[] => [...g.inside.flatMap(rowsOf), ...g.rows];
    return open().flatMap(rowsOf);
  });
  const shown = createMemo(() => {
    let left = most();
    const cut = (g: Part): Part[] => {
      const inside = g.inside.flatMap(cut);
      const rows = g.rows.slice(0, Math.max(0, left));
      left -= rows.length;
      return rows.length || inside.length || !g.open ? [{ ...g, inside, rows }] : [];
    };
    return open().flatMap(cut);
  });
  const elsewhere = () => sessions().some((s) => !isHere(s));
  const keys = (e: KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const all = drawn();
    const at = all.findIndex((r) => r.s.chat === chosen());
    const to = all[Math.max(0, Math.min(all.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))]?.s;
    if (!to) return;
    e.preventDefault();
    select(to.chat);
    queueMicrotask(() =>
      box?.querySelector<HTMLElement>(`.session[data-chat="${to.chat}"]`)?.focus(),
    );
  };
  return (
    <section class="sessions" classList={{ dense: dense() }} aria-label="Sessions" ref={box}>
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
                { label: "Lines close together", checked: dense(), run: () => setDense(!dense()) },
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
          by={(g) => g.key}
          fallback={
            <p class="sessions-none">
              {trouble() || (query() ? "No session has these words." : "No sessions here yet.")}
            </p>
          }
        >
          {(g) => <Section g={g()} now={now()} move={keys} />}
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
        "-",
        {
          label: "What they are told",
          run: () =>
            void Promise.all([import("./agentActivity"), import("../core/tools")]).then(
              ([a, t]) => {
                a.showPart("rules");
                t.openTool("activity");
              },
            ),
        },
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

function Row(props: { line: Line; now: number; move: (e: KeyboardEvent) => void }) {
  const s = () => props.line.s;
  const on_ = () => chosen() === s().chat;
  const shut = () => isShut(kidsOf(s().chat));
  const plain = () => !s().running && s().state !== "asks";
  return (
    <div
      class="session"
      classList={{
        on: on_(),
        open: !on_() && panes().includes(s().chat),
        tall: details(),
        news: s().state === "asks" || s().files.length > 0,
      }}
      style={props.line.deep ? { "--deep": Math.min(4, props.line.deep) } : undefined}
      role="option"
      aria-selected={on_()}
      data-chat={s().chat}
      data-state={s().state}
      tabIndex={on_() ? 0 : -1}
      title={
        s().error ??
        [
          titleOf(s()),
          `${sayProjects(projectsOf(s()))}, ${nameOf(s().agent)}`,
          stateWord(s()),
        ].join("\n")
      }
      onClick={(e) => (e.metaKey || e.ctrlKey ? openBeside(s().chat) : select(s().chat))}
      onPointerDown={(e) =>
        dragFrom(e, { kind: "session", path: s().chat, dir: false, name: titleOf(s()) })
      }
      onKeyDown={(e) => {
        if (e.key === "Enter") select(s().chat);
        else if (props.line.kids && (e.key === "ArrowLeft" || e.key === "ArrowRight"))
          fold(kidsOf(s().chat), e.key === "ArrowLeft");
        else props.move(e);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        sessionMenu(s(), e.clientX, e.clientY, e.currentTarget);
      }}
    >
      <span class="session-sign">
        <AgentMark agent={s().agent} size={14} />
      </span>
      <span class="session-title">
        <span class="truncate">{titleOf(s())}</span>
        <Show when={props.line.kids}>
          <button
            type="button"
            class="icon-btn session-kids"
            title={shut() ? "Show its branches" : "Fold its branches"}
            aria-label={`${shut() ? "Show" : "Fold"} the branches of ${titleOf(s())}`}
            aria-expanded={!shut()}
            tabIndex={-1}
            onClick={(e) => {
              e.stopPropagation();
              fold(kidsOf(s().chat), !shut());
            }}
          >
            <Icon name="chevron" size={12} class={shut() ? "turn-right" : ""} />
          </button>
        </Show>
      </span>
      <span class="session-time num">
        <Switch fallback={shortAgo(s().used, props.now)}>
          <Match when={s().state === "asks"}>asks you</Match>
          <Match when={!plain()}>
            <StateSign s={s()} />
          </Match>
          <Match when={s().state === "failed" || s().files.length}>
            <StateSign s={s()} /> {shortAgo(s().used, props.now)}
          </Match>
        </Switch>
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
        aria-label={`More for ${titleOf(s())}`}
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
