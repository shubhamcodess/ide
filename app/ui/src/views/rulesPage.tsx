/** Settings, Instructions: which count, and how much room they take (ADR-0130). */
import { For, onMount, Show } from "solid-js";
import { folderHere, loadAccounts, nameOf, openPage } from "../core/agents";
import { lastPart } from "../core/places";
import { savePref } from "../core/prefs";
import { aboutTokens, refresh, told, trouble, watchRules } from "../core/rules";
import { AgentMark } from "./agentMark";
import { Group, Line, OnOff } from "./agentParts";
import { FromIde } from "./ready";
import "./toolsPage.css";
import "./agentsPage.css";

export function RulesPage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  onMount(() => {
    watchRules();
    void loadAccounts().catch(() => undefined);
  });
  const flag = (key: string, title: string, says: string) => (
    <Line title={title} says={says} locked={props.locked(key)}>
      <OnOff
        label={title}
        on={props.read(key) !== false}
        off={props.locked(key)}
        set={(v) =>
          void savePref(key, v).then((ok) => {
            if (ok) props.again();
            return refresh();
          })
        }
      />
    </Line>
  );
  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          Instructions say how agents should work. Each is told them with the first message, and
          again when they change.
        </p>
        <button type="button" class="btn sm" onClick={() => openPage("rules")}>
          All instructions…
        </button>
      </div>
      <Show when={trouble()}>
        <p class="s-danger">{trouble()}</p>
      </Show>
      <Group title="What agents are told">
        {flag(
          "ai.instructions.own",
          "Your own instructions",
          "Those you wrote and those of the IDE, for the agents and projects you chose.",
        )}
        <FromIde of="instructions" page={() => openPage("rules")} />
        {flag(
          "ai.instructions.from_projects",
          "Files of projects",
          "AGENTS.md, CLAUDE.md and the like, and .ide/instructions.md above them. Off: some agents still read theirs by themselves.",
        )}
        <Line
          title="Instructions of your organisation"
          says="They always count, and what is locked in them goes before all others."
        >
          <span />
        </Line>
      </Group>
      <Group
        title="Room at the start"
        says={`What a new session is told${folderHere() ? ` in ${lastPart(folderHere())}` : ""}, before you say a word.`}
      >
        <For each={told()} fallback={<p class="tools-row meta">No agent is set up yet.</p>}>
          {(t) => (
            <div class="tools-row">
              <AgentMark agent={t.agent} size={14} />
              <div class="grow">
                <div>{nameOf(t.agent)}</div>
                <Show when={t.itself.length}>
                  <div class="meta">Reads {t.itself.map(lastPart).join(", ")} by itself</div>
                </Show>
              </div>
              <span class="meta num" title="Reckoned at four letters a token">
                {aboutTokens(t.letters)}
              </span>
            </div>
          )}
        </For>
      </Group>
    </div>
  );
}
