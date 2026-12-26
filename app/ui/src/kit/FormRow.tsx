/** The rows of a form: a label at the left, what is set at the right, a hint below. */
import { type JSX, Show } from "solid-js";

export const Row = (p: { label: string; hint?: string; children: JSX.Element }) => (
  <div class="signin-row">
    <span class="fg2 signin-label">{p.label}</span>
    <div class="grow">
      {p.children}
      <Show when={p.hint}>
        <p class="meta">{p.hint}</p>
      </Show>
    </div>
  </div>
);
export const Check = (p: {
  label: string;
  hint?: string;
  on: boolean;
  off?: boolean;
  set: (on: boolean) => void;
}) => (
  <Row label="" hint={p.hint}>
    <label class="run-check">
      <input
        type="checkbox"
        checked={p.on}
        disabled={p.off}
        onChange={(e) => p.set(e.currentTarget.checked)}
      />
      <span>{p.label}</span>
    </label>
  </Row>
);
