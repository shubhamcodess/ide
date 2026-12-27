/** Settings, Agents: who writes commit messages and plans for Git, and how. */
import { createEffect, createSignal, For, on, onMount, Show } from "solid-js";
import { offerOf, readOffer } from "../core/agentOffers";
import {
  agentPrefs,
  readSuggest,
  saveAgentPref,
  setCommitAgent,
  setGitAgent,
  setTermAgent,
  setTermOutput,
  suggestPause,
} from "../core/agentPrefs";
import { accountFor, accounts, folderHere, nameOf, ready } from "../core/agents";
import { valuesOf } from "../core/agentText";
import { NOBODY } from "../core/commitAgent";
import { call } from "../core/rpc";
import { Keys } from "../kit/Keys";
import { Select } from "../kit/Select";
import { Group, Line, OnOff } from "./agentParts";
import type { PageParts } from "./agentTools";

const AGENT = "ai.commit.agent";
const MODEL = "ai.commit.model";
const BODY = "ai.commit.body";
const WORDS = "ai.commit.words";
const GIT_AGENT = "ai.git.agent";
const GIT_MODEL = "ai.git.model";
const GIT_PUSH = "ai.git.push";
const GIT_FORCE = "ai.git.force";
const TERM_AGENT = "ai.terminal.agent";
const TERM_BY = "ai.terminal.by";
const USUAL_MODEL = "=usual";
const TERM_OUTPUT = "ai.terminal.output";

/** An account for one task, and the models it is known to have. */
function chosen(props: PageParts, agent: string, model: string) {
  const text = (key: string) => {
    const v = props.read(key);
    return typeof v === "string" ? v : "";
  };
  const root = folderHere;
  const writer = () => text(agent) || accountFor(root())?.id || "";
  const none = () => text(agent) === NOBODY;
  // What is known of its models already; no program is started for this.
  createEffect(
    on(writer, (id) => {
      if (id && id !== NOBODY && root()) void readOffer(id, root(), false);
    }),
  );
  const models = () => {
    const c = offerOf(writer(), root())?.options.find((o) => o.category === "model");
    const known = c ? valuesOf(c).map((v) => ({ value: v.value, label: v.name })) : [];
    const now = text(model);
    return [
      { value: "", label: "Its usual one" },
      ...known,
      ...(now && !known.some((k) => k.value === now) ? [{ value: now, label: now }] : []),
    ];
  };
  return { text, none, models };
}

interface Ways {
  /** What every agent is told, unless the person says it otherwise. */
  words: string;
  /** What is always said before it. */
  form: string;
  /** The quickest model of each account, as far as it is known. */
  quick: Record<string, string | null>;
}
interface QuickParts extends PageParts {
  /** Where its settings are. */
  by: string;
  /** For what, as said to screen readers. */
  where: string;
  id: string;
  name: string;
  /** Beside its name. */
  says?: string;
  ways: Ways;
  off: boolean;
}
/** One account for small questions: its model, and what it is told. */
function QuickAccount(props: QuickParts) {
  const [open, setOpen] = createSignal(false);
  const model = () => `${props.by}.${props.id}.model`;
  const words = () => `${props.by}.${props.id}.words`;
  const text = (key: string) => String(props.read(key) ?? "");
  onMount(() => void readOffer(props.id, folderHere(), false));
  const models = () => {
    const c = offerOf(props.id, folderHere())?.options.find((o) => o.category === "model");
    const known = c ? valuesOf(c).map((v) => ({ value: v.value, label: v.name })) : [];
    const quick = props.ways.quick[props.id];
    const now = text(model());
    return [
      {
        value: "",
        label: quick ? `Quickest: ${quick}` : quick === null ? "Quickest: not told" : "Quickest",
      },
      { value: USUAL_MODEL, label: "Its usual one" },
      ...known.filter((k, i) => known.findIndex((o) => o.value === k.value) === i),
      ...(now && now !== USUAL_MODEL && !known.some((k) => k.value === now)
        ? [{ value: now, label: now }]
        : []),
    ];
  };
  return (
    <>
      <Line
        title={props.name}
        says={[props.says, text(words()) ? "With your own instructions." : ""]
          .filter(Boolean)
          .join(" ")}
        locked={props.locked(model())}
      >
        <button
          type="button"
          class="btn ghost sm"
          aria-expanded={open()}
          disabled={props.off}
          onClick={() => setOpen(!open())}
        >
          Instructions
        </button>
        <Select
          label={`Model of ${props.name} ${props.where}`}
          off={props.locked(model()) || props.off}
          value={text(model())}
          options={models()}
          onChange={(v) => void props.save(model(), v)}
        />
      </Line>
      <Show when={open()}>
        <div class="term-words">
          <p class="meta">Always said first, so that the answer can be used:</p>
          <p class="term-words-form selectable">{props.ways.form}</p>
          <p class="meta">Then this, which you can change:</p>
          <textarea
            class="input"
            rows={6}
            aria-label={`Instructions for ${props.name} ${props.where}`}
            disabled={props.locked(words()) || props.off}
            value={text(words()) || props.ways.words}
            onChange={(e) => {
              const now = e.currentTarget.value.trim();
              if (!now) e.currentTarget.value = props.ways.words;
              void props.save(words(), now === props.ways.words.trim() ? "" : now);
            }}
          />
          <Show when={text(words()) && !props.locked(words())}>
            <button type="button" class="btn ghost sm" onClick={() => void props.save(words(), "")}>
              Back to the app's own
            </button>
          </Show>
        </div>
      </Show>
    </>
  );
}

