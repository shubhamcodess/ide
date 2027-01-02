/** Rows and groups of the pages about agents. */
import { type JSX, Show } from "solid-js";
import { Icon } from "../kit/icons";

export function OnOff(props: {
  label: string;
  on: boolean;
  off?: boolean;
  set: (on: boolean) => void;
}) {
  return (
    <button
      type="button"
      class="switch"
      role="switch"
      aria-checked={props.on}
      aria-label={props.label}
      disabled={props.off}
      onClick={() => props.set(!props.on)}
    />
  );
}
export function Group(props: {
  title: string;
  /** What it is, in a line under the title. */
  says?: string;
  end?: JSX.Element;
  /** A mark before the title. */
  sign?: JSX.Element;
  count?: number;
  children: JSX.Element;
}) {
  return (
    <section class="tools-group" aria-label={props.title}>
      <header>
        <Show when={props.sign}>
          <span class="thing-mark">{props.sign}</span>
        </Show>
        <div class="grow">
          <h3>
            {props.title}
            <Show when={props.count}>
              <span class="thing-count num">{props.count}</span>
            </Show>
          </h3>
          <Show when={props.says}>
            <p class="meta">{props.says}</p>
          </Show>
        </div>
        {props.end}
      </header>
      {props.children}
    </section>
  );
}
export function Line(props: {
  title: string;
  says: string;
  locked?: boolean;
  children: JSX.Element;
}) {
  return (
    <div class="tools-row agents-line">
      <div class="grow">
        <div>{props.title}</div>
        <Show when={props.says}>
          <div class="meta">{props.says}</div>
        </Show>
      </div>
      <Show when={props.locked}>
        <span class="pref-lock" title="Set by your organisation">
          <Icon name="lock" size={12} /> Set by your organisation
        </span>
      </Show>
      {props.children}
    </div>
  );
}
/** A row of a form: what it is, and where one says it. */
export function Row(props: { label: string; says?: JSX.Element; children: JSX.Element }) {
  return (
    <div class="signin-row">
      <span class="fg2 signin-label">{props.label}</span>
      <div class="grow">
        {props.children}
        <Show when={props.says}>
          <p class="meta">{props.says}</p>
        </Show>
      </div>
    </div>
  );
}
/** An id out of a name, that no other account has. */
export function idFor(name: string, taken: string[]): string {
  const base =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "_")
      .replace(/^_+|_+$/g, "")
      .slice(0, 28) || "agent";
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}_${n}`;
  return id;
}
/** "a, b" or a line each. */
export const listOf = (t: string) => [
  ...new Set(
    t
      .split(/[\n,]/)
      .map((x) => x.trim())
      .filter(Boolean),
  ),
];
