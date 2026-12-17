import { For, Show } from "solid-js";
import { openView, setProject } from "../core/layout";
import { FILES } from "../core/mock";
import { Icon } from "../kit/icons";
import type { ViewProps } from "./registry";

const SERVICES = [
  { name: "payment-gateway", port: 8081, mem: 164, state: "running", tone: "s-ok" },
  { name: "ledger-service", port: 8082, mem: 138, state: "running", tone: "s-ok" },
  { name: "kafka (local)", port: 9092, mem: 212, state: "frozen", tone: "s-info" },
];

/** The work rail: the task, not the file. Projects, what runs, who is working. */
export function WorkRail(props: ViewProps) {
  return (
    <div class="rail scroll">
      <section>
        <div class="section-label rail-label">
          Projects <span class="num">{props.ws.projects.length}</span>
        </div>
        <For each={props.ws.projects}>
          {(p) => (
            <button
              type="button"
              class="row"
              classList={{ on: props.ws.activeProject === p.id }}
              onClick={() => setProject(p.id)}
            >
              <Icon name="folder" size={14} />
              <span class="grow two-line">
                <span class="truncate">{p.name}</span>
                <span class="meta mono truncate">{p.branch}</span>
              </span>
              <Show when={p.dirty > 0}>
                <span class="meta num s-warn" title="Changed files">
                  {p.dirty} changed
                </span>
              </Show>
            </button>
          )}
        </For>
      </section>

      <section>
        <div class="section-label rail-label">Running</div>
        <For each={SERVICES}>
          {(s) => (
            <button
              type="button"
              class="row"
              onClick={() => openView("services", { singleton: true })}
            >
              <Icon name="server" size={14} />
              <span class="grow truncate">{s.name}</span>
              <span class={`meta ${s.tone}`}>{s.state}</span>
              <span class="meta num w-mem">{s.mem} MB</span>
            </button>
          )}
        </For>
      </section>

      <section>
        <div class="section-label rail-label">Agent sessions</div>
        <button type="button" class="row" onClick={() => openView("agent", { singleton: true })}>
          <Icon name="agent" size={14} />
          <span class="grow two-line">
            <span class="truncate">Refund retry backoff</span>
            <span class="meta truncate">agent:copilot</span>
          </span>
          <span class="meta s-agent">editing</span>
        </button>
        <button
          type="button"
          class="row fg3"
          onClick={() => openView("agent", { singleton: true })}
        >
          <Icon name="plus" size={14} />
          <span class="grow">New session</span>
        </button>
      </section>
    </div>
  );
}

/** File tree across the workspace's repos (flat mock). */
export function Files() {
  return (
    <div class="list scroll">
      <For each={FILES}>
        {(f) => {
          const parts = f.split("/");
          return (
            <button
              type="button"
              class="row"
              onClick={() => openView("editor", { props: { path: f } })}
            >
              <Icon name="file" size={14} />
              <span class="truncate">{parts.pop()}</span>
              <span class="meta truncate push">{parts[0]}</span>
            </button>
          );
        }}
      </For>
    </div>
  );
}
