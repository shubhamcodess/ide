/**
 * A session as a conversation (ADR-0096): what the person said, what the agent
 * answered, and between them its steps, each a quiet line that opens to its
 * change or its output.
 */

import {
  createEffect,
  createMemo,
  createSignal,
  For,
  lazy,
  Match,
  onCleanup,
  Show,
  Suspense,
  Switch,
} from "solid-js";
import { text } from "../core/access";
import { signIn } from "../core/accounts";
import { pictureAt, whatIsAt, wholePath } from "../core/agentFiles";
import { agentPrefs } from "../core/agentPrefs";
import {
  branch,
  nameOf,
  openAt,
  openNamed,
  rewindTo,
  sayAgain,
  sayNow,
  session,
  stepsOf,
  unqueue,
} from "../core/agents";
import { openTerminalOf, typedIn } from "../core/agentTerminal";
import {
  type Asked,
  type Compacted,
  cameOut,
  type Did,
  givenTo,
  keepsList,
  lasted,
  newsIn,
  type Out,
  type PanelStep,
  type Piece,
  readable,
  type Said,
  type Session,
  type Step,
  stepOf,
  sumOf,
} from "../core/agentText";
import { pastedPiece } from "../core/attach";
import { notify } from "../core/notify";
import { copyToClipboard, openWeb } from "../core/os";
import { goToPlace } from "../core/recall";
import type { DiffHandle } from "../editor/diffKit";
import { diffLines } from "../editor/lineDiff";
import { activeSurface } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon, type IconName } from "../kit/icons";
import { Markdown } from "../kit/Markdown";
import { Rows } from "../kit/Rows";
import { MadeFiles } from "./agentMade";
import { runActs } from "./agentRun";
import { SendButton, TalkBox, WordsField } from "./agentTalk";
import { CommandOut } from "./agentTerminal";
import { PersonWords, PieceChip, SentPicture } from "./agentWith";
import { fileKind } from "./fileKinds";
import { ReadButton } from "./voice";
import "../kit/diff.css";

export const web = (url: string) =>
  void openWeb(url).catch((e) => notify({ kind: "error", text: text(e) }));

