/** Settings, Memory: whether agents have one, what it learns and where (ADR-0144). */
import { onMount, Show } from "solid-js";
import { openPage } from "../core/agents";
import { here, many, notes, refresh, stands, trouble, watchMemory } from "../core/memory";
import { savePref } from "../core/prefs";
import { Group, Line, OnOff } from "./agentParts";
import "./toolsPage.css";
import "./agentsPage.css";

export function MemoryPage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  onMount(watchMemory);
  const save = (key: string, v: unknown) =>
    void savePref(key, v).then((ok) => {
      if (ok) props.again();
      return refresh();
    });
  const flag = (key: string, title: string, says: string, usual = true) => (
    <Line title={title} says={says} locked={props.locked(key)}>
      <OnOff
        label={title}
        on={(props.read(key) ?? usual) === true}
        off={props.locked(key)}
        set={(v) => save(key, v)}
      />
    </Line>
  );
  const list = (key: string) => (props.read(key) as string[] | undefined) ?? [];
  /** One place in a list of places. */
  const member = (key: string, of: string, title: string, says: string, turned = false) => (
    <Line title={title} says={says} locked={props.locked(key)}>
      <OnOff
        label={title}
        on={list(key).includes(of) !== turned}
        off={props.locked(key)}
        set={(v) =>
          save(key, v !== turned ? [...list(key), of] : list(key).filter((x) => x !== of))
        }
      />
    </Line>
  );
  const project = () => here()?.projects[0];
  const org = () => here()?.organisation ?? undefined;
  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          What you tell one agent, all agents know. Notes are files on this computer, each for one
          project, one organisation or everywhere.
        </p>
        <button type="button" class="btn sm" onClick={() => openPage("memory")}>
          All notes…
        </button>
      </div>
      <Show when={trouble()}>
        <p class="s-danger">{trouble()}</p>
      </Show>
      <Group title="Memory">
        {flag(
          "memory.on",
          "Memory for agents",
          "They get the notes that fit, and keep what you ask them to remember. Off: the notes stay, and nobody gets them.",
        )}
        {flag(
          "memory.ask",
          "Ask where a note holds",
          "One line beside the session when it is unclear, at most three a day. Off: such a note stays in its project.",
        )}
        {flag(
          "memory.others",
          "The agents' own memories, too",
          "Claude Code keeps notes of its own; off, it does not in sessions of this app. Codex keeps none unless you switch it on there. Copilot has no switch for one session, so its own may go on.",
          false,
        )}
      </Group>
      <Group title="Learning">
        {flag(
          "memory.learn",
          "Learn from corrections",
          "What you correct twice becomes a note. No model is asked for it.",
        )}
        {flag(
          "memory.learn_by_model",
          "Look at a session afterwards",
          `When you corrected an agent, its smallest model looks at those places once the session rests: at most ${stands()?.runs ?? 3} times a day, never when your plan is nearly used. What it finds waits for you under Not sure yet.`,
        )}
        <Line title="Today" says="Short looks of a model, and how much they read.">
          <span class="meta num">
            {stands()?.today.runs ?? 0} of {stands()?.runs ?? 3}, about{" "}
            {Math.round((stands()?.today.letters ?? 0) / 4).toLocaleString("en")} tokens
          </span>
        </Line>
        <Line
          title="Tidied once a week"
          says="Notes that say the same become one; those not used for 90 days sleep."
        >
          <span class="meta num">
            {stands()?.joined ?? 0} joined, {stands()?.slept ?? 0} asleep
          </span>
        </Line>
      </Group>
      <Show when={project()}>
        {(p) => (
          <Group title="Here" says="For the folder that is open.">
            {member(
              "memory.off_in",
              p().key,
              `Memory in ${p().name}`,
              "Off: agents in this project get no notes and keep none.",
              true,
            )}
            <Show when={org()}>
              {(o) => (
                <>
                  {member(
                    "memory.off_in",
                    o().key,
                    `Memory in all of ${o().name}`,
                    "Off: none of its projects has memory.",
                    true,
                  )}
                  {member(
                    "memory.stays",
                    o().key,
                    `Notes of ${o().name} stay there`,
                    "On: nothing noted in its projects can be for everywhere.",
                  )}
                </>
              )}
            </Show>
          </Group>
        )}
      </Show>
      <p class="meta">
        {many(notes()?.length ?? 0)} on this computer. Nothing is synced. Those that fit go to the
        maker of the agent with your message.
      </p>
    </div>
  );
}
