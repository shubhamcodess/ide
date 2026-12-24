import {
  type Component,
  createEffect,
  createSignal,
  For,
  lazy,
  onCleanup,
  onMount,
  Show,
  Suspense,
} from "solid-js";
import { Dynamic } from "solid-js/web";
import { type PageId, page, runCommand, setPage } from "./core/commands";
import { focusEditor } from "./core/focus";
import { defineContext, resolveKeyDown, resolveKeyUp } from "./core/keymap";
import { setLens, ws } from "./core/layout";
import { paletteOpen } from "./core/palette";
import { loadReview } from "./core/review";
import { breakEdit, session } from "./editor/debug";
import { filesTick, gitTick, work } from "./editor/state";
import { Keys } from "./kit/Keys";
import { StatusLine, TopStrip } from "./shell/Chrome";
import { ContextMenu } from "./shell/ContextMenu";
import { Dock } from "./shell/Dock";
import { DragLabel } from "./shell/DragLabel";
import { Hints } from "./shell/Hints";
import { LensView, NodeView, PhoneShell } from "./shell/Layout";
import { Palette } from "./shell/Palette";
import { Search } from "./shell/Search";
import { SignatureSheet } from "./shell/SignatureSheet";
import { Toasts } from "./shell/Toasts";
import { TrustBar } from "./shell/TrustBar";

const PHONE = "(max-width: 760px)";

const SettingsPage = lazy(async () => ({ default: (await import("./views/prefs")).Settings }));

const PAGES: Record<PageId, { title: string; view: Component }> = {
  settings: { title: "Settings", view: SettingsPage },
  estate: {
    title: "Home",
    view: lazy(async () => ({ default: (await import("./views/estate")).Estate })),
  },
  catalog: {
    title: "Repositories",
    view: lazy(async () => ({ default: (await import("./views/catalog")).Catalog })) as Component,
  },
  start: {
    title: "",
    view: lazy(async () => ({ default: (await import("./views/start")).Start })),
  },
};

/** A view as a full page while no folder is open. */
function Page() {
  return (
    <Show when={page()} keyed>
      {(p) => (
        <div class="page">
          <Show when={p !== "start"}>
            <div class="page-bar">
              <button type="button" class="btn ghost sm" onClick={() => setPage(null)}>
                Back
              </button>
              <span class="strong">{PAGES[p].title}</span>
            </div>
          </Show>
          <Suspense>
            <Dynamic component={PAGES[p].view} />
          </Suspense>
        </div>
      )}
    </Show>
  );
}

const WELCOME = [
  { label: "Open folder", id: "workspace.openFolder" },
  { label: "Repositories on GitHub", id: "ui.open.catalog" },
  { label: "Home", id: "ui.open.estate" },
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

const BreakPanel = lazy(() =>
  import("./views/breakpoints").then((m) => ({ default: m.BreakPanel })),
);

export default function App() {
  const mq = matchMedia(PHONE);
  const [phone, setPhone] = createSignal(mq.matches);
  const onMq = () => setPhone(mq.matches);
  defineContext("workspaceOpen", () => !!ws());
  defineContext("lens", () => !!ws()?.lens);
  defineContext("editorFocus", () => !!document.activeElement?.closest(".cm-editor"));
  defineContext("treeFocus", () => !!document.activeElement?.closest(".tree"));
  defineContext("phone", phone);
  defineContext("debugging", () => session()?.state === "stopped");

  const onKey = (e: KeyboardEvent) => {
    if (paletteOpen()) return;
    // The editor saves; never let the web engine's own save dialog open.
    if ((e.metaKey || e.ctrlKey) && e.code === "KeyS") e.preventDefault();
    if (e.key === "Escape" && work()) {
      work()?.cancel();
      return;
    }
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
  // Desktop behaviour (docs/ui.md "Native feel"): the browser's own context
  // menu (Back, Reload, Inspect) only in text fields, where Cut/Copy/Paste
  // belong; a file dropped on the window never navigates away from the app.
  const onContextMenu = (e: MouseEvent) => {
    const t = e.target as HTMLElement | null;
    if (!t?.closest("input, textarea, [contenteditable='true']")) e.preventDefault();
  };
  const onDrop = (e: DragEvent) => {
    if (e.dataTransfer?.types.includes("Files")) e.preventDefault();
  };
  // Whether the open folder is a review copy, and how far it got.
  createEffect(() => {
    gitTick();
    filesTick();
    const root = ws()?.root;
    if (root) void loadReview(root);
  });
  onMount(() => {
    if (!ws() && !localStorage.getItem("ui.started")) setPage("start");
    window.addEventListener("contextmenu", onContextMenu);
    window.addEventListener("dragover", onDrop);
    window.addEventListener("drop", onDrop);
    mq.addEventListener("change", onMq);
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKeyUp);
  });
  onCleanup(() => {
    window.removeEventListener("contextmenu", onContextMenu);
    window.removeEventListener("dragover", onDrop);
    window.removeEventListener("drop", onDrop);
    mq.removeEventListener("change", onMq);
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("keyup", onKeyUp);
  });

  return (
    <div class="app" classList={{ phone: phone() }}>
      <TopStrip phone={phone()} />
      <TrustBar />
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
      <Search />
      <Palette />
      <Toasts />
      <Show when={breakEdit()}>
        <BreakPanel />
      </Show>
      <ContextMenu />
      <DragLabel />
      <Hints />
      <SignatureSheet />
    </div>
  );
}