/** The end of a turn: how long it took, what it said, and what went wrong. */
export interface End {
  kind: "end";
  n: number;
  reason: string;
  error: string | null;
  took: number;
  /** The last words of the agent, to copy. */
  words: string;
  /** What the person had said, to say it again. */
  asked?: Said;
  /** All it said and touched in the turn, for the files it left. */
  turn: { since: number; words: string; did: string[] };
}
/** Drawn only where there is one, so loaded only then. */
const Panel = lazy(() => import("./panel").then((m) => ({ default: m.Panel })));
/** Steps to draw: quiet ones in a row as one line, and nothing that is said elsewhere. */
export type Shown = Step | { kind: "row"; n: number; steps: Did[] } | End;
const LOUD = ["edit", "delete", "move"];
export function shownSteps(steps: readonly Step[], whole: boolean, thinking: boolean): Shown[] {
  const out: Shown[] = [];
  let run: Did[] = [];
  const end = () => {
    if (run.length > 1 && !whole) out.push({ kind: "row", n: run[0]?.n ?? 0, steps: run });
    else out.push(...run);
    run = [];
  };
  const calls = new Set(steps.flatMap((s) => (s.kind === "did" ? s.call : [])));
  const listed = steps.some((s) => s.kind === "plan");
  let asked: Said | undefined;
  let words = "";
  let turn: End["turn"] = { since: 0, words: "", did: [] };
  for (const s of steps) {
    if (s.kind === "did") {
      const told = s.input?.command;
      if (typeof told === "string") turn.did.push(told);
      if (LOUD.includes(s.tool)) turn.did.push(...s.out.map((o) => o.path ?? ""));
      // What a helper did stands with the helper, the list of tasks above the box.
      if (!whole && ((s.within && calls.has(s.within)) || (listed && keepsList(s)))) continue;
    }
    if (s.kind === "did" && !LOUD.includes(s.tool) && s.status === "completed") {
      run.push(s);
      continue;
    }
    // The plan stands above the box one writes in, an open question there too.
    if (s.kind === "plan" || (s.kind === "asked" && !s.by)) continue;
    // What a step was allowed with is told by the step itself.
    if (s.kind === "asked" && s.by !== "cancelled" && !whole) continue;
    if (s.kind === "said") {
      if (!s.text.trim() && !s.pieces?.length && !s.pictures?.length) continue;
      if (s.who === "thought" && !thinking && !whole) continue;
      if (s.who === "person") {
        asked = s;
        words = "";
        turn = { since: s.at, words: "", did: [] };
      } else if (s.who === "agent") {
        words = s.text;
        turn.words += `${s.text}\n`;
      }
    }
    end();
    if (s.kind === "ended")
      out.push({
        kind: "end",
        n: s.n,
        reason: s.reason,
        error: s.error,
        took: asked ? s.at - asked.at : 0,
        words,
        asked,
        turn,
      });
    else out.push(s);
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
  /** A step that has to be among those drawn. */
  reach?: number;
}) {
  const [more, setMore] = createSignal(0);
  const all = createMemo(() => shownSteps(props.steps, props.whole, agentPrefs().thinking));
  const from = () => {
    const usual = Math.max(0, all().length - MOST - more());
    const n = props.reach;
    const at = n === undefined ? -1 : all().findIndex((s) => s.n === n);
    return at < 0 ? usual : Math.min(usual, at);
  };
  const last = () => all().at(-1)?.n;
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
              {(x) => (
                <Words
                  s={x()}
                  chat={props.chat}
                  whole={props.whole}
                  live={props.live && x().n === last()}
                />
              )}
            </Match>
            <Match when={s().kind === "did" && (s() as Did)}>
              {(x) => <Tool s={x()} chat={props.chat} live={props.live} open={props.whole} />}
            </Match>
            <Match when={s().kind === "row" && (s() as { steps: Did[] })}>
              {(x) => <Row steps={x().steps} chat={props.chat} />}
            </Match>
            <Match when={s().kind === "asked" && (s() as Asked)}>
              {(x) => (
                <p class="act-note">
                  {x().by === "cancelled" ? "Not answered" : x().answer}
                  {x().by === "setting"
                    ? " (by your settings)"
                    : x().by === "rule"
                      ? " (by a rule)"
                      : ""}
                  : {x().title}
                </p>
              )}
            </Match>
            <Match when={s().kind === "panel" && (s() as PanelStep)}>
              {(x) => (
                <Suspense>
                  <Panel s={x()} chat={props.chat} />
                </Suspense>
              )}
            </Match>
            <Match when={s().kind === "compacted" && (s() as Compacted)}>
              {(x) => <InShort s={x()} />}
            </Match>
            <Match when={s().kind === "end" && (s() as End)}>
              {(x) => <Foot e={x()} chat={props.chat} last={!props.live && x().n === last()} />}
            </Match>
          </Switch>
        )}
      </Rows>
    </>
  );
}

const thousands = (n: number) => (n >= 1000 ? `${Math.round(n / 1000)}k` : `${n}`);
/** The line where what was said before became a summary. */
function InShort(props: { s: Compacted }) {
  const [open, setOpen] = createSignal(false);
  const size = () =>
    props.s.before && props.s.after
      ? `${thousands(props.s.before)} to ${thousands(props.s.after)} tokens`
      : "";
  const said = () => {
    const w = props.s.status;
    if (w === "in_progress") return "Compacting the session";
    if (w === "completed") return "Session compacted";
    return w === "failed" ? "The session was not compacted" : "Compacting was stopped";
  };
  return (
    <div class="act-cut">
      <div class="act-cut-line" role="status">
        <Show when={props.s.status === "in_progress"}>
          <span class="busy-ring" />
        </Show>
        <Show
          when={props.s.summary && props.s.status === "completed"}
          fallback={<span>{said()}</span>}
        >
          <button
            type="button"
            aria-expanded={open()}
            title="What the agent goes on from"
            onClick={() => setOpen(!open())}
          >
            {said()}
            <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
          </button>
        </Show>
        <Show when={size()}>
          <span class="num">{size()}</span>
        </Show>
      </div>
      <Show when={props.s.error}>
        <p class="act-note selectable">{props.s.error}</p>
      </Show>
      <Show when={open()}>
        <div class="act-cut-text selectable">{props.s.summary}</div>
      </Show>
    </div>
  );
}

