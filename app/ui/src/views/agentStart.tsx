/**
 * Where a session begins, and where all of them are in sight (ADR-0098): the
 * box in the middle, below it what is at work now, and the latest ones.
 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import {
  answer,
  isHere,
  nameOf,
  openSession,
  select,
  sessions,
  stepsOf,
  stop,
  wantSteps,
} from "../core/agents";
import {
  type Asked,
  type Did,
  lasted,
  projectsOf,
  type Said,
  type Session,
  sayProjects,
  shortAgo,
  stateWord,
  stepOf,
  titleOf,
} from "../core/agentText";
import { say } from "../core/places";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { StateSign } from "./agentList";
import { AgentMark } from "./agentMark";
import { Talk } from "./agentTalk";

export function Fresh() {
  return (
    <div class="agent-start">
      <div class="agent-start-in">
        <h2>What shall be done?</h2>
        <Talk />
        <Live />
        <Recent />
      </div>
    </div>
  );
}

/** Those at work, those that ask, and those that changed something nobody looked at. */
export const liveOnes = () =>
  sessions().filter((s) => s.running || s.state === "asks" || s.files.length > 0);

function Live() {
  const list = createMemo(liveOnes);
  const [now, setNow] = createSignal(Date.now());
  const tick = window.setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(tick));
  const head = () => {
    const at = list().filter((s) => s.running && s.state !== "asks").length;
    const ask = list().filter((s) => s.state === "asks").length;
    const look = list().length - at - ask;
    return [
      ask && `${ask} ${ask === 1 ? "asks" : "ask"} you`,
      at && `${at} at work`,
      look && `${look} to look at`,
    ]
      .filter(Boolean)
      .join(", ");
  };
  return (
    <Show when={list().length}>
      <section class="live" aria-label="Sessions now">
        <div class="recent-head">
          <span class="grow">{head()}</span>
        </div>
        <div class="live-cards">
          <Rows each={list()} by={(s) => s.chat}>
            {(s) => <Card s={s()} now={now()} />}
          </Rows>
        </div>
      </section>
    </Show>
  );
}

function Card(props: { s: Session; now: number }) {
  const s = () => props.s;
  createEffect(() => wantSteps(s().chat));
  const steps = () => stepsOf(s().chat);
  const doing = () => {
    const d = steps()?.findLast((x): x is Did => x.kind === "did");
    const w = d && stepOf(d);
    return w && s().running ? w : undefined;
  };
  const since = () =>
    steps()?.findLast((x): x is Said => x.kind === "said" && x.who === "person")?.at;
  return (
    <article class="live-card" data-state={s().state} aria-label={titleOf(s())}>
      <button type="button" class="live-open" onClick={() => select(s().chat)}>
        <span class="live-title">
          <AgentMark agent={s().agent} />
          <span class="truncate grow">{titleOf(s())}</span>
          <StateSign s={s()} />
          <Show when={s().running && since()}>
            {(t) => <span class="meta num">{lasted(Math.max(0, props.now - t()))}</span>}
          </Show>
        </span>
        <span class="live-where truncate">
          {sayProjects(projectsOf(s()))}, {nameOf(s().agent)}
        </span>
        <span class="live-now truncate">
          <Show
            when={s().asks[0] ?? doing()}
            fallback={
              s().files.length ? `${say(s().files.length, "file")} changed` : stateWord(s())
            }
          >
            {(w) => {
              const about = () => {
                const x = w();
                return "title" in x ? x.title.replace(/^`(.*)`$/s, "$1") : x.about;
              };
              const verb = () => {
                const x = w();
                return "title" in x ? "Asks:" : x.verb;
              };
              return (
                <>
                  {verb()} <span class="mono">{about()}</span>
                </>
              );
            }}
          </Show>
        </span>
      </button>
      <Show when={s().asks[0]} fallback={<CardFoot s={s()} />}>
        {(q) => <CardAsk s={s()} q={q()} />}
      </Show>
    </article>
  );
}
function CardAsk(props: { s: Session; q: Asked }) {
  const of = (kind: string) => props.q.options.find((o) => o.kind?.startsWith(kind));
  /** Where something new goes is chosen where all of it can be read. */
  const several = () => props.q.options.filter((o) => o.kind === "allow_once").length > 1;
  return (
    <div class="live-foot">
      {/* A plan is agreed to where its parts can be read. */}
      <For
        each={
          props.q.plan || props.q.skill || props.q.git || several()
            ? []
            : [of("allow_once") ?? of("allow"), of("reject")]
        }
      >
        {(o, i) => (
          <Show when={o}>
            {(x) => (
              <button
                type="button"
                class="btn sm"
                classList={{ primary: i() === 0 }}
                onClick={() => void answer(props.q, x().optionId)}
              >
                {x().name}
              </button>
            )}
          </Show>
        )}
      </For>
      <span class="grow" />
      <button type="button" class="btn ghost sm" onClick={() => openSession(props.s.chat)}>
        {props.q.plan || props.q.git
          ? "See the plan"
          : props.q.skill
            ? "See the skill"
            : "Look at it"}
      </button>
    </div>
  );
}
function CardFoot(props: { s: Session }) {
  return (
    <div class="live-foot">
      <Show when={props.s.running && props.s.files.length}>
        <span class="meta">{say(props.s.files.length, "file")} changed</span>
      </Show>
      <span class="grow" />
      <Show
        when={props.s.running}
        fallback={
          <button type="button" class="btn ghost sm" onClick={() => openSession(props.s.chat)}>
            Look at it
          </button>
        }
      >
        <button type="button" class="btn ghost sm" onClick={() => void stop(props.s.chat)}>
          <Icon name="stop" size={11} /> Stop
        </button>
      </Show>
    </div>
  );
}

/** The latest few of this folder that need nothing. */
function Recent() {
  const list = createMemo(() => {
    const live = new Set(liveOnes().map((s) => s.chat));
    return sessions()
      .filter((s) => isHere(s) && !live.has(s.chat))
      .slice(0, 5);
  });
  return (
    <Show when={list().length}>
      <section class="recent" aria-label="Latest sessions">
        <div class="recent-head">
          <span class="grow">Latest</span>
        </div>
        <For each={list()}>
          {(s) => (
            <button type="button" class="recent-row" onClick={() => select(s.chat)}>
              <AgentMark agent={s.agent} />
              <span class="grow truncate">{titleOf(s)}</span>
              <span class="meta truncate">{sayProjects(projectsOf(s))}</span>
              <span class="meta num">{shortAgo(s.used)}</span>
            </button>
          )}
        </For>
      </section>
    </Show>
  );
}
