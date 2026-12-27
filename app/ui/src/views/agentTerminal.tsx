/** What a command of an agent prints, as it comes, with a way to stop and to open it. */
import { createEffect, For, on, onMount, Show } from "solid-js";
import { howEnded, openTerminalOf, stopCommand } from "../core/agentTerminal";
import type { Out, Session } from "../core/agentText";
import { plain } from "../editor/logPaint";
import { Icon } from "../kit/icons";

/** `brief`: only its last lines, while it runs. */
export function CommandOut(props: { o: Out; brief: boolean }) {
  let host: HTMLPreElement | undefined;
  /** It follows the newest line until the person scrolls up. */
  let low = true;
  const text = () => plain(props.o.text ?? "").replace(/\s+$/, "");
  const down = () => {
    if (host && low) host.scrollTop = host.scrollHeight;
  };
  onMount(down);
  createEffect(on([text, () => props.brief], down));
  const runs = () => props.o.term !== undefined && !props.o.ended;
  return (
    <>
      <Show when={text()}>
        <pre
          ref={host}
          class="act-out selectable"
          classList={{ brief: props.brief }}
          onScroll={(e) => {
            const t = e.currentTarget;
            low = t.scrollHeight - t.scrollTop - t.clientHeight < 24;
          }}
        >
          <Show when={props.o.less}>
            <span class="act-less">Earlier output is left out.{"\n"}</span>
          </Show>
          {text()}
        </pre>
      </Show>
      <Show when={props.o.term !== undefined || howEnded(props.o)}>
        <div class="act-foot">
          <span class="meta grow truncate">{howEnded(props.o)}</span>
          <Show when={props.o.term}>
            {(t) => (
              <>
                <button
                  type="button"
                  class="btn sm ghost"
                  title="Show it as a terminal"
                  onClick={() => void openTerminalOf(t(), false)}
                >
                  Open terminal
                </button>
                <Show when={runs()}>
                  <button
                    type="button"
                    class="btn sm"
                    title="Stop this command; the agent goes on"
                    onClick={() => void stopCommand(t())}
                  >
                    Stop command
                  </button>
                </Show>
              </>
            )}
          </Show>
        </div>
      </Show>
    </>
  );
}

/** Commands that go on running after their step, such as a server. */
export function StillRuns(props: { s: Session }) {
  return (
    <For each={props.s.terminals ?? []}>
      {(t) => (
        <div class="agent-next">
          <span class="busy-ring" />
          <span class="grow truncate mono" title={t.title}>
            {t.title}
          </span>
          <button
            type="button"
            class="icon-btn"
            title="Show it as a terminal"
            aria-label={`Open the terminal of ${t.title}`}
            onClick={() => void openTerminalOf(t.term, false)}
          >
            <Icon name="terminal" size={13} />
          </button>
          <button
            type="button"
            class="icon-btn"
            title="Stop this command"
            aria-label={`Stop ${t.title}`}
            onClick={() => void stopCommand(t.term)}
          >
            <Icon name="stop" size={12} />
          </button>
        </div>
      )}
    </For>
  );
}
