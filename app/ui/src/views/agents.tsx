/**
 * The agents in the window (northstar §15.3a, ADR-0096, ADR-0098): the sessions
 * as a list, the chosen one as a conversation, and the box one talks in. They
 * stand beside the code and the tools; there is no other mode to go to.
 */

import {
  createEffect,
  createMemo,
  createSignal,
  Index,
  lazy,
  on,
  onCleanup,
  onMount,
  Show,
  Suspense,
} from "solid-js";
import { Dynamic } from "solid-js/web";
import { failed } from "../core/access";
import { chooseAccount } from "../core/accounts";
import { goToOrg, orgOf } from "../core/agentOrgs";
import {
  agentPrefs,
  agentsOpen,
  saveAgentPref,
  setToolWidth,
  showWork,
  slim,
  toolWidth,
  workShown,
} from "../core/agentPrefs";
import {
  accounts,
  askBeside,
  changesOf,
  chosen,
  closePane,
  followed,
  followIt,
  front,
  goPane,
  isHere,
  listOver,
  loadAccounts,
  nameOf,
  newSession,
  openBeside,
  openPage,
  openSession,
  page,
  panes,
  remove,
  rename,
  session,
  setListOver,
  stepsOf,
  stop,
  suggestName,
  transcript,
  wantSteps,
  watching,
} from "../core/agents";
import {
  lasted,
  type Note,
  noteText,
  planOf,
  rootsOf,
  type Said,
  type Session,
  stateWord,
  titleOf,
} from "../core/agentText";
import { openSettings } from "../core/commands";
import { dropTarget } from "../core/drag";
import { goOnElsewhere } from "../core/handover";
import { mindHooks } from "../core/hooks";
import { ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { saveText } from "../core/os";
import { tidy } from "../core/places";
import { goal, setGoal } from "../core/recall";
import { panelFits, panelOpen, panelShown, shownAside } from "../core/sessionPanel";
import { followTeams, partOf, teamOf } from "../core/swarm";
import { copyText } from "../editor/gitActions";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { keepPlace } from "../kit/keepPlace";
import { keyWords } from "../shell/RunPanel";
import { Sessions, StateSign } from "./agentList";
import { AgentMark } from "./agentMark";
import { Passes } from "./agentPasses";
import { PickedBar } from "./agentPicked";
import { Changes, done, Tasks } from "./agentShelf";
import { Fresh } from "./agentStart";
import { Ghosts, Steps } from "./agentSteps";
import { Talk } from "./agentTalk";
import { AtWork, moodOf } from "./atWork";
import { PanelTabs, PanelToggle, SessionPanel } from "./sessionPanel";
import { Swarm } from "./swarm";
import "./agents.css";
import "./atWork.css";

const [listed, setListed] = remembered("agents.listed", true);
const [listWidth, setListWidth] = remembered("agents.list", 230);
const [width, setWidth] = remembered("agents.talk", 460);

/** Two of them side by side: how wide they are, and the part the first one has. */
const [both, setBoth] = remembered("agents.both", 860);
const [part, setPart] = remembered("agents.part", 0.5);
const HALF = 300;
const two = () => panes().length > 1;

/** With the code beside it, a narrower window has no room for the list as well. */
const ROOM = 1180;
const [roomy, setRoomy] = createSignal(true);
/** The list went to make room as the code came beside the agents; it returns with the full screen. */
const [tucked, setTucked] = remembered("agents.tucked", false);
const railed = () => listed() && (!workShown() || (roomy() && !tucked()));

/**
 * The agents as a part of the window: the sessions and the conversation, each a
 * column of the window's one row, with the code and the tools beside them.
 */
export function Agents(props: { side?: "left" | "right"; phone?: boolean }) {
  const right = () => props.side === "right";
  let view: HTMLDivElement | undefined;
  onMount(() => {
    const see = () => setRoomy(window.innerWidth >= ROOM && !props.phone);
    see();
    window.addEventListener("resize", see);
    onCleanup(() => window.removeEventListener("resize", see));
  });
  // A memo: only as the code comes or goes, not with every change of a panel.
  const code = createMemo(workShown);
  createEffect(on(code, (c) => setTucked(c && agentsOpen()), { defer: true }));
  /** Without room for both side by side, the second stands below the first. */
  const beside = () => two() && !props.phone && (roomy() || !workShown());
  const wide = () => (beside() ? both() : width());
  /** A tool stands there alone: it keeps its width, and the conversation has the rest. */
  const alone = () => slim(ws());
  const edge = () => (
    <Show when={workShown() && !props.phone && !alone()} fallback={aloneEdge()}>
      <Grip
        label="Width of the conversation"
        size={wide()}
        seen={() => Math.round(view?.offsetWidth ?? 0)}
        min={beside() ? 2 * HALF : 320}
        max={beside() ? 1600 : 1000}
        grows={right() ? "left" : "right"}
        set={(px) => (beside() ? setBoth(px) : setWidth(px))}
      />
    </Show>
  );
  const aloneEdge = () => (
    <Show when={workShown() && !props.phone}>
      <Grip
        label="Width of the panel"
        size={toolWidth()}
        seen={() => document.querySelector<HTMLElement>(".desk-main")?.offsetWidth ?? 0}
        min={220}
        max={Math.max(600, window.innerWidth - 420)}
        grows={right() ? "right" : "left"}
        set={setToolWidth}
      />
    </Show>
  );
  return (
    <div class="agents-place">
      <Show when={right()}>{edge()}</Show>
      <Show when={railed() && !props.phone}>
        <aside class="agents-rail" style={{ width: `${listWidth()}px` }}>
          <Sessions top={<RailTop />} />
        </aside>
        <Grip
          label="Width of the sessions"
          size={listWidth()}
          min={180}
          max={420}
          grows="right"
          set={setListWidth}
        />
      </Show>
      <div
        class="agents-view"
        ref={view}
        style={
          workShown() && !props.phone && !alone() ? { flex: `0 1 ${wide()}px` } : { flex: "1 1 0" }
        }
      >
        <Panes beside={beside()} phone={props.phone} />
      </div>
      <Show when={!right()}>{edge()}</Show>
      <Show when={panelShown() && !props.phone}>
        <SessionPanel />
      </Show>
    </div>
  );
}
function RailTop() {
  return (
    <div class="agents-list-top">
      <h2 class="grow">Agents</h2>
      <button
        type="button"
        class="icon-btn"
        title="Hide the sessions"
        aria-label="Hide the sessions"
        onClick={() => setListed(false)}
      >
        <Icon name="panelLeft" size={15} />
      </button>
    </div>
  );
}

/** One session, or two: side by side, or one below the other. */
function Panes(props: { beside: boolean; phone?: boolean }) {
  let box!: HTMLDivElement;
  const [px, setPx] = createSignal(0);
  onMount(() => {
    onCleanup(watching());
    followTeams();
    mindHooks();
    void loadAccounts().catch(() => undefined);
  });
  onMount(() => {
    const watch = new ResizeObserver(() => setPx(box.clientWidth));
    watch.observe(box);
    onCleanup(() => watch.disconnect());
    onCleanup(
      dropTarget(box, {
        kind: "session",
        hint: (d) => (panes().includes(d.path) ? null : "Open beside"),
        drop: (d) => openBeside(d.path),
      }),
    );
  });
  const shown = () => (props.phone ? [chosen()] : panes());
  createEffect(() => {
    for (const id of panes()) if (id) wantSteps(id);
  });
  createEffect(() => {
    // Beside the conversation the list has a place of its own.
    if (railed() && listOver()) setListOver(false);
  });
  return (
    <div
      class="agent-panes"
      classList={{ two: two() && !props.phone, below: two() && !props.beside }}
      ref={box}
    >
      <Show when={!listOver() || railed()} fallback={<Sessions top={<ListTop />} />}>
        <Show when={!page()} fallback={<Page />}>
          <Index each={shown()}>
            {(_, i) => (
              <>
                <Show when={i === 1 && props.beside}>
                  <Grip
                    label="Width of the first session"
                    size={Math.round(px() * part())}
                    min={HALF}
                    max={Math.max(HALF, px() - HALF)}
                    grows="right"
                    set={(to) => px() && setPart(to / px())}
                  />
                </Show>
                <section
                  class="agent-one"
                  ref={(el) =>
                    onCleanup(
                      dropTarget(el, {
                        ...{ kind: "log", logs: true },
                        hint: (d) => (d.log ? `Attach ${d.name} to this chat` : null),
                        drop: (d) => {
                          if (!props.phone) goPane(i);
                          void import("../core/agentLogs").then(
                            (m) => d.log && m.toggleLog(d.log, true),
                          );
                        },
                      }),
                    )
                  }
                  classList={{ quiet: two() && !props.phone && front() !== i }}
                  style={props.beside ? { "flex-grow": i === 0 ? part() : 1 - part() } : undefined}
                  aria-label={i === 0 ? "The session" : "The second session"}
                  onFocusIn={() => props.phone || goPane(i)}
                  onPointerDown={() => props.phone || goPane(i)}
                >
                  {/* Asked of the list itself: when all changes at once, the one that goes is
                      gone before anything in it looks at it again. */}
                  <Show
                    when={session(shown()[i] ?? "")}
                    fallback={<Begin at={i} first={i === 0} />}
                  >
                    {(s) => <Open s={s()} at={i} />}
                  </Show>
                </section>
              </>
            )}
          </Index>
        </Show>
      </Show>
    </div>
  );
}
const PAGES = {
  mcp: ["MCP servers", lazy(() => import("./mcp").then((m) => ({ default: m.McpServers })))],
  skills: ["Skills", lazy(() => import("./skills").then((m) => ({ default: m.Skills })))],
  rules: [
    "Instructions",
    lazy(() => import("./agentRules").then((m) => ({ default: m.AgentRules }))),
  ],
  memory: ["Memory", lazy(() => import("./agentMemory").then((m) => ({ default: m.AgentMemory })))],
  hooks: ["Hooks", lazy(() => import("./agentHooks").then((m) => ({ default: m.AgentHooks })))],
  plugins: ["Plugins", lazy(() => import("./plugins").then((m) => ({ default: m.Plugins })))],
  work: ["Activity", lazy(() => import("./agentActivity").then((m) => ({ default: m.Work })))],
} as const;
/** What belongs to all sessions, in place of the one that is open. */
function Page() {
  const now = () => PAGES[page() || "mcp"];
  return (
    <section class="agent-one agent-page" aria-label={now()[0]}>
      <header class="agent-head">
        <ToList />
        <h2 class="truncate grow">{now()[0]}</h2>
        <Anew />
        <ToSettings of={now()[0]} />
        <button
          type="button"
          class="icon-btn"
          title="Back to the session"
          aria-label="Back to the session"
          onClick={() => openPage("")}
        >
          <Icon name="close" size={14} />
        </button>
      </header>
      <Suspense>
        <Dynamic component={now()[1]} />
      </Suspense>
    </section>
  );
}
function Begin(props: { at: number; first: boolean }) {
  return (
    <>
      <Show when={(props.first && (!railed() || (panelFits() && !panelOpen()))) || two()}>
        <header class="agent-head">
          <Show when={props.first}>
            <ToList />
          </Show>
          <h2 class="truncate grow">New session</h2>
          <Show when={props.first}>
            <ToSettings />
            <PanelToggle />
          </Show>
          <Away at={props.at} />
        </header>
      </Show>
      <Fresh />
    </>
  );
}
/** Closes one of two; the session itself goes on. */
function Away(props: { at: number }) {
  return (
    <Show when={two()}>
      <button
        type="button"
        class="icon-btn"
        title="Close this one; the session stays in the list"
        aria-label="Close this one"
        onClick={(e) => {
          e.stopPropagation();
          closePane(props.at);
        }}
      >
        <Icon name="close" size={14} />
      </button>
    </Show>
  );
}
function ListTop() {
  return (
    <div class="agents-list-top">
      <button
        type="button"
        class="icon-btn"
        title="Back to the conversation (Esc)"
        aria-label="Back to the conversation"
        onClick={() => setListOver(false)}
      >
        <Icon name="chevron" size={14} class="turn-back" />
      </button>
      <h2 class="grow">Agents</h2>
    </div>
  );
}
/** While the list is away: beside the conversation where there is room, else over it. */
function ToList() {
  return (
    <Show when={!railed()}>
      <button
        type="button"
        class="icon-btn"
        title="Show the sessions"
        aria-label="Show the sessions"
        onClick={() => {
          setListed(true);
          setTucked(false);
          if (!railed()) setListOver(true);
        }}
      >
        <Icon name="panelLeft" size={15} />
      </button>
    </Show>
  );
}

/** Beside the list there is one already; without it, this is the way to begin anew. */
function Anew() {
  return (
    <Show when={!railed()}>
      <button
        type="button"
        class="icon-btn"
        title={`New session${keyWords("agents.new")}`}
        aria-label="New session"
        onClick={newSession}
      >
        <Icon name="plus" size={15} />
      </button>
    </Show>
  );
}

/** The settings of the agents, without the list. */
function ToSettings(props: { of?: string }) {
  const part = () =>
    ["Skills", "Instructions", "Memory", "Hooks", "MCP servers"].includes(props.of ?? "")
      ? (props.of ?? "")
      : "Agents";
  const says = () => (part() === "Agents" ? "Agent settings" : `Settings of ${part()}`);
  return (
    <button
      type="button"
      class="icon-btn to-settings"
      title={says()}
      aria-label={says()}
      onClick={() => openSettings(part())}
    >
      <Icon name="settings" size={15} />
    </button>
  );
}

function Open(props: { s: Session; at: number }) {
  let list: HTMLDivElement | undefined;
  const [box, setBox] = createSignal<HTMLElement>();
  const s = () => props.s;
  const [whole, setWhole] = createSignal(false);
  /** The list follows its end until one scrolls up. */
  const [end, setEnd] = createSignal(true);
  const steps = () => stepsOf(s().chat);
  const plan = createMemo(() => planOf(steps() ?? []));
  const files = () => changesOf(s().chat);
  const team = () => teamOf(s().chat);
  // What the session panel or an open tab shows is not said a second time.
  const tasks = () => {
    const p = plan();
    return p && (s().running || !done(p.steps)) && !shownAside(s().chat, "plan") ? p : undefined;
  };
  const swarm = () => (shownAside(s().chat, "helpers") ? undefined : team());
  const changed = () => files().length > 0 && !shownAside(s().chat, "changes");
  /** Where it stood last: only one's own way up ends the following. */
  let top = 0;
  /** The text one reads, held while the panel gets wider or narrower. */
  let held: ReturnType<typeof keepPlace> | undefined;
  /** The message that was gone to, however far up. */
  const [reach, setReach] = createSignal<number>();
  const toEnd = () => {
    if (!list) return;
    list.scrollTo({ top: list.scrollHeight });
    top = list.scrollTop;
  };
  createEffect(
    on(
      () => s().chat,
      () => {
        setEnd(true);
        setWhole(false);
        setReach(undefined);
        requestAnimationFrame(toEnd);
      },
    ),
  );
  /** To one's words with this number. */
  const goTo = (n: number) => {
    setReach(n);
    const at = list?.querySelector(`[data-pass="${n}"]`);
    if (!list || !at) return;
    const by = at.getBoundingClientRect().top - list.getBoundingClientRect().top;
    list.scrollTo({ top: list.scrollTop + by - 16 });
    top = list.scrollTop;
    setEnd(list.scrollHeight - top - list.clientHeight < 24);
  };
  /** A place that was found in this session, once its steps are here. */
  createEffect(() => {
    const g = goal();
    if (g?.chat !== s().chat || !steps()?.some((x) => x.n === g.n)) return;
    setGoal(undefined);
    setReach(g.n);
    // After the step to the end that comes with another session.
    requestAnimationFrame(() => requestAnimationFrame(() => goTo(g.n)));
  });
  /** What one says is in sight, wherever one was. */
  createEffect(
    on(
      () => steps()?.findLast((x) => x.kind === "said" && x.who === "person")?.n,
      (n, was) => {
        if (n === undefined || was === undefined || n <= was) return;
        setEnd(true);
        requestAnimationFrame(toEnd);
      },
    ),
  );
  onMount(() => {
    if (!list) return;
    const place = keepPlace(list);
    held = place;
    const watch = new ResizeObserver(() => {
      place.resized(!end());
      // Steps can go away: then there may be nothing to scroll to.
      if (list && list.scrollHeight - list.clientHeight < 24) setEnd(true);
      if (end()) toEnd();
      else if (list) top = list.scrollTop;
    });
    watch.observe(list);
    for (const x of list.children) watch.observe(x);
    onCleanup(() => {
      watch.disconnect();
      place.stop();
    });
  });
  const more = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect();
    const now = s();
    const all = () => transcript(now.chat).catch((x) => void failed(x));
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "New session", icon: "plus", run: newSession },
        { label: "Open another beside…", icon: "split", run: askBeside },
        {
          label: "Go on with another agent…",
          icon: "agent",
          disabled: !now.turns || !!partOf(now.chat),
          reason: partOf(now.chat) ? "It is a part of a swarm" : "Nothing was said yet",
          run: () => void goOnElsewhere(now),
        },
        "-",
        { label: "Nothing folded", checked: whole(), run: () => setWhole(!whole()) },
        {
          label: "Follow in the editor",
          checked: agentPrefs().follow,
          run: () => void saveAgentPref("follow", !agentPrefs().follow),
        },
        "-",
        { label: "Rename…", icon: "edit", run: () => rename(now) },
        { label: "Name it by its agent", run: () => suggestName(now) },
        {
          label: "Copy the whole text",
          icon: "copy",
          run: () => void all().then((t) => t && copyText(t.text, "the session")),
        },
        {
          label: "Save the whole text…",
          run: () =>
            void all().then(async (t) => {
              if (!t) return;
              const name = `${t.title.replace(/[^\p{L}\p{N} _-]+/gu, "").trim() || "session"}.md`;
              const file = await saveText(name, t.text);
              if (file !== null)
                notify({ kind: "success", text: file ? `Saved as ${file}` : `Saved ${name}` });
            }),
        },
        "-",
        { label: "Agent settings", icon: "settings", run: () => openSettings("Agents") },
        "-",
        { label: "Delete…", icon: "trash", danger: true, run: () => void remove(now) },
      ],
      { back: e.currentTarget },
    );
  };
  return (
    <>
      <header class="agent-head">
        <Show when={props.at === 0}>
          <ToList />
        </Show>
        <AgentMark agent={s().agent} />
        <h2 class="truncate" title={titleOf(s())} onDblClick={() => rename(s())}>
          {titleOf(s())}
        </h2>
        <span
          class={`agent-state ${s().state}`}
          title={`${nameOf(s().agent)}, ${rootsOf(s()).join(", ")}`}
        >
          <StateSign s={s()} /> {stateWord(s())}
        </span>
        <Show when={!isHere(s())}>
          <button
            type="button"
            class="btn ghost sm agent-org"
            title={`This session works in ${orgOf(s()).name}. Go there, with its files and Git`}
            onClick={() => void goToOrg(s())}
          >
            <span class="truncate">Go to {orgOf(s()).name}</span>
          </button>
        </Show>
        <span class="grow" />
        <Show when={partOf(s().chat) && s().parent}>
          {(up) => (
            <button
              type="button"
              class="btn ghost sm"
              title="Back to the session that leads the swarm"
              onClick={() => openSession(up())}
            >
              <Icon name="team" size={14} /> Swarm
            </button>
          )}
        </Show>
        <Show when={s().running}>
          <button
            type="button"
            class="icon-btn"
            classList={{ on: followed() === s().chat }}
            aria-pressed={followed() === s().chat}
            aria-label="Follow in the editor"
            title={
              followed() === s().chat
                ? "The editor goes along with it. Click, scroll or type there to stay where you are."
                : "Follow in the editor"
            }
            onClick={() => {
              const on = followed() !== s().chat;
              if (on && !workShown()) showWork(true);
              followIt(s().chat, on);
            }}
          >
            <Icon name="target" size={15} />
          </button>
        </Show>
        <Show when={props.at === 0}>
          <Anew />
          <ToSettings />
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="More for this session"
          aria-label="More for this session"
          onClick={more}
        >
          <Icon name="more" size={15} />
        </button>
        <Show when={props.at === 0}>
          <PanelToggle />
        </Show>
        <Away at={props.at} />
      </header>
      <Show when={!panelFits()}>
        <PanelTabs s={s()} />
      </Show>
      <div class="agent-scroll">
        <div
          class="agent-steps"
          ref={(el) => {
            list = el;
            setBox(el);
          }}
          onScroll={(e) => {
            const el = e.currentTarget;
            // More may have come since the list was put to its end: that is no way up.
            if (el.scrollHeight - el.scrollTop - el.clientHeight < 24) setEnd(true);
            else if (el.scrollTop < top - 1) setEnd(false);
            top = el.scrollTop;
            held?.scrolled();
          }}
        >
          <div class="agent-column">
            <Steps
              chat={s().chat}
              steps={steps() ?? []}
              whole={whole()}
              live={s().running}
              reach={reach()}
            />
            <Show when={s().state === "works"}>
              <Now s={s()} />
            </Show>
            <Ghosts s={s()} />
          </div>
        </div>
        <Show when={box()}>{(b) => <PickedBar host={b()} />}</Show>
        <Show when={agentPrefs().passes && box()}>
          {(b) => <Passes steps={steps() ?? []} list={b()} go={goTo} />}
        </Show>
        <Show when={!end()}>
          <button
            type="button"
            class="agent-down"
            title="To the end"
            aria-label="To the end"
            onClick={() => {
              setEnd(true);
              toEnd();
            }}
          >
            <Icon name="down" size={14} />
          </button>
        </Show>
      </div>
      <div class="agent-low">
        <Show when={tasks() || swarm() || changed()}>
          <div class="shelf">
            <Show when={tasks()} keyed={false}>
              {(p) => <Tasks steps={p().steps} live={s().running} />}
            </Show>
            <Show when={swarm()}>{(t) => <Swarm t={t()} />}</Show>
            <Show when={changed()}>
              <Changes s={s()} files={files()} />
            </Show>
          </div>
        </Show>
        <Talk s={s()} />
      </div>
    </>
  );
}

