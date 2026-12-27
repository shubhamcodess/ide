/** Top strip and status line (docs/ui.md §10). The search window is in Search.tsx. */
import { createSignal, For, lazy, Show, Suspense } from "solid-js";
import { agentsOpen, showWork, used, workShown } from "../core/agentPrefs";
import { commandTitle, runCommand } from "../core/commands";
import { indexing } from "../core/indexing";
import { PRESET_NAMES, pendingChord, preset } from "../core/keymap";
import { state, switchWorkspace, ws } from "../core/layout";
import { unread } from "../core/notify";
import { openSearch } from "../core/palette";
import { closedBefore, openPlace, orgHere, tidy } from "../core/places";
import { status } from "../core/rpc";
import { groupOf, isOn, placeOf } from "../core/tools";
import { encodingLabel } from "../editor/encoding";
import { goTo } from "../editor/goto";
import { checking, kotlinUnseen, LANGS, lspLabel, lspState, SERVERS } from "../editor/lsp";
import {
  activeFile,
  activeOutline,
  cursor,
  encodings,
  issueHere,
  lineWho,
  suggestHere,
  work,
} from "../editor/state";
import { scopeChain } from "../editor/sticky";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { problemCount } from "../views/problems";
import { WindowButtons } from "./frame";
import { Jobs } from "./Jobs";
import { nativeMenus, openMenus } from "./MenuBar";
import { BranchButton, RunBar } from "./RunBar";
import { keyWords } from "./RunPanel";

const AgentStatus = lazy(async () => ({
  default: (await import("../views/agentStatus")).AgentStatus,
}));

/** The two halves of the window, always at the same place: the agents, and the code. */
function Halves() {
  const right = () => {
    const g = groupOf("agents");
    return !!g && placeOf(g).side === "right";
  };
  const says = (on: boolean, what: string, key: string) =>
    `${on ? "Hide" : "Show"} ${what}${keyWords(key)}`;
  const one = (what: "agents" | "code") => {
    const agents = what === "agents";
    const on = () => (agents ? agentsOpen() : workShown());
    const words = agents ? "the agents" : "the code and the tools";
    return (
      <button
        type="button"
        class="icon-btn half"
        aria-pressed={on()}
        aria-label={agents ? "Agents" : "Code and tools"}
        title={says(on(), words, agents ? "agents.show" : "agents.work")}
        onClick={() => (agents ? runCommand("agents.show") : showWork(!workShown()))}
      >
        <Icon name={agents === right() ? "panelRight" : "panelLeft"} />
      </button>
    );
  };
  return (
    <div class="halves">
      <Show
        when={right()}
        fallback={
          <>
            {one("agents")}
            {one("code")}
          </>
        }
      >
        {one("code")}
        {one("agents")}
      </Show>
    </div>
  );
}

