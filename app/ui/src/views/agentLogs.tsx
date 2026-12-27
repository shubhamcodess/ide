/** The logs a session reads, above its message box, and the button that attaches one (ADR-0112). */
import { For, Show } from "solid-js";
import { type AgentLog, hasLog, used } from "../core/agentPrefs";
import { Icon } from "../kit/icons";

/** Attaches the log one looks at to the session one is in; again, it is taken off. */
export function LogToAgent(props: { run: string; name: string }) {
  const l = (): AgentLog => ({ run: props.run, name: props.name });
  const on = () => hasLog(l());
  const says = () =>
    on()
      ? "The agent reads this log. Click to take it off"
      : "Let the agent's session read this log";
  return (
    <Show when={used() && props.run}>
      <button
        type="button"
        class="icon-btn"
        classList={{ on: on() }}
        aria-pressed={on()}
        title={says()}
        aria-label="The agent's session reads this log"
        onClick={() => void import("../core/agentLogs").then((m) => m.toggleLog(l(), !on()))}
      >
        <Icon name="agent" size={14} />
      </button>
    </Show>
  );
}

/** Attaches a terminal to the session one is in, from the terminal itself. */
export function TermToAgent(props: { term: number; name: string }) {
  const l = (): AgentLog => ({ terminal: props.term, name: props.name });
  const on = () => hasLog(l());
  return (
    <Show when={used() && props.term}>
      <button
        type="button"
        class="btn sm ghost term-attach"
        classList={{ on: on() }}
        aria-pressed={on()}
        title={
          on()
            ? "The agent reads this terminal. Click to take it off"
            : "Let the agent's session read this terminal. You can also drag its tab onto the chat"
        }
        onClick={() => void import("../core/agentLogs").then((m) => m.toggleLog(l(), !on()))}
      >
        {on() ? "Attached to chat" : "Attach to chat"}
      </button>
    </Show>
  );
}

const lives = (l: AgentLog) => !l.state || /^(running|idle)$/.test(l.state);
const errors = (n: number) => (n === 1 ? "1 new error" : `${n} new errors`);

export function LogChips(props: {
  list: AgentLog[];
  show: (l: AgentLog) => void;
  drop: (l: AgentLog) => void;
}) {
  const title = (l: AgentLog) =>
    [
      `The agent reads this ${l.run ? "log" : "terminal"}${l.by_agent ? "; it attached it itself" : ""}`,
      l.last_error,
    ]
      .filter(Boolean)
      .join("\n");
  return (
    <For each={props.list}>
      {(l) => (
        <span class="say-piece" title={title(l)}>
          <button
            type="button"
            class="say-piece-open"
            aria-label={`Show the ${l.run ? "log" : "terminal"} of ${l.name}`}
            onClick={() => props.show(l)}
          >
            <span
              class="run-dot"
              classList={{ live: l.state === "running", wait: l.state === "starting" }}
            />
            <span class="truncate">{l.name}</span>
            <Show when={!lives(l)}>
              <span class="meta">{l.state}</span>
            </Show>
            <Show when={l.errors}>{(n) => <span class="say-bad num">{errors(n())}</span>}</Show>
          </button>
          <button
            type="button"
            class="say-piece-x"
            title="Take it off"
            aria-label={`Take ${l.name} off the session`}
            onClick={() => props.drop(l)}
          >
            <Icon name="close" size={10} />
          </button>
        </span>
      )}
    </For>
  );
}