/** Settings, Agents: plain words in the terminal. */
export function AgentTerminal(props: PageParts) {
  const text = (key: string) => String(props.read(key) ?? "");
  const none = () => text(TERM_AGENT) === NOBODY;
  const [ways, setWays] = createSignal<Ways>({ words: "", form: "", quick: {} });
  onMount(() => void call<Ways>("ai.terminal.ways", {}).then(setWays, () => undefined));
  const own = (key: string) => props.locked(`ui.agents.${key}`);
  return (
    <Group title="In the terminal">
      <Line
        title="Understood by"
        says="Turns plain words into a command on your line. It never runs one: Enter is yours. Below, the model and the instructions of each account; the quickest is found in what its maker says of its models, and where it says nothing the usual one is taken."
        locked={props.locked(TERM_AGENT)}
      >
        <Select
          label="Understood in terminals by"
          off={props.locked(TERM_AGENT)}
          value={text(TERM_AGENT)}
          options={[
            { value: "", label: "The usual account" },
            ...(accounts() ?? []).map((a) => ({ value: a.id, label: a.name })),
            { value: NOBODY, label: "No agent, off" },
          ]}
          onChange={async (v) => {
            if (!(await props.save(TERM_AGENT, v))) return;
            setTermAgent(v);
          }}
        />
      </Line>
      <For each={(accounts() ?? []).filter(ready).map((x) => x.id)}>
        {(id) => (
          <QuickAccount
            {...props}
            by={TERM_BY}
            where="in terminals"
            id={id}
            name={nameOf(id)}
            ways={ways()}
            off={none()}
          />
        )}
      </For>
      <Line
        title="Agent mode in new terminals"
        says="Commands run as always, plain words are understood without a word before them."
        locked={own("terminal_mode")}
      >
        <OnOff
          label="Agent mode in new terminals"
          on={agentPrefs().terminal_mode}
          off={own("terminal_mode") || none()}
          set={(v) => void saveAgentPref("terminal_mode", v)}
        />
      </Line>
      <Line
        title="Word before plain words"
        says="Works without agent mode as well. Leave it empty for none."
        locked={own("terminal_word")}
      >
        <input
          class="input mono num"
          aria-label="Word before plain words"
          disabled={own("terminal_word") || none()}
          value={agentPrefs().terminal_word}
          onChange={(e) =>
            void saveAgentPref("terminal_word", e.currentTarget.value.replace(/\s/g, ""))
          }
        />
      </Line>
      <Line
        title="The last output may be sent"
        says="Only when you press What went wrong? there. It can hold what a program printed, also secrets."
        locked={props.locked(TERM_OUTPUT)}
      >
        <OnOff
          label="The last output may be sent"
          on={props.read(TERM_OUTPUT) !== false}
          off={props.locked(TERM_OUTPUT) || none()}
          set={async (v) => {
            if (await props.save(TERM_OUTPUT, v)) setTermOutput(v);
          }}
        />
      </Line>
      <Line
        title="Say so in new terminals"
        says="One line below, until the first command."
        locked={own("terminal_hint")}
      >
        <OnOff
          label="Say so in new terminals"
          on={agentPrefs().terminal_hint}
          off={own("terminal_hint") || none()}
          set={(v) => void saveAgentPref("terminal_hint", v)}
        />
      </Line>
    </Group>
  );
}

