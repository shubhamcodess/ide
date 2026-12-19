/** The editor view: an EditorSurface bound to one file of a root folder. */
import { createEffect, createSignal, onCleanup, onMount, Show } from "solid-js";
import { keyFor } from "../core/keymap";
import { notify } from "../core/notify";
import {
  activeSurface,
  pendingGoto,
  setActiveFile,
  setActiveOutline,
  setActiveSurface,
  setCursor,
  setPendingGoto,
  setProblems,
  setWrapLines,
  wrapLines,
} from "./state";
import { type EditorSurface, openSurface } from "./surface";

export function RealEditor(props: { root: string; path: string; onDirty?: (d: boolean) => void }) {
  let host: HTMLDivElement | undefined;
  let surface: EditorSurface | undefined;
  let gone = false;
  let latestOutline: import("./doc").OutlineItem[] = [];
  const [error, setError] = createSignal<string | null>(null);
  const [loading, setLoading] = createSignal(true);

  onMount(async () => {
    // The host can be attached a frame late when the layout switches renderers.
    if (!host?.isConnected) await new Promise((r) => requestAnimationFrame(r));
    if (!host || gone) return;
    try {
      surface = await openSurface(host, props.root, props.path, {
        onCursor: setCursor,
        onIssues: (issues) =>
          setProblems(`${props.root}|${props.path}`, {
            root: props.root,
            path: props.path,
            issues,
          }),
        onOutline: (o) => {
          latestOutline = o;
          if (activeSurface() === surface) setActiveOutline(o);
        },
        onDirty: props.onDirty,
        onError: (m) => notify({ kind: "error", text: `Could not save ${props.path}: ${m}` }),
      });
      if (gone) surface.destroy();
      else {
        setActiveSurface(surface);
        setActiveFile({ root: props.root, path: props.path });
        setActiveOutline(latestOutline);
        const g = pendingGoto();
        if (g && g.root === props.root && g.path === props.path) {
          setPendingGoto(null);
          surface.gotoLine(g.line, g.col);
        }
        surface.focus();
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  });
  onCleanup(() => {
    gone = true;
    setProblems(`${props.root}|${props.path}`, undefined as never);
    if (surface && activeSurface() === surface) {
      setActiveSurface(null);
      setActiveOutline([]);
    }
    surface?.destroy();
    setCursor(null);
  });

  createEffect(() => {
    const on = wrapLines();
    surface?.setWrap(on);
  });

  return (
    <div class="editor">
      <div class="crumbs">
        <span class="fg3 truncate">{props.root.split("/").pop()}</span>
        <span class="fg3">/</span>
        <span class="last truncate">{props.path}</span>
        <button
          type="button"
          class="crumb-tool"
          classList={{ on: wrapLines() }}
          aria-pressed={wrapLines()}
          title={`${wrapLines() ? "Wrapping long lines" : "Long lines scroll sideways"} (Toggle word wrap${keyFor("editor.toggleWrap") ? `, ${keyFor("editor.toggleWrap")}` : ""})`}
          onClick={() => setWrapLines(!wrapLines())}
        >
          Wrap
        </button>
      </div>
      <Show when={error()}>
        <div class="editor-error">{error()}</div>
      </Show>
      <Show when={loading() && !error()}>
        <div class="editor-wait">Opening {props.path}</div>
      </Show>
      <div class="cm-host" ref={host} />
    </div>
  );
}
