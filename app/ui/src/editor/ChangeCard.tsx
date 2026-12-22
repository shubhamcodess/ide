/** One change since the last commit: what was there before, with a way back. */
import { For, Show } from "solid-js";
import type { ChangeKind } from "./changeMarks";
import { lineTokens } from "./hoverText";

/** The card shows this much of the old text; the comparison has all of it. */
const MAX_LINES = 14;

const count = (n: number) => `${n} ${n === 1 ? "line" : "lines"}`;

export function ChangeCard(props: {
  kind: ChangeKind;
  /** Lines the change covers now. */
  lines: number;
  before: string;
  path: string;
  onRevert: () => void;
  onCompare: () => void;
}) {
  const old = () => (props.kind === "add" ? [] : props.before.split("\n"));
  const what = () =>
    props.kind === "add"
      ? `${count(props.lines)} added`
      : props.kind === "del"
        ? `${count(old().length)} deleted`
        : `${count(props.lines)} changed`;
  return (
    <>
      <Show when={old().length}>
        <div class="change-old scroll">
          <For each={old().slice(0, MAX_LINES)}>
            {(line) => (
              <div class="change-old-line">
                <For each={lineTokens(line)}>
                  {(t) => (t.cls ? <span class={t.cls}>{t.text}</span> : t.text)}
                </For>
              </div>
            )}
          </For>
          <Show when={old().length > MAX_LINES}>
            <div class="meta change-more">{count(old().length - MAX_LINES)} more</div>
          </Show>
        </div>
      </Show>
      <div class="hc-foot">
        <span class="meta truncate grow">{what()} since the last commit</span>
        <button type="button" class="hc-link" onClick={() => props.onCompare()}>
          Compare
        </button>
        <button type="button" class="hc-link" onClick={() => props.onRevert()}>
          Revert
        </button>
      </div>
    </>
  );
}