interface Pace {
  ms: number | null;
  shown: number;
  taken: number;
}
/** How fast it was here, measured, and how much of it was of use. */
export const paceOf = (p?: Pace) =>
  p?.ms
    ? `Answers in ${p.ms < 950 ? `${Math.max(0.1, Math.round(p.ms / 100) / 10)}` : (p.ms / 1000).toFixed(1)} s here; ${p.shown} shown, ${p.taken} taken since the start.${
        p.ms > 3000 ? " Slow for while you type: better by the key." : ""
      }`
    : "";

/** Settings, Agents: code ahead of the cursor. */
export function AgentSuggest(props: PageParts) {
  const text = (key: string) => String(props.read(`ai.suggest.${key}`) ?? "");
  const locked = (key: string) => props.locked(`ai.suggest.${key}`);
  const save = async (key: string, v: unknown) => {
    if (await props.save(`ai.suggest.${key}`, v)) readSuggest(props.read);
  };
  const none = () => text("agent") === NOBODY;
  const [ways, setWays] = createSignal<Ways & { copilot?: boolean; paces?: Record<string, Pace> }>({
    words: "",
    form: "",
    quick: {},
  });
  onMount(() => {
    const quick = call<Ways>("ai.terminal.ways", {}).then(
      (w) => w.quick,
      () => ({}),
    );
    void call<Ways>("ai.suggest.state", {}).then(
      async (s) => setWays({ ...s, quick: await quick }),
      () => undefined,
    );
  });
  const list = () => props.read("ai.suggest.not_in");
  return (
    <Group title="While you write code">
      <Line
        title="Suggested by"
        says="Grey code ahead of the cursor. The text around the cursor is sent to the agent; files of keys and passwords never are."
        locked={locked("agent")}
      >
        <Select
          label="Code suggested by"
          off={locked("agent")}
          value={text("agent")}
          options={[
            { value: "", label: "The usual account" },
            ...(accounts() ?? []).map((a) => ({ value: a.id, label: a.name })),
            { value: NOBODY, label: "No agent, off" },
          ]}
          onChange={(v) => void save("agent", v)}
        />
      </Line>
      <Line
        title="When"
        says="Copilot's own suggestion program is made to answer by itself. Other agents count every question against your plan, and their makers mean a sign-in for ordinary use by a person: ask them with the key, unless your terms allow more."
        locked={locked("when")}
      >
        <Select
          label="When code is suggested"
          off={locked("when") || none()}
          value={text("when")}
          options={[
            { value: "", label: ways().copilot ? "Copilot by itself, others by key" : "By key" },
            { value: "key", label: "Only by key" },
            { value: "pause", label: "By itself, after a pause" },
          ]}
          onChange={(v) => void save("when", v)}
        />
      </Line>
      <Line
        title="Pause before it comes by itself"
        says="In milliseconds."
        locked={locked("pause")}
      >
        <input
          class="input mono num"
          type="number"
          min={100}
          max={10000}
          step={100}
          aria-label="Pause before it comes by itself"
          disabled={locked("pause") || none() || text("when") === "key"}
          value={suggestPause()}
          onChange={(e) => {
            const n = Math.round(Number(e.currentTarget.value));
            if (n >= 100 && n <= 10_000) void save("pause", n);
            else e.currentTarget.value = String(suggestPause());
          }}
        />
      </Line>
      <Line
        title="Not by itself in"
        says="Endings of files, such as md, properties. The key works there all the same."
        locked={locked("not_in")}
      >
        <input
          class="input mono"
          aria-label="Not by itself in"
          disabled={locked("not_in") || none() || text("when") === "key"}
          value={(Array.isArray(list()) ? (list() as unknown[]) : []).join(", ")}
          onChange={(e) =>
            void save(
              "not_in",
              e.currentTarget.value
                .split(/[\s,]+/)
                .map((x) => x.replace(/^\*?\./, ""))
                .filter(Boolean),
            )
          }
        />
      </Line>
      <For each={(accounts() ?? []).filter(ready).map((x) => x.id)}>
        {(id) => (
          <QuickAccount
            {...props}
            by="ai.suggest.by"
            where="for suggestions"
            id={id}
            name={nameOf(id)}
            says={paceOf(ways().paces?.[id])}
            ways={ways()}
            off={none()}
          />
        )}
      </For>
      <Line
        title="Keys"
        says="Change them in Settings, Keymap. Tab takes the grey code also while a list is open; Enter takes from the list. Escape puts it away."
        locked={false}
      >
        <span class="suggest-keys">
          <For
            each={[
              ["suggest.ask", "ask"],
              ["suggest.all", "all"],
              ["suggest.word", "a word"],
              ["suggest.line", "a line"],
              ["suggest.next", "another"],
            ]}
          >
            {([command, name]) => (
              <span>
                <Keys command={command} /> {name}
              </span>
            )}
          </For>
        </span>
      </Line>
    </Group>
  );
}

