/**
 * The agents in the window (northstar §15.3a, ADR-0096, ADR-0098): the sessions
 * as a list, the chosen one as a conversation, and the box one talks in. They
 * stand beside the code and the tools; there is no other mode to go to.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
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
import { agentPrefs, saveAgentPref, showWork, workShown } from "../core/agentPrefs";
import {
  accounts,
  askBeside,
  type Changed,
  changesOf,
  chosen,
  closePane,
  followed,
  followIt,
  front,
  goPane,
  keep,
  listOver,
  loadAccounts,
  nameOf,
  newSession,
  openAt,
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
  transcript,
  undo,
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
  shortFolder,
  shownPath,
  stateWord,
  titleOf,
} from "../core/agentText";
import { openSettings } from "../core/commands";
import { dropTarget } from "../core/drag";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { saveText } from "../core/os";
import { tidy } from "../core/places";
import { followTeams, partOf, teamOf } from "../core/swarm";
import { copyText } from "../editor/gitActions";
import { diffLines } from "../editor/lineDiff";
import { FileIcon } from "../kit/fileIcons";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { keyWords } from "../shell/RunPanel";
import { Sessions, StateSign } from "./agentList";
import { AgentMark } from "./agentMark";
import { Passes } from "./agentPasses";
import { PickedBar } from "./agentPicked";
import { Fresh } from "./agentStart";
import { Size, Steps } from "./agentSteps";
import { Talk } from "./agentTalk";
import { fileKind } from "./fileKinds";
import { Swarm } from "./swarm";
import "./agents.css";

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
const railed = () => listed() && (roomy() || !workShown());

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
  /** Without room for both side by side, the second stands below the first. */
  const beside = () => two() && !props.phone && (roomy() || !workShown());
  const wide = () => (beside() ? both() : width());
  const edge = () => (
    <Show when={workShown() && !props.phone}>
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
        style={workShown() && !props.phone ? { flex: `0 1 ${wide()}px` } : { flex: "1 1 0" }}
      >
        <Panes beside={beside()} phone={props.phone} />
      </div>
      <Show when={!right()}>{edge()}</Show>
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
          <Index each={props.phone ? [chosen()] : panes()}>
            {(id, i) => (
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
                  <Show when={session(id())} fallback={<Begin at={i} first={i === 0} />}>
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
        <ToSettings />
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
      <Show when={(props.first && !railed()) || two()}>
        <header class="agent-head">
          <Show when={props.first}>
            <ToList />
          </Show>
          <h2 class="truncate grow">New session</h2>
          <Show when={props.first}>
            <ToSettings />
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
function ToSettings() {
  return (
    <button
      type="button"
      class="icon-btn to-settings"
      title="Agent settings"
      aria-label="Agent settings"
      onClick={() => openSettings("Agents")}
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
  /** Where it stood last: only one's own way up ends the following. */
  let top = 0;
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
    const watch = new ResizeObserver(() => {
      // Steps can go away: then there may be nothing to scroll to.
      if (list && list.scrollHeight - list.clientHeight < 24) setEnd(true);
      if (end()) toEnd();
      else if (list) top = list.scrollTop;
    });
    watch.observe(list);
    for (const x of list.children) watch.observe(x);
    onCleanup(() => watch.disconnect());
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
        "-",
        { label: "Nothing folded", checked: whole(), run: () => setWhole(!whole()) },
        {
          label: "Follow in the editor",
          checked: agentPrefs().follow,
          run: () => void saveAgentPref("follow", !agentPrefs().follow),
        },
        "-",
        { label: "Rename…", icon: "edit", run: () => rename(now) },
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
        <Away at={props.at} />
      </header>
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
          </div>
        </div>
        <Show when={box()}>{(b) => <PickedBar host={b()} />}</Show>
        <Show when={agentPrefs().passes && box()}>
          {(b) => (
            <Passes
              steps={steps() ?? []}
              list={b()}
              go={(n) => {
                setReach(n);
                const at = b().querySelector(`[data-pass="${n}"]`);
                if (!at) return;
                const by = at.getBoundingClientRect().top - b().getBoundingClientRect().top;
                b().scrollTo({ top: b().scrollTop + by - 16 });
                top = b().scrollTop;
                setEnd(b().scrollHeight - top - b().clientHeight < 24);
              }}
            />
          )}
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
        <Show when={(plan() && (s().running || !done(plan()?.steps))) || team() || files().length}>
          <div class="shelf">
            <Show when={plan()} keyed={false}>
              {(p) => (
                <Show when={s().running || !done(p().steps)}>
                  <Tasks steps={p().steps} live={s().running} />
                </Show>
              )}
            </Show>
            <Show when={team()}>{(t) => <Swarm t={t()} />}</Show>
            <Show when={files().length}>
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
          <span class="busy-ring" aria-hidden="true" />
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

const done = (steps?: readonly { status: string }[]) =>
  !!steps?.length && steps.every((x) => x.status === "completed");

/** What the agent means to do, and how far it is. */
function Tasks(props: { steps: { content: string; status: string }[]; live: boolean }) {
  const [open, setOpen] = createSignal<boolean>();
  const isOpen = () => open() ?? props.steps.length <= 6;
  const ready = () => props.steps.filter((x) => x.status === "completed").length;
  const now = () =>
    props.steps.find((x) => x.status === "in_progress") ??
    props.steps.find((x) => x.status !== "completed");
  return (
    <section class="tasks" aria-label="Tasks">
      <button
        type="button"
        class="shelf-row"
        aria-expanded={isOpen()}
        onClick={() => setOpen(!isOpen())}
      >
        <Icon name="chevron" size={12} class={isOpen() ? "" : "turn-right"} />
        <span class="strong">Tasks</span>
        <span class="num fg2">
          {ready()} of {props.steps.length}
        </span>
        <span class="grow truncate fg2">{isOpen() ? "" : (now()?.content ?? "")}</span>
      </button>
      <Show when={isOpen()}>
        <ol>
          <For each={props.steps}>
            {(x) => (
              <li class={x.status}>
                <Show
                  when={x.status === "in_progress" && props.live}
                  fallback={
                    <i class="task-sign" aria-hidden="true">
                      <Show when={x.status === "completed"}>
                        <Icon name="check" size={10} />
                      </Show>
                    </i>
                  }
                >
                  <span class="busy-ring" />
                </Show>
                <span>{x.content}</span>
              </li>
            )}
          </For>
        </ol>
      </Show>
    </section>
  );
}

const lines = (t: string | null) => (t ? t.replace(/\n$/, "").split("\n") : []);
export function counts(f: Changed): { added: number; removed: number } {
  let added = 0;
  let removed = 0;
  for (const e of diffLines(lines(f.before), lines(f.after))) {
    removed += e.a[1] - e.a[0];
    added += e.b[1] - e.b[0];
  }
  return { added, removed };
}

function Changes(props: { s: Session; files: Changed[] }) {
  const [open, setOpen] = createSignal<boolean>();
  const isOpen = () => open() ?? (!props.s.running && props.files.length <= 5);
  const all = createMemo(() => {
    const sum = { added: 0, removed: 0 };
    for (const f of props.files) {
      const n = counts(f);
      sum.added += n.added;
      sum.removed += n.removed;
    }
    return sum;
  });
  return (
    <section class="agent-changes" aria-label="What it changed">
      {/* One file needs no line above it that says the same again. */}
      <Show when={props.files.length > 1}>
        <div class="shelf-line">
          <button
            type="button"
            class="shelf-row"
            aria-expanded={isOpen()}
            onClick={() => setOpen(!isOpen())}
          >
            <Icon name="chevron" size={12} class={isOpen() ? "" : "turn-right"} />
            <span class="strong truncate">{props.files.length} files changed</span>
            <span class="num act-size">
              <Size {...all()} />
            </span>
          </button>
          <Show when={!props.s.running}>
            <button
              type="button"
              class="btn ghost sm"
              title="Put all files back"
              onClick={() => void undo(props.s.chat)}
            >
              Undo all
            </button>
            <button
              type="button"
              class="btn sm"
              title="All of it is good"
              onClick={() => void keep(props.s.chat)}
            >
              Keep all
            </button>
          </Show>
        </div>
      </Show>
      <Show when={isOpen() || props.files.length === 1}>
        <div class="agent-files" classList={{ one: props.files.length === 1 }}>
          <Rows each={props.files} by={(f) => f.file}>
            {(f) => <ChangedFile s={props.s} f={f()} alone={props.files.length === 1} />}
          </Rows>
        </div>
      </Show>
    </section>
  );
}

function ChangedFile(props: { s: Session; f: Changed; alone: boolean }) {
  const n = createMemo(() => counts(props.f));
  const path = () => shownPath(props.s, props.f.path);
  const name = () => props.f.path.split("/").pop() ?? props.f.path;
  const first = () => {
    const e = diffLines(lines(props.f.before), lines(props.f.after))[0];
    return e ? e.b[0] + 1 : 1;
  };
  const fate = () => (props.f.after === null ? "deleted" : props.f.before === null ? "new" : "");
  return (
    <div class="shelf-line agent-file">
      <button
        type="button"
        class="shelf-row"
        title={path()}
        disabled={props.f.after === null}
        onClick={() => openAt(props.s.chat, props.f.path, first())}
      >
        <FileIcon kind={fileKind(name())} />
        <span class="truncate" classList={{ gone: props.f.after === null }}>
          {name()}
        </span>
        <Show when={fate()}>{(w) => <span class="agent-fate">{w()}</span>}</Show>
        <span class="meta truncate grow">{shortFolder(path())}</span>
        <Show when={!props.f.unreadable} fallback={<span class="meta">not text</span>}>
          <span class="num act-size">
            <Size {...n()} />
          </span>
        </Show>
      </button>
      <Show when={!props.s.running}>
        <Show
          when={props.alone}
          fallback={
            <>
              <button
                type="button"
                class="icon-btn"
                title="Undo: put this file back"
                aria-label={`Undo ${name()}`}
                onClick={() => void undo(props.s.chat, props.f.path)}
              >
                <Icon name="back" size={14} />
              </button>
              <button
                type="button"
                class="icon-btn"
                title="Keep: this file is good"
                aria-label={`Keep ${name()}`}
                onClick={() => void keep(props.s.chat, props.f.path)}
              >
                <Icon name="check" size={14} />
              </button>
            </>
          }
        >
          <button
            type="button"
            class="btn ghost sm"
            title="Put this file back"
            onClick={() => void undo(props.s.chat, props.f.path)}
          >
            Undo
          </button>
          <button
            type="button"
            class="btn sm"
            title="This file is good"
            onClick={() => void keep(props.s.chat, props.f.path)}
          >
            Keep
          </button>
        </Show>
      </Show>
    </div>
  );
}
