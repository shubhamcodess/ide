/**
 * The agents' window (northstar §15.3a, ADR-0096): the sessions as a list, the
 * chosen one as a conversation, and the box one talks in. Beside the code it is
 * one panel; across the window the list and the conversation stand at the left
 * and the code keeps its full height.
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
import { failed } from "../core/access";
import { chooseAccount } from "../core/accounts";
import { agentPrefs, saveAgentPref, setWide, wide } from "../core/agentPrefs";
import {
  accountFor,
  accounts,
  type Changed,
  changesOf,
  current,
  folderHere,
  keep,
  listOver,
  loadAccounts,
  nameOf,
  newSession,
  openAt,
  remove,
  rename,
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
  type Said,
  type Session,
  stateWord,
} from "../core/agentText";
import { openSettings } from "../core/commands";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { saveText } from "../core/os";
import { tidy } from "../core/places";
import { copyText } from "../editor/gitActions";
import { diffLines } from "../editor/lineDiff";
import { FileIcon } from "../kit/fileIcons";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Recent, Sessions, StateSign } from "./agentList";
import { Size, Steps } from "./agentSteps";
import { Talk } from "./agentTalk";
import { fileKind } from "./fileKinds";
import "./agents.css";

const [listed, setListed] = remembered("agents.listed", true);
const [listWidth, setListWidth] = remembered("agents.list", 236);
const [width, setWidth] = remembered("agents.talk", 460);

/** The panel beside the code. */
export function Agents() {
  return (
    <div class="agents-view">
      <One />
    </div>
  );
}

function Back() {
  return (
    <button type="button" class="btn ghost agents-back" onClick={() => setWide(false)}>
      <Icon name="chevron" size={14} class="turn-back" />
      <span class="truncate">Back to the editor</span>
    </button>
  );
}
/** Across the window: the sessions, and the conversation at the left of the code. */
export function AgentsSide() {
  const code = () => agentPrefs().code;
  return (
    <div class="agents-wide" classList={{ alone: !code() }}>
      <Show when={listed()}>
        <aside class="agents-list" style={{ width: `${listWidth()}px` }}>
          <Sessions
            top={
              <div class="agents-list-top">
                <Back />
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
            }
          />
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
        class="agents-view agents-side"
        style={code() ? { width: `${width()}px` } : { flex: "1 1 0" }}
      >
        <One />
      </div>
      <Show when={code()}>
        <Grip
          label="Width of the conversation"
          size={width()}
          min={320}
          max={1000}
          grows="right"
          set={setWidth}
        />
      </Show>
    </div>
  );
}

function One() {
  onMount(() => {
    onCleanup(watching());
    void loadAccounts().catch(() => undefined);
  });
  createEffect(() => {
    const s = current();
    if (s) wantSteps(s.chat);
  });
  createEffect(() => {
    // Across the window the list has a place of its own.
    if (!wide() || !listOver()) return;
    setListed(true);
    setListOver(false);
  });
  return (
    <Show when={!listOver() || wide()} fallback={<Sessions top={<ListTop />} />}>
      <section class="agent-one" aria-label="The session">
        <Show when={current()} fallback={<Fresh />}>
          {(s) => <Open s={s()} />}
        </Show>
      </section>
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
      <h2 class="grow">Sessions</h2>
    </div>
  );
}

/** Across the window, what the head of a conversation has at its left and right. */
function HeadLeft() {
  return (
    <Show when={wide() && !listed()}>
      <Back />
      <button
        type="button"
        class="icon-btn"
        title="Show the sessions"
        aria-label="Show the sessions"
        onClick={() => setListed(true)}
      >
        <Icon name="panelLeft" size={15} />
      </button>
    </Show>
  );
}
function HeadRight() {
  const says = () => (agentPrefs().code ? "Hide the code" : "Show the code");
  return (
    <Show when={wide()}>
      <button
        type="button"
        class="icon-btn"
        title={says()}
        aria-label={says()}
        onClick={() => void saveAgentPref("code", !agentPrefs().code)}
      >
        <Icon name="panelRight" size={15} />
      </button>
    </Show>
  );
}

/** Nothing said yet: what this is, and where one was. */
function Fresh() {
  const who = () => (accounts() ? accountFor(folderHere())?.name : undefined);
  const folder = () => folderHere().split(/[\\/]/).pop();
  return (
    <>
      <Show when={wide()}>
        <header class="agent-head">
          <HeadLeft />
          <h2 class="truncate grow">New session</h2>
          <HeadRight />
        </header>
      </Show>
      <div class="agent-fresh">
        <div class="agent-fresh-in">
          <h2>What shall be done{folder() ? ` in ${folder()}` : ""}?</h2>
          <p>
            {who() ?? "An agent"} works by itself, also while you do something else. You see each
            step here and each change in the editor, to keep or to undo.
          </p>
          <Show when={!wide() || !listed()}>
            <Recent />
          </Show>
        </div>
      </div>
      <Talk />
    </>
  );
}

