/**
 * Choosing in the look of the rest: `Select` for one of a list, `Combo` for a
 * box one types in that also knows good answers. Both open the app's own menu,
 * so keys and typing ahead work as there.
 */
import { type JSX, Show } from "solid-js";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { Icon } from "./icons";

export interface Option {
  value: string;
  label: string;
  /** Quiet words at the right. */
  meta?: string;
}
const below = (el: HTMLElement, items: MenuEntry[]) => {
  const r = el.getBoundingClientRect();
  openContextMenu(r.left, r.bottom + 3, items, { width: r.width, back: el });
};

export function Select(props: {
  label: string;
  value: string;
  options: Option[];
  onChange: (value: string) => void;
  /** Shown when nothing of the list is chosen. */
  empty?: string;
  class?: string;
  id?: string;
}) {
  const now = () => props.options.find((o) => o.value === props.value);
  const open = (el: HTMLElement) =>
    below(
      el,
      props.options.map((o) => ({
        label: o.label,
        meta: o.meta,
        checked: o.value === props.value,
        run: () => props.onChange(o.value),
      })),
    );
  return (
    <button
      type="button"
      id={props.id}
      class={`select ${props.class ?? ""}`}
      aria-haspopup="menu"
      aria-label={`${props.label}: ${now()?.label ?? props.empty ?? ""}`}
      disabled={!props.options.length}
      onClick={(e) => open(e.currentTarget)}
      onKeyDown={(e) => {
        if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
        e.preventDefault();
        open(e.currentTarget);
      }}
    >
      <span class="truncate grow">{now()?.label ?? props.empty ?? ""}</span>
      <Show when={now()?.meta}>
        <span class="meta truncate">{now()?.meta}</span>
      </Show>
      <Icon name="chevron" size={12} />
    </button>
  );
}

export function Combo(props: {
  label: string;
  value: string;
  onInput: (value: string) => void;
  /** Good answers, asked for when the list is opened. */
  options: () => Option[] | Promise<Option[]>;
  place?: string;
  /** Several values with commas: a choice adds itself or goes. */
  many?: boolean;
  children?: JSX.Element;
}) {
  let box!: HTMLDivElement;
  const list = () =>
    props.value
      .split(",")
      .map((x) => x.trim())
      .filter(Boolean);
  const choose = (v: string) => {
    if (!props.many) return props.onInput(v);
    const have = list();
    props.onInput((have.includes(v) ? have.filter((x) => x !== v) : [...have, v]).join(","));
  };
  const open = async () => {
    const options = await props.options();
    below(
      box,
      options.length
        ? options.map((o) => ({
            label: o.label,
            meta: o.meta,
            checked: props.many ? list().includes(o.value) : o.value === props.value,
            run: () => choose(o.value),
          }))
        : [{ label: "Nothing was found to choose from", disabled: true }],
    );
  };
  return (
    <div class="combo" ref={box}>
      <input
        class="input mono"
        value={props.value}
        placeholder={props.place}
        aria-label={props.label}
        spellcheck={false}
        onInput={(e) => props.onInput(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown") return;
          e.preventDefault();
          void open();
        }}
      />
      <button
        type="button"
        class="icon-btn"
        tabIndex={-1}
        title={`Choose: ${props.label.toLowerCase()}`}
        aria-label={`Choose: ${props.label.toLowerCase()}`}
        onClick={() => void open()}
      >
        <Icon name="chevron" size={12} />
      </button>
    </div>
  );
}
