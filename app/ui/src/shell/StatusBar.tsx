/**
 * The bottom bar (docs/ui.md §10): where one is at the left; at the right what goes
 * on, then the file, the project and the app, a thin line between them. Signs, and
 * words only where they say something new. What shows is chosen by a right-click.
 */
import { For, lazy, Show, Suspense } from "solid-js";
import { agentsOpen, used } from "../core/agentPrefs";
import { openSettings, runCommand } from "../core/commands";
import { indexing } from "../core/indexing";
import { PRESET_NAMES, pendingChord, preset } from "../core/keymap";
import { ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { unread } from "../core/notify";
import { locked } from "../core/prefs";
import { status } from "../core/rpc";
import { BAR_KEY, barShows, PART_IDS, PARTS, showPart } from "../core/statusBar";
import { isOn } from "../core/tools";
import { encodingLabel } from "../editor/encoding";
import { checking, kotlinUnseen, LANGS, lspLabel, lspState, SERVERS } from "../editor/lsp";
import {
  activeFile,
  cursor,
  encodings,
  issueHere,
  lineWho,
  suggestHere,
  work,
} from "../editor/state";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { problemCount } from "../views/problems";
import { Crumbs } from "./Crumbs";
import { Jobs } from "./Jobs";
import { keyWords } from "./RunPanel";

const AgentStatus = lazy(async () => ({
  default: (await import("../views/agentStatus")).AgentStatus,
}));

const DAEMON_LABEL = {
  connected: "Connected to the local service",
  connecting: "Reconnecting to the local service",
  offline: "The local service is not running",
};

const inFront = () => {
  const f = activeFile();
  return f && cursor() ? `${f.root.replace(/[\\/]+$/, "")}/${f.path}` : undefined;
};
const encodingHere = () => encodings[inFront() ?? ""];
/** Who last changed the line the cursor is on. */
const whoHere = () => lineWho[inFront() ?? ""];

const choices = (): MenuEntry[] =>
  PART_IDS.map((p) => ({
    label: PARTS[p].label,
    checked: barShows(p),
    disabled: locked().includes(BAR_KEY),
    reason: "Set by your organisation",
    run: () => void showPart(p, !barShows(p)),
  }));

/** Everything the bar can do for the file, also what it does not show. */
function more(): MenuEntry[] {
  const e = encodingHere();
  const who = whoHere();
  return [
    ...(who
      ? [
          {
            label: who.text,
            icon: "user" as const,
            disabled: !who.show,
            run: () => who.show?.(),
          },
        ]
      : []),
    ...(e ? [{ label: `Encoding: ${encodingLabel(e)}`, command: "file.encoding" }] : []),
    {
      label: `Keymap: ${PRESET_NAMES[preset()]}`,
      icon: "keyboard" as const,
      command: "ui.keymap.open",
    },
    "-",
    { label: "Show in this bar", items: choices() },
    { label: "Settings…", icon: "settings", run: () => openSettings("Appearance") },
  ];
}

export function StatusLine() {
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the same choices are behind the dots at its end
    <footer
      class="statusbar"
      onContextMenu={(e) => {
        e.preventDefault();
        const top = e.currentTarget.getBoundingClientRect().top - 4;
        openContextMenu(
          e.clientX,
          e.clientY,
          [{ label: "Show in this bar", heading: true }, ...choices()],
          { above: top },
        );
      }}
    >
      <Show when={status() !== "connected"}>
        <span
          class="st"
          role="status"
          classList={{ "s-warn": status() === "connecting", "s-danger": status() === "offline" }}
          title={DAEMON_LABEL[status()]}
        >
          <Icon name="plug" size={13} />
          {status() === "offline" ? "Offline" : "Reconnecting"}
        </span>
      </Show>
      <Show when={pendingChord()}>
        {(k) => (
          <span class="st">
            <Keys keys={k()} /> pressed, waiting for the next key
          </span>
        )}
      </Show>
      <Crumbs />
      <Show when={cursor() && issueHere()}>
        {(i) => (
          <button
            type="button"
            class={`st st-btn st-issue ${i().severity}`}
            title={`${i().full}\n\nClick for its fixes`}
            onClick={() => i().open()}
          >
            <Icon name={i().severity === "error" ? "error" : "warning"} size={13} />
            <span class="truncate">{i().text}</span>
          </button>
        )}
      </Show>

      <div class="st-group">
        <Show when={indexing()[0]}>
          {(root) => (
            <span class="st" title={`Reading ${root()} so search and symbols know it`}>
              <span class="busy-ring" aria-hidden="true" /> Indexing {root().split(/[\\/]/).pop()}…
            </span>
          )}
        </Show>
        <Jobs />
        <Show when={work()}>
          {(w) => (
            <button
              type="button"
              class="st st-btn"
              aria-live="polite"
              title="Escape stops it"
              onClick={() => w().cancel()}
            >
              <span class="busy-ring" aria-hidden="true" /> {w().text}…
            </button>
          )}
        </Show>
      </div>

      <fieldset class="st-group" aria-label="The file">
        <Show when={barShows("author") && whoHere()}>
          {(w) => (
            <button
              type="button"
              class="st st-btn st-who"
              title={w().title}
              disabled={!w().show}
              onClick={() => w().show?.()}
            >
              <Icon name="user" size={13} /> <span class="truncate">{w().text}</span>
            </button>
          )}
        </Show>
        <Show when={barShows("position") && cursor()}>
          {(c) => (
            <button
              type="button"
              class="st st-btn num"
              title={`Line ${c().line}, column ${c().col}\nGo to line${keyWords("ui.palette.line")}`}
              onClick={() => runCommand("ui.palette.line")}
            >
              {c().line}:{c().col}
            </button>
          )}
        </Show>
        <Show when={encodingHere()}>
          {(e) => (
            <Show when={barShows("encoding") || encodingLabel(e()) !== "UTF-8"}>
              <button
                type="button"
                class="st st-btn"
                title="How this file keeps its characters: open it with another encoding, or convert it"
                onClick={() => runCommand("file.encoding")}
              >
                {encodingLabel(e())}
              </button>
            </Show>
          )}
        </Show>
        <Show when={barShows("suggest") && cursor() && suggestHere()}>
          {(s) => (
            <button
              type="button"
              class="st st-btn st-suggest"
              classList={{ on: s().on }}
              aria-label="Suggestions while you type"
              aria-pressed={s().on}
              disabled={!s().may}
              title={
                s().may
                  ? `Suggestions ${s().on ? "on" : "off"}: ${s().by} ${s().on ? "suggests code as you type in this file; Tab takes it" : "suggests code in this file only when you ask"}. Click to change it for this file. For all files: Settings, Agents.`
                  : "Your organisation has decided this"
              }
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => s().toggle()}
            >
              <Show
                when={s().busy}
                fallback={<Icon name={s().on ? "suggest" : "suggestOff"} size={14} />}
              >
                <span class="busy-ring" aria-hidden="true" />
              </Show>
            </button>
          )}
        </Show>
      </fieldset>

      <fieldset class="st-group" aria-label="The project">
        <For each={LANGS.filter((l) => lspState(l) !== "off")}>
          {(l) => {
            const bad = () => ["error", "missing"].includes(lspState(l));
            const calm = () => lspState(l) === "ready" && !checking(l);
            return (
              <Show when={barShows("servers") || bad()}>
                <button
                  type="button"
                  class="st st-btn"
                  classList={{
                    "s-danger": bad(),
                    "s-warn":
                      ["starting", "libraries", "installing"].includes(lspState(l)) ||
                      (lspState(l) === "ready" && checking(l)),
                  }}
                  onClick={() => runCommand(`${l}.server.menu`)}
                  title={`${SERVERS[l].name} language server: ${lspLabel(l)}\nClick for its actions${(l === "java" && kotlinUnseen() && `\n${kotlinUnseen()}`) || ""}`}
                  aria-label={`${SERVERS[l].name} language server: ${lspLabel(l)}`}
                >
                  <Icon name="memory" size={13} />
                  {SERVERS[l].name}
                  {calm() ? "" : `: ${lspLabel(l)}`}
                </button>
              </Show>
            );
          }}
        </For>
        <Show when={barShows("problems") && problemCount() > 0}>
          <button
            type="button"
            class="st st-btn num s-danger"
            onClick={() => runCommand("ui.open.problems")}
            title={`${problemCount()} problems in the open files`}
            aria-label={`${problemCount()} problems in the open files`}
          >
            <Icon name="alert" size={13} /> {problemCount()}
          </button>
        </Show>
      </fieldset>

      <fieldset class="st-group" aria-label="The app">
        <Show when={barShows("agents") && ws() && isOn("agents") && (used() || agentsOpen())}>
          <Suspense>
            <AgentStatus />
          </Suspense>
        </Show>
        <Show when={barShows("keys")}>
          <button
            type="button"
            class="st st-btn"
            onClick={() => runCommand("ui.keymap.open")}
            title={`Keymap: ${PRESET_NAMES[preset()]} keys`}
            aria-label={`Keymap: ${PRESET_NAMES[preset()]} keys`}
          >
            <Icon name="keyboard" size={14} />
          </button>
        </Show>
        <Show when={barShows("bell")}>
          <button
            type="button"
            class="st st-btn num"
            onClick={() => runCommand("ui.notifications.show")}
            aria-label={`Notifications, ${unread()} unread`}
            title="Notifications"
          >
            <Icon name="bell" size={13} />
            <Show when={unread() > 0}>{unread()}</Show>
          </button>
        </Show>
        <button
          type="button"
          class="st st-btn"
          aria-label="More of this bar"
          title="More, and what this bar shows"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            openContextMenu(r.left, r.bottom, more(), { above: r.top - 4, back: e.currentTarget });
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </fieldset>
    </footer>
  );
}
