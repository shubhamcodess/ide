import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { runCommand } from "./core/commands";
import { focusEditor } from "./core/focus";
import { defineContext, resolveKeyDown, resolveKeyUp } from "./core/keymap";
import { setLens, ws } from "./core/layout";
import { paletteOpen } from "./core/palette";
import { Keys } from "./kit/Keys";
import { StatusLine, TopStrip } from "./shell/Chrome";
import { LensView, NodeView, PhoneShell } from "./shell/Layout";
import { Palette } from "./shell/Palette";
import { Toasts } from "./shell/Toasts";

const PHONE = "(max-width: 760px)";

const WELCOME = [
  { label: "Open folder", id: "workspace.openFolder" },
  { label: "Show all commands", id: "ui.palette.commands" },
  { label: "Keymap", id: "ui.keymap.pick" },
  { label: "Colour theme", id: "ui.theme.pick" },
];

/** No workspace yet: the first steps and their keys. */
function Welcome() {
  return (
    <div class="welcome">
      <div class="welcome-title">No folder open</div>
      <For each={WELCOME}>
        {(w) => (
          <button type="button" class="empty-row" onClick={() => runCommand(w.id)}>
            <span>{w.label}</span>
            <Keys command={w.id} />
          </button>
        )}
      </For>
    </div>
  );
}

export default function App() {
  const mq = matchMedia(PHONE);
  const [phone, setPhone] = createSignal(mq.matches);
  const onMq = () => setPhone(mq.matches);
  defineContext("workspaceOpen", () => !!ws());
  defineContext("lens", () => !!ws()?.lens);
  defineContext("editorFocus", () => !!document.activeElement?.closest(".cm-editor"));
  defineContext("phone", phone);

  const onKey = (e: KeyboardEvent) => {
    if (paletteOpen()) return;
    // The editor saves; never let the web engine's own save dialog open.
    if ((e.metaKey || e.ctrlKey) && e.code === "KeyS") e.preventDefault();
    if (e.key === "Escape" && !e.defaultPrevented) {
      if (ws()?.lens) setLens(false);
      else focusEditor();
      return;
    }
    const id = resolveKeyDown(e);
    if (id) runCommand(id);
  };
  const onKeyUp = (e: KeyboardEvent) => {
    if (paletteOpen()) return;
    const id = resolveKeyUp(e);
    if (id) runCommand(id);
  };
  onMount(() => {
    mq.addEventListener("change", onMq);
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKeyUp);
  });
  onCleanup(() => {
    mq.removeEventListener("change", onMq);
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("keyup", onKeyUp);
  });

  return (
    <div class="app" classList={{ phone: phone() }}>
      <TopStrip phone={phone()} />
      <main class="workarea">
        <Show when={ws()} fallback={<Welcome />}>
          {(w) => (
            <Show when={!phone()} fallback={<PhoneShell ws={w()} />}>
              <Show when={!w().lens} fallback={<LensView ws={w()} />}>
                <NodeView node={w().layout} ws={w()} />
              </Show>
            </Show>
          )}
        </Show>
      </main>
      <StatusLine />
      <Palette />
      <Toasts />
    </div>
  );
}
