/** Settings, Agents: who writes commit messages, and how. */
import { createEffect, on } from "solid-js";
import { offerOf, readOffer } from "../core/agentOffers";
import { setCommitAgent } from "../core/agentPrefs";
import { accountFor, accounts, folderHere } from "../core/agents";
import { valuesOf } from "../core/agentText";
import { NOBODY } from "../core/commitAgent";
import { Select } from "../kit/Select";
import { Group, Line } from "./agentParts";
import type { PageParts } from "./agentTools";

const AGENT = "ai.commit.agent";
const MODEL = "ai.commit.model";
const BODY = "ai.commit.body";
const WORDS = "ai.commit.words";

export function AgentCommit(props: PageParts) {
  const text = (key: string) => {
    const v = props.read(key);
    return typeof v === "string" ? v : "";
  };
  const root = folderHere;
  const writer = () => text(AGENT) || accountFor(root())?.id || "";
  const none = () => text(AGENT) === NOBODY;
  // What is known of its models already; no program is started for this.
  createEffect(
    on(writer, (id) => {
      if (id && id !== NOBODY && root()) void readOffer(id, root(), false);
    }),
  );
  const models = () => {
    const c = offerOf(writer(), root())?.options.find((o) => o.category === "model");
    const known = c ? valuesOf(c).map((v) => ({ value: v.value, label: v.name })) : [];
    const now = text(MODEL);
    return [
      { value: "", label: "Its usual one" },
      ...known,
      ...(now && !known.some((k) => k.value === now) ? [{ value: now, label: now }] : []),
    ];
  };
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
