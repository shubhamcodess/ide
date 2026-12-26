/** What went wrong with a cluster, what to do, and the tool's own words below. */
import { Show } from "solid-js";
import { plainly } from "../core/kubeText";

export function Trouble(props: { of: unknown; again?: () => void; fix?: () => void }) {
  const said = () => plainly(props.of);
  return (
    <div class="kafka-trouble" role="alert">
      <p class="bad selectable">{said().text}</p>
      <Show when={said().detail}>
        <p class="meta selectable kube-own">{said().detail}</p>
      </Show>
      <Show when={props.again || props.fix}>
        <div class="kafka-file">
          <Show when={props.again}>
            <button type="button" class="btn sm" onClick={() => props.again?.()}>
              Try again
            </button>
          </Show>
          <Show when={props.fix}>
            <button type="button" class="btn sm" onClick={() => props.fix?.()}>
              Terminal for this cluster
            </button>
          </Show>
        </div>
      </Show>
    </div>
  );
}
