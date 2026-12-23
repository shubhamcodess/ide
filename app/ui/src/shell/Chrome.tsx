/** Top strip and status line (docs/ui.md §10). The palette is in Palette.tsx. */
import { createSignal, For, Show } from "solid-js";
import { commandTitle, runCommand } from "../core/commands";
import { indexing } from "../core/indexing";
import { PRESET_NAMES, pendingChord, preset } from "../core/keymap";
import { findStack, setLens, state, switchWorkspace, toggleStack, ws } from "../core/layout";
import { unread } from "../core/notify";
import { openPalette } from "../core/palette";
import { status } from "../core/rpc";
import { encodingLabel } from "../editor/encoding";
import { goTo } from "../editor/goto";
import { checking, kotlinUnseen, LANGS, lspLabel, lspState, SERVERS } from "../editor/lsp";
import { activeFile, activeOutline, cursor, encodings, lineWho, work } from "../editor/state";
import { scopeChain } from "../editor/sticky";
import { Icon, type IconName } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { problemCount } from "../views/problems";
import { WindowButtons } from "./frame";

export function TopStrip(props: { phone: boolean }) {
  const [wsMenu, setWsMenu] = createSignal(false);
  const project = () => ws()?.projects.find((p) => p.id === ws()?.activeProject);
  const shown = (id: string) => {
    const w = ws();
    const s = w && findStack(w.layout, id);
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
    <header class="topbar" data-tauri-drag-region>
      <WindowButtons side="left" />
      <div class="brand" aria-hidden="true" data-tauri-drag-region>
        <span />
      </div>
      <div class="ws-switch">
        <button type="button" class="btn ghost ws-btn" onClick={() => setWsMenu(!wsMenu())}>
          {ws()?.name ?? "No workspace"}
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
                    <span class="fg3 truncate">{w.space ? "workspace" : (w.root ?? "")}</span>
                  </span>
                  <Keys command={`workspace.switch.${i() + 1}`} />
                </button>
              )}
            </For>
            <hr />
            <For
              each={["ui.open.estate", "ui.open.catalog", "workspace.new", "workspace.openFolder"]}
            >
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
      <Show when={project()}>
        {(p) => (
          <span class="ctx" data-tauri-drag-region>
            <span class="sep">/</span>
            <span>{p().name}</span>
            <Show when={p().branch}>
              <Icon name="branch" size={13} />
              <span class="mono">{p().branch}</span>
            </Show>
          </span>
        )}
      </Show>

      <button type="button" class="summon-trigger" onClick={() => openPalette("")}>
        <Icon name="search" size={14} />
        <span class="grow truncate">
          {props.phone ? "Search" : "Search files, views, commands, or ask the agent"}
        </span>
        <Show when={!props.phone}>
          <Keys command="ui.palette.open" />
        </Show>
      </button>

      <Show when={!props.phone && ws()}>
        <div class="tool-group">
          {toggle("left", "panelLeft", "Left stack")}
          {toggle("bottom", "panelBottom", "Tray")}
          {toggle("right", "panelRight", "Right stack")}
          <button
            type="button"
            class="icon-btn"
            classList={{ on: !!ws()?.lens }}
            aria-label="Lens"
            title="Lens"
            onClick={() => setLens()}
          >
            <Icon name="lens" />
          </button>
        </div>
      </Show>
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
      <span class="grow" />
      <Show when={indexing()[0]}>
        {(root) => (
          <span class="st" title={`Reading ${root()} so search and symbols know it`}>
            <span class="busy-ring" aria-hidden="true" /> Indexing {root().split(/[\\/]/).pop()}…
          </span>
        )}
      </Show>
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