/** The line at the end while it works: what it does, for how long, and why nothing comes. */
function Now(props: { s: Session }) {
  const [now, setNow] = createSignal(Date.now());
  const tick = window.setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(tick));
  const from = () =>
    stepsOf(props.s.chat)?.findLast((x): x is Said => x.kind === "said" && x.who === "person")?.at;
  const took = () => now() - (from() ?? now());
  return (
    <Show
      when={props.s.note}
      fallback={
        <p class="act-now" role="status">
          <AtWork mood={moodOf(props.s.line.at(-1)?.[0])} />
          <span>{sentence(stateWord(props.s))}</span>
          <Show when={took() >= 2000}>
            <span class="meta num" aria-hidden="true">
              {lasted(took())}
            </span>
          </Show>
          <button
            type="button"
            class="btn ghost sm"
            title="Stop what it does now (Esc in an empty box)"
            onClick={() => void stop(props.s.chat)}
          >
            Stop
          </button>
        </p>
      }
    >
      {(n) => <Silent s={props.s} note={n()} />}
    </Show>
  );
}
const sentence = (w: string) => w.charAt(0).toUpperCase() + w.slice(1);

function Silent(props: { s: Session; note: Note }) {
  /** The same question again, asked of another account. */
  const other = async () => {
    const mine = stepsOf(props.s.chat)?.findLast((x) => x.kind === "said" && x.who === "person");
    const text = mine?.kind === "said" ? mine.text : undefined;
    await stop(props.s.chat);
    const a = accounts()?.find((x) => x.id === props.s.agent);
    if (a) await chooseAccount(a.vendor, a.vendor_title, text);
    else openSettings("Agents");
  };
  return (
    <div class="agent-card trouble" role="alert">
      <p class="agent-card-head">
        <Icon name="warning" size={15} />
        <span class="strong">{nameOf(props.s.agent)} cannot reach its server</span>
      </p>
      <p class="agent-card-text selectable">{noteText(props.note)}</p>
      <Show when={props.note.from}>
        {(f) => (
          <p class="agent-card-text selectable">
            This address is set in <code>{tidy(f())}</code>, not by this program. Is the VPN of your
            company on? Or go on with an account of your own.
          </p>
        )}
      </Show>
      <p class="agent-card-text">It goes on by itself once the server answers.</p>
      <div class="agent-card-foot">
        <button type="button" class="btn" onClick={() => void stop(props.s.chat)}>
          Stop
        </button>
        <button type="button" class="btn" onClick={() => void other()}>
          Use another account…
        </button>
      </div>
    </div>
  );
}
