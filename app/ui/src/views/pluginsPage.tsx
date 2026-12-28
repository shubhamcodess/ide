/** Settings, Agent plugins: whether they count, and how much room each takes (ADR-0135). */
import { For, onMount, Show } from "solid-js";
import { openPage } from "../core/agents";
import { tidy } from "../core/places";
import {
  counts,
  holds,
  LISTS,
  ONLY,
  plugins,
  refresh,
  trouble,
  watchPlugins,
} from "../core/plugins";
import { savePref } from "../core/prefs";
import { Icon } from "../kit/icons";
import { Group, Line, OnOff } from "./agentParts";
import "./toolsPage.css";
import "./agentsPage.css";

const ON = "ai.plugins.on";

export function PluginsPage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  onMount(watchPlugins);
  const named = () => {
    const l = props.read(LISTS);
    return Array.isArray(l) ? l.map(String) : [];
  };
  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          A plugin brings skills, hooks, instructions and MCP servers in one go. You see all of it
          before anything counts, and every agent gets it, whichever it was made for.
        </p>
        <button type="button" class="btn sm" onClick={() => openPage("plugins")}>
          All plugins…
        </button>
      </div>
      <Show when={trouble()}>
        <p class="s-danger">{trouble()}</p>
      </Show>
      <Group title="Which count">
        <Line
          title="Plugins"
          says="Off: nothing that came with one is told, run or started."
          locked={props.locked(ON)}
        >
          <OnOff
            label="Plugins"
            on={props.read(ON) !== false}
            off={props.locked(ON)}
            set={(on) =>
              void savePref(ON, on).then((ok) => {
                if (ok) props.again();
                return refresh();
              })
            }
          />
        </Line>
        <Line
          title="Only from the lists"
          says="On: no plugin from elsewhere can be added, and one that came from elsewhere stops."
          locked={props.locked(ONLY)}
        >
          <OnOff
            label="Only from the lists"
            on={props.read(ONLY) === true}
            off={props.locked(ONLY)}
            set={(on) =>
              void savePref(ONLY, on).then((ok) => {
                if (ok) props.again();
                return refresh();
              })
            }
          />
        </Line>
      </Group>
      <Group
        title="Lists"
        says="Repositories or folders that name plugins. Each is read only when you ask for it."
      >
        <For
          each={named()}
          fallback={<p class="thing-none">None. Add one on the page of the plugins.</p>}
        >
          {(l) => (
            <div class="tools-row">
              <Icon name="list" size={14} />
              <span class="grow truncate selectable">{tidy(l)}</span>
              <Show
                when={!props.locked(LISTS)}
                fallback={
                  <span class="pref-lock" title="Set by your organisation">
                    <Icon name="lock" size={12} /> Set by your organisation
                  </span>
                }
              >
                <button
                  type="button"
                  class="icon-btn"
                  aria-label={`Remove the list ${l}`}
                  title="Remove"
                  onClick={() =>
                    void savePref(
                      LISTS,
                      named().filter((x) => x !== l),
                    ).then((ok) => ok && props.again())
                  }
                >
                  <Icon name="close" size={13} />
                </button>
              </Show>
            </div>
          )}
        </For>
      </Group>
      <Show when={plugins()?.length}>
        <Group
          title="Room at the start"
          says="What an agent is told of each as a session starts, before you say a word."
        >
          <For each={plugins()}>
            {(p) => (
              <div class="tools-row">
                <Icon name="plugin" size={14} />
                <span class="grow truncate" title={holds(p)}>
                  {p.title}
                </span>
                <span class="meta num" title="Reckoned at four letters a token">
                  {p.on && counts() && !p.problem
                    ? `about ${(Math.round((p.letters ?? 0) / 40) * 10).toLocaleString("en")} tokens`
                    : "off"}
                </span>
              </div>
            )}
          </For>
        </Group>
      </Show>
    </div>
  );
}
