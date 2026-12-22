/**
 * Rows that keep their elements while what they show changes: a tick, a focus
 * or a press on a row outlives a refresh. A row goes only when its key does.
 */
import { type Accessor, createMemo, For, type JSX } from "solid-js";

export function Rows<T>(props: {
  each: readonly T[];
  by: (item: T) => string;
  fallback?: JSX.Element;
  children: (item: Accessor<T>) => JSX.Element;
}) {
  const at = createMemo(() => new Map(props.each.map((x) => [props.by(x), x])));
  return (
    <For each={[...at().keys()]} fallback={props.fallback}>
      {(key) => {
        // On its way out, a row still shows what it was.
        const item = createMemo<T>((last) => at().get(key) ?? (last as T), at().get(key) as T);
        return props.children(item);
      }}
    </For>
  );
}
