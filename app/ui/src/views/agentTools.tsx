/** Settings, Agents: which tools of the app agents get, and what is asked first. */
import { createResource, createSignal, For, Show } from "solid-js";
import { call } from "../core/rpc";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Group, Line, OnOff } from "./agentParts";

type Need = "free" | "look" | "act" | "always";
interface Tool {
  name: string;
  title: string;
  about: string;
  need: Need;
}
export interface Tools {
  key: string;
  title: string;
  about: string;
  mode: string;
  tools: Tool[];
}
export interface PageParts {
  read: (key: string) => unknown;
  locked: (key: string) => boolean;
  save: (key: string, value: unknown) => Promise<boolean>;
}

/** What one can choose for a group: only what makes a difference there. */
export function choicesOf(tools: Pick<Tool, "need">[]) {
  const has = (n: Need) => tools.some((t) => t.need === n);
  const asks = has("look") || has("act") || has("always");
  return [
    { value: "off", label: "Off" },
    { value: "ask", label: asks ? "Ask" : "On" },
    ...(has("look") && (has("act") || has("always"))
      ? [{ value: "look", label: "Look freely, ask to change" }]
      : has("look")
        ? [{ value: "look", label: "Allow" }]
        : []),
    ...(has("act") ? [{ value: "allow", label: "Allow" }] : []),
  ];
}
/** Whether a tool asks first, as its group is set. */
export function asksFor(need: Need, mode: string): string {
  if (mode === "off") return "Off";
  if (need === "always") return "Always asks";
  if (need === "free" || mode === "allow" || (need === "look" && mode === "look"))
    return "Does not ask";
  return need === "look" ? "Asks once a session" : "Asks";
}

export function AgentTools(props: PageParts) {
  // Without an answer the rest of the page stays.
  const [groups] = createResource(() =>
    call<{ groups: Tools[] }>("ai.tools", {}).then(
      (r) => r.groups,
      () => [],
    ),
  );
  const [open, setOpen] = createSignal("");
  const on = () => props.read("ai.tools.enabled") !== false;
  const mode = (g: Tools) => {
    const set = props.read(`ai.tools.${g.key}`);
    const all = choicesOf(g.tools).map((c) => c.value);
    const now = typeof set === "string" ? set : "ask";
    if (all.includes(now)) return now;
    // A choice that means the same here as the nearest one.
    return now === "allow" ? (all.at(-1) ?? "ask") : now === "look" ? "ask" : "off";
  };
  return (
    <Group title="Tools of this app for agents">
      <Line
        title="Agents may use this app's tools"
        says="Search, run, debug, databases, clusters: in place of commands in a terminal. Passwords are never shown to them, and each use is written down."
        locked={props.locked("ai.tools.enabled")}
      >
        <OnOff
          label="Agents may use this app's tools"
          on={on()}
          off={props.locked("ai.tools.enabled")}
          set={(v) => void props.save("ai.tools.enabled", v)}
        />
      </Line>
      <Show when={on()}>
        <For each={groups()}>
          {(g) => (
            <>
              <Line title={g.title} says={g.about} locked={props.locked(`ai.tools.${g.key}`)}>
                <button
                  type="button"
                  class="link agents-more"
                  aria-expanded={open() === g.key}
                  aria-label={`Tools of ${g.title}`}
                  onClick={() => setOpen(open() === g.key ? "" : g.key)}
                >
                  {g.tools.length} {g.tools.length === 1 ? "tool" : "tools"}
                  <Icon name="chevron" size={12} class={open() === g.key ? "" : "turn-right"} />
                </button>
                <Show
                  when={!props.locked(`ai.tools.${g.key}`)}
                  fallback={
                    <span class="meta">
                      {choicesOf(g.tools).find((c) => c.value === mode(g))?.label}
                    </span>
                  }
                >
                  <Select
                    label={`${g.title} for agents`}
                    value={mode(g)}
                    options={choicesOf(g.tools)}
                    onChange={(v) => void props.save(`ai.tools.${g.key}`, v)}
                  />
                </Show>
              </Line>
              <Show when={open() === g.key}>
                <ul class="agents-tools" aria-label={`Tools of ${g.title}`}>
                  <For each={g.tools}>
                    {(t) => (
                      <li>
                        <span class="grow" title={t.about}>
                          {t.title}
                        </span>
                        <code>{t.name}</code>
                        <span class="meta agents-need">{asksFor(t.need, mode(g))}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </>
          )}
        </For>
        <p class="meta agents-note">
          What changes something in production is always asked, whatever is chosen here.
        </p>
        <Line
          title="Tools and MCP servers in short"
          says="An agent sees the names at the start and reads the rest of a tool when it needs it. That leaves more room for the work. Counts for new sessions."
          locked={props.locked("ai.tools.on_demand")}
        >
          <OnOff
            label="Tools and MCP servers in short"
            on={props.read("ai.tools.on_demand") !== false}
            off={props.locked("ai.tools.on_demand")}
            set={(v) => void props.save("ai.tools.on_demand", v)}
          />
        </Line>
        <Line
          title="More commands that sign in"
          says="Agents may open the sign-in of Google, Amazon, Azure and others in a terminal for you. Add your company's own here, with commas between."
          locked={props.locked("ai.tools.sign_in_commands")}
        >
          <input
            class="input"
            aria-label="More commands that sign in"
            placeholder="corp-login"
            disabled={props.locked("ai.tools.sign_in_commands")}
            value={((props.read("ai.tools.sign_in_commands") as string[] | undefined) ?? []).join(
              ", ",
            )}
            onChange={(e) =>
              void props.save(
                "ai.tools.sign_in_commands",
                e.currentTarget.value
                  .split(",")
                  .map((x) => x.trim())
                  .filter(Boolean),
              )
            }
          />
        </Line>
        <Line
          title="Past CPU and memory of a cluster"
          says="Agents may read it from Google Cloud, with your own sign-in, or from a Prometheus in the cluster. Off: only what this app measures itself."
          locked={props.locked("kube.usage.outside")}
        >
          <OnOff
            label="Past CPU and memory of a cluster"
            on={props.read("kube.usage.outside") !== false}
            off={props.locked("kube.usage.outside")}
            set={(v) => void props.save("kube.usage.outside", v)}
          />
        </Line>
        <Line
          title="Go on measuring a cluster"
          says="Minutes after an agent asked for CPU and memory that nobody else keeps. Once a minute; 0 for not at all."
          locked={props.locked("kube.usage.keep_minutes")}
        >
          <input
            class="input"
            type="number"
            min="0"
            max="240"
            aria-label="Minutes to go on measuring a cluster"
            disabled={props.locked("kube.usage.keep_minutes")}
            value={(props.read("kube.usage.keep_minutes") as number | undefined) ?? 30}
            onChange={(e) =>
              void props.save(
                "kube.usage.keep_minutes",
                Math.min(240, Math.max(0, Math.round(Number(e.currentTarget.value) || 0))),
              )
            }
          />
        </Line>
        <Line
          title="Agents that run outside this app"
          says="A program that starts this app's MCP server by itself, such as an agent in your own terminal."
          locked={props.locked("ai.tools.outside")}
        >
          <OnOff
            label="Agents that run outside this app"
            on={props.read("ai.tools.outside") === true}
            off={props.locked("ai.tools.outside")}
            set={(v) => void props.save("ai.tools.outside", v)}
          />
        </Line>
      </Show>
    </Group>
  );
}
