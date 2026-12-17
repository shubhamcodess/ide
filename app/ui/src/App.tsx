import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { handleKey } from "./core/commands";
import { setLens, ws } from "./core/layout";
import { paletteOpen } from "./core/palette";
import { StatusLine, TopStrip } from "./shell/Chrome";
import { LensView, NodeView, PhoneShell } from "./shell/Layout";
import { Palette } from "./shell/Palette";

const PHONE = "(max-width: 760px)";

export default function App() {
  const mq = matchMedia(PHONE);
  const [phone, setPhone] = createSignal(mq.matches);
  const onMq = () => setPhone(mq.matches);
  const onKey = (e: KeyboardEvent) => {
    if (paletteOpen()) return;
    if (e.key === "Escape") {
      if (ws().lens) setLens(false);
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
        <Show when={!phone()} fallback={<PhoneShell ws={ws()} />}>
          <Show when={!ws().lens} fallback={<LensView ws={ws()} />}>
            <NodeView node={ws().layout} ws={ws()} />
          </Show>
        </Show>
      </main>
      <StatusLine />
      <Palette />
    </div>
  );
}
