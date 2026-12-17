/** Top strip and status line (docs/ui.md §10). The palette is in Palette.tsx. */
import { createSignal, For, Show } from "solid-js";
import { prettyKeys } from "../core/commands";
import {
  findStack,
  openView,
  setLens,
  state,
  switchWorkspace,
  toggleStack,
  ws,
} from "../core/layout";
import { openPalette } from "../core/palette";
import { Icon, type IconName } from "../kit/icons";

function Keys(props: { keys?: string }) {
  return (
    <Show when={props.keys}>
      {(k) => (
        <span class="keys">
          <For each={prettyKeys(k())}>{(p) => <kbd>{p}</kbd>}</For>
        </span>
      )}
    </Show>
  );
}

export function TopStrip(props: { phone: boolean }) {
  const [wsMenu, setWsMenu] = createSignal(false);
  const project = () => ws().projects.find((p) => p.id === ws().activeProject);
  const shown = (id: string) => {
    const s = findStack(ws().layout, id);
    return !!s && !s.hidden && s.views.length > 0;
  };
  const toggle = (id: string, icon: IconName, label: string) => (
    <button
      type="button"
      class="icon-btn"
      classList={{ on: shown(id) }}
      aria-label={label}
      title={label}
      onClick={() => toggleStack(id)}
    >
      <Icon name={icon} />
    </button>
  );

  return (
    <header class="topbar">
      <div class="brand" aria-hidden="true">
        <span />
      </div>
      <div class="ws-switch">
        <button type="button" class="btn ghost ws-btn" onClick={() => setWsMenu(!wsMenu())}>
          {ws().name}
          <Icon name="chevron" size={14} />
        </button>
        <Show when={wsMenu()}>
          <div class="scrim" onPointerDown={() => setWsMenu(false)} />
          <div class="menu pop ws-menu" role="menu">
            <div class="section-label menu-label">Workspaces</div>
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
                    <span class="fg3">{w.projects.length} projects</span>
                  </span>
                  <Keys keys={`mod+alt+${i() + 1}`} />
                </button>
              )}
            </For>
            <hr />
            <button type="button" class="menu-item" disabled>
              New workspace
            </button>
          </div>
        </Show>
      </div>
      <Show when={project()}>
        {(p) => (
          <span class="ctx">
            <span class="sep">/</span>
            <span>{p().name}</span>
            <Icon name="branch" size={13} />
            <span class="mono">{p().branch}</span>
          </span>
        )}
      </Show>

      <button type="button" class="summon-trigger" onClick={() => openPalette("")}>
        <Icon name="search" size={14} />
        <span class="grow truncate">
          {props.phone ? "Search" : "Search files, views, commands, or ask the agent"}
        </span>
        <Show when={!props.phone}>
          <Keys keys="mod+k" />
        </Show>
      </button>

      <Show when={!props.phone}>
        <button
          type="button"
          class="btn ghost agent-btn"
          onClick={() => openView("agent", { singleton: true })}
        >
          Agent: editing 4 files
        </button>
        <div class="tool-group">
          {toggle("left", "panelLeft", "Left stack")}
          {toggle("bottom", "panelBottom", "Tray")}
          {toggle("right", "panelRight", "Right stack")}
          <button
            type="button"
            class="icon-btn"
            classList={{ on: ws().lens }}
            aria-label="Lens"
            title="Lens"
            onClick={() => setLens()}
          >
            <Icon name="lens" />
          </button>
        </div>
      </Show>
      <span class="me" title="Git identity: work">
        <Icon name="user" size={14} />
      </span>
    </header>
  );
}

export function StatusLine() {
  return (
    <footer class="statusbar">
      <span class="st">
        Java server <span class="s-ok">ready</span>
      </span>
      <span class="st num">
        <Icon name="memory" size={13} /> 412 MB of 2 GB
      </span>
      <span class="st">Economy off</span>
      <span class="grow" />
      <span class="st">Java · UTF-8 · LF</span>
      <span class="st num">Ln 27, Col 52</span>
      <span class="st num">
        <Icon name="bell" size={13} /> 2
      </span>
    </footer>
  );
}