const WHY: Record<string, string> = {
  cancelled: "Stopped",
  refusal: "The agent refused to go on",
  max_tokens: "It came to the end of what it can hold",
  max_turn_requests: "It came to its limit of steps",
};
function Foot(props: { e: End; chat: string; last: boolean }) {
  const agent = () => session(props.chat)?.agent ?? "";
  return (
    <Show
      when={!props.e.error}
      fallback={
        <div class="agent-card trouble" role="alert">
          <p class="agent-card-head">
            <Icon name="error" size={15} />
            <span class="strong">
              {props.e.reason === "sign_in"
                ? `${nameOf(agent())} is not signed in`
                : "It did not work"}
            </span>
          </p>
          <p class="agent-card-text selectable">{plainError(props.e.error ?? "")}</p>
          <Show when={props.last}>
            <div class="agent-card-foot">
              <Show when={props.e.reason === "sign_in"}>
                <button type="button" class="btn primary" onClick={() => void signIn(agent())}>
                  Sign in
                </button>
              </Show>
              <Show when={props.e.asked}>
                <button
                  type="button"
                  class="btn"
                  onClick={() => void sayAgain(props.chat, props.e.asked?.n ?? 0)}
                >
                  <Icon name="reload" size={13} /> Try again
                </button>
              </Show>
            </div>
          </Show>
        </div>
      }
    >
      <MadeFiles chat={props.chat} turn={props.e.turn} />
      <div class="said-foot" classList={{ last: props.last }}>
        <Show when={WHY[props.e.reason]}>
          <span>{WHY[props.e.reason]}</span>
        </Show>
        <Show when={props.e.took >= 1000}>
          <span class="num" title="How long it took">
            {lasted(props.e.took)}
          </span>
        </Show>
        <Show when={props.e.words}>
          <CopyButton words={props.e.words} what="Copy the answer" />
          <ReadButton name={`${props.chat} ${props.e.n}`} words={props.e.words} chat={props.chat} />
        </Show>
        <Show when={props.e.asked}>
          {(q) => (
            <>
              <button
                type="button"
                class="icon-btn"
                title="Let it answer again"
                aria-label="Let it answer again"
                onClick={() => void sayAgain(props.chat, q().n)}
              >
                <Icon name="reload" size={13} />
              </button>
              <button
                type="button"
                class="icon-btn"
                title="Go on from here in a session of its own"
                aria-label="Go on from here in a session of its own"
                onClick={() => void branch(props.chat, props.e.n)}
              >
                <Icon name="branch" size={13} />
              </button>
            </>
          )}
        </Show>
      </div>
    </Show>
  );
}

function CopyButton(props: { words: string; what: string }) {
  const [copied, setCopied] = createSignal(false);
  const copy = () =>
    void copyToClipboard(props.words).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1200);
      },
      (e) => notify({ kind: "error", text: text(e) }),
    );
  return (
    <button
      type="button"
      class="icon-btn"
      title={props.what}
      aria-label={props.what}
      onClick={copy}
    >
      <Icon name={copied() ? "check" : "copy"} size={13} />
    </button>
  );
}

/** Puts code of an answer where the cursor is, in place of what is chosen. */
const putInEditor = (code: string) => {
  const s = activeSurface();
  if (!s) return notify({ kind: "info", text: "Open a file and put the cursor in it first." });
  s.applyEdits([{ range: s.selection(), text: code }]);
  s.focus();
};

/** A picture that an answer shows by its path. */
async function pictureOn(chat: string, path: string) {
  const full = wholePath(session(chat)?.root ?? "", decodeURI(path));
  const [at] = await whatIsAt([full]);
  return at ? pictureAt(full, at.modified) : null;
}

