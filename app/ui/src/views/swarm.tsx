/**
 * A swarm in the session that leads it (ADR-0115, ADR-0116): the parts before
 * the person agrees, and after that how each one stands and what one can do
 * with it.
 */
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import type { Offer } from "../core/agentOffers";
import { accountsFor, nameOf, openSession, say, session } from "../core/agents";
import { type Choice, nameAt, stateWord } from "../core/agentText";
import { askConfirm } from "../core/confirm";
import { openFolder } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { call } from "../core/rpc";
import {
  askToMend,
  bringAll,
  bringIn,
  changePart,
  fine,
  goOn,
  leaveOut,
  openIn,
  plannedOf,
  putAway,
  putTrialAway,
  readyOf,
  reviewOf,
  setReview,
  stopPart,
  type TeamOf,
  type TeamPart,
  type Trial,
  teamWords,
  tryAll,
  type Want,
  worthTrying,
} from "../core/swarm";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Select } from "../kit/Select";
import { ModelPick } from "./agentChoice";
import { AgentMark } from "./agentMark";

const titles = (parts: readonly TeamPart[], names: readonly string[]) =>
  names.map((n) => parts.find((p) => p.name === n)?.title ?? n).join(", ");

type Change = (id: string, value: unknown) => void;
/** An account and its model, for a part or for the review. */
function WhoPick(props: {
  /** For what, as said to screen readers. */
  label: string;
  root: string;
  agent: string;
  want: Want;
  /** What is chosen when no agent is. */
  nobody?: string;
  give: (agent: string) => void;
  change: Change;
}) {
  const [offer, setOffer] = createSignal<Choice[]>([]);
  const wanted = createMemo(() => JSON.stringify([props.agent, props.root, props.want]));
  createEffect(
    on(wanted, async (mine) => {
      const { agent, root, want } = props;
      if (!agent) return setOffer([]);
      const ask = (ask: boolean) =>
        call<Offer | null>("ai.options", { agent, root, want, ask }, ask ? 90_000 : 20_000).catch(
          () => null,
        );
      // Its program is started only when nothing is known of it.
      const o = (await ask(false)) ?? (mine === wanted() ? await ask(true) : null);
      if (mine === wanted()) setOffer(o?.options ?? []);
    }),
  );
  const list = () =>
    offer().filter((c) => c.category === "model" || c.category === "thought_level");
  return (
    <span class="swarm-who">
      <Select
        quiet
        label={props.label}
        value={props.agent}
        options={[
          ...accountsFor(props.root).map((a) => ({
            value: a.id,
            label: a.name,
            sign: () => <AgentMark agent={a.id} size={14} />,
          })),
          ...(props.nobody ? [{ value: "", label: props.nobody }] : []),
        ]}
        onChange={props.give}
      />
      <ModelPick
        list={list()}
        change={(id, v) =>
          props.change(list().find((c) => c.id === id)?.category === "model" ? "model" : id, v)
        }
      />
    </span>
  );
}

/** What the agent of a part is told and how its work is checked, to be changed. */
function Told(props: { chat: string; p: TeamPart }) {
  // An answer that comes while one writes does not put the old words back.
  const brief = createMemo(() => props.p.brief);
  const check = createMemo(() => props.p.check ?? "");
  const save = (to: { brief?: string; check?: string }) =>
    void changePart(props.chat, props.p.name, to);
  return (
    <div class="swarm-more">
      <textarea
        class="input"
        rows={5}
        aria-label={`What the agent of ${props.p.title} is told`}
        value={brief()}
        onChange={(e) => {
          const now = e.currentTarget.value.trim();
          if (now) save({ brief: now });
          else e.currentTarget.value = brief();
        }}
      />
      <label>
        <span class="meta">Checked with</span>
        <input
          class="input mono"
          spellcheck={false}
          placeholder="No check, for example ./mvnw test"
          aria-label={`Command that checks ${props.p.title}`}
          value={check()}
          onChange={(e) => save({ check: e.currentTarget.value.trim() })}
        />
      </label>
    </div>
  );
}

