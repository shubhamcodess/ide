/** Top strip (docs/ui.md §10). The search window is in Search.tsx. */
import { createSignal, For, Show } from "solid-js";
import { agentsOpen, showWork, workShown } from "../core/agentPrefs";
import { commandTitle, runCommand } from "../core/commands";
import { state, switchWorkspace, ws } from "../core/layout";
import { openSearch } from "../core/palette";
import { closedBefore, openPlace, orgHere, tidy } from "../core/places";
import { groupOf, isOn, placeOf } from "../core/tools";
import { canBack, canForward, watchTrail } from "../editor/trail";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { WindowButtons } from "./frame";
import { nativeMenus, openMenus } from "./MenuBar";
import { BranchButton, RunBar } from "./RunBar";
import { keyWords } from "./RunPanel";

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

/** Back and Forward, wherever one was: code, a page, a session. */
function Ways() {
  watchTrail();
  const one = (id: string, name: string, icon: "arrowLeft" | "arrowRight", can: () => boolean) => (
    <button
      type="button"
      class="bar-way"
      aria-label={name}
      title={`${name}${keyWords(id)}`}
      disabled={!can()}
      onClick={() => runCommand(id)}
    >
      <Icon name={icon} size={15} />
      <Keys command={id} />
    </button>
  );
  return (
    <div class="bar-ways">
      {one("nav.back", "Back", "arrowLeft", canBack)}
      {one("nav.forward", "Forward", "arrowRight", canForward)}
    </div>
  );
}

export function TopStrip(props: { phone: boolean }) {
  const [wsMenu, setWsMenu] = createSignal(false);

  return (
    <header class="topbar" data-tauri-drag-region>
      <WindowButtons side="left" />
      <div class="bar-side" data-tauri-drag-region>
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
        <Show when={!props.phone && ws()}>
          <Ways />
        </Show>
        <div class="ws-switch">
          <button type="button" class="btn ghost ws-btn" onClick={() => setWsMenu(!wsMenu())}>
            <span class="truncate">{ws()?.name ?? "Open your code"}</span>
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
      </div>

      <button
        type="button"
        class="summon-trigger"
        aria-label="Search or command"
        title={"Search or command\nFiles, classes, symbols, text, and everything one can do"}
        onClick={() => openSearch()}
      >
        <Icon name="search" size={14} />
        <span class="truncate">Search or command</span>
        <Show when={!props.phone}>
          <Keys command="ui.palette.open" />
        </Show>
      </button>

      <div class="bar-side end" data-tauri-drag-region>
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
      </div>
      <WindowButtons side="right" />
    </header>
  );
}
