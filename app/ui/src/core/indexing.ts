/** Folders being indexed for search right now (the daemon says when). */
import { createSignal } from "solid-js";
import { subscribe } from "./rpc";

export const [indexing, setIndexing] = createSignal<string[]>([]);

let watching = false;
export function watchIndexing() {
  if (watching) return;
  watching = true;
  void subscribe(["index."], (e) => {
    const p = e.payload as { data?: { root?: string }; root?: string } | undefined;
    const root = p?.data?.root ?? p?.root;
    if (!root) return;
    if (e.topic === "index.started") setIndexing([...new Set([...indexing(), root])]);
    if (e.topic === "index.finished") setIndexing(indexing().filter((r) => r !== root));
  }).catch(() => {
    watching = false;
  });
}