export function TopStrip(props: { phone: boolean }) {
  const [wsMenu, setWsMenu] = createSignal(false);

  return (
    <header class="topbar" data-tauri-drag-region>
      <WindowButtons side="left" />
      <Show
        when={!nativeMenus}
        fallback={
          <div class="brand" aria-hidden="true" data-tauri-drag-region>
            <span />
          </div>
        }
      >
        <button
          type="button"
          class="icon-btn main-menu"
          aria-label="Main menu"
          title="Main menu"
          aria-haspopup="menu"
          // The keyboard stays where it was, for Undo and Copy.
          onPointerDown={(e) => e.preventDefault()}
          onClick={(e) => openMenus(e.currentTarget)}
        >
          <Icon name="menu" size={18} />
        </button>
      </Show>
      <div class="ws-switch">
        <button type="button" class="btn ghost ws-btn" onClick={() => setWsMenu(!wsMenu())}>
          {ws()?.name ?? "Open your code"}
          <Icon name="chevron" size={14} />
        </button>
        <Show when={wsMenu()}>
          <div class="scrim" onPointerDown={() => setWsMenu(false)} />
          <div class="menu pop ws-menu" role="menu">
            <Show when={state.workspaces.length}>
              <div class="section-label menu-label">Open</div>
            </Show>
            <For each={state.workspaces}>
              {(w, i) => (
                <button
                  type="button"
                  class="menu-item"
                  classList={{ on: w.id === state.active }}
                  onClick={() => {
                    switchWorkspace(w.id);
                    setWsMenu(false);
                  }}
                >
                  <span class="grow">
                    <span>{w.name}</span>
                    <br />
                    <span class="fg3 truncate">{tidy(w.root ?? "")}</span>
                  </span>
                  <Keys command={`workspace.switch.${i() + 1}`} />
                </button>
              )}
            </For>
            <Show when={closedBefore().length}>
              <hr />
              <div class="section-label menu-label">Open again</div>
              <For each={closedBefore().slice(0, 4)}>
                {(b) => (
                  <button
                    type="button"
                    class="menu-item"
                    title={b.root}
                    onClick={() => {
                      setWsMenu(false);
                      void openPlace(b.root);
                    }}
                  >
                    <span class="grow truncate">{b.name}</span>
                    <span class="menu-meta truncate">{tidy(b.root)}</span>
                  </button>
                )}
              </For>
            </Show>
            <Show when={orgHere() || state.workspaces.length || closedBefore().length}>
              <hr />
            </Show>
            <Show when={orgHere()}>
              {(o) => (
                <button
                  type="button"
                  class="menu-item"
                  onClick={() => {
                    setWsMenu(false);
                    runCommand("project.add");
                  }}
                >
                  <span class="grow truncate">Add projects to {o().name}…</span>
                  <Keys command="project.add" />
                </button>
              )}
            </Show>
            <For each={["workspace.openFolder", "workspace.new", "ui.open.estate"]}>
              {(id) => (
                <button
                  type="button"
                  class="menu-item"
                  onClick={() => {
                    setWsMenu(false);
                    runCommand(id);
                  }}
                >
                  <span class="grow">{commandTitle(id)}</span>
                  <Keys command={id} />
                </button>
              )}
            </For>
          </div>
        </Show>
      </div>
      <Show when={!props.phone && ws()}>
        <BranchButton />
      </Show>

      <button
        type="button"
        class="summon-trigger"
        title={"Search or command\nFiles, classes, symbols, text, and everything one can do"}
        onClick={() => openSearch()}
      >
        <Icon name="search" size={14} />
        <span class="truncate">Search or command</span>
        <Show when={!props.phone}>
          <Keys command="ui.palette.open" />
        </Show>
      </button>

      <Show when={!props.phone && ws()}>
        <RunBar />
      </Show>
      <div class="bar-end">
        <Show when={!props.phone && ws() && isOn("agents")}>
          <Halves />
        </Show>
        <button
          type="button"
          class="icon-btn"
          aria-label="Settings"
          title={`Settings${keyWords("ui.settings.open")}`}
          onClick={() => runCommand("ui.settings.open")}
        >
          <Icon name="settings" />
        </button>
      </div>
      <WindowButtons side="right" />
    </header>
  );
}

const DAEMON_LABEL = {
  connected: "Connected to the local service",
  connecting: "Reconnecting to the local service",
  offline: "The local service is not running",
};

/** Symbol breadcrumbs of the cursor (IntelliJ shows them under the editor); a click goes there. */
function Crumbs() {
  const chain = () => {
    const c = cursor();
    return c ? scopeChain(activeOutline(), c.line - 1) : [];
  };
  return (
    <Show when={chain().length > 0}>
      <nav class="st crumbs" aria-label="Symbol breadcrumbs">
        <For each={chain()}>
          {(it, i) => (
            <>
              <Show when={i() > 0}>
                <Icon name="chevron" size={10} class="crumb-sep rot" />
              </Show>
              <button
                type="button"
                class="crumb truncate"
                title={`${it.kind.replace(/_/g, " ")} ${it.name}`}
                onClick={() => {
                  const f = activeFile();
                  const at = it.selection.start;
                  if (f) goTo(f.root, f.path, at.line + 1, at.col + 1);
                }}
              >
                {it.name}
              </button>
            </>
          )}
        </For>
      </nav>
    </Show>
  );
}

