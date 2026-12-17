import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { comboOf, commands, handleKey, prettyKeys } from "./core/commands";
import { setLens, ws } from "./core/layout";
import { paletteOpen } from "./core/palette";
import { StatusLine, TopStrip } from "./shell/Chrome";
import { LensView, NodeView, PhoneShell } from "./shell/Layout";
import { Palette } from "./shell/Palette";

const PHONE = "(max-width: 760px)";

const WELCOME = [
  { label: "Open folder", id: "workspace.openFolder", keys: "mod+o" },
  { label: "Show all commands", id: "ui.palette.commands", keys: "mod+shift+p" },
  { label: "Colour theme", id: "ui.theme.pick", keys: "" },
];

/** No workspace yet: the first steps and their keys. */
function Welcome() {
  return (
    <div class="welcome">
      <div class="welcome-title">No folder open</div>
      <For each={WELCOME}>
        {(w) => (
          <button
            type="button"
            class="empty-row"
            onClick={() =>
              commands()
                .find((c) => c.id === w.id)
                ?.run()
            }
          >
            <span>{w.label}</span>
            <Show when={w.keys}>
              <span class="keys">
                <For each={prettyKeys(w.keys)}>{(k) => <kbd>{k}</kbd>}</For>
              </span>
            </Show>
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
  const onKey = (e: KeyboardEvent) => {
    if (paletteOpen()) return;
    // The editor saves; never let the web engine's own save dialog open.
    if (comboOf(e) === "mod+s") e.preventDefault();
    if (e.key === "Escape") {
      if (ws()?.lens) setLens(false);
      return;
    }
    handleKey(e);
  };
  onMount(() => {
    mq.addEventListener("change", onMq);
    window.addEventListener("keydown", onKey);
  });
  onCleanup(() => {
    mq.removeEventListener("change", onMq);
    window.removeEventListener("keydown", onKey);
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
    </div>
  );
}
