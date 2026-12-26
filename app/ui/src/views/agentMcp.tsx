/** Settings, Agents: MCP servers of others, and what may be one. */
import { createSignal, Show } from "solid-js";
import { runCommand } from "../core/commands";
import { Group, Line, OnOff } from "./agentParts";
import type { PageParts } from "./agentTools";

const list = (v: unknown) => (Array.isArray(v) ? v.filter((x) => typeof x === "string") : []);

/** One pattern a line; kept when the field is left. */
function Lines(props: {
  label: string;
  value: string[];
  off: boolean;
  place: string;
  set: (v: string[]) => void;
}) {
  const [draft, setDraft] = createSignal<string>();
  return (
    <textarea
      class="input mono agents-lines"
      aria-label={props.label}
      rows={2}
      spellcheck={false}
      disabled={props.off}
      placeholder={props.place}
      value={draft() ?? props.value.join("\n")}
      onInput={(e) => setDraft(e.currentTarget.value)}
      onBlur={() => {
        const d = draft();
        if (d === undefined) return;
        const next = d
          .split("\n")
          .map((x) => x.trim())
          .filter(Boolean);
        setDraft(undefined);
        if (next.join("\n") !== props.value.join("\n")) props.set(next);
      }}
    />
  );
}

const NUMBERS: [string, number, string, string][] = [
  ["mcp.idle_minutes", 10, "Stop one that nobody uses after", "Minutes; 0 keeps it running."],
  ["mcp.call_seconds", 300, "Longest call", "Seconds; a server can have its own."],
  ["mcp.memory_mb", 2048, "Most memory of a program", "Megabytes, with all that it starts."],
];

export function AgentMcp(props: PageParts) {
  const on = () => props.read("mcp.enabled") !== false;
  const limited = () => Array.isArray(props.read("mcp.allowed"));
  return (
    <Group
      title="MCP servers"
      end={
        <button type="button" class="btn sm" onClick={() => runCommand("agents.mcp")}>
          Open the list
        </button>
      }
    >
      <Line
        title="Agents may use MCP servers"
        says="Those of the list: each is added once and is there for every agent."
        locked={props.locked("mcp.enabled")}
      >
        <OnOff
          label="Agents may use MCP servers"
          on={on()}
          off={props.locked("mcp.enabled")}
          set={(v) => void props.save("mcp.enabled", v)}
        />
      </Line>
      <Show when={on()}>
        <Line
          title="Only certain servers"
          says="By address or command, one a line. A * stays in its part: https://*.example.com/*, npx -y @company/*"
          locked={props.locked("mcp.allowed")}
        >
          <OnOff
            label="Only certain servers"
            on={limited()}
            off={props.locked("mcp.allowed")}
            set={(v) => void props.save("mcp.allowed", v ? [] : null)}
          />
        </Line>
        <Show when={limited()}>
          <Lines
            label="Servers that are allowed"
            value={list(props.read("mcp.allowed"))}
            off={props.locked("mcp.allowed")}
            place="None is allowed yet"
            set={(v) => void props.save("mcp.allowed", v)}
          />
        </Show>
        <Line
          title="Never these"
          says="By name, address or command, one a line. It goes before what is allowed."
          locked={props.locked("mcp.denied")}
        >
          <span />
        </Line>
        <Lines
          label="Servers that are refused"
          value={list(props.read("mcp.denied"))}
          off={props.locked("mcp.denied")}
          place="None"
          set={(v) => void props.save("mcp.denied", v)}
        />
        {NUMBERS.map(([key, usual, title, says]) => (
          <Line title={title} says={says} locked={props.locked(key)}>
            <input
              class="input num agents-number"
              type="number"
              min={key === "mcp.idle_minutes" ? 0 : 1}
              aria-label={title}
              disabled={props.locked(key)}
              value={Number(props.read(key) ?? usual)}
              onChange={(e) => {
                const n = Math.round(Number(e.currentTarget.value));
                if (e.currentTarget.value && n >= Number(e.currentTarget.min))
                  void props.save(key, n);
                else e.currentTarget.value = String(props.read(key) ?? usual);
              }}
            />
          </Line>
        ))}
        <Line
          title="Allow http:// outside this computer"
          says="What is sent there, tokens too, can be read on the way."
          locked={props.locked("mcp.plain_http")}
        >
          <OnOff
            label="Allow http:// outside this computer"
            on={props.read("mcp.plain_http") === true}
            off={props.locked("mcp.plain_http")}
            set={(v) => void props.save("mcp.plain_http", v)}
          />
        </Line>
      </Show>
    </Group>
  );
}