/** Settings, Agents: who turns words into a plan for Git, and what a plan may do. */
export function AgentGit(props: PageParts) {
  const { text, none, models } = chosen(props, GIT_AGENT, GIT_MODEL);
  return (
    <Group title="Ask Git">
      <Line
        title="Understood by"
        says="Turns your words into a plan, sorts changes into commits and writes pull requests. It never runs Git itself."
        locked={props.locked(GIT_AGENT)}
      >
        <Select
          label="Understood by"
          off={props.locked(GIT_AGENT)}
          value={text(GIT_AGENT)}
          options={[
            { value: "", label: "The usual account" },
            ...(accounts() ?? []).map((a) => ({ value: a.id, label: a.name })),
            { value: NOBODY, label: "No agent, plain words only" },
          ]}
          onChange={async (v) => {
            if (!(await props.save(GIT_AGENT, v))) return;
            setGitAgent(v);
            if (text(GIT_MODEL) && !props.locked(GIT_MODEL)) await props.save(GIT_MODEL, "");
          }}
        />
      </Line>
      <Line title="Model" says="" locked={props.locked(GIT_MODEL)}>
        <Select
          label="Model for Git"
          off={props.locked(GIT_MODEL) || none()}
          value={text(GIT_MODEL)}
          options={models()}
          onChange={(v) => void props.save(GIT_MODEL, v)}
        />
      </Line>
      <Line
        title="Plans may push"
        says="Each plan is still shown first."
        locked={props.locked(GIT_PUSH)}
      >
        <OnOff
          label="Plans may push"
          on={props.read(GIT_PUSH) !== false}
          off={props.locked(GIT_PUSH)}
          set={(v) => void props.save(GIT_PUSH, v)}
        />
      </Line>
      <Line
        title="Plans may replace commits on the server"
        says="Needed to push after a rebase. The commits that would go are listed first."
        locked={props.locked(GIT_FORCE)}
      >
        <OnOff
          label="Plans may replace commits on the server"
          on={props.read(GIT_PUSH) !== false && props.read(GIT_FORCE) !== false}
          off={props.locked(GIT_FORCE) || props.read(GIT_PUSH) === false}
          set={(v) => void props.save(GIT_FORCE, v)}
        />
      </Line>
    </Group>
  );
}

export function AgentCommit(props: PageParts) {
  const { text, none, models } = chosen(props, AGENT, MODEL);
  return (
    <Group title="Commit messages">
      <Line
        title="Written by"
        says="From the selected files, when you press Draft in Changes. Of key files and passwords only the name is told."
        locked={props.locked(AGENT)}
      >
        <Select
          label="Written by"
          off={props.locked(AGENT)}
          value={text(AGENT)}
          options={[
            { value: "", label: "The usual account" },
            ...(accounts() ?? []).map((a) => ({ value: a.id, label: a.name })),
            { value: NOBODY, label: "No agent, only the rules" },
          ]}
          onChange={async (v) => {
            if (!(await props.save(AGENT, v))) return;
            setCommitAgent(v);
            // A model belongs to its account.
            if (text(MODEL) && !props.locked(MODEL)) await props.save(MODEL, "");
          }}
        />
      </Line>
      <Line
        title="Model"
        says="A small one is quicker and enough for most commits."
        locked={props.locked(MODEL)}
      >
        <Select
          label="Model for commit messages"
          off={props.locked(MODEL) || none()}
          value={text(MODEL)}
          options={models()}
          onChange={(v) => void props.save(MODEL, v)}
        />
      </Line>
      <Line title="Lines below the title" says="" locked={props.locked(BODY)}>
        <Select
          label="Lines below the title"
          off={props.locked(BODY) || none()}
          value={text(BODY) || "useful"}
          options={[
            { value: "useful", label: "Where they help" },
            { value: "always", label: "Always" },
            { value: "never", label: "Never" },
          ]}
          onChange={(v) => void props.save(BODY, v)}
        />
      </Line>
      <Line
        title="How they are written"
        says="In your own words, such as the language or what must not be missing. The commit rules come first."
        locked={props.locked(WORDS)}
      >
        <textarea
          class="input agents-words"
          rows={2}
          aria-label="How commit messages are written"
          disabled={props.locked(WORDS) || none()}
          value={text(WORDS)}
          onChange={(e) => void props.save(WORDS, e.currentTarget.value.trim())}
        />
      </Line>
    </Group>
  );
}