/** Words: the person's in a box at the right, the agent's as a text, its thinking folded. */
export function Words(props: { s: Said; chat: string; whole: boolean; live?: boolean }) {
  return (
    <Switch>
      <Match when={props.s.who === "person" && newsIn(props.s.text)}>
        {(news) => (
          <div class="swarm-news">
            <Icon name="team" size={14} />
            <span class="selectable">{news()}</span>
          </div>
        )}
      </Match>
      <Match when={props.s.who === "person"}>
        <Mine s={props.s} chat={props.chat} />
      </Match>
      <Match when={props.s.who === "thought"}>
        <Thought s={props.s} whole={props.whole} live={!!props.live} />
      </Match>
      <Match when={props.s.who === "agent"}>
        <div class="said">
          <Markdown
            text={props.s.text}
            open={web}
            file={(path, line, to) => void openNamed(props.chat, path, line, to)}
            session={goToPlace}
            short
            picture={(p) => pictureOn(props.chat, p)}
            acts={(code, lang) => runActs(props.chat, props.s.n, code, lang)}
            put={putInEditor}
            code
          />
        </div>
      </Match>
    </Switch>
  );
}

/** Words that wait while the agent works: still to be taken back, or said at once. */
export function Ghosts(props: { s: Session }) {
  return (
    <For each={props.s.queue}>
      {(q) => (
        <Show
          when={!newsIn(q.text)}
          fallback={
            <p class="act-note">
              <Icon name="team" size={13} /> It hears next what its swarm did
            </p>
          }
        >
          <div class="unheard">
            <div class="unheard-text">{q.text}</div>
            <div class="unheard-foot">
              <Icon name="clock" size={12} />
              <span class="grow">
                {q.soon ? "Goes into its work in a moment" : "Waits for the end of this turn"}
              </span>
              <button
                type="button"
                class="btn ghost sm"
                title={
                  q.soon
                    ? "It hears this now and goes on with its work"
                    : "This may stop what it does now, to say this first"
                }
                onClick={() => void sayNow(props.s.chat, q.id)}
              >
                Send now
              </button>
              <button
                type="button"
                class="btn ghost sm"
                onClick={() => void unqueue(props.s.chat, q.id)}
              >
                Cancel
              </button>
            </div>
          </div>
        </Show>
      )}
    </For>
  );
}

