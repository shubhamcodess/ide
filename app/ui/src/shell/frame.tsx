/**
 * The window frame from the desktop shell (D-133): on macOS the system's
 * traffic lights sit in the top bar; on Windows and Linux the app draws the
 * window buttons on the side the platform uses. Browser mode has no frame.
 */
import { createSignal, For, onCleanup, onMount, Show } from "solid-js";

export interface Frame {
  titlebar: "overlay" | "custom";
  left: string[];
  right: string[];
  drawn: boolean;
  buttonWidth: number;
  insetLeft: number;
  insetRight: number;
  barHeight: number;
}

interface Shell {
  platform: string;
  frame?: Frame;
}

/**
 * In development, `?shell=<json>` stands in for the desktop shell, so another
 * platform's frame can be looked at in the browser (the JSON is what the shell
 * sends, e.g. from its `frame_for` tests).
 */
function devShell(): Shell | undefined {
  if (!import.meta.env.DEV) return undefined;
  const raw = new URLSearchParams(location.search).get("shell");
  try {
    return raw ? (JSON.parse(raw) as Shell) : undefined;
  } catch {
    return undefined;
  }
}

export const shell = (window as { __SHELL__?: Shell }).__SHELL__ ?? devShell();
export const frame = shell?.frame;

/** Marks the page with the frame and passes its sizes to CSS. */
export function applyFrame() {
  const root = document.documentElement;
  if (!shell || !frame) return;
  root.dataset.platform = shell.platform;
  root.dataset.titlebar = frame.titlebar;
  root.style.setProperty("--frame-inset-left", `${frame.insetLeft}px`);
  root.style.setProperty("--frame-inset-right", `${frame.insetRight}px`);
  root.style.setProperty("--frame-button-w", `${frame.buttonWidth}px`);
  root.style.setProperty("--topbar-h", `${frame.barHeight}px`);
}

interface TauriWindow {
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  close(): Promise<void>;
  isMaximized(): Promise<boolean>;
  onResized(cb: () => void): Promise<() => void>;
}

function current(): TauriWindow | null {
  const t = (window as { __TAURI__?: { window?: { getCurrentWindow(): TauriWindow } } }).__TAURI__;
  return t?.window?.getCurrentWindow() ?? null;
}

const GLYPH: Record<string, string> = {
  minimize: "M2 6h8",
  maximize: "M2.5 2.5h7v7h-7z",
  restore: "M2.5 4.5h5v5h-5z M4.5 4.5v-2h5v5h-2",
  close: "M2.5 2.5l7 7M9.5 2.5l-7 7",
};
const LABEL: Record<string, string> = {
  minimize: "Minimise",
  maximize: "Maximise",
  restore: "Restore",
  close: "Close",
};

/** The app-drawn window buttons of one side of the top bar (Windows, Linux). */
export function WindowButtons(props: { side: "left" | "right" }) {
  const list = () => (frame?.drawn ? (props.side === "left" ? frame.left : frame.right) : []);
  const [maximized, setMaximized] = createSignal(false);
  onMount(() => {
    const w = current();
    if (!w || !list().length) return;
    const sync = () => void w.isMaximized().then(setMaximized);
    sync();
    void w.onResized(sync).then((off) => onCleanup(off));
  });
  const run = (b: string) => {
    const w = current();
    if (b === "minimize") void w?.minimize();
    else if (b === "maximize") void w?.toggleMaximize();
    else if (b === "close") void w?.close();
  };
  return (
    <Show when={list().length}>
      <div class={`window-buttons ${props.side}`} data-platform={shell?.platform}>
        <For each={list()}>
          {(b) => {
            const shown = () => (b === "maximize" && maximized() ? "restore" : b);
            return (
              <button
                type="button"
                class="window-button"
                classList={{ close: b === "close" }}
                aria-label={LABEL[shown()]}
                title={LABEL[shown()]}
                onClick={() => run(b)}
              >
                <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                  <path d={GLYPH[shown()]} fill="none" stroke="currentColor" stroke-width="1" />
                </svg>
              </button>
            );
          }}
        </For>
      </div>
    </Show>
  );
}
