/** Settings, Agents: who does and who reviews the parts of a swarm (ADR-0116). */
import { createEffect, For, on } from "solid-js";
import { offerOf, readOffer } from "../core/agentOffers";
import { accounts, folderHere } from "../core/agents";
import { valuesOf } from "../core/agentText";
import { NOBODY } from "../core/commitAgent";
import { Select } from "../kit/Select";
import { Group, Line, OnOff } from "./agentParts";
import type { PageParts } from "./agentTools";

const USUAL_MODEL = "=usual";
const CHECKS = "ai.swarm.checks";
const ROLES: [string, string, string][] = [
  ["small", "Small parts", "Simple, clear work. A quick model does it for less."],
  ["usual", "Usual parts", "Most of the code."],
  ["hard", "Hard parts", "Design, concurrency, subtle bugs."],
  [
    "review",
    "Review",
    "Another session reads each part, and sends it back when something is wrong.",
  ],
];
const NUMBERS: [string, string, string, number, number][] = [
  [
    "ai.swarm.rounds",
    "Times a part is sent back by itself",
    "By a check that fails or by the reviewer. After that you decide.",
    2,
    0,
  ],
  ["ai.swarm.workers", "Parts at work at once", "Each in a copy of the project of its own.", 3, 1],
  [
    "ai.swarm.minutes",
    "Minutes a part may take",
    "Then it is stopped and you can go on with it. 0: no limit.",
    60,
    0,
  ],
  [
    "ai.swarm.usage",
    "Percent of a plan a swarm may use",
    "From there on no new part is begun with that account; what is at work ends. It goes on when the plan is new, or when you say so. 0: no limit.",
    90,
    0,
  ],
];

function Role(props: PageParts & { role: string; title: string; says: string }) {
  const key = (k: string) => `ai.swarm.${props.role}.${k}`;
  const text = (k: string) => String(props.read(key(k)) ?? "");
  const agent = () => text("agent");
  const none = () => agent() === NOBODY;
  createEffect(
    on(agent, (id) => {
      if (id && id !== NOBODY && folderHere()) void readOffer(id, folderHere(), false);
    }),
  );
  const models = () => {
    const c = offerOf(agent(), folderHere())?.options.find((o) => o.category === "model");
    const known = c ? valuesOf(c).map((v) => ({ value: v.value, label: v.name })) : [];
    const now = text("model");
    return [
      { value: "", label: props.role === "small" ? "The quickest" : "Chosen by itself" },
      { value: USUAL_MODEL, label: "Its usual one" },
      ...known,
      ...(now && now !== USUAL_MODEL && !known.some((k) => k.value === now)
        ? [{ value: now, label: now }]
        : []),
    ];
  };
  return (
    <Line
      title={props.title}
      says={props.says}
      locked={props.locked(key("agent")) || props.locked(key("model"))}
    >
      <Select
        label={`${props.title} by`}
        off={props.locked(key("agent"))}
        value={agent()}
        options={[
          { value: "", label: "The agent that leads" },
          ...(accounts() ?? []).map((a) => ({ value: a.id, label: a.name })),
          ...(props.role === "review" ? [{ value: NOBODY, label: "Nobody" }] : []),
        ]}
        onChange={async (v) => {
          // A model belongs to the account it was chosen for.
          if ((await props.save(key("agent"), v)) && text("model") && !props.locked(key("model")))
            void props.save(key("model"), "");
        }}
      />
      <Select
        label={`Model for ${props.title.toLowerCase()}`}
        off={props.locked(key("model")) || none()}
        value={text("model")}
        options={models()}
        onChange={(v) => void props.save(key("model"), v)}
      />
    </Line>
  );
}

export function AgentSwarm(props: PageParts) {
  return (
    <Group
      title="Swarm"
      says="Several agents on one task. What stands here is proposed in each plan, and you can change it there. Chosen by itself is the model the leading agent works with, or an account's usual one."
    >
      <For each={ROLES}>
        {([role, title, says]) => <Role {...props} role={role} title={title} says={says} />}
      </For>
      <Line
        title="Run the checks of a plan"
        says="Such as the tests of a part. Each command stands in the plan before you agree to it."
        locked={props.locked(CHECKS)}
      >
        <OnOff
          label="Run the checks of a plan"
          on={props.read(CHECKS) !== false}
          off={props.locked(CHECKS)}
          set={(v) => void props.save(CHECKS, v)}
        />
      </Line>
      <For each={NUMBERS}>
        {([key, title, says, usually, least]) => (
          <Line title={title} says={says} locked={props.locked(key)}>
            <input
              class="input num agents-number"
              inputmode="numeric"
              aria-label={title}
              disabled={props.locked(key)}
              value={String(props.read(key) ?? usually)}
              onChange={(e) => {
                const typed = e.currentTarget.value.trim();
                const n = Number(typed);
                if (
                  typed &&
                  Number.isInteger(n) &&
                  n >= least &&
                  (key !== "ai.swarm.usage" || n <= 100)
                )
                  void props.save(key, n);
                else e.currentTarget.value = String(props.read(key) ?? usually);
              }}
            />
          </Line>
        )}
      </For>
    </Group>
  );
}