/** What the person said, with what went along; it can be said anew or taken back. */
function Mine(props: { s: Said; chat: string }) {
  const [open, setOpen] = createSignal<Piece>();
  const [all, setAll] = createSignal(false);
  const [edit, setEdit] = createSignal(false);
  const long = () => props.s.text.length > 1200 || props.s.text.split("\n").length > 14;
  return (
    <Show
      when={!edit()}
      fallback={<Anew s={props.s} chat={props.chat} shut={() => setEdit(false)} />}
    >
      <div class="mine" data-pass={props.s.n}>
        <Show when={props.s.pieces?.length || props.s.pictures?.length}>
          <div class="mine-with">
            <For each={props.s.pictures ?? []}>
              {(p) => <SentPicture chat={props.chat} shot={p} />}
            </For>
            <For each={props.s.pieces ?? []}>
              {(p) => (
                <PieceChip
                  p={p}
                  open={open() === p}
                  press={() => setOpen(open() === p ? undefined : p)}
                />
              )}
            </For>
          </div>
          <Show when={open()}>{(p) => <pre class="act-out selectable">{p().text}</pre>}</Show>
        </Show>
        <Show when={props.s.text.trim()}>
          <div class="mine-text">
            <div class="mine-words selectable" classList={{ cut: long() && !all() }}>
              <PersonWords text={props.s.text} chat={props.chat} />
            </div>
          </div>
        </Show>
        <div class="mine-foot">
          <Show when={long()}>
            <button
              type="button"
              class="step-more"
              aria-expanded={all()}
              onClick={() => setAll(!all())}
            >
              {all() ? "Less" : "More"}
            </button>
          </Show>
          <span class="mine-acts">
            <span class="num" title={new Date(props.s.at).toLocaleString()}>
              {new Date(props.s.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}
            </span>
            <CopyButton words={props.s.text} what="Copy your words" />
            <button
              type="button"
              class="icon-btn"
              title="Change your words and say them again"
              aria-label="Change your words and say them again"
              onClick={() => setEdit(true)}
            >
              <Icon name="edit" size={13} />
            </button>
            <button
              type="button"
              class="icon-btn"
              title="Go back to before these words"
              aria-label="Go back to before these words"
              onClick={() => void rewindTo(props.chat, props.s.n)}
            >
              <Icon name="back" size={13} />
            </button>
          </span>
        </div>
      </div>
    </Show>
  );
}
/** The words in a box of their own; nothing is lost before they are sent. */
function Anew(props: { s: Said; chat: string; shut: () => void }) {
  const [words, setWords] = createSignal(props.s.text);
  const [pieces, setPieces] = createSignal(props.s.pieces ?? []);
  const [busy, setBusy] = createSignal(false);
  const off = () => busy() || !(words().trim() || pieces().length);
  const send = async () => {
    if (off()) return;
    setBusy(true);
    const ok = await sayAgain(props.chat, props.s.n, { text: words().trim(), pieces: pieces() });
    setBusy(false);
    if (ok) props.shut();
  };
  return (
    <div class="mine anew">
      <TalkBox
        top={
          <Show when={pieces().length || props.s.pictures?.length}>
            <div class="say-with">
              <For each={props.s.pictures ?? []}>
                {(p) => <SentPicture chat={props.chat} shot={p} />}
              </For>
              <For each={pieces()}>
                {(p) => <PieceChip p={p} drop={() => setPieces(pieces().filter((x) => x !== p))} />}
              </For>
            </div>
          </Show>
        }
        foot={
          <>
            <span class="meta truncate anew-says">What came after goes away</span>
            <span class="grow" />
            <button type="button" class="btn ghost sm" onClick={props.shut}>
              Cancel
            </button>
            <SendButton label="Say it anew" off={off()} send={() => void send()} />
          </>
        }
      >
        <WordsField
          ref={(el) =>
            requestAnimationFrame(() => {
              el.focus({ preventScroll: true });
              el.setSelectionRange(el.value.length, el.value.length);
            })
          }
          value={words()}
          set={setWords}
          send={() => void send()}
          cancel={props.shut}
          long={(text) => {
            const p = pastedPiece(text, pieces());
            if (p) setPieces([...pieces(), p]);
          }}
          label="Your words"
          place="Your words"
        />
      </TalkBox>
    </div>
  );
}

function Thought(props: { s: Said; whole: boolean; live: boolean }) {
  const [open, setOpen] = createSignal<boolean>();
  const isOpen = () => open() ?? props.whole;
  const took = () => (props.s.until ?? props.s.at) - props.s.at;
  return (
    <div class="act">
      <button
        type="button"
        class="act-row"
        aria-expanded={isOpen()}
        onClick={() => setOpen(!isOpen())}
      >
        <Icon name="bulb" size={14} />
        <span class="truncate">
          {props.live ? "Thinking" : took() >= 1000 ? `Thought for ${lasted(took())}` : "Thought"}
        </span>
        <Icon name="chevron" size={12} class={isOpen() ? "act-turn" : "act-turn turn-right"} />
      </button>
      <Show when={isOpen()}>
        <div class="act-in thought">
          <Markdown text={props.s.text} open={web} />
        </div>
      </Show>
    </div>
  );
}

/** Quiet steps one after the other, as one line. */
function Row(props: { steps: Did[]; chat: string }) {
  const [open, setOpen] = createSignal(false);
  return (
    <div class="act">
      <button type="button" class="act-row" aria-expanded={open()} onClick={() => setOpen(!open())}>
        <Icon name="list" size={14} />
        <span class="truncate">{sumOf(props.steps)}</span>
        <Icon name="chevron" size={12} class={open() ? "act-turn" : "act-turn turn-right"} />
      </button>
      <Show when={open()}>
        <div class="act-in">
          <Rows each={props.steps} by={(s) => String(s.n)}>
            {(s) => <Tool s={s()} chat={props.chat} live={false} open={false} />}
          </Rows>
        </div>
      </Show>
    </div>
  );
}

export const SIGN: Record<string, IconName> = {
  read: "file",
  search: "search",
  fetch: "outside",
  edit: "edit",
  delete: "trash",
  move: "follow",
  execute: "terminal",
};
/** Lines added and taken away by a step, as far as it told them. */
function sizeOf(out: readonly Out[]): { added: number; removed: number } | undefined {
  const told = out.filter((o) => o.path && (o.old != null || o.new != null));
  if (!told.length) return;
  const lines = (t: string | null | undefined) => (t ? t.replace(/\n$/, "").split("\n") : []);
  let added = 0;
  let removed = 0;
  for (const o of told)
    for (const e of diffLines(lines(o.old), lines(o.new))) {
      removed += e.a[1] - e.a[0];
      added += e.b[1] - e.b[0];
    }
  return { added, removed };
}

/** So many lines more and less; what is none is not told. */
export function Size(props: { added: number; removed: number }) {
  return (
    <>
      <Show when={props.added}>
        <span class="n-add">+{props.added}</span>
      </Show>
      <Show when={props.removed}>
        <span class="n-del">−{props.removed}</span>
      </Show>
    </>
  );
}

const DOES: Record<string, string> = {
  Read: "Reading",
  Edited: "Editing",
  Deleted: "Deleting",
  Moved: "Moving",
  Searched: "Searching",
  Fetched: "Fetching",
  Ran: "Running",
};
/** What a program said, without the words of the way it came. */
export const plainError = (t: string) => {
  const say = t.replace(/^the turn failed: /i, "").replace(/^server error -?\d+: /i, "");
  return say.charAt(0).toUpperCase() + say.slice(1);
};

function Tool(props: { s: Did; chat: string; live: boolean; open: boolean }) {
  const s = () => props.s;
  const [open, setOpen] = createSignal<boolean>();
  const loud = () => LOUD.includes(s().tool);
  // A command at work shows its last lines.
  const says = () => works() && s().out.some((o) => o.terminal && (o.text || o.term));
  const isOpen = () => open() ?? (says() || (props.open && loud()));
  const what = createMemo(() => stepOf(s()));
  const works = () => props.live && !["completed", "failed"].includes(s().status);
  const diffs = () => s().out.filter((o) => o.path);
  const first = () =>
    s().files[0] ?? (diffs()[0]?.path ? { path: diffs()[0]?.path ?? "" } : undefined);
  const under = createMemo(() =>
    s().input?.subagent_type || s().input?.agent_type
      ? (stepsOf(props.chat) ?? []).filter(
          (x): x is Did => x.kind === "did" && x.within === s().call,
        )
      : [],
  );
  const more = () =>
    s().out.length > 0 ||
    typeof s().input?.command === "string" ||
    under().length > 0 ||
    (!first() && givenTo(s()).length > 0);
  const took = () => (s().until ? (s().until ?? 0) - s().at : 0);
  const size = createMemo(() => (loud() ? sizeOf(s().out) : undefined));
  const go = () => {
    const f = first();
    if (f) openAt(props.chat, f.path, "line" in f ? f.line : undefined);
  };
  return (
    <div class="act" classList={{ loud: loud(), failed: s().status === "failed" }}>
      <div class="act-line">
        <button
          type="button"
          class="act-row"
          aria-expanded={more() ? isOpen() : undefined}
          title={s().title}
          onClick={() => (more() ? setOpen(!isOpen()) : go())}
        >
          <Show when={!works()} fallback={<span class="busy-ring" />}>
            <Show
              when={loud() && first()}
              fallback={
                <Icon
                  name={s().status === "failed" ? "error" : (SIGN[s().tool] ?? "evaluate")}
                  size={14}
                />
              }
            >
              {(f) => <FileIcon kind={fileKind(f().path.split(/[\\/]/).pop() ?? "")} />}
            </Show>
          </Show>
          <Show when={what().verb}>
            <span class="act-verb">
              {works() ? (DOES[what().verb] ?? what().verb) : what().verb}
            </span>
          </Show>
          <span class="truncate act-about" classList={{ mono: what().code && !loud() }}>
            {what().about}
          </span>
          <Show when={size()}>
            {(n) => (
              <span class="num act-size">
                <Size {...n()} />
              </span>
            )}
          </Show>
          <Show when={under().length}>
            <span class="meta num">
              {under().length} {under().length === 1 ? "step" : "steps"}
            </span>
          </Show>
          <Show when={cameOut(s())}>
            {(t) => (
              <span
                class="meta num"
                classList={{ "act-bad": s().status === "failed" || /^exit/.test(t()) }}
              >
                {t()}
              </span>
            )}
          </Show>
          <Show when={took() >= 2000 && !loud()}>
            <span class="meta num">{lasted(took())}</span>
          </Show>
          <Show when={more()}>
            <Icon name="chevron" size={12} class={isOpen() ? "act-turn" : "act-turn turn-right"} />
          </Show>
        </button>
        <Show when={typedIn(s())}>
          {(t) => (
            <button
              type="button"
              class="icon-btn act-go"
              title="Show the terminal"
              aria-label="Show the terminal"
              onClick={() => void openTerminalOf(t(), true)}
            >
              <Icon name="terminal" size={13} />
            </button>
          )}
        </Show>
        <Show when={first()}>
          {(f) => (
            <button
              type="button"
              class="icon-btn act-go"
              title="Show it in the editor"
              aria-label={`Open ${f().path.split(/[\\/]/).pop()}`}
              onClick={go}
            >
              <Icon name="outside" size={13} />
            </button>
          )}
        </Show>
      </div>
      <Show when={isOpen()}>
        <div class="act-in">
          <Show when={under().length}>
            <div class="act-under">
              <Rows each={under()} by={(x) => String(x.n)}>
                {(x) => <Tool s={x()} chat={props.chat} live={props.live} open={false} />}
              </Rows>
            </div>
          </Show>
          <Inside s={s()} brief={says() && !open()} />
        </div>
      </Show>
    </div>
  );
}

/** What a step did in full: its command, its changes and what came out. */
export function Inside(props: { s: Did; brief?: boolean }) {
  const s = () => props.s;
  // By name, so that new output does not build it anew.
  const terminals = () => s().out.flatMap((o) => o.terminal ?? []);
  return (
    <>
      <Show when={!props.brief && s().tool === "execute" && typeof s().input?.command === "string"}>
        <Piecemeal name="Command" text={String(s().input?.command)} />
      </Show>
      <Show when={!props.brief && !s().files.length}>
        <For each={givenTo(s())}>{([name, text]) => <Piecemeal name={name} text={text} />}</For>
      </Show>
      <For each={s().out.filter((o) => o.path)}>
        {(d) => <Change d={d} line={s().files.find((f) => f.path === d.path)?.line ?? 1} />}
      </For>
      <For each={terminals()}>
        {(id) => (
          <Show when={s().out.find((o) => o.terminal === id)}>
            {(o) => <CommandOut o={o()} brief={!!props.brief} />}
          </Show>
        )}
      </For>
      <For each={s().out.filter((o) => !o.path && !o.terminal && o.text?.trim())}>
        {(o) => (
          <Piecemeal
            name={s().status === "failed" ? "Error" : "Result"}
            text={readable(o.text ?? "")}
          />
        )}
      </For>
    </>
  );
}

/** One part of a step: its name, and the text to read or copy. */
function Piecemeal(props: { name: string; text: string }) {
  const short = () => props.text.length < 90 && !props.text.includes("\n");
  return (
    <div class="act-part" classList={{ short: short() && props.name !== "Command" }}>
      <div class="act-part-head">
        <span>{props.name.charAt(0).toUpperCase() + props.name.slice(1)}</span>
        <CopyButton words={props.text} what={`Copy: ${props.name.toLowerCase()}`} />
      </div>
      <pre class="act-out selectable">{props.text}</pre>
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
    <Show when={said()} fallback={<p class="act-note">The change is too long to show here.</p>}>
      <div class="diff-host act-diff" ref={host} />
    </Show>
  );
}
