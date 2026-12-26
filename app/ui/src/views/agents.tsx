/**
 * The agents' window (northstar §15.3a, ADR-0095): lanes of all sessions, the
 * steps of the one that is chosen, what it changed, and where one talks to it.
 * Beside the code it is one panel; across the window the lanes are on top, the
 * steps at the left, and the code is the ordinary editor.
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
import { agentPrefs, saveAgentPref, setWide } from "../core/agentPrefs";
import {
  type Changed,
  changesOf,
  current,
  keep,
  loadAccounts,
  nameOf,
  openAt,
  remove,
  rename,
  stepsOf,
  transcript,
  undo,
  wantSteps,
  watching,
} from "../core/agents";
import { planOf, type Session, stateWord } from "../core/agentText";
import { openSettings } from "../core/commands";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { saveText } from "../core/os";
import { copyText } from "../editor/gitActions";
import { diffLines } from "../editor/lineDiff";
import { FileIcon } from "../kit/fileIcons";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Lanes } from "./agentLanes";
import { Steps } from "./agentSteps";
import { Talk } from "./agentTalk";
import { fileKind } from "./fileKinds";
import "./review.css";
import "./agents.css";

/** The panel beside the code. */
export function Agents() {
  return (
    <div class="agents-view">
      <Lanes />
      <One />
    </div>
  );
}

/** The bar and the lanes over the window. */
export function AgentsTop() {
  return (
    <div class="agents-over">
      <div class="review-bar agents-bar" role="toolbar" aria-label="Agents across the window">
        <button type="button" class="btn ghost" onClick={() => setWide(false)}>
          <Icon name="chevron" size={14} class="turn-back" />
          <span class="truncate">Back to the editor</span>
        </button>
        <span class="review-rule" />
        <Icon name="agent" size={16} />
        <span class="strong">Agents</span>
        <span class="grow" />
        <button type="button" class="btn ghost" onClick={() => openSettings("Agents")}>
          <Icon name="settings" size={14} /> Settings
        </button>
      </div>
      <div class="agents-top">
        <Lanes />
      </div>
    </div>
  );
}
const [width, setWidth] = remembered("agents.side", 420);
/** The steps at the left of the code. */
export function AgentsSide() {
  return (
    <>
      <div class="agents-view agents-side" style={{ width: `${width()}px` }}>
        <One />
      </div>
      <Grip
        label="Width of the steps"
        size={width()}
        min={300}
        max={900}
        grows="right"
        set={setWidth}
      />
    </>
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
  return (
    <section class="agent-one" aria-label="The session">
      <Show
        when={current()}
        fallback={
          <>
            <div class="agent-new">
              <h2>New session</h2>
              <p class="fg2">
                Each session works by itself, also when this window is closed. You see its steps
                here and its changes in the editor.
              </p>
            </div>
            <Talk />
          </>
        }
      >
        {(s) => <Open s={s()} />}
      </Show>
    </section>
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
        { label: "Rename…", run: () => rename(now) },
        {
          label: "Copy the whole text",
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
        { label: "Delete…", danger: true, run: () => void remove(now) },
      ],
      { back: e.currentTarget },
    );
  };
  const used = () => {
    const u = s().usage;
    return u?.used && u.size ? Math.round((u.used / u.size) * 100) : null;
  };
  return (
    <>
      <header class="agent-head">
        <h2 class="truncate" title={s().title} onDblClick={() => rename(s())}>
          {s().title || "New session"}
        </h2>
        <span class="meta truncate" title={s().root}>
          {nameOf(s().agent)}
        </span>
        <span class={`agent-state ${s().state}`}>{stateWord(s())}</span>
        <span class="grow" />
        <Show when={used() !== null}>
          <span class="meta num" title="How full its memory of this session is">
            {used()} %
          </span>
        </Show>
        <button
          type="button"
          class="find-toggle"
          classList={{ on: agentPrefs().follow }}
          aria-pressed={agentPrefs().follow}
          title="The editor goes to the file the agent works on"
          onClick={() => void saveAgentPref("follow", !agentPrefs().follow)}
        >
          Follow
        </button>
        <button
          type="button"
          class="find-toggle"
          classList={{ on: whole() }}
          aria-pressed={whole()}
          title="All words and changes, nothing folded"
          onClick={() => setWhole(!whole())}
        >
          Whole
        </button>
        <button
          type="button"
          class="icon-btn"
          title="More for this session"
          aria-label="More for this session"
          onClick={more}
        >
          <Icon name="more" size={14} />
        </button>
      </header>
      <Show when={plan()}>{(p) => <Plan steps={p().steps} live={s().running} />}</Show>
      <div
        class="agent-steps"
        ref={list}
        onScroll={(e) => {
          const el = e.currentTarget;
          setEnd(el.scrollHeight - el.scrollTop - el.clientHeight < 24);
        }}
      >
        <div>
          <Steps chat={s().chat} steps={steps() ?? []} whole={whole()} live={s().running} />
          <Show when={s().state === "works"}>
            <p class="step-now" role="status">
              <span class="busy-ring" aria-hidden="true" /> {stateWord(s())}
            </p>
          </Show>
        </div>
      </div>
      <Changes s={s()} />
      <Talk s={s()} />
    </>
  );
}

