import { createEffect, onCleanup, Show } from "solid-js";
import type { DiffHandle } from "../editor/diffKit";
import "../kit/diff.css";

/** One change, in the tones of every difference. */
export function Change(props: {
  d: { path?: string; old?: string | null; new?: string | null };
  line: number;
}) {
  let host: HTMLDivElement | undefined;
  let handle: DiffHandle | null = null;
  let gone = false;
  const said = () => props.d.old != null || props.d.new != null;
  createEffect(() => {
    const { path, old, new: now } = props.d;
    const line = props.line || 1;
    if (!said()) return;
    void import("../editor/diffKit").then((m) => {
      if (gone || !host) return;
      handle = m.showDiff(host, handle, {
        before: old ?? "",
        after: now ?? "",
        path: path ?? "",
        unified: true,
        start: { old: line, new: line },
      });
    });
  });
  onCleanup(() => {
    gone = true;
    handle?.destroy();
  });
  return (
    <Show when={said()} fallback={<p class="act-note">The change is too long to show here.</p>}>
      <div class="diff-host act-diff" ref={host} />
    </Show>
  );
}
