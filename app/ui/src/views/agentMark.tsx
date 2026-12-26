/** Whose agent an account is, as a mark; with what is used of its plan around it. */
import { Show } from "solid-js";
import { vendorOf } from "../core/agents";
import { levelOf } from "../core/agentUsage";
import { VendorMark } from "../kit/agentMarks";

export function AgentMark(props: { agent?: string; size?: number; class?: string }) {
  return <VendorMark vendor={vendorOf(props.agent ?? "")} size={props.size} class={props.class} />;
}

const ROUND = 2 * Math.PI * 10;
/** A ring that fills as the plan is used, around the mark of the agent. */
export function UsageMark(props: { agent: string; percent?: number | null }) {
  const p = () => Math.max(0, Math.min(100, props.percent ?? 0));
  const known = () => props.percent !== undefined && props.percent !== null;
  return (
    <span class={`usage-mark ${levelOf(p())}`} aria-hidden="true">
      <svg width="22" height="22" viewBox="0 0 22 22" aria-hidden="true">
        <circle cx="11" cy="11" r="10" />
        <Show when={known()}>
          <circle
            class="is"
            cx="11"
            cy="11"
            r="10"
            stroke-dasharray={`${(ROUND * p()) / 100} ${ROUND}`}
          />
        </Show>
      </svg>
      <AgentMark agent={props.agent} size={11} />
    </span>
  );
}