/** What is proposed: who does which part with which model, and what may be left out. */
export function SwarmPlan(props: { chat: string; title: string }) {
  const parts = () => plannedOf(props.chat);
  const [, ...more] = props.title.split("\n");
  // Said when it is not simply the folder of the session.
  const places = () => parts().some((p) => p.root !== session(props.chat)?.root);
  const review = () => reviewOf(props.chat);
  return (
    <>
      <p class="agent-card-text">
        {parts().length === 1
          ? "Let one agent work on this?"
          : `Let ${parts().length} agents work on this?`}
      </p>
      <ol class="swarm-plan">
        <Rows each={parts()} by={(p) => p.name}>
          {(p) => (
            <li>
              <details>
                <summary>
                  <Icon name="chevron" size={12} />
                  <span class="truncate" title={p().title}>
                    {p().title}
                  </span>
                  <Show when={p().size && p().size !== "usual"}>
                    <span
                      class="swarm-size"
                      title={
                        p().size === "small"
                          ? "Simple work: a quick model is enough"
                          : "Heavy work: it needs a strong model"
                      }
                    >
                      {p().size}
                    </span>
                  </Show>
                </summary>
                <Told chat={props.chat} p={p()} />
              </details>
              <WhoPick
                label={`Who does ${p().title}`}
                root={p().root}
                agent={p().agent}
                want={p().want ?? {}}
                give={(agent) => void changePart(props.chat, p().name, { agent })}
                change={(id, v) => void changePart(props.chat, p().name, { want: { [id]: v } })}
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
                <span class="meta swarm-when truncate">
                  {[
                    places() && `In ${nameAt(p().root)}`,
                    p().after.length && `After ${titles(parts(), p().after)}`,
                  ]
                    .filter(Boolean)
                    .join(". ")}
                </span>
              </Show>
              <Show when={p().skills?.length}>
                <span class="meta swarm-when truncate" title="Its agent works by these skills">
                  Skills: {p().skills?.join(", ")}
                </span>
              </Show>
              <Show when={p().check}>
                <span class="meta swarm-when truncate" title={`This is run: ${p().check}`}>
                  Checked with <span class="mono">{p().check}</span>
                </span>
              </Show>
            </li>
          )}
        </Rows>
      </ol>
      <div class="swarm-review">
        <span class="grow truncate" title="Another session reads each part before you do">
          Reviewed by
        </span>
        <WhoPick
          label="Who reviews the parts"
          root={parts()[0]?.root ?? ""}
          agent={review()?.agent ?? ""}
          want={review()?.want ?? {}}
          nobody="Nobody"
          give={(agent) => void setReview(props.chat, agent)}
          change={(id, v) => void setReview(props.chat, review()?.agent ?? "", { [id]: v })}
        />
      </div>
      <p class="meta swarm-say">
        Each works in a copy of its own. Nothing reaches your files until you bring it in.
        {parts().some((p) => p.check) ? " The checks are run on this computer." : ""}{" "}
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

export function Swarm(props: { t: TeamOf }) {
  const parts = () => props.t.parts.filter((p) => p.state !== "planned");
  // One that waits for a new plan may do so for days: it holds up nothing.
  const busy = () => parts().some((p) => p.state === "works" || (p.state === "waits" && !p.held));
  const [open, setOpen] = createSignal(true);
  const [joins, setJoins] = createSignal(false);
  const [tries, setTries] = createSignal(false);
  return (
    <section class="agent-swarm" aria-label="The swarm">
      <div class="shelf-line">
        <button
          type="button"
          class="shelf-row"
          aria-expanded={open()}
          title={props.t.goal}
          onClick={() => setOpen(!open())}
        >
          <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
          <span class="strong">Swarm</span>
          <span class="meta truncate grow">{teamWords(parts())}</span>
        </button>
        <Show when={worthTrying(props.t)}>
          <button
            type="button"
            class="btn sm"
            title="Merge what is ready in a copy of its own and run the checks there. Your files stay as they are."
            disabled={tries()}
            onClick={() => {
              setTries(true);
              void tryAll(props.t.chat).finally(() => setTries(false));
            }}
          >
            Try together
          </button>
        </Show>
        <Show when={!busy() && readyOf(parts()).length > 1}>
          <button
            type="button"
            class="btn sm"
            title="Merge every part that is ready into the branch you are on, one after the other"
            disabled={joins()}
            onClick={() => {
              setJoins(true);
              void bringAll(props.t.chat, parts()).finally(() => setJoins(false));
            }}
          >
            Bring all in
          </button>
        </Show>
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
          <Rows each={props.t.trials ?? []} by={(t) => t.id}>
            {(t) => <Together t={props.t} all={t()} />}
          </Rows>
        </div>
      </Show>
    </section>
  );
}

const CLOCK = new Intl.DateTimeFormat(undefined, {
  weekday: "short",
  hour: "2-digit",
  minute: "2-digit",
});
const heldWords = (h: NonNullable<TeamPart["held"]>) =>
  `${h.percent} % of ${h.label} used${h.resets ? `, new ${CLOCK.format(h.resets)}` : ""}`;

/** All that is ready in one copy: whether it goes together, before it reaches one's files. */
function Together(props: { t: TeamOf; all: Trial }) {
  const all = () => props.all;
  const named = (names: readonly string[]) => titles(props.t.parts, names);
  const bad = () => all().checks.filter((c) => !c.ok);
  const wrong = () => !!all().clash.length || !!bad().length;
  const word = (): [string, string] => {
    if (all().state === "checks") return ["checking", ""];
    if (all().state === "stopped") return ["stopped", ""];
    if (all().old) return ["out of date", ""];
    if (wrong()) return ["do not go together", "failed"];
    if (all().note) return ["to look at", "asks"];
    return ["go together", "done"];
  };
  const about = () => {
    if (all().note) return all().note as string;
    if (all().clash.length) return `${named(all().clash)}: changed the same lines as the others`;
    if (bad().length)
      return `Fails: ${bad()
        .map((c) => c.command)
        .join(", ")}`;
    if (all().state === "checks") return named(all().parts);
    const n = all().checks.length;
    const checked = n ? `${n} ${n === 1 ? "check" : "checks"} passed` : "nothing was checked";
    return fine(all()) ? `${all().parts.length} parts, ${checked}` : named(all().parts);
  };
  const [output, setOutput] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const by = async (job: Promise<unknown>) => {
    setBusy(true);
    await job;
    setBusy(false);
  };
  const compare = async () =>
    (await import("../editor/gitActions")).compareOnPage(all().root, all().base, all().branch);
  const more = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect();
    const items: MenuEntry[] = [
      {
        label: output() ? "Hide the output of the checks" : "Show the output of the checks",
        icon: "terminal",
        disabled: !all().checks.length,
        reason: "Nothing was checked",
        run: () => setOutput(!output()),
      },
      {
        label: "Open this copy as a project",
        icon: "folder",
        about: "To run and debug all of it",
        run: () => openFolder(all().dir),
      },
      {
        label: "Open a terminal in it",
        icon: "terminal",
        run: () => void import("../editor/terminal").then((m) => m.openTerminalAt(all().dir)),
      },
      "-",
      {
        label: "Try again",
        icon: "reload",
        run: () => void by(tryAll(props.t.chat)),
      },
      {
        label: "Put the copy away",
        icon: "close",
        about: "The parts and their branches stay",
        run: () => void by(putTrialAway(props.t.chat)),
      },
    ];
    openContextMenu(r.left, r.bottom + 3, items, { above: r.top - 3, back: e.currentTarget });
  };
  return (
    <>
      <div class="shelf-line agent-file swarm-part swarm-all">
        <button
          type="button"
          class="shelf-row"
          title={[about(), `In ${all().dir}`].join("\n\n")}
          aria-expanded={output()}
          aria-label="All parts together"
          disabled={!all().checks.length}
          onClick={() => setOutput(!output())}
        >
          <Icon name="layers" size={14} />
          <span class="truncate">All together</span>
          <span class={`swarm-word ${word()[1]}`}>{word()[0]}</span>
          <span class="meta truncate grow">{about()}</span>
        </button>
        <Show when={wrong() && !all().old && all().state === "done"}>
          <button
            type="button"
            class="btn sm"
            title="Tell the agent that leads what does not go together; it sends the part back that has to change"
            disabled={busy()}
            onClick={() => void by(say(props.t.chat, askToMend(all(), named)))}
          >
            Have it mended
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="See all that changes"
          aria-label="What all parts change together"
          onClick={() => void compare()}
        >
          <Icon name="compare" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="More for all together"
          aria-label="More for all together"
          aria-haspopup="menu"
          onClick={more}
        >
          <Icon name="more" size={14} />
        </button>
      </div>
      <Show when={output()}>
        <For each={all().checks}>
          {(c) => (
            <pre class="swarm-output selectable">
              {`${c.command}: ${c.ok ? "passed" : "failed"}\n${c.said || "It said nothing."}`}
            </pre>
          )}
        </For>
      </Show>
    </>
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
  /** The session that is at it: its own, or the one that reviews. */
  const now = () => (p().state === "works" && p().stage === "reviews" && p().reviewer) || p().chat;
  const its = () => (now() ? session(now() as string) : undefined);
  const asks = () => its()?.state === "asks";
  const look = () => p().state === "done" && openIn(p());
  const word = () => {
    if (look()) return "to look at";
    if (p().held) return "held";
    if (p().state !== "works") return WORDS[p().state];
    if (asks()) return "asks you";
    const s = its();
    switch (p().stage) {
      case "checks":
        return "checking";
      case "reviews":
        return "in review";
      case "mends":
        return "mending";
    }
    // Its agent is through; what it did is being committed.
    return s ? (s.running ? stateWord(s) : "finishing") : WORDS.works;
  };
  const about = () => {
    if (p().note) return p().note as string;
    if (p().held) return heldWords(p().held as NonNullable<TeamPart["held"]>);
    const before = props.t.parts.filter(
      (x) => p().after.includes(x.name) && !["done", "brought"].includes(x.state),
    );
    if (p().state === "waits" && before.length)
      return `After ${titles(
        before,
        before.map((x) => x.name),
      )}`;
    if (p().state === "done") {
      const seen = [p().checked?.ok && "checked", p().reviewed?.ok && "reviewed"].filter(Boolean);
      if (seen.length) return `${nameOf(p().agent)}, ${seen.join(" and ")}`;
    }
    if (p().state === "works" && p().stage === "checks") return p().check ?? "";
    return nameOf((p().state === "works" && p().stage === "reviews" && its()?.agent) || p().agent);
  };
  const [output, setOutput] = createSignal(false);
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
        label: "Read the review",
        icon: "info",
        disabled: !p().reviewer,
        reason: "It was not reviewed",
        run: () => p().reviewer && openSession(p().reviewer as string),
      },
      {
        label: output() ? "Hide the output of its check" : "Show the output of its check",
        icon: "terminal",
        disabled: !p().checked,
        reason: p().check ? "It was not run yet" : "This part has no check",
        run: () => setOutput(!output()),
      },
      {
        label: "See what it changed",
        icon: "compare",
        disabled: !p().branch,
        reason: "It changed nothing yet",
        run: () => void compare(),
      },
      "-",
      ...(p().state === "failed" && p().branch
        ? [
            {
              label: "Bring in all the same",
              icon: "pull" as const,
              run: () => void by(bringIn(props.t.chat, p())),
            },
          ]
        : []),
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
    <>
      <div class="shelf-line agent-file swarm-part" data-state={p().state}>
        <button
          type="button"
          class="shelf-row"
          title={[p().title, p().note, p().brief].filter(Boolean).join("\n\n")}
          disabled={!now()}
          aria-label={`Open the session of ${p().title}`}
          onClick={() => now() && openSession(now() as string)}
        >
          <AgentMark agent={p().agent} size={14} />
          <span class="truncate" classList={{ gone: p().state === "dropped" }}>
            {p().title}
          </span>
          <span class={`swarm-word ${asks() || look() || p().held ? "asks" : p().state}`}>
            {word()}
          </span>
          <span class="meta truncate grow">{about()}</span>
        </button>
        <Show when={asks()}>
          <button type="button" class="btn sm primary" onClick={() => openSession(now() as string)}>
            Answer
          </button>
        </Show>
        <Show when={look() && p().reviewed?.ok === false && p().reviewer}>
          {(chat) => (
            <button
              type="button"
              class="btn sm"
              title="What the reviewer still wants changed"
              onClick={() => openSession(chat())}
            >
              Review
            </button>
          )}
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
        <Show when={p().held && p().state === "waits"}>
          <button
            type="button"
            class="btn sm"
            title="Begin it now, however much of the plan is used"
            disabled={busy()}
            onClick={() => void by(goOn(props.t.chat, p().name))}
          >
            Begin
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
      <Show when={output() && p().checked}>
        {(v) => <pre class="swarm-output selectable">{v().said || "It said nothing."}</pre>}
      </Show>
    </>
  );
}