function Open(props: { s: Session }) {
  let list: HTMLDivElement | undefined;
  const s = () => props.s;
  const [whole, setWhole] = createSignal(false);
  /** The list follows its end until one scrolls up. */
  const [end, setEnd] = createSignal(true);
  const steps = () => stepsOf(s().chat);
  const plan = createMemo(() => planOf(steps() ?? []));
  const files = () => changesOf(s().chat);
  const toEnd = () => list?.scrollTo({ top: list.scrollHeight });
  createEffect(
    on(
      () => s().chat,
      () => {
        setEnd(true);
        setWhole(false);
        requestAnimationFrame(toEnd);
      },
    ),
  );
  onMount(() => {
    if (!list) return;
    const watch = new ResizeObserver(() => end() && toEnd());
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
        { label: "Delete…", icon: "trash", danger: true, run: () => void remove(now) },
      ],
      { back: e.currentTarget },
    );
  };
  return (
    <>
      <header class="agent-head">
        <HeadLeft />
        <Show
          when={wide()}
          fallback={
            <button
              type="button"
              class="agent-title"
              title="All sessions"
              aria-label={`All sessions; this one is ${s().title || "New session"}`}
              onClick={() => setListOver(true)}
            >
              <span class="truncate">{s().title || "New session"}</span>
              <Icon name="chevron" size={12} />
            </button>
          }
        >
          <h2 class="truncate" title={s().title} onDblClick={() => rename(s())}>
            {s().title || "New session"}
          </h2>
        </Show>
        <span class={`agent-state ${s().state}`} title={`${nameOf(s().agent)}, ${s().root}`}>
          <StateSign s={s()} /> {stateWord(s())}
        </span>
        <span class="grow" />
        <button
          type="button"
          class="icon-btn"
          title="More for this session"
          aria-label="More for this session"
          onClick={more}
        >
          <Icon name="more" size={15} />
        </button>
        <HeadRight />
      </header>
      <div class="agent-scroll">
        <div
          class="agent-steps"
          ref={list}
          onScroll={(e) => {
            const el = e.currentTarget;
            setEnd(el.scrollHeight - el.scrollTop - el.clientHeight < 24);
          }}
        >
          <div class="agent-column">
            <Steps chat={s().chat} steps={steps() ?? []} whole={whole()} live={s().running} />
            <Show when={s().state === "works"}>
              <Now s={s()} />
            </Show>
          </div>
        </div>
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
            <Icon name="down" size={16} />
          </button>
        </Show>
      </div>
      <div class="agent-low">
        <Show when={(plan() && (s().running || !done(plan()?.steps))) || files().length}>
          <div class="shelf">
            <Show when={plan()} keyed={false}>
              {(p) => (
                <Show when={s().running || !done(p().steps)}>
                  <Tasks steps={p().steps} live={s().running} />
                </Show>
              )}
            </Show>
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
      <div class="shelf-line">
        <button
          type="button"
          class="shelf-row"
          aria-expanded={isOpen()}
          onClick={() => setOpen(!isOpen())}
        >
          <Icon name="chevron" size={12} class={isOpen() ? "" : "turn-right"} />
          <span class="strong truncate">
            {props.files.length} {props.files.length === 1 ? "file" : "files"} changed
          </span>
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
            class="btn sm primary"
            title="All of it is good"
            onClick={() => void keep(props.s.chat)}
          >
            Keep all
          </button>
        </Show>
      </div>
      <Show when={isOpen()}>
        <div class="agent-files">
          <Rows each={props.files} by={(f) => f.file}>
            {(f) => <ChangedFile s={props.s} f={f()} />}
          </Rows>
        </div>
      </Show>
    </section>
  );
}

function ChangedFile(props: { s: Session; f: Changed }) {
  const n = createMemo(() => counts(props.f));
  const name = () => props.f.path.split("/").pop() ?? props.f.path;
  const first = () => {
    const e = diffLines(lines(props.f.before), lines(props.f.after))[0];
    return e ? e.b[0] + 1 : 1;
  };
  return (
    <div class="shelf-line agent-file">
      <button
        type="button"
        class="shelf-row"
        title={props.f.path}
        disabled={props.f.after === null}
        onClick={() => openAt(props.s.chat, props.f.path, first())}
      >
        <FileIcon kind={fileKind(name())} />
        <span class="truncate" classList={{ gone: props.f.after === null }}>
          {name()}
        </span>
        <span class="meta truncate grow">{props.f.path.split("/").slice(0, -1).join("/")}</span>
        <Show when={!props.f.unreadable} fallback={<span class="meta">not text</span>}>
          <span class="num act-size">
            <Size {...n()} />
          </span>
        </Show>
      </button>
      <button
        type="button"
        class="btn ghost sm"
        disabled={props.s.running}
        onClick={() => void undo(props.s.chat, props.f.path)}
      >
        Undo
      </button>
      <button
        type="button"
        class="btn ghost sm"
        disabled={props.s.running}
        onClick={() => void keep(props.s.chat, props.f.path)}
      >
        Keep
      </button>
    </div>
  );
}
