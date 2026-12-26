/** The steps of one session: each a line that opens to its change or its output. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import { text } from "../core/access";
import { agentPrefs } from "../core/agentPrefs";
import { openAt } from "../core/agents";
import {
  type Asked,
  type Did,
  lasted,
  type Out,
  type Said,
  type Step,
  stepOf,
} from "../core/agentText";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import type { DiffHandle } from "../editor/diffKit";
import { Icon } from "../kit/icons";
import { Markdown } from "../kit/Markdown";
import { Rows } from "../kit/Rows";
import "../kit/diff.css";

const web = (url: string) =>
  void openWeb(url).catch((e) => notify({ kind: "error", text: text(e) }));

/** Steps to draw: looking around in one row, and nothing that is said elsewhere. */
export type Shown = Step | { kind: "looked"; n: number; steps: Did[] };
/** Fewer in a row than this stand for themselves. */
const FOLD = 3;
export function shownSteps(steps: readonly Step[], whole: boolean, thinking: boolean): Shown[] {
  const out: Shown[] = [];
  let run: Did[] = [];
  const end = () => {
    if (run.length >= FOLD && !whole) out.push({ kind: "looked", n: run[0]?.n ?? 0, steps: run });
    else out.push(...run);
    run = [];
  };
  for (const s of steps) {
    if (
      s.kind === "did" &&
      ["read", "search", "fetch"].includes(s.tool) &&
      s.status === "completed"
    ) {
      run.push(s);
      continue;
    }
    // The plan stands above the steps, an open question below them.
    if (s.kind === "plan" || (s.kind === "asked" && !s.by)) continue;
    if (s.kind === "said" && !s.text.trim()) continue;
    if (s.kind === "said" && s.who === "thought" && !thinking && !whole) continue;
    if (
      s.kind === "ended" &&
      !s.error &&
      !["cancelled", "refusal", "max_tokens"].includes(s.reason)
    )
      continue;
    end();
    out.push(s);
  }
  end();
  return out;
}

/** What is drawn at once; the rest is a click away. */
const MOST = 200;

export function Steps(props: {
  chat: string;
  steps: readonly Step[];
  whole: boolean;
  live: boolean;
}) {
  const [more, setMore] = createSignal(0);
  const all = createMemo(() => shownSteps(props.steps, props.whole, agentPrefs().thinking));
  const from = () => Math.max(0, all().length - MOST - more());
  const last = () => all().findLast((s) => s.kind === "said" && s.who === "agent")?.n;
  return (
    <>
      <Show when={from() > 0}>
        <button type="button" class="btn ghost sm" onClick={() => setMore(more() + MOST)}>
          {from()} earlier steps
        </button>
      </Show>
      <Rows each={all().slice(from())} by={(s) => `${s.kind}${s.n}`}>
        {(s) => (
          <Switch>
            <Match when={s().kind === "said" && (s() as Said)}>
              {(x) => <Words s={x()} whole={props.whole || x().n === last()} />}
            </Match>
            <Match when={s().kind === "did" && (s() as Did)}>
              {(x) => <Tool s={x()} chat={props.chat} live={props.live} open={props.whole} />}
            </Match>
            <Match when={s().kind === "looked" && (s() as { steps: Did[] })}>
              {(x) => <Looked steps={x().steps} chat={props.chat} />}
            </Match>
            <Match when={s().kind === "asked" && (s() as Asked)}>
              {(x) => (
                <p class="step-note">
                  {x().by === "cancelled" ? "Not answered" : x().answer}
                  {x().by === "setting" ? " (by your settings)" : ""}: {x().title}
                </p>
              )}
            </Match>
            <Match when={s().kind === "ended" && (s() as { reason: string; error: string | null })}>
              {(x) => (
                <p class="step-note" classList={{ bad: !!x().error }}>
                  {x().error ||
                    {
                      cancelled: "Stopped.",
                      refusal: "The agent refused to go on.",
                      max_tokens: "It came to the end of what it can hold.",
                    }[x().reason]}
                </p>
              )}
            </Match>
          </Switch>
        )}
      </Rows>
    </>
  );
}

/** Words, a few lines of them until one wants all. */
export function Words(props: { s: Said; whole: boolean }) {
  let box: HTMLDivElement | undefined;
  const [open, setOpen] = createSignal(false);
  const [long, setLong] = createSignal(false);
  const thought = () => props.s.who === "thought";
  const all = () => open() || (props.whole && !thought());
  onMount(() => {
    if (!box) return;
    const watch = new ResizeObserver(() => box && setLong(box.scrollHeight > box.clientHeight + 4));
    watch.observe(box);
    if (box.firstElementChild) watch.observe(box.firstElementChild);
    onCleanup(() => watch.disconnect());
  });
  return (
    <div class={`step-words ${props.s.who}`}>
      <div class="step-clip" classList={{ all: all() }} ref={box}>
        <Show
          when={props.s.who !== "person"}
          fallback={<div class="step-mine selectable">{props.s.text}</div>}
        >
          <Markdown text={props.s.text} open={web} />
        </Show>
      </div>
      <For each={props.s.pieces ?? []}>{(p) => <PieceRow title={p.title} text={p.text} />}</For>
      <Show when={long() || open()}>
        <button
          type="button"
          class="step-more"
          aria-expanded={open()}
          onClick={() => setOpen(!open())}
        >
          {open() ? "Less" : "More"}
        </button>
      </Show>
    </div>
  );
}

