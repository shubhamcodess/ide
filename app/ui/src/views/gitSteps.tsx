/** The steps of a plan for Git: what each does, to what, and its command. */
import { createSignal, For, Show } from "solid-js";
import { markOf, type Step } from "../core/gitAgent";
import { Icon } from "../kit/icons";
import "./gitSteps.css";

const SHOWN = 6;

export function StepRow(props: { step: Step; n: number; running: boolean }) {
  const [all, setAll] = createSignal(false);
  const about = () => (all() ? props.step.about : props.step.about.slice(0, SHOWN));
  const more = () => props.step.about.length - about().length;
  const status = () => (props.running ? "running" : props.step.status);
  return (
    <li
      class="gitask-step"
      data-status={status()}
      aria-current={props.running ? "step" : undefined}
    >
      <span class="gitask-n" role="img" aria-label={`Step ${props.n}, ${status()}`}>
        <Show when={status() === "done"} fallback={props.n}>
          <Icon name="check" size={12} />
        </Show>
      </span>
      <div class="grow">
        <div class="gitask-title">
          <span class="grow">{props.step.title}</span>
          <Show when={props.running}>
            <span class="meta">Running…</span>
          </Show>
          <Show when={!props.running && status() !== "done" && markOf(props.step)}>
            {(m) => <span class="chip warn">{m()}</span>}
          </Show>
        </div>
        <Show when={props.step.about.length}>
          <ul class="gitask-about">
            <For each={about()}>{(a) => <li>{a}</li>}</For>
            <Show when={more() > 0}>
              <li>
                <button type="button" class="btn ghost sm" onClick={() => setAll(true)}>
                  {more()} more
                </button>
              </li>
            </Show>
          </ul>
        </Show>
        <For each={props.step.shown}>{(c) => <code class="gitask-command">{c}</code>}</For>
      </div>
    </li>
  );
}

/** All of them, before anything runs. */
export function GitSteps(props: { steps: Step[] }) {
  return (
    <ol class="git-steps">
      <For each={props.steps}>{(s, i) => <StepRow step={s} n={i() + 1} running={false} />}</For>
    </ol>
  );
}
