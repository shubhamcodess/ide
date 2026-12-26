/**
 * One choice out of a few: the app's own menu under a button, never the
 * system's drop-down. A long list opens the picker, which can be searched.
 */
import { openContextMenu } from "../core/menu";
import { openPicker } from "../core/palette";
import { Icon } from "../kit/icons";

const MENU_MOST = 14;

export function Choice(props: {
  label: string;
  value: string;
  options: { value: string; label: string; meta?: string }[];
  choose: (value: string) => void;
  /** Said while nothing is chosen. */
  none?: string;
}) {
  const now = () => props.options.find((o) => o.value === props.value);
  const open = (button: HTMLElement) => {
    const options = props.options;
    const meta = (o: (typeof options)[number]) => (o.value === props.value ? "shown" : o.meta);
    if (options.length > MENU_MOST)
      return openPicker({
        title: props.label,
        placeholder: props.label,
        items: () =>
          options.map((o) => ({
            id: o.value,
            label: o.label,
            description: meta(o),
            run: () => props.choose(o.value),
          })),
      });
    const at = button.getBoundingClientRect();
    openContextMenu(
      at.left,
      at.bottom + 2,
      options.map((o) => ({ label: o.label, meta: meta(o), run: () => props.choose(o.value) })),
    );
  };
  return (
    <button
      type="button"
      class="choice"
      aria-label={`${props.label}: ${now()?.label ?? "none"}`}
      aria-haspopup="menu"
      onClick={(e) => open(e.currentTarget)}
    >
      <span class="truncate grow">{now()?.label ?? props.none}</span>
      <Icon name="chevron" size={12} />
    </button>
  );
}
