/** Beside the code: the bar over lines an agent changed, and the box one talks to it in. */
import { createEffect, createMemo, createSignal, For, onMount, Show } from "solid-js";
import {
  accountFor,
  accounts,
  accountsFor,
  changesOf,
  keep,
  loadAccounts,
  nameOf,
  openSession,
  say,
  session,
  stepsOf,
  stop,
  undo,
} from "../core/agents";
import { type Did, noteText, type Place, type Said, stateWord, stepOf } from "../core/agentText";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { AgentMark } from "../views/agentMark";
import { Words } from "../views/agentSteps";
import { Question, SendButton, TalkBox, WordsField } from "../views/agentTalk";
import "../views/agents.css";

export function AgentBar(props: {
  name: string;
  chat: string;
  says: string;
  old: string;
  gone?: boolean;
  keep: () => void;
  undo: () => void;
}) {
  const [open, setOpen] = createSignal(false);
  const count = () => props.old.split("\n").length;
  return (
    <div class="agent-bar">
      <div class="agent-bar-row">
        <button
          type="button"
          class="agent-bar-who truncate"
          title="Show the session"
          onClick={() => openSession(props.chat)}
        >
          {props.name}
        </button>
        <Show when={props.says}>
          <span class="meta truncate">{props.says}</span>
        </Show>
        <Show when={props.old}>
          <button
            type="button"
            class="step-more"
            aria-expanded={open()}
            onClick={() => setOpen(!open())}
          >
            {open()
              ? "Hide the old lines"
              : `${props.gone ? "Took out" : "Before:"} ${count()} ${count() === 1 ? "line" : "lines"}`}
          </button>
        </Show>
        <span class="grow" />
        <button type="button" class="btn ghost sm" onClick={props.undo}>
          Undo
        </button>
        <button type="button" class="btn sm" onClick={props.keep}>
          Keep
        </button>
      </div>
      <Show when={open()}>
        <div class="agent-bar-old">
          <For each={props.old.split("\n")}>
            {(l) => <div class="talk-line del">{l || " "}</div>}
          </For>
        </div>
      </Show>
    </div>
  );
}

export function AgentBox(props: {
  chat?: string;
  root?: string;
  lines?: Place;
  shut: () => void;
  begin?: (words: string, agent?: string) => Promise<boolean>;
}) {
  let field: HTMLTextAreaElement | undefined;
  const s = () => (props.chat ? session(props.chat) : undefined);
  const [words, setWords] = createSignal("");
  const [agent, setAgent] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const steps = createMemo(() => (props.chat ? (stepsOf(props.chat) ?? []) : []));
  const asked = () => steps().findLast((x): x is Said => x.kind === "said" && x.who === "person");
  /** Of this turn only. */
  const said = createMemo(() => {
    const n = asked()?.n ?? -1;
    return steps().findLast((x): x is Said => x.kind === "said" && x.who === "agent" && x.n > n);
  });
  const does = createMemo(() => {
    const d = steps().findLast((x): x is Did => x.kind === "did");
    if (!d) return "";
    const w = stepOf(d);
    return `${w.verb} ${w.about}`.trim();
  });
  const files = () => (props.chat ? changesOf(props.chat) : []);
  onMount(() => {
    if (!accounts()) void loadAccounts().catch(() => undefined);
    if (props.chat) return;
    // The code editor takes the keyboard once more after what opened this.
    requestAnimationFrame(() => field?.focus({ preventScroll: true }));
  });
  createEffect(() => {
    // Deleted elsewhere: nothing to talk to.
    if (props.chat && !s()) props.shut();
  });
  const send = async () => {
    const text = words().trim();
    if (!text || busy()) return;
    setBusy(true);
    const ok = props.chat
      ? await say(props.chat, text)
      : await props.begin?.(text, agent() || undefined);
    setBusy(false);
    if (ok) setWords("");
  };
  const range = () => {
    const l = props.lines;
    return !l ? "" : l.from === l.to ? `Line ${l.from}` : `Lines ${l.from} to ${l.to}`;
  };
  return (
    <div class="talk-card agent-box" data-session={props.chat}>
      <div class="agent-box-top">
        <Show when={s()} fallback={<span class="strong">Ask about {range().toLowerCase()}</span>}>
          {(x) => (
            <>
              <AgentMark agent={x().agent} size={14} />
              <span class="strong">{nameOf(x().agent)}</span>
              <span class={`agent-state ${x().state}`} role="status">
                {stateWord(x())}
              </span>
              <span class="meta truncate">{x().running ? does() : ""}</span>
            </>
          )}
        </Show>
        <span class="grow" />
        <Show when={props.chat}>
          <button
            type="button"
            class="btn ghost sm"
            title="All its steps, in the agents' window"
            onClick={() => openSession(props.chat ?? "")}
          >
            Steps
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          title={props.chat ? "Put it away; it stays in the list" : "Close"}
          aria-label={props.chat ? "Put it away" : "Close"}
          onClick={props.shut}
        >
          <Icon name="close" size={14} />
        </button>
      </div>
      <Show when={asked()}>{(x) => <div class="agent-box-mine selectable">{x().text}</div>}</Show>
      <Show when={said()}>{(x) => <Words s={x()} chat={props.chat ?? ""} whole={true} />}</Show>
      <Show when={s()?.error}>{(x) => <p class="act-note bad">{x()}</p>}</Show>
      <Show when={s()?.note}>{(n) => <p class="act-note bad">{noteText(n())}</p>}</Show>
      <For each={s()?.asks ?? []}>
        {(q) => <Question q={q} chat={props.chat ?? ""} agent={s()?.agent ?? ""} />}
      </For>
      <Show when={files().length && !s()?.running}>
        <div class="agent-box-top">
          <span class="fg2 truncate">
            Changed{" "}
            {files().length === 1 ? files()[0]?.path.split("/").pop() : `${files().length} files`}
          </span>
          <span class="grow" />
          <button type="button" class="btn ghost sm" onClick={() => void undo(props.chat ?? "")}>
            Undo
          </button>
          <button type="button" class="btn sm" onClick={() => void keep(props.chat ?? "")}>
            Keep
          </button>
        </div>
      </Show>
      <TalkBox
        foot={
          <>
            <Show when={!props.chat}>
              <Select
                quiet
                label="Account"
                empty="No agent"
                value={agent() || (accountFor(props.root ?? "")?.id ?? "")}
                options={accountsFor(props.root ?? "").map((a) => ({
                  value: a.id,
                  label: a.name,
                  sign: () => <AgentMark agent={a.id} />,
                }))}
                onChange={setAgent}
              />
            </Show>
            <span class="grow" />
            <SendButton
              label={s()?.running ? "Say it next" : props.chat ? "Send" : "Ask"}
              off={!words().trim() || busy()}
              send={() => void send()}
              stop={s()?.running ? () => void stop(props.chat ?? "") : undefined}
            />
          </>
        }
      >
        <WordsField
          ref={(el) => {
            field = el;
          }}
          value={words()}
          set={setWords}
          send={() => void send()}
          cancel={() => !words().trim() && !props.chat && props.shut()}
          label={props.chat ? "Reply here" : "What to ask or change"}
          place={props.chat ? "Reply here" : "Ask, or say what to change"}
        />
      </TalkBox>
    </div>
  );
}
