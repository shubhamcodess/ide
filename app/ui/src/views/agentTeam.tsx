/**
 * A team of agents in the session that leads it (ADR-0115): the parts before
 * the person agrees, and after that how each one stands and what one can do
 * with it.
 */
import { createSignal, Show } from "solid-js";
import { accountsFor, nameOf, openSession, session } from "../core/agents";
import {
  bringIn,
  giveTo,
  goOn,
  leaveOut,
  plannedOf,
  putAway,
  stopPart,
  type TeamOf,
  type TeamPart,
  teamWords,
} from "../core/agentTeam";
import { nameAt, stateWord } from "../core/agentText";
import { askConfirm } from "../core/confirm";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Select } from "../kit/Select";
import { AgentMark } from "./agentMark";

const titles = (parts: readonly TeamPart[], names: readonly string[]) =>
  names.map((n) => parts.find((p) => p.name === n)?.title ?? n).join(", ");

/** What is proposed: who does which part, and what may be left out. */
export function TeamPlan(props: { chat: string; title: string }) {
  const parts = () => plannedOf(props.chat);
  const [head, ...more] = props.title.split("\n");
  const places = () => new Set(parts().map((p) => p.root)).size > 1;
  return (
    <>
      <p class="agent-card-text">{head}</p>
      <ol class="team-plan">
        <Rows each={parts()} by={(p) => p.name}>
          {(p) => (
            <li>
              <details>
                <summary>
                  <Icon name="chevron" size={12} />
                  <span class="truncate" title={p().title}>
                    {p().title}
                  </span>
                </summary>
                <p class="team-brief selectable">{p().brief}</p>
              </details>
              <Select
                quiet
                label={`Who does ${p().title}`}
                value={p().agent}
                options={accountsFor(p().root).map((a) => ({
                  value: a.id,
                  label: a.name,
                  sign: () => <AgentMark agent={a.id} size={14} />,
                }))}
                onChange={(v) => void giveTo(props.chat, p().name, v)}
              />
              <Show when={parts().length > 1}>
                <button
                  type="button"
                  class="icon-btn"
                  title="Leave this part out"
                  aria-label={`Leave out ${p().title}`}
                  onClick={() => void leaveOut(props.chat, p().name)}
                >
                  <Icon name="close" size={12} />
                </button>
              </Show>
              <Show when={places() || p().after.length}>
                <span class="meta team-when truncate">
                  {[
                    places() && `In ${nameAt(p().root)}`,
                    p().after.length && `After ${titles(parts(), p().after)}`,
                  ]
                    .filter(Boolean)
                    .join(". ")}
                </span>
              </Show>
            </li>
          )}
        </Rows>
      </ol>
      <p class="meta team-say">
        Each works in a copy of its own. Nothing reaches your files until you bring it in.{" "}
        {more.join(" ")}
      </p>
    </>
  );
}

const WORDS = {
  planned: "planned",
  waits: "waits",
  works: "works",
  done: "ready",
  failed: "failed",
  stopped: "stopped",
  brought: "brought in",
  dropped: "put away",
} as const;

export function Team(props: { t: TeamOf }) {
  const parts = () => props.t.parts.filter((p) => p.state !== "planned");
  const busy = () => parts().some((p) => p.state === "works" || p.state === "waits");
  const [open, setOpen] = createSignal(true);
  return (
    <section class="agent-team" aria-label="The team">
      <div class="shelf-line">
        <button
          type="button"
          class="shelf-row"
          aria-expanded={open()}
          title={props.t.goal}
          onClick={() => setOpen(!open())}
        >
          <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
          <span class="strong">Team</span>
          <span class="meta truncate grow">{teamWords(parts())}</span>
        </button>
        <Show when={busy()}>
          <button
            type="button"
            class="btn ghost sm"
            title="Stop every part; what is done stays"
            onClick={() => void stopPart(props.t.chat)}
          >
            Stop all
          </button>
        </Show>
      </div>
      <Show when={open()}>
        <div class="agent-files">
          <Rows each={parts()} by={(p) => p.name}>
            {(p) => <Part t={props.t} p={p()} />}
          </Rows>
        </div>
      </Show>
    </section>
  );
}