/** What the agent means to do, and how far it is. */
function Plan(props: { steps: { content: string; status: string }[]; live: boolean }) {
  const [open, setOpen] = createSignal(false);
  const done = () => props.steps.filter((x) => x.status === "completed").length;
  const now = () =>
    props.steps.find((x) => x.status === "in_progress") ??
    props.steps.find((x) => x.status !== "completed");
  return (
    <div class="agent-plan">
      <button
        type="button"
        class="step-row"
        aria-expanded={open()}
        onClick={() => setOpen(!open())}
      >
        <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
        <span class="strong">Plan</span>
        <span class="grow truncate fg2">{open() ? "" : (now()?.content ?? "")}</span>
        <span class="meta num">
          {done()} of {props.steps.length}
        </span>
      </button>
      <Show when={open()}>
        <ol>
          <For each={props.steps}>
            {(x) => (
              <li class={x.status}>
                <Icon
                  name={x.status === "completed" ? "check" : "chevron"}
                  size={12}
                  class={{ completed: "", in_progress: "turn-right" }[x.status] ?? "step-flat"}
                />
                <span>{x.content}</span>
              </li>
            )}
          </For>
        </ol>
      </Show>
    </div>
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

function Changes(props: { s: Session }) {
  const files = () => changesOf(props.s.chat);
  const [open, setOpen] = createSignal(true);
  return (
    <Show when={files().length}>
      <section class="agent-changes" aria-label="What it changed">
        <div class="step-line">
          <button
            type="button"
            class="step-row"
            aria-expanded={open()}
            onClick={() => setOpen(!open())}
          >
            <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
            <span class="strong">
              {files().length} {files().length === 1 ? "file" : "files"} changed
            </span>
          </button>
          <button
            type="button"
            class="btn ghost sm"
            disabled={props.s.running}
            title={props.s.running ? "It is still at work" : "Put all files back"}
            onClick={() => void undo(props.s.chat)}
          >
            Undo all
          </button>
          <button
            type="button"
            class="btn sm"
            disabled={props.s.running}
            title={props.s.running ? "It is still at work" : "All of it is good"}
            onClick={() => void keep(props.s.chat)}
          >
            Keep all
          </button>
        </div>
        <Show when={open()}>
          <div class="agent-files">
            <Rows each={files()} by={(f) => f.file}>
              {(f) => <ChangedFile s={props.s} f={f()} />}
            </Rows>
          </div>
        </Show>
      </section>
    </Show>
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
    <div class="agent-file">
      <button
        type="button"
        class="step-row"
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
          <span class="num n-add">+{n().added}</span>
          <span class="num n-del">−{n().removed}</span>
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