const encodingHere = () => {
  const f = activeFile();
  return f ? encodings[`${f.root.replace(/[\\/]+$/, "")}/${f.path}`] : undefined;
};

/** Who last changed the line the cursor is on. */
const whoHere = () => {
  const f = activeFile();
  return f && cursor() ? lineWho[`${f.root.replace(/[\\/]+$/, "")}/${f.path}`] : undefined;
};

export function StatusLine() {
  return (
    <footer class="statusbar">
      <span
        class="st"
        role="status"
        classList={{
          "s-ok": status() === "connected",
          "s-warn": status() === "connecting",
          "s-danger": status() === "offline",
        }}
        title={DAEMON_LABEL[status()]}
        aria-label={DAEMON_LABEL[status()]}
      >
        <Icon name="plug" size={13} />
        <Show when={status() !== "connected"}>
          {status() === "offline" ? "Offline" : "Reconnecting"}
        </Show>
      </span>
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
      <span class="grow" />
      <Show when={indexing()[0]}>
        {(root) => (
          <span class="st" title={`Reading ${root()} so search and symbols know it`}>
            <span class="busy-ring" aria-hidden="true" /> Indexing {root().split(/[\\/]/).pop()}…
          </span>
        )}
      </Show>
      <Show when={ws() && isOn("agents") && (used() || agentsOpen())}>
        <Suspense>
          <AgentStatus />
        </Suspense>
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
      <Show when={whoHere()}>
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
      <Show when={cursor()}>
        {(c) => (
          <span class="st num">
            Ln {c().line}, Col {c().col}
          </span>
        )}
      </Show>
      <Show when={cursor() && suggestHere()}>
        {(s) => (
          <button
            type="button"
            class="st st-btn st-suggest"
            classList={{ on: s().on }}
            aria-pressed={s().on}
            disabled={!s().may}
            title={
              s().may
                ? `${s().by} ${s().on ? "suggests code as you type in this file; Tab takes it" : "suggests code in this file only when you ask"}. Click to change it for this file. For all files: Settings, Agents.`
                : "Your organisation has decided this"
            }
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => s().toggle()}
          >
            <Show when={s().busy} fallback={<span class="st-lamp" aria-hidden="true" />}>
              <span class="busy-ring" aria-hidden="true" />
            </Show>
            Suggestions {s().on ? "on" : "off"}
          </button>
        )}
      </Show>
      <Show when={cursor() && encodingHere()}>
        {(e) => (
          <button
            type="button"
            class="st st-btn"
            title="How this file keeps its characters: open it with another encoding, or convert it"
            onClick={() => runCommand("file.encoding")}
          >
            {encodingLabel(e())}
          </button>
        )}
      </Show>
      <For each={LANGS.filter((l) => lspState(l) !== "off")}>
        {(l) => (
          <button
            type="button"
            class="st st-btn"
            classList={{
              "s-danger": lspState(l) === "error" || lspState(l) === "missing",
              "s-warn":
                ["starting", "libraries", "installing"].includes(lspState(l)) ||
                (lspState(l) === "ready" && checking(l)),
            }}
            onClick={() => runCommand(`${l}.server.menu`)}
            title={`${SERVERS[l].name} language server: status and actions${(l === "java" && kotlinUnseen() && `\n${kotlinUnseen()}`) || ""}`}
            aria-label={`${SERVERS[l].name} language server: ${lspLabel(l)}`}
          >
            <Icon name="memory" size={13} /> {SERVERS[l].name}: {lspLabel(l)}
          </button>
        )}
      </For>
      <Show when={problemCount() > 0}>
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
      <button
        type="button"
        class="st st-btn"
        onClick={() => runCommand("ui.keymap.open")}
        title={`Keymap: ${PRESET_NAMES[preset()]} keys`}
        aria-label={`Keymap: ${PRESET_NAMES[preset()]} keys`}
      >
        <Icon name="keyboard" size={14} />
      </button>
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
    </footer>
  );
}
