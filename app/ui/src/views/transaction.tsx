/** In the Debugger, beside the place it stands at: whether a transaction is open there. */
import { createEffect, createSignal, on, onCleanup, Show } from "solid-js";
import { configs } from "../core/running";
import { answer, question, type Tx } from "../core/transaction";
import { evaluate, session } from "../editor/debug";

/** Quick steps are not kept waiting by a question. */
const REST = 350;
/** Programs that cannot say it are not asked again. */
const silent = new Set<string>();

export function Transaction() {
  const [now, setNow] = createSignal<Tx | null>(null);
  createEffect(
    on(
      () => {
        const s = session();
        return s?.state === "stopped" && s.frames.length ? `${s.id} ${s.stops} ${s.thread}` : "";
      },
      (at) => {
        const s = session();
        const spring = !!s?.test || configs().find((c) => c.run === s?.run)?.kind === "spring_boot";
        if (!at || !s || !spring || silent.has(s.id)) return setNow(null);
        const { id, stops } = s;
        const t = setTimeout(async () => {
          const here = () => session()?.id === id && session()?.stops === stops;
          try {
            const tx = answer(await evaluate(question(s.language), "hover"));
            if (!tx) silent.add(id);
            if (here()) setNow(tx);
          } catch {
            // It went on meanwhile, or there is no Spring transaction in it at all.
            if (here() && session()?.state === "stopped") {
              silent.add(id);
              setNow(null);
            }
          }
        }, REST);
        onCleanup(() => clearTimeout(t));
      },
    ),
  );
  return (
    <Show when={now()}>
      {(t) => (
        <span
          class="meta truncate debug-tx"
          title={
            t().open
              ? "A transaction is open on this thread. Its locks are held while it stands here."
              : "No transaction is open on this thread: each statement is one of its own."
          }
        >
          {t().open
            ? `In a transaction${t().by ? ` of ${t().by}` : ""}${t().readOnly ? ", read only" : ""}`
            : "No transaction"}
        </span>
      )}
    </Show>
  );
}
