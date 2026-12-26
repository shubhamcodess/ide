/** Settings, Tools: which tools there are, where their group is, and which have an icon of their own. */
import { For, Show } from "solid-js";
import {
  choice,
  GROUPS,
  giveIcon,
  hasOwn,
  isOn,
  moveGroup,
  openTool,
  placeOf,
  resetTools,
  switchTool,
} from "../core/tools";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { PLACES } from "../shell/Dock";
import { VIEW_TYPES } from "./registry";
import "./toolsPage.css";

const ABOUT: Record<string, string> = {
  files: "The folders and files of the project",
  find: "A text in all files, and replacing it",
  bookmarks: "Lines to come back to",
  changes: "What changed since the last commit, and committing it",
  pulls: "Pull requests to look at and one's own",
  log: "Commits and branches",
  review: "Notes on the pull request that is open; comes by itself",
  run: "What runs, with its output",
  debugger: "Threads, variables and breakpoints",
  tests: "Tests and how they went",
  coverage: "What the tests run through; comes by itself",
  performance: "Where time and memory go",
  problems: "Mistakes and warnings in the open files",
  todo: "Comments that say something is to be done",
  holes: "Libraries with known security holes",
  references: "Where a name is used; comes by itself",
  refactoring: "What a refactoring would change; comes by itself",
  terminal: "A shell in the project",
  structure: "Classes and methods of the open file",
  spring: "Endpoints, beans and settings of Spring applications",
  hierarchy: "Who calls, who inherits; comes by itself",
  containers: "Containers, images and volumes",
  agents: "Coding agents: what each did when, its steps, and talking to it",
  kube: "Workloads, pods and logs of a cluster",
  database: "Tables, queries and diagrams",
  kafka: "Topics, messages and consumers",
  request: "HTTP requests and their answers",
};
const placeId = (p: { side: string; group: string }) => `${p.side} ${p.group}`;

export function ToolsPage(props: { locked: boolean }) {
  const changed = () =>
    choice().off.length + choice().own.length + Object.keys(choice().places).length > 0;
  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          Each group is one icon at the window's edge; its tools are the tabs of its panel. A tool
          that is switched off can still be opened from the menus.
        </p>
        <button
          type="button"
          class="btn sm"
          disabled={props.locked || !changed()}
          onClick={() => void resetTools()}
        >
          As it was at first
        </button>
      </div>
      <For each={GROUPS}>
        {(g) => (
          <section class="tools-group" aria-label={g.title}>
            <header>
              <Icon name={g.icon} size={16} />
              <h3 class="grow">{g.title}</h3>
              <Select
                label={`Place of ${g.title}`}
                value={placeId(placeOf(g))}
                options={PLACES.map(([label, p]) => ({ value: placeId(p), label }))}
                onChange={(v) => {
                  const p = PLACES.find(([, x]) => placeId(x) === v)?.[1];
                  if (p && !props.locked) void moveGroup(g.id, p);
                }}
              />
            </header>
            <For each={g.tools}>
              {(t) => (
                <div class="tools-row" classList={{ off: !isOn(t) }}>
                  <button
                    type="button"
                    class="switch"
                    role="switch"
                    aria-checked={isOn(t)}
                    aria-label={VIEW_TYPES[t]?.title}
                    disabled={props.locked}
                    onClick={() => void switchTool(t, !isOn(t))}
                  />
                  <Icon name={VIEW_TYPES[t]?.icon ?? "file"} size={15} />
                  <span class="tools-name">{VIEW_TYPES[t]?.title}</span>
                  <span class="meta truncate grow">{ABOUT[t]}</span>
                  <Show when={g.tools.length > 1}>
                    <button
                      type="button"
                      class="btn ghost sm"
                      aria-pressed={hasOwn(t)}
                      disabled={props.locked || !isOn(t)}
                      onClick={() => void giveIcon(t, !hasOwn(t))}
                    >
                      {hasOwn(t) ? "Back into the group" : "Own icon"}
                    </button>
                  </Show>
                  <button type="button" class="btn ghost sm" onClick={() => openTool(t)}>
                    Open
                  </button>
                </div>
              )}
            </For>
          </section>
        )}
      </For>
    </div>
  );
}
