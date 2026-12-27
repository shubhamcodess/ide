/** Settings, Agents: who writes commit messages and plans for Git, and how. */
import { createEffect, on } from "solid-js";
import { offerOf, readOffer } from "../core/agentOffers";
import {
  agentPrefs,
  saveAgentPref,
  setCommitAgent,
  setGitAgent,
  setTermAgent,
  setTermOutput,
} from "../core/agentPrefs";
import { accountFor, accounts, folderHere } from "../core/agents";
import { valuesOf } from "../core/agentText";
import { NOBODY } from "../core/commitAgent";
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
const TERM_MODEL = "ai.terminal.model";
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

/** Settings, Agents: plain words in the terminal. */
export function AgentTerminal(props: PageParts) {
  const { text, none, models } = chosen(props, TERM_AGENT, TERM_MODEL);
  const own = (key: string) => props.locked(`ui.agents.${key}`);
  return (
    <Group title="In the terminal">
      <Line
        title="Understood by"
        says="Turns plain words into a command on your line. It never runs one: Enter is yours."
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
            if (text(TERM_MODEL) && !props.locked(TERM_MODEL)) await props.save(TERM_MODEL, "");
          }}
        />
      </Line>
      <Line
        title="Model"
        says="A small one answers sooner and is enough for most commands."
        locked={props.locked(TERM_MODEL)}
      >
        <Select
          label="Model for terminals"
          off={props.locked(TERM_MODEL) || none()}
          value={text(TERM_MODEL)}
          options={models()}
          onChange={(v) => void props.save(TERM_MODEL, v)}
        />
      </Line>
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
