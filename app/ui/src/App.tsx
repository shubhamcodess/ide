import {
  type Component,
  createComputed,
  createEffect,
  createSignal,
  lazy,
  on,
  onCleanup,
  onMount,
  Show,
  Suspense,
} from "solid-js";
import { Dynamic } from "solid-js/web";
import { agentsOpen, slim, toolWidth, workShown } from "./core/agentPrefs";
import { type PageId, page, runCommand, setPage } from "./core/commands";
import { focusEditor } from "./core/focus";
import { setGitHere } from "./core/gitNews";
import { defineContext, pendingChord, resolveKeyDown, resolveKeyUp } from "./core/keymap";
import { setLens, ws } from "./core/layout";
import { paletteOpen } from "./core/palette";
import { arrived, look, remember, setHere } from "./core/places";
import { loadReview, reviewOf } from "./core/review";
import { setRepoHere } from "./core/running";
import { groupOf, placeOf } from "./core/tools";
import { breakEdit, peek, session } from "./editor/debug";
import { filesChanged, filesTick, gitTick, setActiveFile, suggested, work } from "./editor/state";
import { TopStrip } from "./shell/Chrome";
import { ContextMenu } from "./shell/ContextMenu";
import { Dock } from "./shell/Dock";
import { DragLabel } from "./shell/DragLabel";
import { Hints } from "./shell/Hints";
import { LensView, NodeView, PhoneShell } from "./shell/Layout";
import { useMenus } from "./shell/MenuBar";
import { Palette } from "./shell/Palette";
import { PlaceSheet } from "./shell/PlaceSheet";
import { Search } from "./shell/Search";
import { SignatureSheet } from "./shell/SignatureSheet";
import { StatusLine } from "./shell/StatusBar";
import { Toasts } from "./shell/Toasts";
import { TrustBar } from "./shell/TrustBar";
import { QuickDefinition } from "./views/quickDefinition";
import { Welcome } from "./views/welcome";

const PHONE = "(max-width: 760px)";

const ReviewBar = lazy(async () => ({ default: (await import("./views/reviewBar")).ReviewBar }));
const Agents = lazy(async () => ({ default: (await import("./views/agents")).Agents }));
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

/** The edge the agents stand at: where their icon is. */
const agentsSide = () => {
  const g = groupOf("agents");
  return g ? placeOf(g).side : "left";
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

const ValuePanel = lazy(() =>
  import("./views/valuePanel").then((m) => ({ default: m.ValuePanel })),
);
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
  // In the text of a file, not in its find bar or in a box of code elsewhere.
  const inCode = () => !!document.activeElement?.closest(".cm-host .cm-content");
  defineContext("codeFocus", inCode);
  defineContext("suggestion", () => suggested() && inCode());
  defineContext("terminalFocus", () => !!document.activeElement?.closest(".xterm"));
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
  // In the code a key of the app comes before the editor's own meaning of it.
  const onKeyFirst = (e: KeyboardEvent) => {
    if (e.key === "Escape" || e.key === "Shift" || paletteOpen() || !inCode()) return;
    // A letter being typed asks nothing, unless it is the second half of a key.
    if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey && !pendingChord()) return;
    const id = resolveKeyDown(e);
    if (id) runCommand(id);
    if (e.defaultPrevented) e.stopImmediatePropagation();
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
  // Another folder: nothing of the one before stays in the top bar or the status line.
  createComputed(
    on(
      () => ws()?.id,
      (id, was) => {
        if (!was || id === was) return;
        setActiveFile(null);
        setRepoHere(null);
        setGitHere(null);
      },
    ),
  );
  // What the open folder holds; asked again when files or projects came or went.
  createEffect(on(arrived, filesChanged, { defer: true }));
  createEffect(
    on([() => ws()?.root, filesTick], ([root]) => {
      if (!root) return setHere(null);
      void look(root).then(
        (l) => ws()?.root === root && setHere(l),
        () => {},
      );
    }),
  );
  createEffect(
    on(
      () => ws()?.id,
      () => {
        const w = ws();
        if (w?.root && !w.space) remember(w.root, w.name);
      },
    ),
  );
  // Whether the open folder is a review copy, and how far it got.
  createEffect(() => {
    gitTick();
    filesTick();
    const root = ws()?.root;
    if (root) void loadReview(root);
  });
  useMenus();
  onMount(() => {
    // Not among the first things: what runs elsewhere may show a moment later.
    setTimeout(() => void import("./core/outside").then((m) => m.watchOutside()), 2500);
    if (!ws() && !localStorage.getItem("ui.started")) setPage("start");
    window.addEventListener("contextmenu", onContextMenu);
    window.addEventListener("dragover", onDrop);
    window.addEventListener("drop", onDrop);
    mq.addEventListener("change", onMq);
    window.addEventListener("keydown", onKeyFirst, true);
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKeyUp);
  });
  onCleanup(() => {
    window.removeEventListener("contextmenu", onContextMenu);
    window.removeEventListener("dragover", onDrop);
    window.removeEventListener("drop", onDrop);
    mq.removeEventListener("change", onMq);
    window.removeEventListener("keydown", onKeyFirst, true);
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("keyup", onKeyUp);
  });

  return (
    <div class="app" classList={{ phone: phone() }}>
      <TopStrip phone={phone()} />
      <TrustBar />
      <Show when={reviewOf(ws()?.root)}>
        <ReviewBar />
      </Show>
      <main class="workarea">
        <Show when={ws()} fallback={page() ? <Page /> : <Welcome />}>
          {(w) => (
            <Show when={!phone()} fallback={<PhoneShell ws={w()} />}>
              <div class="desk" classList={{ "agents-right": agentsSide() === "right" }}>
                <Dock side="left" ws={w()} />
                <Show when={agentsOpen()}>
                  <Suspense>
                    <Agents side={agentsSide()} />
                  </Suspense>
                </Show>
                <div
                  class="desk-main"
                  classList={{ slim: slim(w()) }}
                  style={slim(w()) ? { flex: `0 1 ${toolWidth()}px` } : undefined}
                  hidden={!workShown()}
                >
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
      <PlaceSheet />
      <Toasts />
      <Show when={peek()}>
        <ValuePanel />
      </Show>
      <QuickDefinition />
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
