/** Settings, Skills: which count, and how much room they may take (ADR-0129). */
import { createEffect, For, on, onMount, Show } from "solid-js";
import { folderHere, loadAccounts, nameOf, openPage } from "../core/agents";
import { lastPart } from "../core/places";
import { savePref } from "../core/prefs";
import { refresh, room, trouble, watchSkills } from "../core/skills";
import { Select } from "../kit/Select";
import { AgentMark } from "./agentMark";
import { Group, Line, OnOff } from "./agentParts";
import "./toolsPage.css";
import "./agentsPage.css";

const START = [20, 60, 120];

export function SkillsPage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  onMount(() => {
    watchSkills();
    void loadAccounts().catch(() => undefined);
  });
  createEffect(on(folderHere, () => void refresh(), { defer: true }));
  const save = async (key: string, value: unknown) => {
    if (await savePref(key, value)) props.again();
    await refresh();
  };
  const lent = () =>
    props.read("ai.tools.enabled") !== false && props.read("ai.tools.skills") !== "off";
  const lentLocked = () => props.locked("ai.tools.skills") || props.locked("ai.tools.enabled");
  const flag = (key: string, title: string, says: string) => (
    <Line title={title} says={says} locked={props.locked(key)}>
      <OnOff
        label={title}
        on={props.read(key) !== false}
        off={props.locked(key) || !lent()}
        set={(v) => void save(key, v)}
      />
    </Line>
  );
  const start = () => {
    const n = Number(props.read("ai.skills.at_start") ?? 60);
    return Number.isFinite(n) ? n : 60;
  };
  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          A skill is a tested way to do a kind of work. Agents see the names and purposes, and read
          the whole of one when a task fits it.
        </p>
        <button type="button" class="btn sm" onClick={() => openPage("skills")}>
          All skills…
        </button>
      </div>
      <Show when={trouble()}>
        <p class="s-danger">{trouble()}</p>
      </Show>
      <Group title="What agents get">
        <Line
          title="Skills for agents"
          says="Off: no agent is told of any skill, and none can read one."
          locked={lentLocked()}
        >
          <OnOff
            label="Skills for agents"
            on={lent()}
            off={lentLocked() || props.read("ai.tools.enabled") === false}
            set={(on) => void save("ai.tools.skills", on ? "ask" : "off")}
          />
        </Line>
        {flag(
          "ai.skills.from_projects",
          "Skills of projects",
          "From .agents/skills, .claude/skills and the like in the folders that are open.",
        )}
        {flag(
          "ai.skills.from_tools",
          "Look into the folders of other agents",
          "What Claude Code, Copilot and others have on this computer is shown, for you to take. Nothing is used by itself.",
        )}
        <Line
          title="Skills with programs"
          says="Those that come with this app are not asked for."
          locked={props.locked("ai.skills.programs")}
        >
          <Select
            label="Skills with programs"
            value={props.read("ai.skills.programs") === "never" ? "never" : "ask"}
            off={props.locked("ai.skills.programs") || !lent()}
            options={[
              { value: "ask", label: "Ask me once", about: "And again when one changes" },
              { value: "never", label: "Never use" },
            ]}
            onChange={(v) => void save("ai.skills.programs", v)}
          />
        </Line>
      </Group>
      <Group
        title="Room at the start"
        says={`What a new session is told${folderHere() ? ` in ${lastPart(folderHere())}` : ""}, before you say a word.`}
      >
        <Line
          title="Skills told with their purpose"
          says="Agents find the rest by asking for the list."
          locked={props.locked("ai.skills.at_start")}
        >
          <Select
            label="Skills told with their purpose"
            value={String(start())}
            off={props.locked("ai.skills.at_start") || !lent()}
            options={[
              { value: "0", label: "None" },
              ...[...new Set([...START, start()])]
                .filter((n) => n > 0)
                .sort((a, b) => a - b)
                .map((n) => ({ value: String(n), label: `Up to ${n}` })),
            ]}
            onChange={(v) => void save("ai.skills.at_start", Number(v))}
          />
        </Line>
        <Show when={lent()}>
          <For each={room()}>
            {(r) => (
              <div class="tools-row">
                <AgentMark agent={r.agent} size={14} />
                <span class="grow">{nameOf(r.agent)}</span>
                <span class="meta num" title="Reckoned at four letters a token">
                  {r.skills === 1 ? "1 skill" : `${r.skills} skills`}, about{" "}
                  {(Math.round(r.letters / 40) * 10).toLocaleString("en")} tokens
                </span>
              </div>
            )}
          </For>
        </Show>
      </Group>
    </div>
  );
}
