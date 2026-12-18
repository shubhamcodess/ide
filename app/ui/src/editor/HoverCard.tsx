/** The editor's hover card: problems at the pointer, then the symbol's signature and docs. */
import { For, Show } from "solid-js";
import { Markdown } from "../kit/Markdown";

const TONE: Record<string, string> = { error: "s-danger", warning: "s-warn", info: "fg3" };

export function HoverCard(props: {
  issues: { message: string; severity: string; source: string }[];
  text: string | null;
}) {
  return (
    <>
      <Show when={props.issues.length}>
        <div class="hc-section">
          <For each={props.issues}>
            {(i) => (
              <div class="hc-issue">
                <span class={`hc-sev ${TONE[i.severity] ?? "s-danger"}`}>{i.severity}</span>
                <span class="hc-msg">{i.message}</span>
                <span class="hc-src">{i.source}</span>
              </div>
            )}
          </For>
        </div>
      </Show>
      <Show when={props.text}>
        {(t) => (
          <div class="hc-section">
            <Markdown text={t()} />
          </div>
        )}
      </Show>
    </>
  );
}
