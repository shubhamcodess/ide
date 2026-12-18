import { createSignal, For, lazy, onCleanup, onMount, Show, Suspense } from "solid-js";
import { page, runCommand, setPage } from "./core/commands";
import { focusEditor } from "./core/focus";
import { defineContext, resolveKeyDown, resolveKeyUp } from "./core/keymap";
import { setLens, ws } from "./core/layout";
import { paletteOpen } from "./core/palette";
import { Keys } from "./kit/Keys";
import { StatusLine, TopStrip } from "./shell/Chrome";
import { ContextMenu } from "./shell/ContextMenu";
import { Dock } from "./shell/Dock";
import { LensView, NodeView, PhoneShell } from "./shell/Layout";
import { Palette } from "./shell/Palette";
import { SignatureSheet } from "./shell/SignatureSheet";
import { Toasts } from "./shell/Toasts";

const PHONE = "(max-width: 760px)";

const SettingsPage = lazy(async () => ({ default: (await import("./views/prefs")).Settings }));
const KeymapPage = lazy(async () => ({ default: (await import("./views/prefs")).KeymapEditor }));

/** Settings or Keymap as a full page while no folder is open. */
function Page() {
  return (
    <div class="page">
      <div class="page-bar">
        <button type="button" class="btn ghost sm" onClick={() => setPage(null)}>
          Back
        </button>
        <span class="strong">{page() === "keymap" ? "Keymap" : "Settings"}</span>
      </div>
      <Suspense>
        <Show when={page() === "keymap"} fallback={<SettingsPage />}>
          <KeymapPage />
        </Show>
      </Suspense>
    </div>
  );
}

const WELCOME = [
  { label: "Open folder", id: "workspace.openFolder" },
  { label: "Show all commands", id: "ui.palette.commands" },
  { label: "Settings", id: "ui.settings.open" },
  { label: "Keymap", id: "ui.keymap.open" },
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
      if (page() && !ws()) setPage(null);
      else if (ws()?.lens) setLens(false);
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
        <Show when={ws()} fallback={page() ? <Page /> : <Welcome />}>
          {(w) => (
            <Show when={!phone()} fallback={<PhoneShell ws={w()} />}>
              <div class="desk">
                <Dock side="left" ws={w()} />
                <div class="desk-main">
                  <Show when={!w().lens} fallback={<LensView ws={w()} />}>
                    <NodeView node={w().layout} ws={w()} />
                  </Show>
                </div>
                <Dock side="right" ws={w()} />
              </div>
            </Show>
          )}
        </Show>
      </main>
      <StatusLine />
      <Palette />
      <Toasts />
      <ContextMenu />
      <SignatureSheet />
    </div>
  );
}
