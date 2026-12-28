/** For which agents and in which projects something counts: the same choice wherever it is made. */
import { createEffect, For, onMount, Show } from "solid-js";
import { accounts, folderHere, loadAccounts, nameOf } from "../core/agents";
import { lastPart } from "../core/places";
import { type ForWhom, kindStands, kindsOf, reaches, sayWhom, ticked } from "../core/whom";
import { VendorMark } from "../kit/agentMarks";
import { Select } from "../kit/Select";
import "./whom.css";

/** The kind by its name, as its maker writes it. */
export const kindName = (kind: string) =>
  kind === "other"
    ? "Other agents"
    : (accounts()?.find((a) => a.vendor === kind)?.vendor_title ?? kind);
export const inWords = (w?: Partial<ForWhom>) => sayWhom(w, kindName, nameOf, lastPart);

export function Whom(props: { at: ForWhom; off?: boolean; set: (w: Partial<ForWhom>) => void }) {
  onMount(() => {
    if (!accounts()) void loadAccounts().catch(() => undefined);
  });
  const all = () => accounts() ?? [];
  const Tick = (t: { label: string; kind: string; id?: string }) => {
    const is = () =>
      t.id
        ? reaches(props.at.agents, t.id, t.kind)
          ? "all"
          : "none"
        : kindStands(props.at.agents, t.kind, all());
    return (
      <label class="run-check">
        <input
          type="checkbox"
          checked={is() === "all"}
          ref={(el) =>
            createEffect(() => {
              el.indeterminate = is() === "some";
            })
          }
          disabled={props.off}
          onChange={(e) => {
            const box = e.currentTarget;
            const next = ticked(props.at.agents, t, box.checked, all());
            if (next) props.set({ agents: next });
            // Nobody would mean everybody: the last one stays.
            else box.checked = true;
          }}
        />
        <Show when={!t.id}>
          <VendorMark vendor={t.kind} size={13} />
        </Show>
        <span>{t.label}</span>
      </label>
    );
  };
  return (
    <div class="whom">
      <Select
        label="In which projects"
        value={props.at.projects.length ? "some" : "all"}
        off={props.off}
        options={[
          { value: "all", label: "Every project" },
          {
            value: "some",
            label: `Only ${props.at.projects.map(lastPart).join(", ") || lastPart(folderHere()) || "this project"}`,
          },
        ]}
        onChange={(v) => {
          if (v === "all") props.set({ projects: [] });
          else if (!props.at.projects.length && folderHere())
            props.set({ projects: [folderHere()] });
        }}
      />
      <For each={kindsOf(all())}>
        {(kind) => {
          const its = () => all().filter((a) => a.vendor === kind);
          return (
            <fieldset class="whom-kind" aria-label={kindName(kind)}>
              <Tick
                label={its().length > 1 ? `All of ${kindName(kind)}` : kindName(kind)}
                kind={kind}
              />
              <Show when={its().length > 1}>
                <For each={its()}>{(a) => <Tick label={a.name} kind={kind} id={a.id} />}</For>
              </Show>
            </fieldset>
          );
        }}
      </For>
    </div>
  );
}
