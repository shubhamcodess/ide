/**
 * Pages of what one can add for the agents: MCP servers now, skills and
 * plugins on the same parts. What one has stands first, with one button to
 * add; what other tools on this computer have follows, a group for each.
 */
import { type JSX, Show } from "solid-js";
import { Icon } from "../kit/icons";
import { Group } from "./agentParts";
import "./things.css";

/** The groups of a page, one under the other. */
export function Things(props: { label: string; children: JSX.Element }) {
  return (
    <section class="tools-page things" aria-label={props.label}>
      {props.children}
    </section>
  );
}

export function ThingGroup(props: {
  title: string;
  says: string;
  /** The mark of the tool it comes from. */
  sign?: JSX.Element;
  count?: number;
  /** The one place to add another. */
  add?: { label: string; run: (by: HTMLElement) => void; menu?: boolean };
  /** What else one does with the group. */
  end?: JSX.Element;
  children: JSX.Element;
}) {
  return (
    <Group
      title={props.title}
      says={props.says}
      sign={props.sign}
      count={props.count}
      end={
        <>
          {props.end}
          <Show when={props.add}>
            {(add) => (
              <button
                type="button"
                class="btn sm"
                aria-haspopup={add().menu ? "menu" : undefined}
                onClick={(e) => add().run(e.currentTarget)}
              >
                <Icon name="plus" size={13} />
                {add().label}
              </button>
            )}
          </Show>
        </>
      }
    >
      {props.children}
    </Group>
  );
}

/** One of them: its name, what it is in a line under it, and what one can do with it at the right. */
export function Thing(props: {
  name: string;
  /** A small word beside the name. */
  kind?: string;
  /** How it does, as a sign before the name. */
  sign?: JSX.Element;
  says: JSX.Element;
  /** All of the line, where it may be cut. */
  hint?: string;
  dim?: boolean;
  chosen?: boolean;
  open?: () => void;
  remove?: () => void;
  menu?: (x: number, y: number, by?: HTMLElement) => void;
  children?: JSX.Element;
}) {
  const inner = () => (
    <>
      <span class="thing-sign">{props.sign}</span>
      <span class="thing-text">
        <span class="thing-name">
          <span class="truncate">{props.name}</span>
          <Show when={props.kind}>
            <span class="meta">{props.kind}</span>
          </Show>
        </span>
        <span class="meta truncate" title={props.hint}>
          {props.says}
        </span>
      </span>
    </>
  );
  const step = (from: HTMLElement, by: 1 | -1) => {
    const all = [
      ...(from.closest(".things")?.querySelectorAll<HTMLElement>("button.thing-main") ?? []),
    ];
    all[all.indexOf(from) + by]?.focus();
  };
  return (
    <fieldset
      aria-label={props.name}
      class="tools-row thing"
      classList={{ on: props.chosen, dim: props.dim, opens: !!props.open }}
      onContextMenu={(e) => {
        if (!props.menu) return;
        e.preventDefault();
        props.menu(e.clientX, e.clientY);
      }}
    >
      <Show when={props.open} fallback={<div class="thing-main">{inner()}</div>}>
        <button
          type="button"
          class="thing-main"
          aria-label={props.name}
          aria-pressed={!!props.chosen}
          onClick={() => props.open?.()}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") step(e.currentTarget, 1);
            else if (e.key === "ArrowUp") step(e.currentTarget, -1);
            else if ((e.key === "Delete" || e.key === "Backspace") && props.remove) props.remove();
            else return;
            e.preventDefault();
          }}
        >
          {inner()}
        </button>
      </Show>
      {props.children}
      <Show when={props.menu}>
        <button
          type="button"
          class="icon-btn"
          title="More"
          aria-label={`More for ${props.name}`}
          aria-haspopup="menu"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            props.menu?.(r.left, r.bottom + 3, e.currentTarget);
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </Show>
    </fieldset>
  );
}