function Part(props: { t: TeamOf; p: TeamPart }) {
  const p = () => props.p;
  const [busy, setBusy] = createSignal(false);
  const by = async (job: Promise<unknown>) => {
    setBusy(true);
    await job;
    setBusy(false);
  };
  const its = () => (p().chat ? session(p().chat as string) : undefined);
  const asks = () => its()?.state === "asks";
  const word = () => {
    const s = its();
    // Its agent is through; what it did is being committed.
    if (p().state === "works" && s && !s.running) return "finishing";
    if (p().state === "works" && s) return asks() ? "asks you" : stateWord(s);
    return WORDS[p().state];
  };
  const about = () => {
    if (p().note) return p().note as string;
    const before = props.t.parts.filter(
      (x) => p().after.includes(x.name) && !["done", "brought"].includes(x.state),
    );
    if (p().state === "waits" && before.length)
      return `After ${titles(
        before,
        before.map((x) => x.name),
      )}`;
    return nameOf(p().agent);
  };
  const ready = () => p().state === "done" && !!p().branch;
  const still = () => p().state === "failed" || p().state === "stopped";
  const compare = async () => {
    const m = await import("../editor/gitActions");
    if (p().branch) m.compareOnPage(p().root, p().base ?? "HEAD", p().branch as string);
  };
  const away = async () => {
    const yes = await askConfirm({
      title: `Put "${p().title}" away?`,
      body: p().branch
        ? `Its copy of the project goes away. What it did stays on the branch ${p().branch}.`
        : "It was not begun; nothing is lost.",
      action: "Put away",
    });
    if (yes) await by(putAway(props.t.chat, p().name));
  };
  const over = () => p().state === "brought" || p().state === "dropped";
  const more = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect();
    const items: MenuEntry[] = [
      {
        label: "Open its session",
        icon: "agent",
        disabled: !p().chat,
        reason: "It is not begun",
        run: () => p().chat && openSession(p().chat as string),
      },
      {
        label: "See what it changed",
        icon: "compare",
        disabled: !p().branch,
        reason: "It changed nothing yet",
        run: () => void compare(),
      },
      "-",
      {
        label: "Bring in, not committed",
        icon: "pull",
        about: "Its changes are put in your files; you commit them",
        disabled: !p().branch || over() || p().state === "works",
        reason: over() ? "It is through" : "It is not done yet",
        run: () => void by(bringIn(props.t.chat, p(), true)),
      },
      {
        label: "Put away…",
        icon: "close",
        disabled: over(),
        reason: "It is through",
        run: () => void away(),
      },
    ];
    openContextMenu(r.left, r.bottom + 3, items, { above: r.top - 3, back: e.currentTarget });
  };
  return (
    <div class="shelf-line agent-file team-part" data-state={p().state}>
      <button
        type="button"
        class="shelf-row"
        title={[p().title, p().note, p().brief].filter(Boolean).join("\n\n")}
        disabled={!p().chat}
        aria-label={`Open the session of ${p().title}`}
        onClick={() => p().chat && openSession(p().chat as string)}
      >
        <AgentMark agent={p().agent} size={14} />
        <span class="truncate" classList={{ gone: p().state === "dropped" }}>
          {p().title}
        </span>
        <span class={`team-word ${asks() ? "asks" : p().state}`}>{word()}</span>
        <span class="meta truncate grow">{about()}</span>
      </button>
      <Show when={asks()}>
        <button
          type="button"
          class="btn sm primary"
          onClick={() => openSession(p().chat as string)}
        >
          Answer
        </button>
      </Show>
      <Show when={ready()}>
        <button
          type="button"
          class="icon-btn"
          title="See what it changed"
          aria-label={`What ${p().title} changed`}
          onClick={() => void compare()}
        >
          <Icon name="compare" size={14} />
        </button>
        <button
          type="button"
          class="btn sm"
          title={`Merge ${p().branch} into the branch you are on`}
          disabled={busy()}
          onClick={() => void by(bringIn(props.t.chat, p()))}
        >
          Bring in
        </button>
      </Show>
      <Show when={still()}>
        <button
          type="button"
          class="btn sm"
          title="Its agent goes on where it was"
          disabled={busy()}
          onClick={() => void by(goOn(props.t.chat, p().name))}
        >
          Go on
        </button>
      </Show>
      <Show when={p().state === "works" || p().state === "waits"}>
        <button
          type="button"
          class="icon-btn"
          title="Stop this part"
          aria-label={`Stop ${p().title}`}
          onClick={() => void stopPart(props.t.chat, p().name)}
        >
          <Icon name="stop" size={13} />
        </button>
      </Show>
      <button
        type="button"
        class="icon-btn"
        title="More for this part"
        aria-label={`More for ${p().title}`}
        aria-haspopup="menu"
        onClick={more}
      >
        <Icon name="more" size={14} />
      </button>
    </div>
  );
}