function PieceRow(props: { title: string; text: string }) {
  const [open, setOpen] = createSignal(false);
  return (
    <div class="step">
      <button
        type="button"
        class="step-row"
        aria-expanded={open()}
        onClick={() => setOpen(!open())}
      >
        <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
        <span class="truncate">{props.title}</span>
      </button>
      <Show when={open()}>
        <pre class="step-out selectable">{props.text}</pre>
      </Show>
    </div>
  );
}

function Looked(props: { steps: Did[]; chat: string }) {
  const [open, setOpen] = createSignal(false);
  const files = () =>
    new Set(props.steps.flatMap((s) => (s.tool === "read" ? s.files.map((f) => f.path) : []))).size;
  const searches = () => props.steps.filter((s) => s.tool !== "read").length;
  const says = () =>
    [
      files() ? `Read ${files()} ${files() === 1 ? "file" : "files"}` : "",
      searches() ? `${files() ? "searched" : "Searched"} ${searches()} times` : "",
    ]
      .filter(Boolean)
      .join(", ") || `Looked around, ${props.steps.length} steps`;
  return (
    <div class="step">
      <button
        type="button"
        class="step-row"
        aria-expanded={open()}
        onClick={() => setOpen(!open())}
      >
        <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
        <span class="grow truncate">{says()}</span>
      </button>
      <Show when={open()}>
        <div class="step-inner">
          <Rows each={props.steps} by={(s) => String(s.n)}>
            {(s) => <Tool s={s()} chat={props.chat} live={false} open={false} />}
          </Rows>
        </div>
      </Show>
    </div>
  );
}

function Tool(props: { s: Did; chat: string; live: boolean; open: boolean }) {
  const s = () => props.s;
  const [open, setOpen] = createSignal<boolean>();
  const isOpen = () => open() ?? (props.open && s().tool === "edit");
  const what = createMemo(() => stepOf(s()));
  const works = () => props.live && !["completed", "failed"].includes(s().status);
  const first = () =>
    s().files[0] ?? (diffs()[0]?.path ? { path: diffs()[0]?.path ?? "" } : undefined);
  const diffs = () => s().out.filter((o) => o.path);
  const texts = () => s().out.filter((o) => !o.path && o.text?.trim());
  const more = () => s().out.length > 0 || typeof s().input?.command === "string";
  const took = () => (s().until ? (s().until ?? 0) - s().at : 0);
  return (
    <div class="step" classList={{ failed: s().status === "failed" }}>
      <div class="step-line">
        <button
          type="button"
          class="step-row"
          aria-expanded={more() ? isOpen() : undefined}
          title={s().title}
          onClick={() => {
            const f = first();
            if (more()) setOpen(!isOpen());
            else if (f) openAt(props.chat, f.path, "line" in f ? f.line : undefined);
          }}
        >
          <Show when={!works()} fallback={<span class="busy-ring" />}>
            <Icon
              name={s().status === "failed" ? "error" : "chevron"}
              size={12}
              class={isOpen() || s().status === "failed" ? "" : more() ? "turn-right" : "step-flat"}
            />
          </Show>
          <Show when={what().verb}>
            <span class="step-verb">{what().verb}</span>
          </Show>
          <span class="grow truncate" classList={{ mono: what().code }}>
            {what().about}
          </span>
          <Show when={took() >= 1000}>
            <span class="meta num">{lasted(took())}</span>
          </Show>
        </button>
        <Show when={first()}>
          {(f) => (
            <button
              type="button"
              class="icon-btn step-go"
              title="Open the file"
              aria-label={`Open ${f().path.split(/[\\/]/).pop()}`}
              onClick={() => {
                const x = f();
                openAt(props.chat, x.path, "line" in x ? x.line : undefined);
              }}
            >
              <Icon name="outside" size={12} />
            </button>
          )}
        </Show>
      </div>
      <Show when={isOpen()}>
        <div class="step-inner">
          <Show when={s().tool === "execute" && typeof s().input?.command === "string"}>
            <pre class="step-out command selectable">{String(s().input?.command)}</pre>
          </Show>
          <For each={diffs()}>
            {(d) => <Change d={d} line={s().files.find((f) => f.path === d.path)?.line ?? 1} />}
          </For>
          <For each={texts()}>
            {(o) => <pre class="step-out selectable">{o.text?.replace(/\n+$/, "")}</pre>}
          </For>
        </div>
      </Show>
    </div>
  );
}

/** One change, in the tones of every difference. */
function Change(props: { d: Out; line: number }) {
  let host: HTMLDivElement | undefined;
  let handle: DiffHandle | null = null;
  let gone = false;
  const said = () => props.d.old != null || props.d.new != null;
  createEffect(() => {
    const { path, old, new: now } = props.d;
    const line = props.line || 1;
    if (!said()) return;
    void import("../editor/diffKit").then((m) => {
      if (gone || !host) return;
      handle = m.showDiff(host, handle, {
        before: old ?? "",
        after: now ?? "",
        path: path ?? "",
        unified: true,
        start: { old: line, new: line },
      });
    });
  });
  onCleanup(() => {
    gone = true;
    handle?.destroy();
  });
  return (
    <Show when={said()} fallback={<p class="step-note">The change is too long to show here.</p>}>
      <div class="diff-host step-diff" ref={host} />
    </Show>
  );
}
