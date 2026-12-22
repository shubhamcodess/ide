/** A long name cut in its middle: names of one family differ at the end. */
import { Show } from "solid-js";

/** The part that stays: from a word border near the end, or the last 12 characters. */
export function tailOf(text: string): string {
  if (text.length < 28) return "";
  return /[-_.][^\s]{4,17}$/.exec(text)?.[0] ?? text.slice(-12);
}

export function Mid(props: { text: string; class?: string }) {
  const end = () => tailOf(props.text);
  return (
    <span class={`mid ${props.class ?? ""}`}>
      <Show when={end()} fallback={<span class="truncate">{props.text}</span>}>
        <span class="truncate">{props.text.slice(0, -end().length)}</span>
        <span class="mid-end">{end()}</span>
      </Show>
    </span>
  );
}
